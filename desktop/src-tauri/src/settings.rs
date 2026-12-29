use crate::paths::Paths;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const DEFAULT_PROVIDER: &str = "deepseek";
pub const DEFAULT_MODEL: &str = "deepseek-flash";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-6.1-terra";
pub const OPENAI_URL: &str = "https://api.openai.com/v1";
pub const DEEPSEEK_URL: &str = "https://api.deepseek.com";
pub const DEEPSEEK_KEY_ENV: &str = "DEEPSEEK_API_KEY";
pub const DEFAULT_GO_ON_S: f64 = 3.0;
pub const DEFAULT_PLAIN_AFTER_MS: u64 = 4000;
static NEXT_WRITE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderProtocol {
    #[serde(rename = "openai")]
    OpenAi,
    #[serde(rename = "deepseek")]
    DeepSeek,
}

impl ProviderProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::DeepSeek => "deepseek",
        }
    }

    fn default_url(self) -> &'static str {
        match self {
            Self::OpenAi => OPENAI_URL,
            Self::DeepSeek => DEEPSEEK_URL,
        }
    }

    fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => DEFAULT_OPENAI_MODEL,
            Self::DeepSeek => DEFAULT_MODEL,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderAuth {
    #[serde(rename = "apiKey")]
    ApiKey,
    #[serde(rename = "chatgpt")]
    Chatgpt,
}

impl ProviderAuth {
    pub fn engine_name(self) -> &'static str {
        match self {
            Self::ApiKey => "api_key",
            Self::Chatgpt => "chatgpt",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProxyMode {
    #[default]
    System,
    Direct,
    Custom,
}

impl ProxyMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Direct => "direct",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeepSeekEffort {
    #[default]
    None,
    Low,
    High,
    Max,
}

impl DeepSeekEffort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::High => "high",
            Self::Max => "max",
        }
    }
}

fn default_proxy_mode() -> ProxyMode {
    ProxyMode::System
}

fn default_go_on_s() -> f64 {
    DEFAULT_GO_ON_S
}

fn default_enabled() -> bool {
    true
}

