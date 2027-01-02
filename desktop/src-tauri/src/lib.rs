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

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatgptLoginStatus {
    pub running: bool,
    pub target_profile_id: Option<String>,
    pub activated_profile_id: Option<String>,
    pub error: Option<String>,
    #[serde(skip)]
    pub cancelled: bool,
    #[serde(skip)]
    pub generation: u64,
}

pub struct AppState {
    pub paths: paths::Paths,
    pub child: listener::SharedChild,
    /// 0: running, 1: asynchronous cleanup, 2: safe to leave the event loop.
    pub exit_phase: AtomicU8,
    pub settings_lock: Arc<Mutex<()>>,
    pub login_status: Arc<Mutex<ChatgptLoginStatus>>,
    pub login_pid: Arc<Mutex<Option<u32>>>,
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
                login_status: Arc::new(Mutex::new(ChatgptLoginStatus::default())),
                login_pid: Arc::new(Mutex::new(None)),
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
            get_chatgpt_login_status,
            cancel_chatgpt_login,
            open_provider_console,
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
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    update: settings::SettingsUpdate,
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
        let saved = settings::save_launcher(&paths, update).map_err(|error| error.to_string())?;
        let current = settings::load(&paths);
        if settings::runtime_changed(&previous, &current) {
            listener::restart_if_running(&app, &paths, &child, &current)
                .map_err(|error| format!("设置已保存，但监听器重启失败：{error:#}"))?;
        }
        Ok(saved)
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
        ensure_switch_ready(&paths, &child)?;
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
fn get_chatgpt_login_status(state: State<'_, AppState>) -> ChatgptLoginStatus {
    state
        .login_status
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

#[tauri::command]
fn open_chatgpt_login(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    force_new: bool,
    activate_profile_id: Option<String>,
) -> Result<ChatgptLoginStatus, String> {
    if state.exit_phase.load(Ordering::Acquire) != 0 {
        return Err("Auralis 正在退出，请等待清理完成".into());
    }
    if !state.paths.engine.is_file() {
        return Err(format!(
            "找不到 Auralis 引擎：{}",
            state.paths.engine.display()
        ));
    }
    let settings_file = settings::load(&state.paths);
    if let Some(id) = activate_profile_id.as_deref() {
        let profile = settings::find_profile(&settings_file, id)?;
        if profile.auth != settings::ProviderAuth::Chatgpt {
            return Err("只有 ChatGPT 订阅渠道可以通过浏览器授权".into());
        }
        if settings::credential_ready(&state.paths, profile) {
            return Err("该渠道已有可用的 ChatGPT 订阅授权，可以直接切换".into());
        }
    }
    let login_model = activate_profile_id
        .as_deref()
        .and_then(|id| {
            settings_file
                .profiles
                .iter()
                .find(|profile| profile.id == id)
        })
        .map(|profile| profile.model.clone())
        .unwrap_or_else(|| settings::DEFAULT_OPENAI_MODEL.into());
    let login_generation = {
        let mut login = state
            .login_status
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if login.running {
            return Err("ChatGPT 授权窗口已经打开，请先在浏览器完成授权".into());
        }
        login.generation = login.generation.wrapping_add(1);
        let generation = login.generation;
        *login = ChatgptLoginStatus {
            running: true,
            target_profile_id: activate_profile_id.clone(),
            activated_profile_id: None,
            error: None,
            cancelled: false,
            generation,
        };
        generation
    };
    let login_config = match write_chatgpt_session_config(
        &state.paths,
        &settings_file,
        &login_model,
        "desktop.chatgpt-login",
    ) {
        Ok(config) => config,
        Err(error) => {
            let mut login = state
                .login_status
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            login.running = false;
            login.error = Some("无法准备 ChatGPT 登录配置，请重试".into());
            return Err(error);
        }
    };

    let before_stamp = settings::chatgpt_credential_path()
        .and_then(|path| std::fs::metadata(path).ok())
        .and_then(|metadata| metadata.modified().ok());
    let mut command = Command::new(&state.paths.engine);
    command.arg("login");
    if force_new {
        command.arg("--new");
    }
    command
        .args(["--config"])
        .arg(&login_config)
        .args(["--provider", "openai", "--auth", "chatgpt"])
        .current_dir(&state.paths.runtime)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW.0);
    }
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_file(&login_config);
            let mut login = state
                .login_status
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            login.running = false;
            login.error = Some("无法启动 ChatGPT 登录，请稍后重试".into());
            return Err(format!("无法启动 ChatGPT 登录：{error}"));
        }
    };
    let child_pid = child.id();
    *state
        .login_pid
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(child_pid);
    let started = state
        .login_status
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let app = app.clone();
    let paths = state.paths.clone();
    let child_process = state.child.clone();
    let settings_lock = state.settings_lock.clone();
    let login_state = state.login_status.clone();
    let login_pid = state.login_pid.clone();
    std::thread::spawn(move || {
        let output = child.wait_with_output();
        let _ = std::fs::remove_file(&login_config);
        {
            let mut current_pid = login_pid
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if *current_pid == Some(child_pid) {
                *current_pid = None;
            }
        }
        let superseded = {
            let login = login_state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            login.cancelled || login.generation != login_generation
        };
        if superseded {
            return;
        }
        let after_stamp = settings::chatgpt_credential_path()
            .and_then(|path| std::fs::metadata(path).ok())
            .and_then(|metadata| metadata.modified().ok());
        let credential_changed = before_stamp != after_stamp;
        let process_succeeded = output
            .as_ref()
            .is_ok_and(|result| result.status.success());
        let authorized = settings::chatgpt_credential_ready()
            && (process_succeeded || !force_new || credential_changed);
        let mut activated_profile_id = None;
        let error = if authorized {
            if let Some(id) = activate_profile_id {
                let _guard = settings_lock
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if let Err(error) = ensure_switch_ready(&paths, &child_process) {
                    Some(format!("授权成功，但无法自动切换：{error}"))
                } else {
                    match settings::activate_profile(&paths, &id) {
                        Ok(_) => {
                            let current = settings::load(&paths);
                            match listener::restart_if_running(
                                &app,
                                &paths,
                                &child_process,
                                &current,
                            ) {
                                Ok(_) => {
                                    activated_profile_id = Some(id);
                                    None
                                }
                                Err(error) => Some(format!("授权成功，但监听器重启失败：{error:#}")),
                            }
                        }
                        Err(error) => Some(format!("授权成功，但切换渠道失败：{error:#}")),
                    }
                }
            } else {
                None
            }
        } else {
            Some(login_failure_message(&output))
        };
        let mut login = login_state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if login.generation != login_generation || login.cancelled {
            return;
        }
        login.running = false;
        login.activated_profile_id = activated_profile_id;
        login.error = error;
    });
    Ok(started)
}

