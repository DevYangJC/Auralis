mod listener;
mod paths;
mod settings;
mod status;
mod tray;

use anyhow::Result;
use serde::Serialize;
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};
use tauri::{Manager, Runtime, State};

pub struct AppState {
    pub paths: paths::Paths,
    pub child: listener::SharedChild,
    /// 0: running, 1: asynchronous cleanup, 2: safe to leave the event loop.
    pub exit_phase: AtomicU8,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionResult {
    pub ok: bool,
    pub message: String,
    pub latency_ms: Option<u64>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_window(app);
        }))
        .setup(|app| {
            let resolved = paths::Paths::resolve(app.handle())?;
            let state = AppState {
                paths: resolved,
                child: listener::new(),
                exit_phase: AtomicU8::new(0),
            };
            let auto_start = settings::load(&state.paths).auto_start;
            app.manage(state);
            tray::build(app.handle())?;
            // The login entry starts hidden so a restored session does not
            // interrupt the desktop the user is returning to. The tray and
            // single-instance activation remain available.
            if std::env::args().any(|argument| argument == "--autostart") {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            if auto_start {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(900));
                    let state = handle.state::<AppState>();
                    if state.exit_phase.load(Ordering::Acquire) != 0 {
                        return;
                    }
                    let settings = settings::load(&state.paths);
                    let _ =
                        listener::start_automatic(&handle, &state.paths, &state.child, &settings);
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    let state = window.app_handle().state::<AppState>();
                    let settings = settings::load(&state.paths);
                    api.prevent_close();
                    if settings.minimize_to_tray {
                        let _ = window.hide();
                    } else {
                        request_quit(window.app_handle());
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            start_listener,
            stop_listener,
            restart_listener,
            get_settings,
            save_settings,
            get_logs,
            open_runtime_dir,
            open_logs,
            open_settings_file,
            test_connection,
            quit_app,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Auralis desktop")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                let state = app.state::<AppState>();
                if state.exit_phase.load(Ordering::Acquire) != 2 {
                    api.prevent_exit();
                    request_quit(app);
                }
            }
        });
}

pub fn show_window<R: Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[tauri::command]
async fn get_status(state: State<'_, AppState>) -> Result<status::Status, String> {
    let (paths, child) = (state.paths.clone(), state.child.clone());
    tauri::async_runtime::spawn_blocking(move || listener::current_status(&paths, &child))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn start_listener(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<status::Status, String> {
    if state.exit_phase.load(Ordering::Acquire) != 0 {
        return Err("Auralis 正在退出，请等待清理完成".into());
    }
    let (paths, child) = (state.paths.clone(), state.child.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let settings = settings::load(&paths);
        listener::start(&app, &paths, &child, &settings).map_err(|error| format!("{error:#}"))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn stop_listener(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<status::Status, String> {
    let (paths, child) = (state.paths.clone(), state.child.clone());
    tauri::async_runtime::spawn_blocking(move || {
        listener::stop(&app, &paths, &child).map_err(|error| format!("{error:#}"))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn restart_listener(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<status::Status, String> {
    if state.exit_phase.load(Ordering::Acquire) != 0 {
        return Err("Auralis 正在退出，请等待清理完成".into());
    }
    let (paths, child) = (state.paths.clone(), state.child.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let settings = settings::load(&paths);
        listener::restart(&app, &paths, &child, &settings).map_err(|error| format!("{error:#}"))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> settings::SettingsView {
    settings::view(&state.paths, &settings::load(&state.paths))
}

#[tauri::command]
fn save_settings(
    state: State<'_, AppState>,
    update: settings::SettingsUpdate,
) -> Result<settings::SettingsView, String> {
    settings::save(&state.paths, update).map_err(|error| error.to_string())
}

#[tauri::command]
fn get_logs(
    state: State<'_, AppState>,
    source: String,
    max: Option<usize>,
) -> Vec<listener::LogEntry> {
    listener::recent(&state.paths, &source, max.unwrap_or(240))
}

#[tauri::command]
fn open_runtime_dir(state: State<'_, AppState>) -> Result<(), String> {
    open_folder(&state.paths.runtime)
}

#[tauri::command]
fn open_logs(state: State<'_, AppState>) -> Result<(), String> {
    let path = state.paths.listener_log();
    if !path.exists() {
        return Err("监听日志还没有生成".into());
    }
    Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开日志：{error}"))
}

#[tauri::command]
fn open_settings_file(state: State<'_, AppState>) -> Result<(), String> {
    let path = state.paths.settings_file.clone();
    if !path.exists() {
        settings::save(
            &state.paths,
            settings::SettingsUpdate {
                provider: settings::DEFAULT_PROVIDER.into(),
                model: settings::DEFAULT_MODEL.into(),
                endpoint_ms: 600,
                threshold: 400,
                pre_roll_ms: 300,
                auto_start: true,
                launch_at_login: false,
                minimize_to_tray: true,
                api_key: None,
            },
        )
        .map_err(|error| error.to_string())?;
    }
    Command::new("notepad")
        .arg(&path)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开设置文件：{error}"))
}

#[tauri::command]
async fn test_connection(state: State<'_, AppState>) -> Result<ConnectionResult, String> {
    let key = settings::read_env_key(&state.paths.env_file())
        .ok_or_else(|| "请先在设置里填写 DeepSeek API Key".to_string())?;
    tauri::async_runtime::spawn_blocking(move || test_deepseek(key))
        .await
        .map_err(|error| error.to_string())?
}

fn test_deepseek(key: String) -> Result<ConnectionResult, String> {
    let started = std::time::Instant::now();
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get("https://api.deepseek.com/models")
        .bearer_auth(key)
        .send()
        .map_err(|error| format!("连接 DeepSeek 失败：{error}"))?;
    let latency = started.elapsed().as_millis() as u64;
    let status = response.status();
    if status.is_success() {
        Ok(ConnectionResult {
            ok: true,
            message: format!("DeepSeek 连接正常 · {latency} ms"),
            latency_ms: Some(latency),
        })
    } else if status.as_u16() == 401 {
        Ok(ConnectionResult {
            ok: false,
            message: "Key 无效或已失效，请重新填写".into(),
            latency_ms: Some(latency),
        })
    } else {
        Ok(ConnectionResult {
            ok: false,
            message: format!("DeepSeek 返回 HTTP {} · {latency} ms", status.as_u16()),
            latency_ms: Some(latency),
        })
    }
}

#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    request_quit(&app);
}

pub fn request_quit(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    if state
        .exit_phase
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    listener::begin_shutdown(&state.child);
    let (app, paths, child) = (app.clone(), state.paths.clone(), state.child.clone());
    std::thread::spawn(move || {
        match listener::stop(&app, &paths, &child) {
            Ok(_) => {
                app.state::<AppState>()
                    .exit_phase
                    .store(2, Ordering::Release);
                app.exit(0);
            }
            Err(_) => {
                // The supervisor publishes the cleanup error. Keep its job
                // handle alive so the user can retry instead of orphaning it.
                app.state::<AppState>()
                    .exit_phase
                    .store(0, Ordering::Release);
                listener::cancel_shutdown(&child);
                show_window(&app);
            }
        }
    });
}

fn open_folder(path: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|error| error.to_string())?;
    Command::new("explorer")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开目录：{error}"))
}
