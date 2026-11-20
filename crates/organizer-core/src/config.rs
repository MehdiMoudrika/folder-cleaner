use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// What to do when the destination file already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    /// Leave the source file alone.
    Skip,
    /// Move as "name (1).ext", "name (2).ext", ...
    Rename,
    /// Replace only when the source is strictly newer; the old destination
    /// goes to the Recycle Bin first (journaled).
    OverwriteIfNewer,
}

impl Default for ConflictPolicy {
    fn default() -> Self {
        Self::Rename
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub conflict: ConflictPolicy,
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(default)]
    pub include_system: bool,
    #[serde(default = "default_true")]
    pub protect_system: bool,
    #[serde(default)]
    pub extra_protected: Vec<PathBuf>,
    #[serde(default)]
    pub exclude_globs: Vec<String>,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            conflict: ConflictPolicy::default(),
            include_hidden: false,
            include_system: false,
            protect_system: true,
            extra_protected: Vec::new(),
            exclude_globs: Vec::new(),
        }
    }
}

/// One organizing rule. All present conditions must match (AND).
/// An empty `extensions` list means "no extension condition".
/// `destination` is a folder, relative to the scan root or absolute,
/// and may contain {year} / {month} tokens from the file's modified time.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuleConfig {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub name_glob: Option<String>,
    #[serde(default)]
    pub name_regex: Option<String>,
    #[serde(default)]
    pub min_size: Option<u64>,
    #[serde(default)]
    pub max_size: Option<u64>,
    /// Inclusive YYYY-MM-DD bounds on the file's local modified date.
    #[serde(default)]
    pub modified_after: Option<String>,
    #[serde(default)]
    pub modified_before: Option<String>,
    #[serde(default)]
    pub created_after: Option<String>,
    #[serde(default)]
    pub created_before: Option<String>,
    #[serde(default)]
    pub source_under: Option<PathBuf>,
    #[serde(default)]
    pub destination: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub cleanup: CleanupSettings,
    #[serde(default = "default_rules")]
    pub rules: Vec<RuleConfig>,
    /// Per-extension destination overrides. An empty value disables the
    /// extension (the file is left alone). User rules still win.
    #[serde(default)]
    pub filetypes: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            cleanup: CleanupSettings::default(),
            rules: default_rules(),
            filetypes: BTreeMap::new(),
        }
    }
}

/// Thresholds for cleanup suggestions (phase 2). All sizes in bytes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupSettings {
    /// Files smaller than this are never considered duplicates.
    #[serde(default = "d_duplicates_min_size")]
    pub duplicates_min_size: u64,
    /// "Large file" threshold for cold-file suggestions.
    #[serde(default = "d_large_file_min_size")]
    pub large_file_min_size: u64,
    /// Days without access before a large file is "cold".
    #[serde(default = "d_cold_days")]
    pub cold_days: u64,
    /// Days since modification before a Downloads installer is "old".
    #[serde(default = "d_installer_age_days")]
    pub installer_age_days: u64,
}

fn d_duplicates_min_size() -> u64 {
    4096
}
fn d_large_file_min_size() -> u64 {
    104_857_600
}
fn d_cold_days() -> u64 {
    180
}
fn d_installer_age_days() -> u64 {
    90
}

impl Default for CleanupSettings {
    fn default() -> Self {
        Self {
            duplicates_min_size: d_duplicates_min_size(),
            large_file_min_size: d_large_file_min_size(),
            cold_days: d_cold_days(),
            installer_age_days: d_installer_age_days(),
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Config> {
        let s = std::fs::read_to_string(path).map_err(|e| crate::error::io(path, e))?;
        toml::from_str(&s).map_err(|e| Error::Config(format!("{}: {e}", path.display())))
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|e| Error::Config(e.to_string()))
    }
}

pub fn default_rules() -> Vec<RuleConfig> {
    fn cat(name: &str, exts: &[&str], dest: &str) -> RuleConfig {
        RuleConfig {
            name: name.into(),
            extensions: exts.iter().map(|s| s.to_string()).collect(),
            destination: dest.into(),
            ..Default::default()
        }
    }
    vec![
        cat("Executables", &["exe", "msi"], "Executables"),
        cat(
            "Documents",
            &[
                "pdf", "doc", "docx", "txt", "rtf", "odt", "xls", "xlsx", "ppt", "pptx", "csv",
                "md",
            ],
            "Documents",
        ),
        cat(
            "Images",
            &[
                "jpg", "jpeg", "png", "gif", "bmp", "webp", "svg", "heic", "tif", "tiff", "ico",
            ],
            "Images",
        ),
        cat(
            "Videos",
            &[
                "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg",
            ],
            "Videos",
        ),
        cat(
            "Audio",
            &["mp3", "wav", "flac", "aac", "ogg", "m4a", "wma", "opus"],
            "Audio",
        ),
        cat(
            "Archives",
            &["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "zst"],
            "Archives",
        ),
        cat("ISOs", &["iso", "img"], "ISOs"),
        cat(
            "Code",
            &[
                "rs", "py", "js", "ts", "jsx", "tsx", "json", "toml", "yaml", "yml", "html",
                "css", "c", "cpp", "h", "hpp", "cs", "java", "go", "rb", "php", "sh", "bat",
                "cmd", "ps1", "sql",
            ],
            "Code",
        ),
        cat("Fonts", &["ttf", "otf", "woff", "woff2"], "Fonts"),
    ]
}

/// Portable-first data dir: `data/` next to the exe when writable, else
/// %LOCALAPPDATA%\FolderOrganizer. Resolved once per process: journals, config
/// and watchers must never disagree about where the data lives, even when
/// several commands resolve it concurrently.
pub fn default_data_dir() -> PathBuf {
    static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
    DATA_DIR.get_or_init(resolve_data_dir).clone()
}

fn resolve_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("data");
            if dir_writable(&candidate) {
                return candidate;
            }
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("FolderOrganizer");
    }
    PathBuf::from("FolderOrganizer-data")
}

fn dir_writable(dir: &Path) -> bool {
    // A unique probe keeps two processes starting at once from stepping on
    // each other's probe file (which used to push one caller to AppData).
    static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);
    let probe = dir.join(format!(
        ".write-probe-{}-{}",
        std::process::id(),
        PROBE_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(&probe, b"ok"))
        .and_then(|_| std::fs::remove_file(&probe))
        .is_ok()
}

/// Config next to the exe if present, else inside the data dir.
pub fn locate_config() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside = dir.join("organizer.toml");
            if beside.exists() {
                return beside;
            }
        }
    }
    default_data_dir().join("organizer.toml")
}

pub fn init_config(path: &Path) -> Result<()> {
    if path.exists() {
        return Err(Error::Config(format!(
            "{} already exists; refusing to overwrite",
            path.display()
        )));
    }
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| crate::error::io(p, e))?;
    }
    std::fs::write(path, Config::default().to_toml()?)
        .map_err(|e| crate::error::io(path, e))?;
    Ok(())
}
