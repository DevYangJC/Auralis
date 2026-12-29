use crate::paths::Paths;
use crate::status::{self, ActiveSession, Status};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Emitter;

const MAX_LOG_BYTES: u64 = 256 * 1024;
const MAX_LINE_BYTES: usize = 32 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub at: String,
    pub source: String,
    pub level: String,
    pub message: String,
}

/// Waiting for lifecycle operations never blocks status reads or the UI thread.
#[derive(Default)]
pub struct Supervisor {
    operation: Mutex<()>,
    session: Mutex<Session>,
    touched: AtomicBool,
    closing: AtomicBool,
}

#[derive(Default)]
struct Session {
    generation: u64,
    process: Option<ProcessTree>,
    stopping: bool,
    error: Option<String>,
}

pub type SharedChild = Arc<Supervisor>;

pub fn new() -> SharedChild {
    Arc::new(Supervisor::default())
}

pub fn begin_shutdown(child: &SharedChild) {
    child.closing.store(true, Ordering::Release);
}

pub fn cancel_shutdown(child: &SharedChild) {
    child.closing.store(false, Ordering::Release);
}

pub fn current_status(paths: &Paths, child: &SharedChild) -> Status {
    let session = child.session.lock().unwrap_or_else(|e| e.into_inner());
    snapshot(paths, &session)
}

pub fn is_running(child: &SharedChild) -> Result<bool> {
    let mut session = child
        .session
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    Ok(match session.process.as_mut() {
        Some(process) => process.process.try_wait()?.is_none(),
        None => false,
    })
}

fn snapshot(paths: &Paths, session: &Session) -> Status {
    let active = session.process.as_ref().map(|process| ActiveSession {
        generation: session.generation,
        pid: process.process.id(),
        stopping: session.stopping,
    });
    let mut current = status::read(paths, active);
    if let Some(error) = &session.error {
        current.state = "error".into();
        current.error = Some(error.clone());
        current.last_event = Some(error.clone());
    }
    current
}

pub fn start(
    app: &tauri::AppHandle,
    paths: &Paths,
    child: &SharedChild,
    settings: &crate::settings::SettingsFile,
) -> Result<Status> {
    let _operation = child.operation.lock().unwrap_or_else(|e| e.into_inner());
    child.touched.store(true, Ordering::Release);
    let result = start_locked(app, paths, child, settings);
    if let Err(error) = &result {
        report_error(app, paths, child, format!("监听器启动失败：{error:#}"));
    }
    result
}

pub fn start_automatic(
    app: &tauri::AppHandle,
    paths: &Paths,
    child: &SharedChild,
    settings: &crate::settings::SettingsFile,
) -> Result<Status> {
    let _operation = child.operation.lock().unwrap_or_else(|e| e.into_inner());
    if child.touched.swap(true, Ordering::AcqRel) {
        return Ok(current_status(paths, child));
    }
    let result = start_locked(app, paths, child, settings);
    if let Err(error) = &result {
        report_error(app, paths, child, format!("自动启动失败：{error:#}"));
    }
    result
}