fn default_plain_after_ms() -> u64 {
    DEFAULT_PLAIN_AFTER_MS
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderProfile {
    pub id: String,
    pub name: String,
    pub protocol: ProviderProtocol,
    pub auth: ProviderAuth,
    pub model: String,
    pub base_url: String,
    pub api_key_env: String,
    #[serde(default)]
    pub built_in: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderProfileView {
    pub id: String,
    pub name: String,
    pub protocol: ProviderProtocol,
    pub auth: ProviderAuth,
    pub model: String,
    pub base_url: String,
    pub api_key_env: String,
    pub built_in: bool,
    pub current: bool,
    pub credential_ready: bool,
    pub credential_label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsFile {
    pub active_profile_id: String,
    #[serde(default)]
    pub profiles: Vec<ProviderProfile>,
    // Kept for settings-file compatibility and for status readers.
    pub provider: String,
    pub model: String,
    pub endpoint_ms: u64,
    pub threshold: u64,
    pub pre_roll_ms: u64,
    pub auto_start: bool,
    pub launch_at_login: bool,
    pub minimize_to_tray: bool,
    pub proxy_mode: ProxyMode,
    pub proxy_url: String,
    pub go_on_s: f64,
    pub film: bool,
    pub deepseek_effort: DeepSeekEffort,
    pub deepseek_twice: bool,
    pub plain_after_ms: u64,
}

impl Default for SettingsFile {
    fn default() -> Self {
        let profiles = default_profiles();
        let active = profiles
            .iter()
            .find(|profile| profile.id == DEFAULT_PROVIDER)
            .cloned()
            .unwrap_or_else(|| profiles[0].clone());
        Self {
            active_profile_id: active.id.clone(),
            provider: active.id,
            model: active.model.clone(),
            profiles,
            endpoint_ms: 600,
            threshold: 400,
            pre_roll_ms: 300,
            auto_start: true,
            launch_at_login: false,
            minimize_to_tray: true,
            proxy_mode: ProxyMode::System,
            proxy_url: String::new(),
            go_on_s: DEFAULT_GO_ON_S,
            film: true,
            deepseek_effort: DeepSeekEffort::None,
            deepseek_twice: true,
            plain_after_ms: DEFAULT_PLAIN_AFTER_MS,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub active_profile_id: String,
    pub profiles: Vec<ProviderProfileView>,
    pub endpoint_ms: u64,
    pub threshold: u64,
    pub pre_roll_ms: u64,
    pub auto_start: bool,
    pub launch_at_login: bool,
    pub minimize_to_tray: bool,
    pub proxy_mode: ProxyMode,
    pub proxy_url: String,
    pub go_on_s: f64,
    pub film: bool,
    pub deepseek_effort: DeepSeekEffort,
    pub deepseek_twice: bool,
    pub plain_after_ms: u64,
    pub hotkey: String,
    pub voice_key_set: bool,
    pub voice_key_masked: String,
    pub transcription_provider: String,
    pub runtime_dir: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpdate {
    pub endpoint_ms: u64,
    pub threshold: u64,
    pub pre_roll_ms: u64,
    pub auto_start: bool,
    pub launch_at_login: bool,
    pub minimize_to_tray: bool,
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: ProxyMode,
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default = "default_go_on_s")]
    pub go_on_s: f64,
    #[serde(default = "default_enabled")]
    pub film: bool,
    #[serde(default)]
    pub deepseek_effort: DeepSeekEffort,
    #[serde(default = "default_enabled")]
    pub deepseek_twice: bool,
    #[serde(default = "default_plain_after_ms")]
    pub plain_after_ms: u64,
    #[serde(default)]
    pub voice_api_key: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderProfileInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub protocol: ProviderProtocol,
    pub auth: ProviderAuth,
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_api_key: bool,
}

fn default_profiles() -> Vec<ProviderProfile> {
    vec![
        ProviderProfile {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            protocol: ProviderProtocol::DeepSeek,
            auth: ProviderAuth::ApiKey,
            model: DEFAULT_MODEL.into(),
            base_url: DEEPSEEK_URL.into(),
            api_key_env: DEEPSEEK_KEY_ENV.into(),
            built_in: true,
        },
        ProviderProfile {
            id: "openai".into(),
            name: "OpenAI API".into(),
            protocol: ProviderProtocol::OpenAi,
            auth: ProviderAuth::ApiKey,
            model: DEFAULT_OPENAI_MODEL.into(),
            base_url: OPENAI_URL.into(),
            api_key_env: "OPENAI_API_KEY".into(),
            built_in: true,
        },
        ProviderProfile {
            id: "chatgpt".into(),
            name: "ChatGPT 订阅".into(),
            protocol: ProviderProtocol::OpenAi,
            auth: ProviderAuth::Chatgpt,
            model: DEFAULT_OPENAI_MODEL.into(),
            base_url: OPENAI_URL.into(),
            api_key_env: "AURALIS_KEY_CHATGPT".into(),
            built_in: true,
        },
    ]
}

pub fn load(paths: &Paths) -> SettingsFile {
    let Some(text) = fs::read_to_string(&paths.settings_file).ok() else {
        return SettingsFile::default();
    };
    let parsed = parse_settings(&text).unwrap_or_default();
    normalize_file(parsed)
}

fn normalize_file(mut file: SettingsFile) -> SettingsFile {
    let migrating_legacy = file.profiles.is_empty();
    if migrating_legacy {
        file.profiles = default_profiles();
        let legacy_provider = file.provider.trim().to_ascii_lowercase();
        let legacy_model = file.model.trim();
        if let Some(profile) = file.profiles.iter_mut().find(|p| p.id == legacy_provider) {
            if valid_model(legacy_model) {
                profile.model = legacy_model.to_string();
            }
            file.active_profile_id = legacy_provider;
        } else {
            file.active_profile_id = DEFAULT_PROVIDER.into();
        }
    }

    let mut seen = HashSet::new();
    let mut seen_env = HashSet::new();
    file.profiles.retain_mut(|profile| {
        if !valid_profile_id(&profile.id) || !seen.insert(profile.id.clone()) {
            return false;
        }
        normalize_profile(profile);
        seen_env.insert(profile.api_key_env.clone())
    });
    if file.profiles.is_empty() {
        file.profiles = default_profiles();
    }
    if !file
        .profiles
        .iter()
        .any(|profile| profile.id == file.active_profile_id)
    {
        file.active_profile_id = file
            .profiles
            .iter()
            .find(|profile| profile.id == DEFAULT_PROVIDER)
            .map(|profile| profile.id.clone())
            .unwrap_or_else(|| file.profiles[0].id.clone());
    }
    let (provider, model) = {
        let active = active_profile(&file).expect("normalized active profile");
        (active.id.clone(), active.model.clone())
    };
    file.provider = provider;
    file.model = model;
    normalize_runtime_tuning(&mut file);
    file
}

fn normalize_runtime_tuning(file: &mut SettingsFile) {
    let proxy_url = file.proxy_url.trim();
    if valid_single_line(proxy_url, 256) {
        file.proxy_url = proxy_url.to_string();
    } else {
        file.proxy_url.clear();
    }
    if file.proxy_mode == ProxyMode::Custom && normalize_proxy_url(&file.proxy_url).is_err() {
        file.proxy_mode = ProxyMode::System;
        file.proxy_url.clear();
    }
    if !file.go_on_s.is_finite() || !(0.0..=3600.0).contains(&file.go_on_s) {
        file.go_on_s = DEFAULT_GO_ON_S;
    }
    if file.plain_after_ms != 0 && !(500..=60_000).contains(&file.plain_after_ms) {
        file.plain_after_ms = DEFAULT_PLAIN_AFTER_MS;
    }
}

fn normalize_profile(profile: &mut ProviderProfile) {
    profile.id = profile.id.trim().to_ascii_lowercase();
    profile.name = clean_or(&profile.name, default_name(&profile.id));
    profile.model = if valid_model(profile.model.trim()) {
        profile.model.trim().to_string()
    } else {
        profile.protocol.default_model().into()
    };
    if profile.auth == ProviderAuth::Chatgpt {
        profile.protocol = ProviderProtocol::OpenAi;
        profile.base_url = OPENAI_URL.into();
    } else if normalize_base_url(&profile.base_url, profile.protocol, profile.auth).is_err() {
        profile.base_url = profile.protocol.default_url().into();
    } else {
        profile.base_url =
            normalize_base_url(&profile.base_url, profile.protocol, profile.auth).unwrap();
    }
    profile.api_key_env = env_for_id(&profile.id);
    profile.built_in = matches!(profile.id.as_str(), "deepseek" | "openai" | "chatgpt");
}

fn default_name(id: &str) -> String {
    match id {
        "deepseek" => "DeepSeek".into(),
        "openai" => "OpenAI API".into(),
        "chatgpt" => "ChatGPT 订阅".into(),
        _ => id.into(),
    }
}

fn clean_or(value: &str, fallback: impl Into<String>) -> String {
    let value = value.trim();
    if value.is_empty() || !valid_single_line(value, 160) {
        fallback.into()
    } else {
        value.to_string()
    }
}

pub fn view(paths: &Paths, file: &SettingsFile) -> SettingsView {
    let voice_key = read_env_key_named(&paths.env_file(), DEEPSEEK_KEY_ENV);
    let profiles = file
        .profiles
        .iter()
        .map(|profile| {
            let (ready, label) = credential_status(paths, profile);
            ProviderProfileView {
                id: profile.id.clone(),
                name: profile.name.clone(),
                protocol: profile.protocol,
                auth: profile.auth,
                model: profile.model.clone(),
                base_url: profile.base_url.clone(),
                api_key_env: profile.api_key_env.clone(),
                built_in: profile.built_in,
                current: profile.id == file.active_profile_id,
                credential_ready: ready,
                credential_label: label,
            }
        })
        .collect();
    SettingsView {
        active_profile_id: file.active_profile_id.clone(),
        profiles,
        endpoint_ms: file.endpoint_ms,
        threshold: file.threshold,
        pre_roll_ms: file.pre_roll_ms,
        auto_start: file.auto_start,
        launch_at_login: file.launch_at_login,
        minimize_to_tray: file.minimize_to_tray,
        proxy_mode: file.proxy_mode,
        proxy_url: file.proxy_url.clone(),
        go_on_s: file.go_on_s,
        film: file.film,
        deepseek_effort: file.deepseek_effort,
        deepseek_twice: file.deepseek_twice,
        plain_after_ms: file.plain_after_ms,
        hotkey: "voice".into(),
        voice_key_set: voice_key.is_some(),
        voice_key_masked: voice_key.as_deref().map(mask_key).unwrap_or_default(),
        transcription_provider: "DeepSeek ASR".into(),
        runtime_dir: paths.runtime.display().to_string(),
    }
}

pub fn ensure_file(paths: &Paths) -> Result<()> {
    if !paths.settings_file.is_file() {
        write_json(&paths.settings_file, &SettingsFile::default())?;
    }
    Ok(())
}

pub fn save_launcher(paths: &Paths, update: SettingsUpdate) -> Result<SettingsView> {
    validate_launcher(&update)?;
    let mut file = normalize_file(load_for_update(paths)?);
    let login_changed = file.launch_at_login != update.launch_at_login;
    file.endpoint_ms = update.endpoint_ms;
    file.threshold = update.threshold;
    file.pre_roll_ms = update.pre_roll_ms;
    file.auto_start = update.auto_start;
    file.launch_at_login = update.launch_at_login;
    file.minimize_to_tray = update.minimize_to_tray;
    file.proxy_mode = update.proxy_mode;
    file.proxy_url = update.proxy_url.trim().to_string();
    file.go_on_s = update.go_on_s;
    file.film = update.film;
    file.deepseek_effort = update.deepseek_effort;
    file.deepseek_twice = update.deepseek_twice;
    file.plain_after_ms = update.plain_after_ms;

    if let Some(key) = update.voice_api_key.as_deref() {
        if key.trim().is_empty() {
            remove_env_keys(&paths.env_file(), &[DEEPSEEK_KEY_ENV])?;
        } else {
            validate_api_key(key)?;
            write_env_keys(&paths.env_file(), &[(DEEPSEEK_KEY_ENV, key.trim())])?;
        }
    }
    write_json(&paths.settings_file, &file)?;
    if login_changed {
        set_launch_at_login(file.launch_at_login)?;
    }
    Ok(view(paths, &file))
}

fn validate_launcher(update: &SettingsUpdate) -> Result<()> {
    if !(100..=3000).contains(&update.endpoint_ms) {
        bail!("分句等待需要在 100–3000 毫秒之间");
    }
    if !(1..=20000).contains(&update.threshold) {
        bail!("麦克风阈值需要在 1–20000 之间");
    }
    if !(0..=2000).contains(&update.pre_roll_ms) {
        bail!("前置缓冲需要在 0–2000 毫秒之间");
    }
    if !update.go_on_s.is_finite() || !(0.0..=3600.0).contains(&update.go_on_s) {
        bail!("接管后恢复等待需要在 0–3600 秒之间");
    }
    if update.plain_after_ms != 0 && !(500..=60_000).contains(&update.plain_after_ms) {
        bail!("无推理回退延迟需要是 0，或 500–60000 毫秒");
    }
    if update.proxy_mode == ProxyMode::Custom {
        normalize_proxy_url(&update.proxy_url)?;
    }
    Ok(())
}

fn normalize_proxy_url(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 256
        || value
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        bail!("请填写 HTTP 代理地址，例如 http://127.0.0.1:7890");
    }
    let host = value.strip_prefix("http://").unwrap_or(value);
    if host.is_empty()
        || (host == value
            && host
                .rsplit_once(':')
                .and_then(|(_, port)| port.parse::<u16>().ok())
                .is_none())
    {
        bail!("请填写 HTTP 代理地址，例如 http://127.0.0.1:7890");
    }
    if host
        .strip_suffix('/')
        .unwrap_or(host)
        .contains(['/', '@', '?', '#', '\\'])
    {
        bail!("HTTP 代理地址不能包含用户名、密码、路径或查询参数");
    }
    let url = reqwest::Url::parse(&format!("http://{host}"))
        .map_err(|_| anyhow::anyhow!("HTTP 代理地址格式不正确"))?;
    if url.host().is_none() || url.port() == Some(0) {
        bail!("HTTP 代理地址格式不正确");
    }
    Ok(value.to_string())
}

pub fn runtime_changed(previous: &SettingsFile, next: &SettingsFile) -> bool {
    previous.endpoint_ms != next.endpoint_ms
        || previous.threshold != next.threshold
        || previous.pre_roll_ms != next.pre_roll_ms
        || previous.proxy_mode != next.proxy_mode
        || previous.proxy_url != next.proxy_url
        || previous.go_on_s != next.go_on_s
        || previous.film != next.film
        || previous.deepseek_effort != next.deepseek_effort
        || previous.deepseek_twice != next.deepseek_twice
        || previous.plain_after_ms != next.plain_after_ms
}

pub fn save_profile(paths: &Paths, input: ProviderProfileInput) -> Result<SettingsView> {
    let name = required_single_line(&input.name, "渠道名称", 64)?;
    let model = required_single_line(&input.model, "模型名称", 160)?;
    if !valid_model(&model) {
        bail!("模型名称不能包含空白字符");
    }
    let base_url = normalize_base_url(&input.base_url, input.protocol, input.auth)?;
    if input.auth == ProviderAuth::Chatgpt
        && input
            .api_key
            .as_deref()
            .is_some_and(|key| !key.trim().is_empty())
    {
        bail!("ChatGPT 订阅渠道不使用 API Key，请通过 ChatGPT 登录授权");
    }

    if let Some(key) = input
        .api_key
        .as_deref()
        .filter(|key| !key.trim().is_empty())
    {
        validate_api_key(key)?;
    }
    let mut file = normalize_file(load_for_update(paths)?);
    let is_edit = input.id.as_deref().is_some_and(|id| !id.trim().is_empty());
    let (index, id, api_key_env, built_in) = if is_edit {
        let id = input.id.as_deref().unwrap().trim();
        require_profile_id(id)?;
        let index = file
            .profiles
            .iter()
            .position(|profile| profile.id == id)
            .with_context(|| format!("找不到渠道：{id}"))?;
        let current = &file.profiles[index];
        (
            index,
            current.id.clone(),
            current.api_key_env.clone(),
            current.built_in,
        )
    } else {
        let id = generate_profile_id(&name, &file.profiles)?;
        (usize::MAX, id.clone(), env_for_id(&id), false)
    };

    if file
        .profiles
        .iter()
        .enumerate()
        .any(|(other, profile)| other != index && profile.name.eq_ignore_ascii_case(&name))
    {
        bail!("渠道名称已存在，请换一个名称");
    }

    let mut profile = ProviderProfile {
        id,
        name,
        protocol: input.protocol,
        auth: input.auth,
        model,
        base_url,
        api_key_env,
        built_in,
    };
    if profile.auth == ProviderAuth::Chatgpt {
        profile.protocol = ProviderProtocol::OpenAi;
        profile.base_url = OPENAI_URL.into();
    }

    if input.clear_api_key {
        remove_env_keys(&paths.env_file(), &[profile.api_key_env.as_str()])?;
    } else if let Some(key) = input.api_key.as_deref() {
        if !key.trim().is_empty() && profile.auth == ProviderAuth::ApiKey {
            write_env_keys(
                &paths.env_file(),
                &[(profile.api_key_env.as_str(), key.trim())],
            )?;
        }
    }

    if index == usize::MAX {
        file.profiles.push(profile);
    } else {
        file.profiles[index] = profile;
    }
    sync_active(&mut file);
    write_json(&paths.settings_file, &file)?;
    Ok(view(paths, &file))
}

pub fn delete_profile(paths: &Paths, id: &str) -> Result<SettingsView> {
    require_profile_id(id)?;
    let mut file = normalize_file(load_for_update(paths)?);
    if file.profiles.len() <= 1 {
        bail!("至少需要保留一个模型渠道");
    }
    if file.active_profile_id == id {
        bail!("当前渠道不能删除，请先切换到其他渠道");
    }
    let index = file
        .profiles
        .iter()
        .position(|profile| profile.id == id)
        .with_context(|| format!("找不到渠道：{id}"))?;
    let removed = file.profiles.remove(index);
    let env_still_used = file
        .profiles
        .iter()
        .any(|profile| profile.api_key_env == removed.api_key_env);
    if !env_still_used && removed.api_key_env != DEEPSEEK_KEY_ENV {
        remove_env_keys(&paths.env_file(), &[removed.api_key_env.as_str()])?;
    }
    sync_active(&mut file);
    write_json(&paths.settings_file, &file)?;
    Ok(view(paths, &file))
}

pub fn activate_profile(paths: &Paths, id: &str) -> Result<SettingsView> {
    require_profile_id(id)?;
    let mut file = normalize_file(load_for_update(paths)?);
    let profile = file
        .profiles
        .iter()
        .find(|profile| profile.id == id)
        .with_context(|| format!("找不到渠道：{id}"))?;
    if !credential_ready(paths, profile) {
        match profile.auth {
            ProviderAuth::ApiKey => {
                bail!("渠道「{}」尚未填写 API Key，请先完成配置", profile.name);
            }
            ProviderAuth::Chatgpt => {
                bail!("渠道「{}」尚未完成 ChatGPT 订阅授权，请先登录", profile.name);
            }
        }
    }
    file.active_profile_id = id.to_string();
    sync_active(&mut file);
    write_json(&paths.settings_file, &file)?;
    Ok(view(paths, &file))
}

fn sync_active(file: &mut SettingsFile) {
    if let Some(active) = file
        .profiles
        .iter()
        .find(|profile| profile.id == file.active_profile_id)
    {
        file.provider = active.id.clone();
        file.model = active.model.clone();
    }
}

fn load_for_update(paths: &Paths) -> Result<SettingsFile> {
    let text = match fs::read_to_string(&paths.settings_file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SettingsFile::default());
        }
        Err(error) => return Err(error).context("无法读取设置文件"),
    };
    parse_settings(&text)
}

fn parse_settings(text: &str) -> Result<SettingsFile> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str(text).map_err(|_| anyhow::anyhow!("设置文件格式不正确，请修复后重试"))
}