#[tauri::command]
fn cancel_chatgpt_login(app: tauri::AppHandle) -> ChatgptLoginStatus {
    cancel_login(&app)
}

fn cancel_login(app: &tauri::AppHandle) -> ChatgptLoginStatus {
    let state = app.state::<AppState>();
    let pid = state
        .login_pid
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    let status = {
        let mut login = state
            .login_status
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !login.running {
            return login.clone();
        }
        login.running = false;
        login.target_profile_id = None;
        login.activated_profile_id = None;
        login.error = None;
        login.cancelled = true;
        login.clone()
    };
    if let Some(pid) = pid {
        let mut command = Command::new("taskkill");
        command.args(["/PID", &pid.to_string(), "/F"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows::Win32::System::Threading::CREATE_NO_WINDOW;
            command.creation_flags(CREATE_NO_WINDOW.0);
        }
        let _ = command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    status
}

fn login_failure_message(output: &Result<std::process::Output, std::io::Error>) -> String {
    let text = output
        .as_ref()
        .ok()
        .map(|result| String::from_utf8_lossy(&result.stderr))
        .unwrap_or_default();
    if text.contains("超时") {
        "等待 ChatGPT 授权超时，请重新打开登录".into()
    } else if text.contains("拒绝") {
        "ChatGPT 授权被拒绝，请重试".into()
    } else if text.contains("未授权") || text.contains("scope") {
        "登录成功但未授权订阅访问，请重新登录并在网页上同意".into()
    } else {
        "ChatGPT 授权未完成，请重新打开登录并完成浏览器授权".into()
    }
}

fn chatgpt_session_config(settings: &settings::SettingsFile, model: &str) -> String {
    let proxy = match settings.proxy_mode {
        settings::ProxyMode::System => String::new(),
        settings::ProxyMode::Direct => "none".into(),
        settings::ProxyMode::Custom => settings.proxy_url.trim().to_string(),
    };
    let quote = |value: &str| serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
    format!(
        "[app]\nproxy = {}\n\n[model]\nprovider = \"openai\"\n\n[provider.openai]\nauth = \"chatgpt\"\nmodel = {}\nurl = {}\nlive = \"\"\ntranscribe = \"deepseek\"\n",
        quote(&proxy),
        quote(model),
        quote(settings::OPENAI_URL),
    )
}

fn write_chatgpt_session_config(
    paths: &paths::Paths,
    settings: &settings::SettingsFile,
    model: &str,
    prefix: &str,
) -> Result<std::path::PathBuf, String> {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let config = paths
        .runtime
        .join(format!("{prefix}-{}-{suffix}.toml", std::process::id()));
    std::fs::write(&config, chatgpt_session_config(settings, model))
        .map_err(|error| format!("无法准备 ChatGPT 运行配置：{error}"))?;
    Ok(config)
}

fn client_proxy_url(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if value.starts_with("http://") {
        Some(value.to_string())
    } else if value.contains("://") {
        None
    } else {
        Some(format!("http://{value}"))
    }
}

fn windows_system_proxy(scheme: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;

        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
            .ok()?;
        let enabled: u32 = key.get_value("ProxyEnable").ok()?;
        if enabled == 0 {
            return None;
        }
        let server: String = key.get_value("ProxyServer").ok()?;
        let want = if scheme.eq_ignore_ascii_case("https") {
            "https"
        } else {
            "http"
        };
        let (mut matched, mut bare) = (None, None);
        for part in server
            .split(';')
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            if let Some((name, address)) = part.split_once('=') {
                if name.trim().eq_ignore_ascii_case(want) {
                    matched = Some(address.trim().to_string());
                }
            } else if bare.is_none() {
                bare = Some(part.to_string());
            }
        }
        matched.or(bare).and_then(|value| client_proxy_url(&value))
    }
    #[cfg(not(windows))]
    {
        let _ = scheme;
        None
    }
}

