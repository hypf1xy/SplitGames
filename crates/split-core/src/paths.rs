use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitPaths {
    pub home: PathBuf,
    pub data_home: PathBuf,
    pub config_home: PathBuf,
    pub runtime_dir: PathBuf,
}

impl SplitPaths {
    pub fn from_env() -> Result<Self, PathError> {
        let home = env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or(PathError::MissingHome)?;

        let data_home = xdg_dir("XDG_DATA_HOME", home.join(".local/share"));
        let config_home = xdg_dir("XDG_CONFIG_HOME", home.join(".config"));
        let runtime_dir = env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from("/tmp"));

        Ok(Self {
            home,
            data_home,
            config_home,
            runtime_dir,
        })
    }

    pub fn from_roots(
        home: impl Into<PathBuf>,
        data_home: impl Into<PathBuf>,
        config_home: impl Into<PathBuf>,
        runtime_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            home: home.into(),
            data_home: data_home.into(),
            config_home: config_home.into(),
            runtime_dir: runtime_dir.into(),
        }
    }

    pub fn split_root(&self) -> PathBuf {
        self.data_home.join("split-screen")
    }

    pub fn games_dir(&self) -> PathBuf {
        self.split_root().join("games")
    }

    pub fn game_json(&self, slug: &str) -> PathBuf {
        self.games_dir().join(format!("{slug}.json"))
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.split_root().join("backups")
    }

    pub fn pad_order_json(&self) -> PathBuf {
        self.split_root().join("pad_order.json")
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.split_root().join("profiles")
    }

    pub fn prefixes_dir(&self) -> PathBuf {
        self.split_root().join("prefixes")
    }

    pub fn tmp_dir(&self) -> PathBuf {
        self.split_root().join("tmp")
    }

    pub fn handlers_dir(&self) -> PathBuf {
        self.split_root().join("handlers")
    }

    pub fn tools_dir(&self) -> PathBuf {
        self.split_root().join("tools")
    }

    pub fn default_goldberg_dir(&self) -> PathBuf {
        self.split_root().join("goldberg")
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.home.join(".local/bin")
    }

    pub fn gui_config_dir(&self) -> PathBuf {
        self.config_home.join("split-gui")
    }

    pub fn ui_json(&self) -> PathBuf {
        self.gui_config_dir().join("ui.json")
    }

    pub fn lutris_dir(&self) -> PathBuf {
        self.data_home.join("lutris")
    }

    pub fn lutris_db(&self) -> PathBuf {
        self.lutris_dir().join("pga.db")
    }

    pub fn run_dir(&self) -> PathBuf {
        self.runtime_dir.join("split-run")
    }

    pub fn gui_ipc_socket(&self) -> PathBuf {
        self.runtime_dir.join("split-gui.sock")
    }

    pub fn resolve_goldberg_root(&self) -> PathBuf {
        resolve_goldberg_root_with(
            env::var_os("SPLIT_GOLDBERG_DIR"),
            &self.default_goldberg_dir(),
        )
    }

    pub fn resolve_goldberg_override(&self, override_dir: Option<&Path>) -> PathBuf {
        if let Some(p) = override_dir
            && !p.as_os_str().is_empty()
            && p.is_dir()
        {
            return p.to_path_buf();
        }
        self.resolve_goldberg_root()
    }
}

pub fn resolve_goldberg_root_with(env_val: Option<OsString>, fallback: &Path) -> PathBuf {
    if let Some(raw) = env_val
        && !raw.is_empty()
    {
        let candidate = PathBuf::from(raw);
        if candidate.is_dir() {
            return candidate;
        }
    }
    fallback.to_path_buf()
}

fn xdg_dir(var: &str, fallback: PathBuf) -> PathBuf {
    env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(fallback)
}

#[derive(Debug, thiserror::Error)]
pub enum PathError {
    #[error("HOME ortam değişkeni tanımlı değil veya boş")]
    MissingHome,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_goldberg_fallback_and_env() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let fallback = tmp.path().join("default_gb");
        let custom = tmp.path().join("custom_gb");
        std::fs::create_dir_all(&custom).expect("mkdir");

        assert_eq!(resolve_goldberg_root_with(None, &fallback), fallback);
        assert_eq!(
            resolve_goldberg_root_with(Some(OsString::from("")), &fallback),
            fallback
        );
        assert_eq!(
            resolve_goldberg_root_with(Some(tmp.path().join("missing").into_os_string()), &fallback),
            fallback
        );
        assert_eq!(
            resolve_goldberg_root_with(Some(custom.clone().into_os_string()), &fallback),
            custom
        );
    }

    #[test]
    fn builds_expected_xdg_layout() {
        let paths = SplitPaths::from_roots(
            "/home/u",
            "/home/u/.local/share",
            "/home/u/.config",
            "/run/user/1000",
        );
        assert_eq!(
            paths.game_json("dead-island-2"),
            PathBuf::from("/home/u/.local/share/split-screen/games/dead-island-2.json")
        );
        assert_eq!(paths.ui_json(), PathBuf::from("/home/u/.config/split-gui/ui.json"));
        assert_eq!(paths.lutris_db(), PathBuf::from("/home/u/.local/share/lutris/pga.db"));
        assert_eq!(paths.run_dir(), PathBuf::from("/run/user/1000/split-run"));
        assert_eq!(
            paths.gui_ipc_socket(),
            PathBuf::from("/run/user/1000/split-gui.sock")
        );
    }
}