fn required_single_line(value: &str, label: &str, max: usize) -> Result<String> {
    let value = value.trim();
    if value.is_empty() {
        bail!("{label}不能为空");
    }
    if !valid_single_line(value, max) {
        bail!("{label}需要是 {max} 个字符以内的单行文本");
    }
    Ok(value.to_string())
}

fn valid_single_line(value: &str, max: usize) -> bool {
    value.chars().count() <= max && !value.chars().any(|c| c.is_control())
}

fn valid_model(value: &str) -> bool {
    !value.is_empty() && valid_single_line(value, 160) && !value.chars().any(char::is_whitespace)
}

fn normalize_base_url(
    value: &str,
    protocol: ProviderProtocol,
    auth: ProviderAuth,
) -> Result<String> {
    let value = value.trim();
    let value = if value.is_empty() {
        protocol.default_url()
    } else {
        value
    };
    let value = value.trim_end_matches('/');
    if value.is_empty()
        || value.len() > 512
        || value
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        bail!("接口地址格式不正确");
    }
    let url = reqwest::Url::parse(value).map_err(|_| anyhow::anyhow!("接口地址格式不正确"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        bail!("接口地址需要以 http:// 或 https:// 开头");
    }
    if !url.username().is_empty() || value.contains('@') {
        bail!("接口地址不能包含用户名或密码");
    }
    if url.query().is_some() || url.fragment().is_some() {
        bail!("接口地址不能包含查询参数或片段");
    }
    if auth == ProviderAuth::Chatgpt {
        if protocol != ProviderProtocol::OpenAi || value != OPENAI_URL {
            bail!("ChatGPT 订阅仅支持 OpenAI 官方地址 {OPENAI_URL}");
        }
    }
    Ok(value.to_string())
}

