use anyhow::{Context, Result, bail};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::Manager;

#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    pub runtime: PathBuf,
    pub listener_script: PathBuf,
    pub python: PathBuf,
    pub engine: PathBuf,
    pub settings_file: PathBuf,
}

impl Paths {
    pub fn resolve(app: &tauri::AppHandle) -> Result<Self> {
        #[cfg(debug_assertions)]
        {
            let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            let root = manifest
                .parent()
                .and_then(Path::parent)
                .context("cannot find the Auralis repository above desktop/src-tauri")?
                .to_path_buf();
            let installed_runtime = root.join("runtime").join("auralis-0.2.0-windows-x64");
            let runtime = if installed_runtime.join("auralis.exe").is_file() {
                installed_runtime
            } else {
                root.join("desktop")
                    .join("src-tauri")
                    .join("resources")
                    .join("runtime")
            };
            let python = find_python(&root).context(
                "cannot find .venv-listen; run the listener setup or set AURALIS_PYTHON",
            )?;
            let paths = Self {
                root: root.clone(),
                runtime: runtime.clone(),
                listener_script: root.join("tools").join("continuous_listen.py"),
                python,
                engine: runtime.join("auralis.exe"),
                settings_file: app.path().app_config_dir()?.join("settings.json"),
            };
            paths.ensure_dirs()?;
            Ok(paths)
        }

        #[cfg(not(debug_assertions))]
        {
            let resource = app.path().resource_dir()?;
            let data = match std::env::var_os("AURALIS_DESKTOP_DATA_DIR") {
                Some(path) => PathBuf::from(path),
                None => PathBuf::from(
                    std::env::var_os("LOCALAPPDATA")
                        .context("Windows did not provide LOCALAPPDATA")?,
                ).join("Auralis"),
            };
            let runtime = data.join("runtime");
            let paths = Self {
                root: data.clone(),
                runtime: runtime.clone(),
                listener_script: resource.join("listener").join("continuous_listen.py"),
                python: resource.join("python").join("python.exe"),
                engine: runtime.join("auralis.exe"),
                settings_file: app.path().app_config_dir()?.join("settings.json"),
            };
            paths.ensure_dirs()?;
            stage_runtime(&resource.join("runtime"), &runtime)?;
            Ok(paths)
        }
    }

    fn ensure_dirs(&self) -> Result<()> {
        for dir in [&self.runtime, self.settings_file.parent().unwrap()] {
            fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        Ok(())
    }

    pub fn listener_log(&self) -> PathBuf {
        self.runtime.join("continuous.listener.log")
    }

    pub fn agent_log(&self) -> PathBuf {
        self.runtime.join("continuous.agent.log")
    }

    pub fn status_file(&self) -> PathBuf {
        self.runtime.join("continuous.status.json")
    }

    pub fn stop_file(&self) -> PathBuf {
        self.runtime.join("continuous.stop")
    }

    pub fn env_file(&self) -> PathBuf {
        self.runtime.join(".env")
    }
}

#[cfg(debug_assertions)]
fn find_python(root: &Path) -> Option<PathBuf> {
    if let Ok(path) = std::env::var("AURALIS_PYTHON") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut cursor = Some(root);
    while let Some(dir) = cursor {
        let candidate = dir.join(".venv-listen").join("Scripts").join("python.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
        cursor = dir.parent();
    }
    None
}

fn stage_runtime(source: &Path, target: &Path) -> Result<()> {
    if !source.is_dir() {
        bail!(
            "the packaged runtime is missing: {}",
            source.display()
        );
    }
    if !source.join("auralis.exe").is_file() {
        bail!("the packaged Auralis engine is missing");
    }
    // Only distribution-owned paths are updated. The user's .env, prompts,
    // settings.toml, logs and stop/status files never come from the bundle.
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if matches!(
            name.as_ref(),
            "auralis.exe" | "assets" | "defaults" | "docs" |
            "README.md" | "README.zh-CN.md" | "LICENSE" |
            "LICENSE-FREEFALL.txt" | "THIRD-PARTY-LICENSES.txt" |
            "CONTINUOUS-LISTEN.zh-CN.md"
        ) || name.ends_with(".dll") {
            copy_owned(&entry.path(), &target.join(name.as_ref()))?;
        }
    }
    Ok(())
}

fn copy_owned(source: &Path, target: &Path) -> Result<()> {
    if source.is_dir() {
        fs::create_dir_all(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_owned(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else if !same_contents(source, target)? {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let staged = target.with_extension("desktop-installing");
        fs::copy(source, &staged)
            .with_context(|| format!("cannot stage {}", target.display()))?;
        fs::rename(&staged, target)
            .with_context(|| format!("cannot update {}; stop the running engine and retry", target.display()))?;
    }
    Ok(())
}

fn same_contents(left: &Path, right: &Path) -> Result<bool> {
    if !right.is_file() || fs::metadata(left)?.len() != fs::metadata(right)?.len() {
        return Ok(false);
    }
    let mut left = fs::File::open(left)?;
    let mut right = fs::File::open(right)?;
    let mut a = [0u8; 65536];
    let mut b = [0u8; 65536];
    loop {
        let count = left.read(&mut a)?;
        right.read_exact(&mut b[..count])?;
        if a[..count] != b[..count] {
            return Ok(false);
        }
        if count == 0 {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_replaces_owned_files_and_preserves_user_data() {
        let temp = std::env::temp_dir().join(format!(
            "auralis-runtime-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        ));
        let source = temp.join("bundle");
        let target = temp.join("installed");
        fs::create_dir_all(source.join("defaults")).unwrap();
        fs::create_dir_all(target.join("prompts")).unwrap();
        fs::write(source.join("auralis.exe"), b"new engine").unwrap();
        fs::write(source.join("defaults/settings.toml"), b"new defaults").unwrap();
        fs::write(source.join(".env"), b"must never be installed").unwrap();
        fs::write(target.join("auralis.exe"), b"old engine").unwrap();
        fs::write(target.join(".env"), b"local key fixture").unwrap();
        fs::write(target.join("settings.toml"), b"local settings").unwrap();
        fs::write(target.join("prompts/system.md"), b"local prompt").unwrap();

        stage_runtime(&source, &target).unwrap();
        stage_runtime(&source, &target).unwrap();
        assert_eq!(fs::read(target.join("auralis.exe")).unwrap(), b"new engine");
        assert_eq!(fs::read(target.join(".env")).unwrap(), b"local key fixture");
        assert_eq!(fs::read(target.join("settings.toml")).unwrap(), b"local settings");
        assert_eq!(fs::read(target.join("prompts/system.md")).unwrap(), b"local prompt");
        assert_eq!(fs::read(target.join("defaults/settings.toml")).unwrap(), b"new defaults");

        fs::write(source.join("auralis.exe"), b"next build").unwrap();
        stage_runtime(&source, &target).unwrap();
        assert_eq!(fs::read(target.join("auralis.exe")).unwrap(), b"next build");
        fs::remove_dir_all(&temp).unwrap();
    }
}