fn desktop_proxy_url(settings: &settings::SettingsFile, scheme: &str) -> Option<String> {
    match settings.proxy_mode {
        settings::ProxyMode::System => windows_system_proxy(scheme),
        settings::ProxyMode::Direct => None,
        settings::ProxyMode::Custom => client_proxy_url(&settings.proxy_url),
    }
}

fn connection_client(
    settings: &settings::SettingsFile,
    endpoint: &str,
) -> Result<reqwest::blocking::Client, String> {
    let scheme = if endpoint.starts_with("https://") {
        "https"
    } else {
        "http"
    };
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .no_proxy();
    if let Some(url) = desktop_proxy_url(settings, scheme) {
        let proxy = reqwest::Proxy::all(&url)
            .map_err(|_| "网络代理设置不可用，请检查代理地址".to_string())?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|_| "无法初始化连接测试，请检查代理与系统网络配置".to_string())
}

fn ensure_switch_ready(
    paths: &paths::Paths,
    child: &listener::SharedChild,
) -> Result<(), String> {
    if !listener::is_running(child).map_err(|error| format!("无法检查监听器状态：{error:#}"))? {
        return Ok(());
    }
    if settings::read_env_key_named(&paths.env_file(), settings::DEEPSEEK_KEY_ENV).is_none() {
        return Err("请先在设置页填写 DeepSeek ASR Key".into());
    }
    for required in [&paths.python, &paths.listener_script, &paths.engine] {
        if !required.is_file() {
            return Err(format!("找不到运行所需文件：{}", required.display()));
        }
    }
    Ok(())
}