fn valid_profile_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 32
        && bytes[0].is_ascii_lowercase()
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_' || *byte == b'-'
        })
        && id != "live"
}

fn require_profile_id(id: &str) -> Result<()> {
    if !valid_profile_id(id) {
        bail!("渠道 ID 格式不正确");
    }
    Ok(())
}

fn generate_profile_id(name: &str, profiles: &[ProviderProfile]) -> Result<String> {
    let mut slug = String::new();
    let mut separator = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if separator && !slug.is_empty() && slug.len() < 26 {
                slug.push('-');
            }
            separator = false;
            if slug.len() < 26 {
                slug.push(ch.to_ascii_lowercase());
            }
        } else {
            separator = true;
        }
    }
    let mut base = slug.trim_matches('-').to_string();
    if base.is_empty()
        || !base.as_bytes()[0].is_ascii_lowercase()
        || matches!(base.as_str(), "live" | "openai" | "deepseek" | "chatgpt")
    {
        base = if base.is_empty() {
            "provider".into()
        } else {
            format!("provider-{base}")
        };
    }
    base.truncate(26);
    let taken: HashSet<&str> = profiles.iter().map(|profile| profile.id.as_str()).collect();
    let taken_env: HashSet<&str> = profiles
        .iter()
        .map(|profile| profile.api_key_env.as_str())
        .collect();
    if !taken.contains(base.as_str()) && !taken_env.contains(env_for_id(&base).as_str()) {
        return Ok(base);
    }
    for number in 2..=99_999 {
        let candidate = format!("{base}-{number}");
        if !taken.contains(candidate.as_str())
            && !taken_env.contains(env_for_id(&candidate).as_str())
        {
            return Ok(candidate);
        }
    }
    bail!("渠道数量过多，请先删除不再使用的渠道")
}

fn env_for_id(id: &str) -> String {
    match id {
        "deepseek" => DEEPSEEK_KEY_ENV.into(),
        "openai" => "OPENAI_API_KEY".into(),
        _ => format!("AURALIS_KEY_{}", id.to_ascii_uppercase().replace('-', "_")),
    }
}

fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        && !name.to_ascii_lowercase().starts_with("sk")
}

fn validate_api_key(key: &str) -> Result<()> {
    let key = key.trim();
    if key.len() < 4
        || key.len() > 4096
        || key
            .chars()
            .any(|character| !character.is_ascii_graphic() || matches!(character, '"' | '\''))
    {
        bail!("API Key 格式看起来不正确");
    }
    Ok(())
}

pub fn active_profile(file: &SettingsFile) -> Result<&ProviderProfile, String> {
    file.profiles
        .iter()
        .find(|profile| profile.id == file.active_profile_id)
        .ok_or_else(|| "当前模型渠道不存在，请在桌面端重新选择".into())
}

pub fn find_profile<'a>(file: &'a SettingsFile, id: &str) -> Result<&'a ProviderProfile, String> {
    require_profile_id(id).map_err(|error| error.to_string())?;
    file.profiles
        .iter()
        .find(|profile| profile.id == id)
        .ok_or_else(|| format!("找不到模型渠道：{id}"))
}

