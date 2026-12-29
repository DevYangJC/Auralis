mod listener;
mod paths;
mod settings;
mod status;
mod tray;

use anyhow::Result;
use serde::Serialize;
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Manager, Runtime, State};

pub struct AppState {
    pub paths: paths::Paths,
    pub child: listener::SharedChild,
    /// 0: running, 1: asynchronous cleanup, 2: safe to leave the event loop.
    pub exit_phase: AtomicU8,
    pub settings_lock: Arc<Mutex<()>>,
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
                settings_lock: Arc::new(Mutex::new(())),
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
                    let _guard = state
                        .settings_lock
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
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
            save_provider_profile,
            delete_provider_profile,
            activate_provider_profile,
            test_provider_profile,
            open_chatgpt_login,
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
    let (paths, child, lock) = (
        state.paths.clone(),
        state.child.clone(),
        state.settings_lock.clone(),
    );
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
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
    let (paths, child, lock) = (
        state.paths.clone(),
        state.child.clone(),
        state.settings_lock.clone(),
    );
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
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
    let (paths, child, lock) = (
        state.paths.clone(),
        state.child.clone(),
        state.settings_lock.clone(),
    );
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        let settings = settings::load(&paths);
        listener::restart(&app, &paths, &child, &settings).map_err(|error| format!("{error:#}"))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Result<settings::SettingsView, String> {
    let (paths, lock) = (state.paths.clone(), state.settings_lock.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        settings::view(&paths, &settings::load(&paths))
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
async fn save_settings(
    state: State<'_, AppState>,
    update: settings::SettingsUpdate,
) -> Result<settings::SettingsView, String> {
    let (paths, lock) = (state.paths.clone(), state.settings_lock.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        settings::save_launcher(&paths, update).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn save_provider_profile(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: settings::ProviderProfileInput,
) -> Result<settings::SettingsView, String> {
    if state.exit_phase.load(Ordering::Acquire) != 0 {
        return Err("Auralis 正在退出，请等待清理完成".into());
    }
    let (paths, child, lock) = (
        state.paths.clone(),
        state.child.clone(),
        state.settings_lock.clone(),
    );
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        let previous = settings::load(&paths);
        let previous_active = settings::active_profile(&previous)?.clone();
        let previous_key = settings::credential_value(&paths, &previous_active).ok();
        let next = settings::save_profile(&paths, input).map_err(|error| format!("{error:#}"))?;
        let current = settings::load(&paths);
        let current_active = settings::active_profile(&current)?;
        let current_key = settings::credential_value(&paths, current_active).ok();
        if previous_active != *current_active || previous_key != current_key {
            listener::restart_if_running(&app, &paths, &child, &current)
                .map_err(|error| format!("渠道已保存，但监听器重启失败：{error:#}"))?;
        }
        Ok(next)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn delete_provider_profile(
    state: State<'_, AppState>,
    id: String,
) -> Result<settings::SettingsView, String> {
    let (paths, lock) = (state.paths.clone(), state.settings_lock.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        settings::delete_profile(&paths, &id).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn activate_provider_profile(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<settings::SettingsView, String> {
    if state.exit_phase.load(Ordering::Acquire) != 0 {
        return Err("Auralis 正在退出，请等待清理完成".into());
    }
    let (paths, child, lock) = (
        state.paths.clone(),
        state.child.clone(),
        state.settings_lock.clone(),
    );
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        let previous = settings::load(&paths);
        settings::find_profile(&previous, &id)?;
        if previous.active_profile_id == id {
            return Ok(settings::view(&paths, &previous));
        }
        let next = settings::activate_profile(&paths, &id).map_err(|error| format!("{error:#}"))?;
        let current = settings::load(&paths);
        listener::restart_if_running(&app, &paths, &child, &current)
            .map_err(|error| format!("渠道已切换，但监听器重启失败：{error:#}"))?;
        Ok(next)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn test_provider_profile(
    state: State<'_, AppState>,
    id: String,
) -> Result<ConnectionResult, String> {
    let (paths, lock) = (state.paths.clone(), state.settings_lock.clone());
    tauri::async_runtime::spawn_blocking(move || test_profile(&paths, &lock, Some(&id)))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
fn open_chatgpt_login(state: State<'_, AppState>, force_new: bool) -> Result<(), String> {
    if !state.paths.engine.is_file() {
        return Err(format!(
            "找不到 Auralis 引擎：{}",
            state.paths.engine.display()
        ));
    }
    let mut command = Command::new(&state.paths.engine);
    command.arg("login");
    if force_new {
        command.arg("--new");
    }
    command.current_dir(&state.paths.runtime);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NEW_CONSOLE;
        command.creation_flags(CREATE_NEW_CONSOLE.0);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法启动 ChatGPT 登录：{error}"))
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
async fn open_settings_file(state: State<'_, AppState>) -> Result<(), String> {
    let (paths, lock) = (state.paths.clone(), state.settings_lock.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        settings::ensure_file(&paths).map_err(|error| error.to_string())?;
        Command::new("notepad")
            .arg(&paths.settings_file)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("无法打开设置文件：{error}"))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn test_connection(state: State<'_, AppState>) -> Result<ConnectionResult, String> {
    let (paths, lock) = (state.paths.clone(), state.settings_lock.clone());
    tauri::async_runtime::spawn_blocking(move || test_profile(&paths, &lock, None))
        .await
        .map_err(|error| error.to_string())?
}

fn test_profile(
    paths: &paths::Paths,
    lock: &Mutex<()>,
    id: Option<&str>,
) -> Result<ConnectionResult, String> {
    let (profile, key) = profile_test_snapshot(paths, lock, id)?;
    if let Some(key) = key {
        test_api_profile(&profile, &key)
    } else {
        test_chatgpt_profile(paths, &profile)
    }
}

fn profile_test_snapshot(
    paths: &paths::Paths,
    lock: &Mutex<()>,
    id: Option<&str>,
) -> Result<(settings::ProviderProfile, Option<String>), String> {
    let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
    let file = settings::load(paths);
    let profile = match id {
        Some(id) => settings::find_profile(&file, id)?,
        None => settings::active_profile(&file)?,
    }
    .clone();
    let key = match profile.auth {
        settings::ProviderAuth::ApiKey => Some(settings::credential_value(paths, &profile)?),
        settings::ProviderAuth::Chatgpt => None,
    };
    Ok((profile, key))
}

fn test_api_profile(
    profile: &settings::ProviderProfile,
    key: &str,
) -> Result<ConnectionResult, String> {
    let started = std::time::Instant::now();
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|_| "无法初始化连接测试，请检查系统网络配置".to_string())?;
    let endpoint = format!("{}/models", profile.base_url.trim_end_matches('/'));
    let response = client
        .get(endpoint)
        .bearer_auth(key)
        .send()
        .map_err(|_| format!("连接 {} 失败，请检查网络、接口地址及凭据", profile.name))?;
    let latency = started.elapsed().as_millis() as u64;
    let status = response.status();
    if status.is_success() {
        Ok(ConnectionResult {
            ok: true,
            message: format!("{} 连接正常 · {latency} ms", profile.name),
            latency_ms: Some(latency),
        })
    } else if matches!(status.as_u16(), 401 | 403) {
        Ok(ConnectionResult {
            ok: false,
            message: "API Key 无效、权限不足或已失效，请重新填写".into(),
            latency_ms: Some(latency),
        })
    } else {
        Ok(ConnectionResult {
            ok: false,
            message: format!(
                "{} 返回 HTTP {} · {latency} ms",
                profile.name,
                status.as_u16()
            ),
            latency_ms: Some(latency),
        })
    }
}

fn test_chatgpt_profile(
    paths: &paths::Paths,
    profile: &settings::ProviderProfile,
) -> Result<ConnectionResult, String> {
    if !settings::chatgpt_credential_ready() {
        return Ok(ConnectionResult {
            ok: false,
            message: "尚未登录 ChatGPT 订阅，请先完成浏览器授权".into(),
            latency_ms: None,
        });
    }
    if !paths.engine.is_file() {
        return Err("找不到 Auralis 引擎，无法验证 ChatGPT 登录".into());
    }
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let config = paths.runtime.join(format!(
        "desktop.chatgpt-test-{}-{suffix}.toml",
        std::process::id()
    ));
    let escaped = profile.model.replace('\\', "\\\\").replace('"', "\\\"");
    let body = format!(
        "[model]\nprovider = \"openai\"\n\n[provider.openai]\nauth = \"chatgpt\"\nmodel = \"{escaped}\"\nurl = \"{}\"\nlive = \"\"\ntranscribe = \"deepseek\"\n",
        settings::OPENAI_URL
    );
    std::fs::write(&config, body).map_err(|error| format!("无法准备 ChatGPT 连接测试：{error}"))?;

    let started = std::time::Instant::now();
    let mut command = Command::new(&paths.engine);
    command
        .args(["models", "--config"])
        .arg(&config)
        .args(["--provider", "openai", "--auth", "chatgpt"])
        .current_dir(&paths.runtime)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW.0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_file(&config);
            return Err(format!("无法验证 ChatGPT 登录：{error}"));
        }
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(());
            }
            Err(_error) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(());
            }
        }
    };
    let _ = std::fs::remove_file(&config);
    let latency = started.elapsed().as_millis() as u64;
    match status {
        Ok(status) if status.success() => Ok(ConnectionResult {
            ok: true,
            message: format!("ChatGPT 订阅连接正常 · {latency} ms"),
            latency_ms: Some(latency),
        }),
        Ok(_) => Ok(ConnectionResult {
            ok: false,
            message: "ChatGPT 登录校验失败，请重新登录后再试".into(),
            latency_ms: Some(latency),
        }),
        Err(()) => Ok(ConnectionResult {
            ok: false,
            message: "ChatGPT 连接校验超时，请检查网络后重试".into(),
            latency_ms: Some(latency),
        }),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_errors_do_not_expose_request_details() {
        let mut profile = settings::SettingsFile::default().profiles.remove(1);
        profile.base_url = "https://example.invalid/private-endpoint".into();
        let error = test_api_profile(&profile, "fixture\rprivate-key").unwrap_err();
        assert!(!error.contains("private-key"));
        assert!(!error.contains("private-endpoint"));
        assert!(!error.contains("example.invalid"));
        assert!(error.contains("OpenAI API"));
    }

    #[test]
    fn connection_snapshot_waits_for_config_changes_and_keeps_credentials_paired() {
        let dir = std::env::temp_dir().join(format!(
            "auralis-connection-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = paths::Paths {
            root: dir.clone(),
            runtime: dir.clone(),
            listener_script: dir.join("listener.py"),
            python: dir.join("python.exe"),
            engine: dir.join("auralis.exe"),
            settings_file: dir.join("settings.json"),
        };
        let mut file = settings::SettingsFile::default();
        std::fs::write(&paths.settings_file, serde_json::to_vec(&file).unwrap()).unwrap();
        std::fs::write(paths.env_file(), "OPENAI_API_KEY=fixture-old-1111\n").unwrap();
        let lock = Arc::new(Mutex::new(()));
        let guard = lock.lock().unwrap();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let test_paths = paths.clone();
        let test_lock = lock.clone();
        let worker = std::thread::spawn(move || {
            ready_tx.send(()).unwrap();
            profile_test_snapshot(&test_paths, &test_lock, Some("openai")).unwrap()
        });
        ready_rx.recv().unwrap();
        file.profiles[1].base_url = "https://new.example/v1".into();
        std::fs::write(paths.env_file(), "OPENAI_API_KEY=fixture-new-2222\n").unwrap();
        std::fs::write(&paths.settings_file, serde_json::to_vec(&file).unwrap()).unwrap();
        drop(guard);
        let (profile, key) = worker.join().unwrap();
        assert_eq!(profile.base_url, "https://new.example/v1");
        assert_eq!(
            key.as_deref().map(settings::mask_key),
            Some("••••2222".into())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