#[tauri::command]
fn open_provider_console(protocol: String) -> Result<(), String> {
    let url = match protocol.trim().to_ascii_lowercase().as_str() {
        "openai" => "https://platform.openai.com/api-keys",
        "deepseek" => "https://platform.deepseek.com/api_keys",
        _ => return Err("该渠道没有内置的 Key 获取页面".into()),
    };
    let mut command = Command::new("rundll32");
    command.args(["url.dll,FileProtocolHandler", url]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW.0);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开浏览器：{error}"))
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
    let (file, profile, key) = profile_test_snapshot(paths, lock, id)?;
    if let Some(key) = key {
        test_api_profile(&file, &profile, &key)
    } else {
        test_chatgpt_profile(paths, &file, &profile)
    }
}

fn profile_test_snapshot(
    paths: &paths::Paths,
    lock: &Mutex<()>,
    id: Option<&str>,
) -> Result<
    (
        settings::SettingsFile,
        settings::ProviderProfile,
        Option<String>,
    ),
    String,
> {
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
    Ok((file, profile, key))
}

fn test_api_profile(
    settings_file: &settings::SettingsFile,
    profile: &settings::ProviderProfile,
    key: &str,
) -> Result<ConnectionResult, String> {
    let started = std::time::Instant::now();
    let endpoint = format!("{}/models", profile.base_url.trim_end_matches('/'));
    let client = connection_client(settings_file, &endpoint)?;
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
    settings_file: &settings::SettingsFile,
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
    let config =
        write_chatgpt_session_config(paths, settings_file, &profile.model, "desktop.chatgpt-test")?;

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
    let _ = cancel_login(app);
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
        let mut file = settings::SettingsFile::default();
        file.proxy_mode = settings::ProxyMode::Direct;
        let error = test_api_profile(&file, &profile, "fixture\rprivate-key").unwrap_err();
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
        let (file, profile, key) = worker.join().unwrap();
        assert_eq!(file.active_profile_id, "deepseek");
        assert_eq!(profile.base_url, "https://new.example/v1");
        assert_eq!(
            key.as_deref().map(settings::mask_key),
            Some("••••2222".into())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn chatgpt_engine_config_uses_the_desktop_proxy_and_safely_quotes_values() {
        let mut file = settings::SettingsFile::default();
        file.proxy_mode = settings::ProxyMode::Custom;
        file.proxy_url = "http://127.0.0.1:7890".into();
        let config = chatgpt_session_config(&file, "model\"quoted");
        assert!(config.contains("[app]\nproxy = \"http://127.0.0.1:7890\"\n"));
        assert!(config.contains("model = \"model\\\"quoted\"\n"));
        assert!(config.contains("[provider.openai]\nauth = \"chatgpt\"\n"));

        file.proxy_mode = settings::ProxyMode::Direct;
        assert!(chatgpt_session_config(&file, "model").contains("proxy = \"none\"\n"));
        file.proxy_mode = settings::ProxyMode::System;
        assert!(chatgpt_session_config(&file, "model").contains("proxy = \"\"\n"));
    }

    #[test]
    fn connection_test_proxy_mode_is_explicit() {
        let mut file = settings::SettingsFile::default();
        file.proxy_mode = settings::ProxyMode::Direct;
        assert_eq!(desktop_proxy_url(&file, "https"), None);

        file.proxy_mode = settings::ProxyMode::Custom;
        file.proxy_url = "127.0.0.1:7890".into();
        assert_eq!(
            desktop_proxy_url(&file, "https").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        file.proxy_url = "https://unsupported.example".into();
        assert_eq!(desktop_proxy_url(&file, "https"), None);
    }
}