fn start_locked(
    app: &tauri::AppHandle,
    paths: &Paths,
    child: &SharedChild,
    settings: &crate::settings::SettingsFile,
) -> Result<Status> {
    if child.closing.load(Ordering::Acquire) {
        bail!("Auralis 正在退出，已取消新的监听任务");
    }
    {
        let mut session = child.session.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(process) = session.process.as_mut() {
            if process.process.try_wait()?.is_none() {
                return Ok(snapshot(paths, &session));
            }
            process.terminate_all()?;
            session.process = None;
        }
    }
    let voice_key =
        crate::settings::read_env_key_named(&paths.env_file(), crate::settings::DEEPSEEK_KEY_ENV)
            .context("请先在语音转写设置里填写 DeepSeek ASR API Key")?;
    let profile = crate::settings::active_profile(settings).map_err(anyhow::Error::msg)?;
    if !crate::settings::credential_ready(paths, profile) {
        match profile.auth {
            crate::settings::ProviderAuth::ApiKey => {
                bail!("请先为当前渠道「{}」填写 API Key", profile.name);
            }
            crate::settings::ProviderAuth::Chatgpt => {
                bail!("请先在当前渠道「{}」完成 ChatGPT 订阅登录", profile.name);
            }
        }
    }
    let profile_key = match profile.auth {
        crate::settings::ProviderAuth::ApiKey => {
            Some(crate::settings::credential_value(paths, profile).map_err(anyhow::Error::msg)?)
        }
        crate::settings::ProviderAuth::Chatgpt => None,
    };
    for path in [&paths.python, &paths.listener_script, &paths.engine] {
        if !path.is_file() {
            bail!("找不到运行所需文件：{}", path.display());
        }
    }
    match std::fs::remove_file(paths.stop_file()) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("无法清除旧的停止信号"),
    }
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.runtime.join("desktop.listener.log"))
        .context("cannot open the listener log")?;
    let mut command = Command::new(&paths.python);
    command
        .arg("-u")
        .arg(&paths.listener_script)
        .args(["--endpoint-ms", &settings.endpoint_ms.to_string()])
        .args(["--threshold", &settings.threshold.to_string()])
        .args(["--pre-roll-ms", &settings.pre_roll_ms.to_string()])
        .current_dir(&paths.runtime)
        .env("AURALIS_RUNTIME_DIR", &paths.runtime)
        .env("AURALIS_ENGINE", &paths.engine)
        .env("AURALIS_STATUS_FILE", paths.status_file())
        .env("AURALIS_LISTENER_LOG", paths.listener_log())
        .env("AURALIS_ROOT", &paths.root)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log));
    configure_profile_environment(&mut command, profile, &voice_key, profile_key.as_deref());
    configure_optimization_environment(&mut command, settings);

    let mut session = child.session.lock().unwrap_or_else(|e| e.into_inner());
    session.generation = session.generation.wrapping_add(1);
    session.stopping = false;
    session.error = None;
    let generation = session.generation;
    command.env("AURALIS_SESSION_ID", generation.to_string());
    status::write_starting(paths, settings, generation, None)?;
    let _ = app.emit("auralis://status", snapshot(paths, &session));
    let mut tail = Tail::new(paths);
    File::create(paths.agent_log()).context("无法准备引擎日志")?;
    let process = ProcessTree::spawn(&mut command, |pid| {
        status::write_starting(paths, settings, generation, Some(pid))
    })?;
    session.process = Some(process);
    let started = snapshot(paths, &session);
    let _ = app.emit("auralis://status", started.clone());
    drop(session);

    let (app, paths, child) = (app.clone(), paths.clone(), child.clone());
    std::thread::spawn(move || monitor(app, paths, child, generation, &mut tail));
    Ok(started)
}

fn configure_profile_environment(
    command: &mut Command,
    profile: &crate::settings::ProviderProfile,
    voice_key: &str,
    profile_key: Option<&str>,
) {
    command
        .env("AURALIS_ENGINE_PROVIDER", &profile.id)
        .env("AURALIS_ENGINE_MODEL", &profile.model)
        .env("AURALIS_ENGINE_PROTOCOL", profile.protocol.as_str())
        .env("AURALIS_ENGINE_AUTH", profile.auth.engine_name())
        .env("AURALIS_ENGINE_URL", &profile.base_url)
        .env("AURALIS_ENGINE_KEY_ENV", &profile.api_key_env)
        .env("AURALIS_ENGINE_NAME", &profile.name)
        .env_remove(crate::settings::DEEPSEEK_KEY_ENV)
        .env_remove(&profile.api_key_env)
        .env(crate::settings::DEEPSEEK_KEY_ENV, voice_key);
    if let Some(key) = profile_key {
        command.env(&profile.api_key_env, key);
    }
}

