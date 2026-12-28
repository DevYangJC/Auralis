use crate::paths::Paths;
use crate::settings;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RuntimeStatus {
    pub state: Option<String>,
    pub session_id: Option<u64>,
    pub pid: Option<u32>,
    pub started_at: Option<String>,
    pub last_event: Option<String>,
    pub last_event_at: Option<String>,
    pub last_transcription: Option<String>,
    pub last_transcription_at: Option<String>,
    pub asr_ms: Option<f64>,
    pub total_ms: Option<f64>,
    pub peak_rms: Option<f64>,
    pub threshold: Option<f64>,
    pub noise_floor: Option<f64>,
    pub dropped_audio_blocks: Option<u64>,
    pub sequence: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct ActiveSession {
    pub generation: u64,
    pub pid: u32,
    pub stopping: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: String,
    pub elevated: bool,
    pub execute: bool,
    pub provider: String,
    pub model: String,
    pub runtime_dir: String,
    pub pid: Option<u32>,
    pub started_at: Option<String>,
    pub uptime_seconds: u64,
    pub last_event: Option<String>,
    pub last_event_at: Option<String>,
    pub last_transcription: Option<String>,
    pub last_transcription_at: Option<String>,
    pub asr_ms: Option<f64>,
    pub total_ms: Option<f64>,
    pub peak_rms: Option<f64>,
    pub threshold: Option<f64>,
    pub noise_floor: Option<f64>,
    pub dropped_audio_blocks: u64,
    pub sequence: u64,
    pub error: Option<String>,
}

pub fn read(paths: &Paths, active: Option<ActiveSession>) -> Status {
    let file = settings::load(paths);
    let mut raw = fs::read_to_string(paths.status_file())
        .ok()
        .and_then(|text| serde_json::from_str::<RuntimeStatus>(&text).ok())
        .unwrap_or_default();
    if let Some(session) = active {
        if raw.pid != Some(session.pid) || raw.session_id != Some(session.generation) {
            raw = RuntimeStatus::default();
        }
    }
    let state = if active.is_some_and(|session| session.stopping) {
        "stopping".into()
    } else if active.is_some() {
        match raw.state.as_deref() {
            Some("listening" | "stopping" | "error") => raw.state.clone().unwrap(),
            _ => "starting".into(),
        }
    } else if raw.error.as_deref().is_some_and(|e| !e.is_empty()) {
        "error".into()
    } else {
        "stopped".into()
    };
    let started_at = raw.started_at.clone();
    let uptime_seconds = active
        .and(started_at.as_deref().and_then(parse_time))
        .map(|started| {
            SystemTime::now()
                .duration_since(started)
                .unwrap_or_default()
                .as_secs()
        })
        .unwrap_or(0);
    Status {
        state,
        elevated: is_elevated(),
        execute: true,
        provider: file.provider,
        model: file.model,
        runtime_dir: paths.runtime.display().to_string(),
        pid: active.map(|session| session.pid),
        started_at,
        uptime_seconds,
        last_event: raw.last_event,
        last_event_at: raw.last_event_at,
        last_transcription: raw.last_transcription,
        last_transcription_at: raw.last_transcription_at,
        asr_ms: raw.asr_ms,
        total_ms: raw.total_ms,
        peak_rms: raw.peak_rms,
        threshold: raw.threshold,
        noise_floor: raw.noise_floor,
        dropped_audio_blocks: raw.dropped_audio_blocks.unwrap_or_default(),
        sequence: raw.sequence.unwrap_or_default(),
        error: raw.error.filter(|e| !e.trim().is_empty()),
    }
}

pub fn write_starting(
    paths: &Paths,
    settings: &settings::SettingsFile,
    generation: u64,
    pid: Option<u32>,
) -> Result<()> {
    write(
        paths,
        &serde_json::json!({
            "state": "starting",
            "session_id": generation,
            "pid": pid,
            "started_at": now(),
            "last_event": "监听器启动中",
            "last_event_at": now(),
            "provider": settings.provider,
            "model": settings.model,
            "threshold": settings.threshold,
            "sequence": 0,
            "error": null,
        }),
    )
}

pub fn write_error(paths: &Paths, message: impl Into<String>) -> Result<()> {
    let text = serde_json::json!({
        "state": "error",
        "error": message.into(),
        "last_event_at": now(),
    });
    write(paths, &text)
}

pub fn write_stopping(paths: &Paths) -> Result<()> {
    let mut current = fs::read_to_string(paths.status_file())
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter(|value| value.is_object())
        .unwrap_or_else(|| serde_json::json!({}));
    current["state"] = "stopping".into();
    current["last_event"] = "正在关闭麦克风与引擎".into();
    current["last_event_at"] = now().into();
    write(paths, &current)
}

pub fn write_stopped(paths: &Paths) -> Result<()> {
    let text = serde_json::json!({
        "state": "stopped",
        "last_event": "监听器已停止",
        "last_event_at": now(),
    });
    write(paths, &text)
}

fn write(paths: &Paths, value: &serde_json::Value) -> Result<()> {
    // A separate temporary filename avoids colliding with Python's publisher.
    let temp = paths.runtime.join("continuous.desktop-status.tmp");
    fs::write(&temp, serde_json::to_vec_pretty(value)?).context("无法写入桌面状态文件")?;
    fs::rename(&temp, paths.status_file()).context("无法更新桌面状态文件")
}

pub fn is_elevated() -> bool {
    #[cfg(windows)]
    unsafe {
        windows::Win32::UI::Shell::IsUserAnAdmin().as_bool()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn now() -> String {
    chrono::Local::now()
        .format("%Y-%m-%dT%H:%M:%S%.3f%:z")
        .to_string()
}

fn parse_time(value: &str) -> Option<SystemTime> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .and_then(|time| {
            let millis = time.timestamp_millis();
            if millis >= 0 {
                SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(millis as u64))
            } else {
                SystemTime::UNIX_EPOCH.checked_sub(Duration::from_millis(millis.unsigned_abs()))
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Paths {
        let dir = std::env::temp_dir().join(format!(
            "auralis-status-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        Paths {
            root: dir.clone(),
            runtime: dir.clone(),
            listener_script: dir.join("listener.py"),
            python: dir.join("python.exe"),
            engine: dir.join("auralis.exe"),
            settings_file: dir.join("settings.json"),
        }
    }

    #[test]
    fn old_pid_or_generation_cannot_reuse_a_previous_listening_snapshot() {
        let paths = paths();
        fs::write(
            paths.status_file(),
            r#"{
            "state":"listening","pid":123,"session_id":8,"error":"old error",
            "last_transcription":"old words"
        }"#,
        )
        .unwrap();
        let active = ActiveSession {
            generation: 9,
            pid: 123,
            stopping: false,
        };
        let result = read(&paths, Some(active));
        assert_eq!(result.state, "starting");
        assert_eq!(result.pid, Some(123));
        assert!(result.error.is_none());
        assert!(result.last_transcription.is_none());
        let result = read(
            &paths,
            Some(ActiveSession {
                generation: 8,
                pid: 456,
                stopping: false,
            }),
        );
        assert_eq!(result.state, "starting");
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn stopping_wins_over_an_inflight_python_snapshot() {
        let paths = paths();
        fs::write(
            paths.status_file(),
            r#"{"state":"listening","pid":123,"session_id":8}"#,
        )
        .unwrap();
        let result = read(
            &paths,
            Some(ActiveSession {
                generation: 8,
                pid: 123,
                stopping: true,
            }),
        );
        assert_eq!(result.state, "stopping");
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn stopped_snapshot_has_no_live_pid_or_growing_uptime() {
        let paths = paths();
        fs::write(
            paths.status_file(),
            r#"{
            "state":"listening","pid":123,"session_id":8,
            "started_at":"2020-01-01T00:00:00+00:00"
        }"#,
        )
        .unwrap();
        let result = read(&paths, None);
        assert_eq!(result.state, "stopped");
        assert_eq!(result.pid, None);
        assert_eq!(result.uptime_seconds, 0);
        fs::remove_dir_all(paths.runtime).unwrap();
    }
}
