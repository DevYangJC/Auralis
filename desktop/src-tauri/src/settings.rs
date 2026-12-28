use crate::paths::Paths;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::Path;

pub const DEFAULT_PROVIDER: &str = "deepseek";
pub const DEFAULT_MODEL: &str = "deepseek-flash";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsFile {
    pub provider: String,
    pub model: String,
    pub endpoint_ms: u64,
    pub threshold: u64,
    pub pre_roll_ms: u64,
    pub auto_start: bool,
    pub launch_at_login: bool,
    pub minimize_to_tray: bool,
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            provider: DEFAULT_PROVIDER.into(),
            model: DEFAULT_MODEL.into(),
            endpoint_ms: 600,
            threshold: 400,
            pre_roll_ms: 300,
            auto_start: true,
            launch_at_login: false,
            minimize_to_tray: true,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub provider: String,
    pub model: String,
    pub endpoint_ms: u64,
    pub threshold: u64,
    pub pre_roll_ms: u64,
    pub auto_start: bool,
    pub launch_at_login: bool,
    pub minimize_to_tray: bool,
    pub hotkey: String,
    pub api_key_set: bool,
    pub api_key_masked: String,
    pub runtime_dir: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpdate {
    pub provider: String,
    pub model: String,
    pub endpoint_ms: u64,
    pub threshold: u64,
    pub pre_roll_ms: u64,
    pub auto_start: bool,
    pub launch_at_login: bool,
    pub minimize_to_tray: bool,
    pub api_key: Option<String>,
}

pub fn load(paths: &Paths) -> SettingsFile {
    let Ok(text) = fs::read_to_string(&paths.settings_file) else {
        return SettingsFile::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn view(paths: &Paths, file: &SettingsFile) -> SettingsView {
    let key = read_env_key(&paths.env_file());
    SettingsView {
        provider: file.provider.clone(),
        model: file.model.clone(),
        endpoint_ms: file.endpoint_ms,
        threshold: file.threshold,
        pre_roll_ms: file.pre_roll_ms,
        auto_start: file.auto_start,
        launch_at_login: file.launch_at_login,
        minimize_to_tray: file.minimize_to_tray,
        hotkey: "voice".into(),
        api_key_set: key.is_some(),
        api_key_masked: key.as_deref().map(mask_key).unwrap_or_default(),
        runtime_dir: paths.runtime.display().to_string(),
    }
}

pub fn save(paths: &Paths, update: SettingsUpdate) -> Result<SettingsView> {
    if update.provider.trim() != DEFAULT_PROVIDER {
        bail!("当前桌面版只接入了 DeepSeek");
    }
    if update.model.trim().is_empty() {
        bail!("模型名称不能为空");
    }
    if !(100..=3000).contains(&update.endpoint_ms) {
        bail!("分句等待需要在 100–3000 毫秒之间");
    }
    if !(1..=20000).contains(&update.threshold) {
        bail!("麦克风阈值需要在 1–20000 之间");
    }
    if !(0..=2000).contains(&update.pre_roll_ms) {
        bail!("前置缓冲需要在 0–2000 毫秒之间");
    }

    let file = SettingsFile {
        provider: update.provider.trim().to_lowercase(),
        model: update.model.trim().to_string(),
        endpoint_ms: update.endpoint_ms,
        threshold: update.threshold,
        pre_roll_ms: update.pre_roll_ms,
        auto_start: update.auto_start,
        launch_at_login: update.launch_at_login,
        minimize_to_tray: update.minimize_to_tray,
    };

    if let Some(key) = update.api_key.as_deref() {
        write_env_key(&paths.env_file(), key.trim())?;
    }
    write_json(&paths.settings_file, &file)?;
    set_launch_at_login(file.launch_at_login)?;
    Ok(view(paths, &file))
}

pub fn read_env_key(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() == "DEEPSEEK_API_KEY" {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub fn mask_key(key: &str) -> String {
    let tail: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    if tail.len() < 4 {
        "••••".into()
    } else {
        format!("sk-••••{tail}")
    }
}

fn write_env_key(path: &Path, key: &str) -> Result<()> {
    if key.is_empty() {
        if path.exists() {
            let lines = fs::read_to_string(path)?
                .lines()
                .filter(|line| !line.trim().starts_with("DEEPSEEK_API_KEY="))
                .map(str::to_string)
                .collect::<Vec<_>>();
            write_atomic(path, &(lines.join("\n") + "\n"))?;
        }
        return Ok(());
    }
    if key.len() < 12 || key.contains(char::is_whitespace) {
        bail!("DeepSeek Key 格式看起来不正确");
    }
    let mut lines = fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .filter(|line| !line.trim().starts_with("DEEPSEEK_API_KEY="))
        .collect::<Vec<_>>();
    if !lines.last().is_some_and(|line| line.is_empty()) {
        lines.push(String::new());
    }
    lines.push(format!("DEEPSEEK_API_KEY={key}"));
    write_atomic(path, &(lines.join("\n") + "\n"))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(value)?;
    write_atomic(path, &(text + "\n"))
}

fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let temp = path.with_extension("tmp");
    let mut file = fs::File::create(&temp).with_context(|| format!("cannot write {}", temp.display()))?;
    file.write_all(text.as_bytes())?;
    drop(file);
    fs::rename(&temp, path).with_context(|| format!("cannot replace {}", path.display()))?;
    Ok(())
}

fn set_launch_at_login(enabled: bool) -> Result<()> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;

    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .context("cannot open the Windows login items")?;
    if enabled {
        let exe = std::env::current_exe().context("cannot locate Auralis.exe")?;
        let command = format!("\"{}\" --autostart", exe.display());
        key.set_value("Auralis", &command)
            .context("cannot add Auralis to login items")?;
    } else if let Ok(value) = key.get_value::<String, _>("Auralis") {
        if value.contains("Auralis") {
            key.delete_value("Auralis")
                .context("cannot remove Auralis from login items")?;
        }
    }
    let _ = KEY_SET_VALUE;
    Ok(())
}
