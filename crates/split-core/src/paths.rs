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
            .unwrap_or_else(|| {
                use std::os::unix::fs::MetadataExt;
                let uid = nix::unistd::getuid().as_raw();
                let run_user = PathBuf::from(format!("/run/user/{uid}"));
                if let Ok(meta) = std::fs::symlink_metadata(&run_user)
                    && meta.is_dir()
                    && !meta.file_type().is_symlink()
                    && meta.uid() == uid
                {
                    run_user
                } else {
                    PathBuf::from(format!("/tmp/split-user-{uid}"))
                }
            });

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

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PathError {
    #[error("HOME ortam değişkeni tanımlı değil veya boş")]
    MissingHome,
    #[error("Geçersiz mutlak yol: {0}")]
    InvalidPath(String),
}

/// Lexically normalizes an absolute path and collapses immutable-distro mount aliases
/// (`/var/home` -> `/home`, `/var/mnt` -> `/mnt`) without following symlinks.
pub fn normalize_mount_path(path: &Path) -> Result<PathBuf, PathError> {
    let raw = path
        .to_str()
        .ok_or_else(|| PathError::InvalidPath(path.display().to_string()))?;
    if raw.is_empty() || raw.contains('\0') || !path.is_absolute() {
        return Err(PathError::InvalidPath(raw.to_owned()));
    }

    let mut segments: Vec<&str> = Vec::new();
    for comp in path.components() {
        match comp {
            std::path::Component::RootDir | std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                segments.pop();
            }
            std::path::Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| PathError::InvalidPath(raw.to_owned()))?;
                if !s.is_empty() {
                    segments.push(s);
                }
            }
            std::path::Component::Prefix(_) => {
                return Err(PathError::InvalidPath(raw.to_owned()));
            }
        }
    }

    // Collapse immutable OS aliases (Bazzite / Silverblue / SteamOS) without stat/readlink.
    if segments.len() >= 2
        && segments[0] == "var"
        && (segments[1] == "home" || segments[1] == "mnt")
    {
        segments.remove(0);
    }

    let mut out = PathBuf::from("/");
    for seg in segments {
        out.push(seg);
    }
    Ok(out)
}

/// Returns `true` when two absolute paths refer to the same location after immutable
/// mount alias normalization (no symlinks followed).
#[must_use]
pub fn canonical_equivalent_path(a: &Path, b: &Path) -> bool {
    match (normalize_mount_path(a), normalize_mount_path(b)) {
        (Ok(na), Ok(nb)) => na == nb,
        _ => false,
    }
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
            resolve_goldberg_root_with(
                Some(tmp.path().join("missing").into_os_string()),
                &fallback
            ),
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
        assert_eq!(
            paths.ui_json(),
            PathBuf::from("/home/u/.config/split-gui/ui.json")
        );
        assert_eq!(
            paths.lutris_db(),
            PathBuf::from("/home/u/.local/share/lutris/pga.db")
        );
        assert_eq!(paths.run_dir(), PathBuf::from("/run/user/1000/split-run"));
        assert_eq!(
            paths.gui_ipc_socket(),
            PathBuf::from("/run/user/1000/split-gui.sock")
        );
    }

    #[test]
    fn normalizes_immutable_var_mnt_and_var_home_prefixes() {
        assert_eq!(
            normalize_mount_path(Path::new("/var/mnt/games/foo")).expect("norm"),
            PathBuf::from("/mnt/games/foo")
        );
        assert_eq!(
            normalize_mount_path(Path::new("/var/home/player/.local/share")).expect("norm"),
            PathBuf::from("/home/player/.local/share")
        );
        assert_eq!(
            normalize_mount_path(Path::new("/var/log/syslog")).expect("norm"),
            PathBuf::from("/var/log/syslog")
        );
    }

    #[test]
    fn strips_trailing_slashes_and_cleans_dot_segments() {
        assert_eq!(
            normalize_mount_path(Path::new("/var/mnt/games/./demo/../coop///")).expect("norm"),
            PathBuf::from("/mnt/games/coop")
        );
        assert_eq!(
            normalize_mount_path(Path::new("/../../")).expect("norm"),
            PathBuf::from("/")
        );
    }

    #[test]
    fn rejects_relative_empty_and_nul_paths() {
        assert!(matches!(
            normalize_mount_path(Path::new("games/foo")),
            Err(PathError::InvalidPath(_))
        ));
        assert!(matches!(
            normalize_mount_path(Path::new("")),
            Err(PathError::InvalidPath(_))
        ));
        assert!(matches!(
            normalize_mount_path(Path::new("/mnt/bad\0path")),
            Err(PathError::InvalidPath(_))
        ));
    }

    #[test]
    fn compares_equivalent_paths_without_following_symlinks() {
        assert!(canonical_equivalent_path(
            Path::new("/var/mnt/games/di2/"),
            Path::new("/mnt/games/di2")
        ));
        assert!(canonical_equivalent_path(
            Path::new("/var/home/u/games"),
            Path::new("/home/u/games/")
        ));
        assert!(!canonical_equivalent_path(
            Path::new("/mnt/games/a"),
            Path::new("/mnt/games/b")
        ));
        assert!(!canonical_equivalent_path(
            Path::new("relative/a"),
            Path::new("/relative/a")
        ));
    }
}