fn configure_optimization_environment(
    command: &mut Command,
    settings: &crate::settings::SettingsFile,
) {
    for (name, value) in optimization_environment(settings) {
        command.env(name, value);
    }
}

fn optimization_environment(
    settings: &crate::settings::SettingsFile,
) -> Vec<(&'static str, String)> {
    vec![
        (
            "AURALIS_ENGINE_PROXY_MODE",
            settings.proxy_mode.as_str().into(),
        ),
        ("AURALIS_ENGINE_PROXY_URL", settings.proxy_url.clone()),
        ("AURALIS_ENGINE_GO_ON_S", settings.go_on_s.to_string()),
        ("AURALIS_ENGINE_FILM", bool_flag(settings.film)),
        (
            "AURALIS_ENGINE_EFFORT",
            settings.deepseek_effort.as_str().into(),
        ),
        (
            "AURALIS_ENGINE_TWICE",
            bool_flag(settings.deepseek_twice),
        ),
        (
            "AURALIS_ENGINE_PLAIN_AFTER_MS",
            settings.plain_after_ms.to_string(),
        ),
    ]
}

fn bool_flag(value: bool) -> String {
    if value { "1" } else { "0" }.into()
}

pub fn stop(app: &tauri::AppHandle, paths: &Paths, child: &SharedChild) -> Result<Status> {
    let _operation = child.operation.lock().unwrap_or_else(|e| e.into_inner());
    child.touched.store(true, Ordering::Release);
    let result = stop_locked(app, paths, child);
    if let Err(error) = &result {
        report_error(app, paths, child, format!("停止监听失败：{error:#}"));
    }
    result
}