pub fn credential_ready(paths: &Paths, profile: &ProviderProfile) -> bool {
    match profile.auth {
        ProviderAuth::ApiKey => {
            read_env_key_named(&paths.env_file(), &profile.api_key_env).is_some()
        }
        ProviderAuth::Chatgpt => chatgpt_credential_ready(),
    }
}

pub fn credential_value(paths: &Paths, profile: &ProviderProfile) -> Result<String, String> {
    read_env_key_named(&paths.env_file(), &profile.api_key_env)
        .ok_or_else(|| format!("渠道「{}」尚未配置 API Key", profile.name))
}

fn credential_status(paths: &Paths, profile: &ProviderProfile) -> (bool, String) {
    match profile.auth {
        ProviderAuth::ApiKey => match read_env_key_named(&paths.env_file(), &profile.api_key_env) {
            Some(key) => (true, mask_key(&key)),
            None => (false, "未配置 API Key".into()),
        },
        ProviderAuth::Chatgpt => {
            if chatgpt_credential_ready() {
                (true, "已检测到 ChatGPT 登录凭据".into())
            } else {
                (false, "等待 ChatGPT 登录".into())
            }
        }
    }
}

pub fn chatgpt_credential_path() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|home| home.join(".auralis").join("chatgpt.dat"))
}

pub fn chatgpt_credential_ready() -> bool {
    chatgpt_credential_path()
        .is_some_and(|path| chatgpt_credential_ready_at(&path))
}

fn chatgpt_credential_ready_at(path: &Path) -> bool {
    let Ok(sealed) = fs::read(path) else {
        return false;
    };
    let Some(plain) = unseal_chatgpt_credential(&sealed) else {
        return false;
    };
    let Ok(saved) = serde_json::from_slice::<serde_json::Value>(&plain) else {
        return false;
    };
    let refresh_ready = saved
        .get("refresh")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|value| !value.is_empty());
    let direct_scope = saved
        .get("scopes")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|scopes| {
            scopes
                .iter()
                .filter_map(serde_json::Value::as_str)
                .any(|scope| scope == "chatgpt.tokens.use.direct")
        });
    refresh_ready && direct_scope
}

#[cfg(windows)]
fn unseal_chatgpt_credential(sealed: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    if sealed.is_empty() || sealed.len() > u32::MAX as usize {
        return None;
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: sealed.len() as u32,
        pbData: sealed.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    }
    .ok()?;
    if output.pbData.is_null() || output.cbData == 0 {
        unsafe {
            let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        }
        return None;
    }
    let plain = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe {
        std::ptr::write_bytes(output.pbData, 0, output.cbData as usize);
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
    }
    Some(plain)
}

#[cfg(not(windows))]
fn unseal_chatgpt_credential(_sealed: &[u8]) -> Option<Vec<u8>> {
    None
}

pub fn read_env_key_named(path: &Path, variable: &str) -> Option<String> {
    if !valid_env_name(variable) {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let (_, value) = text
        .lines()
        .filter_map(env_assignment)
        .filter(|(name, _)| *name == variable)
        .last()?;
    let value = value.trim();
    let value = ['"', '\'']
        .iter()
        .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(value);
    validate_api_key(value).ok()?;
    Some(value.to_string())
}

fn env_assignment(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start_matches('\u{feff}').trim();
    if line.starts_with('#') {
        return None;
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (name, value) = line.split_once('=')?;
    Some((name.trim(), value))
}

pub fn mask_key(key: &str) -> String {
    if key.chars().count() <= 4 {
        return "••••".into();
    }
    let tail: String = key
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if tail.len() < 4 {
        "••••".into()
    } else if key.starts_with("sk-") {
        format!("sk-••••{tail}")
    } else {
        format!("••••{tail}")
    }
}

fn write_env_keys(path: &Path, updates: &[(&str, &str)]) -> Result<()> {
    for (name, value) in updates {
        if !valid_env_name(name) {
            bail!("环境变量名称不正确");
        }
        validate_api_key(value)?;
    }
    let names: HashSet<&str> = updates.iter().map(|(name, _)| *name).collect();
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error).context("无法读取凭据文件"),
    };
    let mut lines: Vec<String> = text
        .lines()
        .filter(|line| env_assignment(line).is_none_or(|(name, _)| !names.contains(name)))
        .map(str::to_string)
        .collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    for (name, value) in updates {
        lines.push(format!("{name}={}", value.trim()));
    }
    write_atomic(path, &(lines.join("\n") + "\n"))
}