fn stop_locked(app: &tauri::AppHandle, paths: &Paths, child: &SharedChild) -> Result<Status> {
    {
        let mut session = child.session.lock().unwrap_or_else(|e| e.into_inner());
        if session.process.is_none() {
            session.stopping = false;
            session.error = None;
            status::write_stopped(paths)?;
            let current = snapshot(paths, &session);
            let _ = app.emit("auralis://status", current.clone());
            return Ok(current);
        }
        session.stopping = true;
        status::write_stopping(paths)?;
        let _ = app.emit("auralis://status", snapshot(paths, &session));
    }
    // If the signal cannot be written, still close the supervised process tree.
    let signal_error = File::create(paths.stop_file()).err();
    let deadline = Instant::now() + Duration::from_secs(10);
    if signal_error.is_none() {
        while Instant::now() < deadline {
            let mut session = child.session.lock().unwrap_or_else(|e| e.into_inner());
            let exited = match session.process.as_mut() {
                Some(process) => process.process.try_wait()?.is_some(),
                None => true,
            };
            drop(session);
            if exited {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let mut session = child.session.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(process) = session.process.as_mut() {
        process
            .terminate_all()
            .context("无法清理监听器与引擎进程树")?;
    }
    session.process = None;
    session.stopping = false;
    session.error = None;
    status::write_stopped(paths)?;
    let stopped = snapshot(paths, &session);
    let _ = app.emit("auralis://status", stopped.clone());
    if let Some(error) = signal_error {
        return Err(error).context("停止信号写入失败；进程树已安全关闭");
    }
    Ok(stopped)
}

pub fn restart(
    app: &tauri::AppHandle,
    paths: &Paths,
    child: &SharedChild,
    settings: &crate::settings::SettingsFile,
) -> Result<Status> {
    let _operation = child.operation.lock().unwrap_or_else(|e| e.into_inner());
    child.touched.store(true, Ordering::Release);
    let result =
        stop_locked(app, paths, child).and_then(|_| start_locked(app, paths, child, settings));
    if let Err(error) = &result {
        report_error(app, paths, child, format!("重新启动失败：{error:#}"));
    }
    result
}

pub fn restart_if_running(
    app: &tauri::AppHandle,
    paths: &Paths,
    child: &SharedChild,
    settings: &crate::settings::SettingsFile,
) -> Result<Status> {
    let _operation = child
        .operation
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let running = {
        let mut session = child
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match session.process.as_mut() {
            Some(process) => process.process.try_wait()?.is_none(),
            None => false,
        }
    };
    if !running {
        return Ok(current_status(paths, child));
    }
    child.touched.store(true, Ordering::Release);
    let result =
        stop_locked(app, paths, child).and_then(|_| start_locked(app, paths, child, settings));
    if let Err(error) = &result {
        report_error(
            app,
            paths,
            child,
            format!("切换渠道后重新启动失败：{error:#}"),
        );
    }
    result
}

fn report_error(app: &tauri::AppHandle, paths: &Paths, child: &SharedChild, message: String) {
    let mut session = child.session.lock().unwrap_or_else(|e| e.into_inner());
    session.error = Some(message.clone());
    let _ = status::write_error(paths, message);
    let _ = app.emit("auralis://status", snapshot(paths, &session));
}

fn monitor(
    app: tauri::AppHandle,
    paths: Paths,
    child: SharedChild,
    generation: u64,
    tail: &mut Tail,
) {
    loop {
        let mut session = child.session.lock().unwrap_or_else(|e| e.into_inner());
        if session.generation != generation {
            return;
        }
        let mut finished = session.process.is_none();
        if !session.stopping {
            let outcome = session
                .process
                .as_mut()
                .map(|process| process.process.try_wait());
            match outcome {
                Some(Ok(Some(exit))) => {
                    let existing = status::read(&paths, None).error;
                    let error = if exit.success() {
                        existing
                    } else {
                        Some(existing.unwrap_or_else(|| {
                            format!("监听器退出，代码 {}", exit.code().unwrap_or(-1))
                        }))
                    };
                    let cleanup = session.process.as_mut().unwrap().terminate_all();
                    if let Err(error) = cleanup {
                        session.error = Some(format!("监听器退出后清理失败：{error:#}"));
                    } else {
                        session.process = None;
                        session.error = error;
                        finished = true;
                    }
                    if let Some(error) = &session.error {
                        let _ = status::write_error(&paths, error);
                    } else {
                        let _ = status::write_stopped(&paths);
                    }
                }
                Some(Err(error)) => {
                    session.error = Some(format!("无法读取监听器状态：{error}"));
                }
                _ => {}
            }
        }
        // Checking the generation and emitting share a lock, so an old monitor
        // cannot publish stopped/error after a new start has emitted starting.
        for entry in tail.read(&paths) {
            let _ = app.emit("auralis://log", entry);
        }
        let _ = app.emit("auralis://status", snapshot(&paths, &session));
        drop(session);
        if finished {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

struct ProcessTree {
    process: Child,
    job: Job,
}

impl ProcessTree {
    fn spawn(command: &mut Command, before_resume: impl FnOnce(u32) -> Result<()>) -> Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::{ChildExt, CommandExt};
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED, ResumeThread};

        let job = Job::new()?;
        command.creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0);
        let mut process = command
            .spawn()
            .context("无法启动监听器，请检查内置 Python 环境")?;
        let ready = (|| {
            job.assign(&process)?;
            before_resume(process.id())?;
            let resumed =
                unsafe { ResumeThread(HANDLE(process.main_thread_handle().as_raw_handle())) };
            if resumed != 1 {
                bail!(
                    "无法恢复监听器主线程（挂起计数 {resumed}）：{}",
                    std::io::Error::last_os_error()
                );
            }
            Ok(())
        })();
        if let Err(error) = ready {
            let _ = process.kill();
            let _ = job.terminate();
            let _ = process.wait();
            return Err(error);
        }
        Ok(Self { process, job })
    }

    fn terminate_all(&mut self) -> Result<()> {
        self.job.terminate()?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.job.active_processes()? > 0 {
            if Instant::now() >= deadline {
                bail!("进程树在 5 秒内仍未退出");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        // Job accounting can reach zero just before Rust's Child observes the
        // exited process. Poll briefly so callers never see a stale live child.
        while self.process.try_wait()?.is_none() {
            if Instant::now() >= deadline {
                bail!("Windows 未回报监听器退出状态");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(())
    }
}

struct Job(std::os::windows::io::OwnedHandle);

impl Job {
    fn new() -> Result<Self> {
        use std::os::windows::io::FromRawHandle;
        use windows::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        let raw = unsafe { CreateJobObjectW(None, windows::core::PCWSTR::null()) }?;
        // SECURITY_ATTRIBUTES=None makes this handle non-inheritable.
        let job = Self(unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(raw.0) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                job.raw(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        }?;
        Ok(job)
    }

    fn raw(&self) -> windows::Win32::Foundation::HANDLE {
        use std::os::windows::io::AsRawHandle;
        windows::Win32::Foundation::HANDLE(self.0.as_raw_handle())
    }

    fn assign(&self, process: &Child) -> Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{Foundation::HANDLE, System::JobObjects::AssignProcessToJobObject};
        unsafe { AssignProcessToJobObject(self.raw(), HANDLE(process.as_raw_handle())) }
            .context("无法把监听器加入受控进程树")
    }

    fn terminate(&self) -> Result<()> {
        unsafe { windows::Win32::System::JobObjects::TerminateJobObject(self.raw(), 0) }
            .context("Windows 无法关闭受控进程树")
    }

    fn active_processes(&self) -> Result<u32> {
        use windows::Win32::System::JobObjects::{
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
            QueryInformationJobObject,
        };
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        unsafe {
            QueryInformationJobObject(
                Some(self.raw()),
                JobObjectBasicAccountingInformation,
                (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                std::mem::size_of_val(&accounting) as u32,
                None,
            )
        }?;
        Ok(accounting.ActiveProcesses)
    }
}

#[derive(Default)]
struct Cursor {
    offset: u64,
    pending: Vec<u8>,
    discard_line: bool,
}

pub struct Tail {
    listener: Cursor,
    agent: Cursor,
}

impl Tail {
    fn new(paths: &Paths) -> Self {
        Self {
            listener: Cursor {
                offset: file_len(&paths.listener_log()),
                ..Cursor::default()
            },
            // The engine truncates this log at every start.
            agent: Cursor::default(),
        }
    }

    fn read(&mut self, paths: &Paths) -> Vec<LogEntry> {
        let mut out = self.listener.read(&paths.listener_log(), "listener");
        out.extend(self.agent.read(&paths.agent_log(), "agent"));
        out
    }
}

impl Cursor {
    fn read(&mut self, path: &Path, source: &str) -> Vec<LogEntry> {
        let Ok(mut file) = File::open(path) else {
            return Vec::new();
        };
        let len = file.metadata().map_or(0, |metadata| metadata.len());
        if len < self.offset {
            *self = Self::default();
        }
        if len.saturating_sub(self.offset) > MAX_LOG_BYTES {
            self.offset = len - MAX_LOG_BYTES;
            self.pending.clear();
            self.discard_line = true;
        }
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return Vec::new();
        }
        let mut bytes = Vec::new();
        let Ok(count) = file.take(MAX_LOG_BYTES).read_to_end(&mut bytes) else {
            return Vec::new();
        };
        self.offset += count as u64;
        let mut entries = Vec::new();
        for byte in bytes {
            if byte == b'\n' {
                if !self.discard_line && !self.pending.is_empty() {
                    entries.push(log_entry(source, &self.pending));
                }
                self.pending.clear();
                self.discard_line = false;
            } else if !self.discard_line {
                self.pending.push(byte);
                if self.pending.len() > MAX_LINE_BYTES {
                    self.pending.clear();
                    self.discard_line = true;
                }
            }
        }
        entries
    }
}

pub fn recent(paths: &Paths, source: &str, max: usize) -> Vec<LogEntry> {
    let path = if source == "agent" {
        paths.agent_log()
    } else {
        paths.listener_log()
    };
    let len = file_len(&path);
    let mut cursor = Cursor {
        offset: len.saturating_sub(MAX_LOG_BYTES),
        discard_line: len > MAX_LOG_BYTES,
        ..Cursor::default()
    };
    let mut entries = cursor.read(&path, source);
    let excess = entries.len().saturating_sub(max.min(2000));
    entries.drain(..excess);
    entries
}

fn log_entry(source: &str, bytes: &[u8]) -> LogEntry {
    let line = String::from_utf8_lossy(bytes).trim_end().to_string();
    LogEntry {
        at: line.get(..8).unwrap_or("").into(),
        source: source.into(),
        level: classify(&line).into(),
        message: line,
    }
}

fn classify(line: &str) -> &'static str {
    let lower = line.to_lowercase();
    if lower.contains("error")
        || lower.contains("failed")
        || lower.contains("exception")
        || lower.contains("失败")
    {
        "error"
    } else if lower.contains("warning") || lower.contains("跳过") || lower.contains("丢弃") {
        "warning"
    } else if lower.contains("delivered") || lower.contains("executed") || lower.contains("ok") {
        "success"
    } else {
        "info"
    }
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |metadata| metadata.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn folder(label: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "auralis-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn tail_preserves_partial_utf8_and_waits_for_a_complete_line() {
        let dir = folder("tail");
        let log = dir.join("log");
        let mut output = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap();
        let bytes = "12:34:56 正常\n".as_bytes();
        let mut cursor = Cursor::default();
        output.write_all(&bytes[..11]).unwrap();
        assert!(cursor.read(&log, "listener").is_empty());
        output.write_all(&bytes[11..]).unwrap();
        let lines = cursor.read(&log, "listener");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].message, "12:34:56 正常");
        assert!(cursor.read(&log, "listener").is_empty());
        drop(output);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tail_skips_oversize_lines_and_recovers_after_rotation() {
        let dir = folder("long-tail");
        let log = dir.join("log");
        std::fs::write(
            &log,
            [vec![b'x'; MAX_LINE_BYTES + 1], b"\n12:00:00 ok\n".to_vec()].concat(),
        )
        .unwrap();
        let mut cursor = Cursor::default();
        let lines = cursor.read(&log, "agent");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].message, "12:00:00 ok");
        std::fs::write(&log, b"12:00:01 new\n").unwrap();
        let lines = cursor.read(&log, "agent");
        assert_eq!(lines[0].message, "12:00:01 new");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recent_log_is_bounded_and_in_chronological_order() {
        let dir = folder("recent");
        let paths = Paths {
            root: dir.clone(),
            runtime: dir.clone(),
            listener_script: dir.join("listener.py"),
            python: dir.join("python.exe"),
            engine: dir.join("auralis.exe"),
            settings_file: dir.join("settings.json"),
        };
        let mut bytes = vec![b'x'; MAX_LOG_BYTES as usize + 10];
        bytes.extend_from_slice(b"\n12:00:00 first\n12:00:01 second\n12:00:02 third\n");
        std::fs::write(paths.listener_log(), bytes).unwrap();
        let lines = recent(&paths, "listener", 2);
        assert_eq!(
            lines
                .iter()
                .map(|line| line.message.as_str())
                .collect::<Vec<_>>(),
            ["12:00:01 second", "12:00:02 third"]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn listener_uses_saved_credentials_and_keeps_them_out_of_command_arguments() {
        let profile = crate::settings::ProviderProfile {
            id: "test-proxy".into(),
            name: "Test Gateway".into(),
            protocol: crate::settings::ProviderProtocol::OpenAi,
            auth: crate::settings::ProviderAuth::ApiKey,
            model: "test-model".into(),
            base_url: "https://gateway.example/v1".into(),
            api_key_env: "AURALIS_KEY_TEST_PROXY".into(),
            built_in: false,
        };
        let mut command = Command::new("unused.exe");
        command
            .env(crate::settings::DEEPSEEK_KEY_ENV, "stale-voice-1111")
            .env(&profile.api_key_env, "stale-profile-2222");
        configure_profile_environment(
            &mut command,
            &profile,
            "saved-voice-3333",
            Some("saved-profile-4444"),
        );
        for (name, expected) in [
            (crate::settings::DEEPSEEK_KEY_ENV, "••••3333"),
            (profile.api_key_env.as_str(), "••••4444"),
        ] {
            let value = command
                .get_envs()
                .find(|(variable, _)| *variable == name)
                .and_then(|(_, value)| value)
                .and_then(std::ffi::OsStr::to_str)
                .map(crate::settings::mask_key);
            assert_eq!(value.as_deref(), Some(expected));
        }
        assert_eq!(command.get_args().count(), 0);
        let mut chatgpt = profile;
        chatgpt.auth = crate::settings::ProviderAuth::Chatgpt;
        configure_profile_environment(&mut command, &chatgpt, "saved-voice-3333", None);
        assert!(command.get_envs().any(|(variable, value)| *variable
            == *chatgpt.api_key_env.as_str()
            && value.is_none()));
    }

    #[test]
    fn optimization_settings_are_passed_to_the_listener_as_plain_environment_values() {
        let mut settings = crate::settings::SettingsFile::default();
        settings.proxy_mode = crate::settings::ProxyMode::Custom;
        settings.proxy_url = "http://127.0.0.1:7890".into();
        settings.go_on_s = 5.5;
        settings.film = false;
        settings.deepseek_effort = crate::settings::DeepSeekEffort::High;
        settings.deepseek_twice = false;
        settings.plain_after_ms = 1500;
        let mut command = Command::new("unused.exe");
        configure_optimization_environment(&mut command, &settings);
        for (name, expected) in [
            ("AURALIS_ENGINE_PROXY_MODE", "custom"),
            ("AURALIS_ENGINE_PROXY_URL", "http://127.0.0.1:7890"),
            ("AURALIS_ENGINE_GO_ON_S", "5.5"),
            ("AURALIS_ENGINE_FILM", "0"),
            ("AURALIS_ENGINE_EFFORT", "high"),
            ("AURALIS_ENGINE_TWICE", "0"),
            ("AURALIS_ENGINE_PLAIN_AFTER_MS", "1500"),
        ] {
            let actual = command
                .get_envs()
                .find(|(variable, _)| *variable == name)
                .and_then(|(_, value)| value)
                .and_then(std::ffi::OsStr::to_str);
            assert_eq!(actual, Some(expected));
        }
        assert_eq!(command.get_args().count(), 0);
    }

    #[test]
    fn owned_job_terminates_the_listener_and_its_descendant() {
        let dir = folder("job");
        let ready = dir.join("ready");
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "listener::tests::job_child_helper",
                "--ignored",
                "--nocapture",
            ])
            .env("AURALIS_JOB_TEST", &ready)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut tree = ProcessTree::spawn(&mut command, |_| {
            assert!(
                !ready.exists(),
                "suspended child executed before job assignment"
            );
            Ok(())
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(ready.exists(), "test descendant did not start");
        assert!(tree.job.active_processes().unwrap() >= 2);
        tree.terminate_all().unwrap();
        assert_eq!(tree.job.active_processes().unwrap(), 0);
        assert!(tree.process.try_wait().unwrap().is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "process fixture used by owned_job_terminates_the_listener_and_its_descendant"]
    fn job_child_helper() {
        let Ok(ready) = std::env::var("AURALIS_JOB_TEST") else {
            return;
        };
        if std::env::var_os("AURALIS_JOB_GRANDCHILD").is_none() {
            let _child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "listener::tests::job_child_helper",
                    "--ignored",
                    "--nocapture",
                ])
                .env("AURALIS_JOB_GRANDCHILD", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
        } else {
            std::fs::write(ready, b"ready").unwrap();
        }
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }
}