fn remove_env_keys(path: &Path, names: &[&str]) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let remove: HashSet<&str> = names.iter().copied().collect();
    let lines: Vec<String> = fs::read_to_string(path)?
        .lines()
        .filter(|line| env_assignment(line).is_none_or(|(name, _)| !remove.contains(name)))
        .map(str::to_string)
        .collect();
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
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let serial = NEXT_WRITE.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_extension(format!("{}.{serial}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .with_context(|| format!("cannot write {}", temp.display()))?;
    let result = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(error).context("无法写入设置或凭据文件");
    }
    let result =
        fs::rename(&temp, path).with_context(|| format!("cannot replace {}", path.display()));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn set_launch_at_login(enabled: bool) -> Result<()> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture() -> Paths {
        let dir = std::env::temp_dir().join(format!(
            "auralis-settings-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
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
    fn legacy_settings_migrate_without_losing_the_saved_deepseek_key() {
        let paths = fixture();
        fs::write(
            &paths.settings_file,
            r#"{"provider":"deepseek","model":"deepseek-custom","endpointMs":700,"threshold":500,"preRollMs":200,"autoStart":false,"launchAtLogin":false,"minimizeToTray":true}"#,
        )
        .unwrap();
        write_env_keys(
            &paths.env_file(),
            &[(DEEPSEEK_KEY_ENV, "sk-existing-123456")],
        )
        .unwrap();

        let settings = load(&paths);
        let rendered = view(&paths, &settings);
        assert_eq!(rendered.active_profile_id, "deepseek");
        assert_eq!(rendered.profiles.len(), 3);
        assert_eq!(
            rendered
                .profiles
                .iter()
                .find(|profile| profile.current)
                .unwrap()
                .model,
            "deepseek-custom"
        );
        assert!(rendered.voice_key_set);
        assert_eq!(rendered.voice_key_masked, "sk-••••3456");
        assert!(rendered.profiles[0].credential_ready);
        assert_eq!(rendered.endpoint_ms, 700);
        assert!(
            !serde_json::to_string(&rendered)
                .unwrap()
                .contains("sk-existing-123456")
        );
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn old_settings_get_safe_runtime_optimization_defaults() {
        let paths = fixture();
        fs::write(
            &paths.settings_file,
            r#"{"provider":"deepseek","model":"deepseek-flash","endpointMs":650,"threshold":450,"preRollMs":250,"autoStart":true,"launchAtLogin":false,"minimizeToTray":true}"#,
        )
        .unwrap();

        let settings = load(&paths);
        assert_eq!(settings.proxy_mode, ProxyMode::System);
        assert_eq!(settings.proxy_url, "");
        assert_eq!(settings.go_on_s, DEFAULT_GO_ON_S);
        assert!(settings.film);
        assert_eq!(settings.deepseek_effort, DeepSeekEffort::None);
        assert!(settings.deepseek_twice);
        assert_eq!(settings.plain_after_ms, DEFAULT_PLAIN_AFTER_MS);
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn runtime_optimization_settings_validate_and_persist_without_restarting_for_ui_only_changes() {
        let paths = fixture();
        let original = SettingsFile::default();
        let mut update = SettingsUpdate {
            endpoint_ms: 650,
            threshold: 420,
            pre_roll_ms: 250,
            auto_start: true,
            launch_at_login: false,
            minimize_to_tray: true,
            proxy_mode: ProxyMode::Custom,
            proxy_url: "http://127.0.0.1:7890".into(),
            go_on_s: 5.5,
            film: false,
            deepseek_effort: DeepSeekEffort::High,
            deepseek_twice: false,
            plain_after_ms: 0,
            voice_api_key: None,
        };
        let saved = save_launcher(&paths, update.clone()).unwrap();
        assert_eq!(saved.proxy_mode, ProxyMode::Custom);
        assert_eq!(saved.proxy_url, "http://127.0.0.1:7890");
        assert_eq!(saved.go_on_s, 5.5);
        assert!(!saved.film);
        assert_eq!(saved.deepseek_effort, DeepSeekEffort::High);
        assert!(!saved.deepseek_twice);
        assert_eq!(saved.plain_after_ms, 0);
        let loaded = load(&paths);
        assert!(runtime_changed(&original, &loaded));

        let before = fs::read(&paths.settings_file).unwrap();
        for (proxy_mode, proxy_url, go_on_s, plain_after_ms) in [
            (ProxyMode::Custom, "", 3.0, 4000),
            (ProxyMode::Custom, "socks5://127.0.0.1:1080", 3.0, 4000),
            (
                ProxyMode::Custom,
                "http://user@127.0.0.1:7890",
                3.0,
                4000,
            ),
            (ProxyMode::System, "", f64::INFINITY, 4000),
            (ProxyMode::System, "", 3.0, 250),
        ] {
            update.proxy_mode = proxy_mode;
            update.proxy_url = proxy_url.into();
            update.go_on_s = go_on_s;
            update.plain_after_ms = plain_after_ms;
            assert!(save_launcher(&paths, update.clone()).is_err());
        }
        assert_eq!(fs::read(&paths.settings_file).unwrap(), before);

        update.proxy_mode = ProxyMode::System;
        update.proxy_url.clear();
        update.go_on_s = DEFAULT_GO_ON_S;
        update.film = true;
        update.deepseek_effort = DeepSeekEffort::None;
        update.deepseek_twice = true;
        update.plain_after_ms = DEFAULT_PLAIN_AFTER_MS;
        let baseline = save_launcher(&paths, update.clone()).unwrap();
        assert!(baseline.auto_start);
        let before_ui = load(&paths);
        update.auto_start = false;
        let ui_only = save_launcher(&paths, update).unwrap();
        assert!(!ui_only.auto_start);
        assert!(!runtime_changed(&before_ui, &load(&paths)));
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn legacy_settings_with_a_utf8_bom_can_be_loaded_and_updated() {
        let paths = fixture();
        fs::write(
            &paths.settings_file,
            "\u{feff}{\"provider\":\"deepseek\",\"model\":\"deepseek-flash\",\"endpointMs\":650,\"threshold\":450,\"preRollMs\":250,\"autoStart\":true,\"launchAtLogin\":false,\"minimizeToTray\":true}",
        )
        .unwrap();
        write_env_keys(
            &paths.env_file(),
            &[(DEEPSEEK_KEY_ENV, "sk-fixture-bom-1234")],
        )
        .unwrap();

        let loaded = load(&paths);
        assert_eq!(loaded.active_profile_id, "deepseek");
        assert_eq!(loaded.threshold, 450);
        assert_eq!(loaded.profiles.len(), 3);
        assert!(credential_ready(&paths, &loaded.profiles[0]));

        let migrated = activate_profile(&paths, "deepseek").unwrap();
        assert_eq!(migrated.active_profile_id, "deepseek");
        let written = fs::read_to_string(&paths.settings_file).unwrap();
        assert!(!written.starts_with('\u{feff}'));
        assert!(written.contains("\"profiles\""));
        let mut with_bom = b"\xef\xbb\xbf".to_vec();
        with_bom.extend_from_slice(written.as_bytes());
        fs::write(&paths.settings_file, with_bom).unwrap();
        let reloaded = load(&paths);
        assert_eq!(reloaded.active_profile_id, "deepseek");
        assert_eq!(reloaded.profiles.len(), 3);
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn profile_keys_are_isolated_masked_and_other_env_lines_survive() {
        let paths = fixture();
        fs::write(&paths.env_file(), "# keep me\nOTHER=value\n").unwrap();
        let first = save_profile(
            &paths,
            ProviderProfileInput {
                id: None,
                name: "My Proxy".into(),
                protocol: ProviderProtocol::OpenAi,
                auth: ProviderAuth::ApiKey,
                model: "vision-model".into(),
                base_url: "https://proxy.example/v1/".into(),
                api_key: Some("proxy-secret-9999".into()),
                clear_api_key: false,
            },
        )
        .unwrap();
        let created = first.profiles.last().unwrap();
        assert_eq!(created.id, "my-proxy");
        assert_eq!(created.api_key_env, "AURALIS_KEY_MY_PROXY");
        assert_eq!(created.base_url, "https://proxy.example/v1");
        assert_eq!(created.credential_label, "••••9999");
        let env = fs::read_to_string(paths.env_file()).unwrap();
        assert!(env.contains("# keep me\nOTHER=value\n"));
        assert!(env.contains("AURALIS_KEY_MY_PROXY=proxy-secret-9999"));

        write_env_keys(&paths.env_file(), &[(DEEPSEEK_KEY_ENV, "ds-secret-7777")]).unwrap();
        let saved = save_launcher(
            &paths,
            SettingsUpdate {
                endpoint_ms: 650,
                threshold: 420,
                pre_roll_ms: 250,
                auto_start: true,
                launch_at_login: false,
                minimize_to_tray: true,
                proxy_mode: ProxyMode::System,
                proxy_url: String::new(),
                go_on_s: DEFAULT_GO_ON_S,
                film: true,
                deepseek_effort: DeepSeekEffort::None,
                deepseek_twice: true,
                plain_after_ms: DEFAULT_PLAIN_AFTER_MS,
                voice_api_key: None,
            },
        )
        .unwrap();
        assert_eq!(saved.voice_key_masked, "••••7777");
        let env = fs::read_to_string(paths.env_file()).unwrap();
        assert!(env.contains("AURALIS_KEY_MY_PROXY=proxy-secret-9999"));
        assert!(!serde_json::to_string(&saved).unwrap().contains("secret"));
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn active_and_last_profiles_are_protected_and_deletion_only_removes_owned_secret() {
        let paths = fixture();
        let settings = save_profile(
            &paths,
            ProviderProfileInput {
                id: None,
                name: "Team Gateway".into(),
                protocol: ProviderProtocol::OpenAi,
                auth: ProviderAuth::ApiKey,
                model: "team-model".into(),
                base_url: "https://gateway.example/v1".into(),
                api_key: Some("team-secret-8888".into()),
                clear_api_key: false,
            },
        )
        .unwrap();
        let id = settings.profiles.last().unwrap().id.clone();
        assert!(delete_profile(&paths, "deepseek").is_err());
        assert!(activate_profile(&paths, &id).is_ok());
        write_env_keys(
            &paths.env_file(),
            &[(DEEPSEEK_KEY_ENV, "voice-secret-5555")],
        )
        .unwrap();
        let after = delete_profile(&paths, "deepseek").unwrap();
        assert_eq!(after.active_profile_id, id);
        assert!(read_env_key_named(&paths.env_file(), DEEPSEEK_KEY_ENV).is_some());
        assert!(delete_profile(&paths, &id).is_err());
        write_env_keys(
            &paths.env_file(),
            &[("OPENAI_API_KEY", "fixture-openai-key-1234")],
        )
        .unwrap();
        activate_profile(&paths, "openai").unwrap();
        let after = delete_profile(&paths, &id).unwrap();
        assert!(after.profiles.iter().all(|profile| profile.id != id));
        assert!(read_env_key_named(&paths.env_file(), "AURALIS_KEY_TEAM_GATEWAY").is_none());

        let mut single = SettingsFile::default();
        single.profiles.truncate(1);
        write_json(&paths.settings_file, &single).unwrap();
        assert!(
            delete_profile(&paths, "deepseek")
                .unwrap_err()
                .to_string()
                .contains("至少")
        );
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn activation_rejects_missing_credentials_before_changing_the_active_profile() {
        let paths = fixture();
        write_json(&paths.settings_file, &SettingsFile::default()).unwrap();

        let api_error = activate_profile(&paths, "openai").unwrap_err().to_string();
        assert!(api_error.contains("尚未填写 API Key"));
        assert_eq!(load(&paths).active_profile_id, "deepseek");

        let chatgpt_error = activate_profile(&paths, "chatgpt").unwrap_err().to_string();
        assert!(chatgpt_error.contains("尚未完成 ChatGPT 订阅授权"));
        assert_eq!(load(&paths).active_profile_id, "deepseek");
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn chatgpt_credentials_require_a_complete_encrypted_subscription_session() {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        use windows::Win32::Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
        };

        fn seal(plain: &[u8]) -> Vec<u8> {
            let input = CRYPT_INTEGER_BLOB {
                cbData: plain.len() as u32,
                pbData: plain.as_ptr().cast_mut(),
            };
            let mut output = CRYPT_INTEGER_BLOB::default();
            unsafe {
                CryptProtectData(
                    &input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            }
            .unwrap();
            let bytes =
                unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }
                    .to_vec();
            unsafe {
                let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
            }
            bytes
        }

        let paths = fixture();
        let credential = paths.runtime.join("chatgpt.dat");
        fs::write(
            &credential,
            seal(br#"{"host":"machine","client":"client-id"}"#),
        )
        .unwrap();
        assert!(!chatgpt_credential_ready_at(&credential));

        fs::write(
            &credential,
            seal(
                br#"{"refresh":"fixture-refresh","access":"fixture-access","scopes":["openid"]}"#,
            ),
        )
        .unwrap();
        assert!(!chatgpt_credential_ready_at(&credential));

        fs::write(
            &credential,
            seal(
                br#"{"refresh":"fixture-refresh","access":"fixture-access","scopes":["chatgpt.tokens.use.direct"]}"#,
            ),
        )
        .unwrap();
        assert!(chatgpt_credential_ready_at(&credential));
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn chatgpt_plan_is_restricted_to_the_official_openai_endpoint() {
        let paths = fixture();
        for (protocol, url) in [
            (ProviderProtocol::OpenAi, "https://proxy.example/v1"),
            (ProviderProtocol::DeepSeek, OPENAI_URL),
        ] {
            let error = save_profile(
                &paths,
                ProviderProfileInput {
                    id: None,
                    name: "Restricted".into(),
                    protocol,
                    auth: ProviderAuth::Chatgpt,
                    model: DEFAULT_OPENAI_MODEL.into(),
                    base_url: url.into(),
                    api_key: None,
                    clear_api_key: false,
                },
            )
            .unwrap_err();
            assert!(error.to_string().contains("ChatGPT"));
        }
        assert!(
            save_profile(
                &paths,
                ProviderProfileInput {
                    id: None,
                    name: "ChatGPT Plus".into(),
                    protocol: ProviderProtocol::OpenAi,
                    auth: ProviderAuth::Chatgpt,
                    model: DEFAULT_OPENAI_MODEL.into(),
                    base_url: OPENAI_URL.into(),
                    api_key: None,
                    clear_api_key: false,
                },
            )
            .is_ok()
        );
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn unsafe_ids_and_urls_are_rejected_before_writing() {
        let paths = fixture();
        write_json(&paths.settings_file, &SettingsFile::default()).unwrap();
        let original = fs::read_to_string(&paths.settings_file).unwrap();
        let result = save_profile(
            &paths,
            ProviderProfileInput {
                id: None,
                name: "Injected".into(),
                protocol: ProviderProtocol::OpenAi,
                auth: ProviderAuth::ApiKey,
                model: "model\n[provider.bad]".into(),
                base_url: "https://example.com/?key=value".into(),
                api_key: None,
                clear_api_key: false,
            },
        );
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&paths.settings_file).unwrap(), original);
        for id in [
            "",
            "../bad",
            "Upper",
            "a.b",
            "live",
            "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
        ] {
            assert!(!valid_profile_id(id), "id should be rejected: {id}");
        }
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn legacy_openai_selection_and_model_survive_migration() {
        let paths = fixture();
        fs::write(
            &paths.settings_file,
            r#"{"provider":"openai","model":"legacy-openai","threshold":450}"#,
        )
        .unwrap();
        let settings = load(&paths);
        assert_eq!(settings.active_profile_id, "openai");
        assert_eq!(settings.provider, "openai");
        assert_eq!(settings.model, "legacy-openai");
        assert_eq!(settings.threshold, 450);
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn custom_profiles_cannot_borrow_builtin_keys_or_collide_with_slug_env_names() {
        let paths = fixture();
        let mut file = SettingsFile::default();
        let mut profile = file.profiles[1].clone();
        profile.id = "team_proxy".into();
        profile.name = "Existing Gateway".into();
        profile.api_key_env = DEEPSEEK_KEY_ENV.into();
        file.profiles.push(profile);
        write_json(&paths.settings_file, &file).unwrap();
        write_env_keys(
            &paths.env_file(),
            &[
                (DEEPSEEK_KEY_ENV, "fixture-voice-1234"),
                ("AURALIS_KEY_TEAM_PROXY", "fixture-existing-5678"),
            ],
        )
        .unwrap();
        let normalized = load(&paths);
        assert_eq!(
            find_profile(&normalized, "team_proxy").unwrap().api_key_env,
            "AURALIS_KEY_TEAM_PROXY"
        );
        let updated = save_profile(
            &paths,
            ProviderProfileInput {
                id: None,
                name: "Team Proxy".into(),
                protocol: ProviderProtocol::OpenAi,
                auth: ProviderAuth::ApiKey,
                model: "proxy-model".into(),
                base_url: OPENAI_URL.into(),
                api_key: Some("fixture-new-9012".into()),
                clear_api_key: false,
            },
        )
        .unwrap();
        let created = updated.profiles.last().unwrap();
        assert_eq!(created.id, "team-proxy-2");
        assert_eq!(created.api_key_env, "AURALIS_KEY_TEAM_PROXY_2");
        assert_eq!(updated.profiles[0].credential_label, "••••1234");
        assert_eq!(updated.profiles[3].credential_label, "••••5678");
        assert_eq!(created.credential_label, "••••9012");
        delete_profile(&paths, "team_proxy").unwrap();
        assert!(read_env_key_named(&paths.env_file(), DEEPSEEK_KEY_ENV).is_some());
        assert!(read_env_key_named(&paths.env_file(), "AURALIS_KEY_TEAM_PROXY_2").is_some());
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn empty_profile_keys_preserve_credentials_and_explicit_clear_removes_them() {
        let paths = fixture();
        write_json(&paths.settings_file, &SettingsFile::default()).unwrap();
        write_env_keys(
            &paths.env_file(),
            &[("OPENAI_API_KEY", "fixture-existing-1234")],
        )
        .unwrap();
        let mut input = ProviderProfileInput {
            id: Some("openai".into()),
            name: "OpenAI API".into(),
            protocol: ProviderProtocol::OpenAi,
            auth: ProviderAuth::ApiKey,
            model: DEFAULT_OPENAI_MODEL.into(),
            base_url: OPENAI_URL.into(),
            api_key: None,
            clear_api_key: false,
        };
        for key in [None, Some(String::new())] {
            input.api_key = key;
            assert!(save_profile(&paths, input.clone()).unwrap().profiles[1].credential_ready);
        }
        let original = fs::read(paths.env_file()).unwrap();
        input.clear_api_key = true;
        input.api_key = Some("invalid\nkey".into());
        assert!(save_profile(&paths, input.clone()).is_err());
        assert_eq!(fs::read(paths.env_file()).unwrap(), original);
        input.api_key = None;
        assert!(!save_profile(&paths, input).unwrap().profiles[1].credential_ready);
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn env_updates_handle_bom_export_and_duplicates_without_removing_other_lines() {
        let paths = fixture();
        fs::write(
            paths.env_file(),
            "\u{feff}# preserved\nexport OPENAI_API_KEY='fixture-old-1111'\nOTHER=value\nOPENAI_API_KEY=fixture-latest-2222\n# OPENAI_API_KEY=comment\n",
        )
        .unwrap();
        assert_eq!(
            read_env_key_named(&paths.env_file(), "OPENAI_API_KEY")
                .as_deref()
                .map(mask_key),
            Some("••••2222".into())
        );
        write_env_keys(
            &paths.env_file(),
            &[("OPENAI_API_KEY", "fixture-saved-3333")],
        )
        .unwrap();
        let text = fs::read_to_string(paths.env_file()).unwrap();
        assert!(text.starts_with("\u{feff}# preserved\n"));
        assert!(text.contains("OTHER=value\n"));
        assert!(text.contains("# OPENAI_API_KEY=comment\n"));
        assert_eq!(
            text.lines()
                .filter_map(env_assignment)
                .filter(|(name, _)| *name == "OPENAI_API_KEY")
                .count(),
            1
        );
        remove_env_keys(&paths.env_file(), &["OPENAI_API_KEY"]).unwrap();
        assert!(read_env_key_named(&paths.env_file(), "OPENAI_API_KEY").is_none());
        assert!(
            fs::read_to_string(paths.env_file())
                .unwrap()
                .contains("OTHER=value")
        );
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn invalid_settings_or_env_files_are_not_silently_overwritten() {
        let paths = fixture();
        fs::write(&paths.settings_file, b"{invalid").unwrap();
        assert!(activate_profile(&paths, "openai").is_err());
        assert_eq!(fs::read(&paths.settings_file).unwrap(), b"{invalid");
        write_json(&paths.settings_file, &SettingsFile::default()).unwrap();
        fs::write(paths.env_file(), [0xff, 0xfe, 0xfd]).unwrap();
        assert!(write_env_keys(&paths.env_file(), &[("OPENAI_API_KEY", "fixture-1234")]).is_err());
        assert_eq!(fs::read(paths.env_file()).unwrap(), [0xff, 0xfe, 0xfd]);
        fs::remove_dir_all(paths.runtime).unwrap();
    }

    #[test]
    fn unsafe_command_ids_urls_and_model_names_are_rejected() {
        let paths = fixture();
        write_json(&paths.settings_file, &SettingsFile::default()).unwrap();
        let original = fs::read(&paths.settings_file).unwrap();
        for id in ["../profile", "profile.toml", "a\nb", "live"] {
            assert!(activate_profile(&paths, id).is_err());
            assert!(delete_profile(&paths, id).is_err());
            assert!(find_profile(&load(&paths), id).is_err());
        }
        for url in [
            "file:///tmp/config",
            "https://user:password@example.com/v1",
            "https://example.com/v1?key=private",
            "https://example.com/v1#fragment",
            "https://example.com/\u{0}",
        ] {
            assert!(
                normalize_base_url(url, ProviderProtocol::OpenAi, ProviderAuth::ApiKey).is_err()
            );
        }
        assert!(!valid_model("model with spaces"));
        assert!(!valid_model("model\ninjection"));
        assert_eq!(fs::read(&paths.settings_file).unwrap(), original);
        assert_eq!(mask_key("1234"), "••••");
        assert_eq!(mask_key("短"), "••••");
        assert!(validate_api_key("非ASCII凭据").is_err());
        fs::remove_dir_all(paths.runtime).unwrap();
    }
}
