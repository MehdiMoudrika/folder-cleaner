//! Wire types for the webview. Everything here is camelCase JSON; nothing in
//! this module touches the filesystem. Conversions are explicit so the UI never
//! sees a core type evolve under it (for example `created_utc`).

use organizer_core::catalog::{Catalog, Category};
use organizer_core::cleanup::{CleanupReport, Confidence, Suggestion, SuggestionKind};
use organizer_core::config::{CleanupSettings, Config, ConflictPolicy, RuleConfig, Settings};
use organizer_core::execute::RunReport;
use organizer_core::plan::{Action, Plan};
use organizer_core::undo::UndoReport;
use organizer_core::watch::{WatchEvent, WatchSettings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

fn iso(ts: SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Utc> = ts.into();
    dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn path_string(p: &std::path::Path) -> String {
    p.display().to_string()
}

// ---------------------------------------------------------------- progress

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub phase: String,
    pub done: u64,
    pub total: u64,
}

// -------------------------------------------------------------------- plan

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ActionDto {
    Move {
        src: String,
        dst: String,
        rule: String,
    },
    Skip {
        src: String,
        reason: String,
    },
    Delete {
        path: String,
        reason: String,
        kind: String,
    },
}

impl ActionDto {
    pub fn from_core(a: &Action) -> Self {
        match a {
            Action::Move { src, dst, rule } => ActionDto::Move {
                src: path_string(src),
                dst: path_string(dst),
                rule: rule.clone(),
            },
            Action::Skip { src, reason } => ActionDto::Skip {
                src: path_string(src),
                reason: reason.clone(),
            },
            Action::Delete { path, reason, kind } => ActionDto::Delete {
                path: path_string(path),
                reason: reason.clone(),
                kind: kind.clone(),
            },
        }
    }

    pub fn into_core(self) -> Action {
        match self {
            ActionDto::Move { src, dst, rule } => Action::Move {
                src: PathBuf::from(src),
                dst: PathBuf::from(dst),
                rule,
            },
            ActionDto::Skip { src, reason } => Action::Skip {
                src: PathBuf::from(src),
                reason,
            },
            ActionDto::Delete { path, reason, kind } => Action::Delete {
                path: PathBuf::from(path),
                reason,
                kind,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDto {
    pub root: String,
    pub created_utc: String,
    pub conflict: ConflictPolicy,
    pub actions: Vec<ActionDto>,
}

impl PlanDto {
    pub fn from_core(p: &Plan) -> Self {
        Self {
            root: path_string(&p.root),
            created_utc: p.created_utc.clone(),
            conflict: p.conflict,
            actions: p.actions.iter().map(ActionDto::from_core).collect(),
        }
    }

    /// Rebuild the core plan. Conflict is re-read from the DTO, so the screen's
    /// selector wins over whatever the scan used.
    pub fn into_core(self) -> Plan {
        Plan {
            root: PathBuf::from(self.root),
            created_utc: self.created_utc,
            conflict: self.conflict,
            actions: self.actions.into_iter().map(ActionDto::into_core).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanPlanDto {
    pub plan: PlanDto,
    pub files: u64,
    pub bytes: u64,
    pub skipped: u64,
    pub errors: u64,
}

// ----------------------------------------------------------------- reports

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathReason {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathPair {
    pub src: String,
    pub dst: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReportDto {
    pub dry_run: bool,
    pub moves: Vec<PathPair>,
    pub skipped: Vec<PathReason>,
    pub errors: Vec<PathReason>,
    pub recycled: Vec<String>,
    pub bytes: u64,
}

impl RunReportDto {
    pub fn from_core(r: &RunReport) -> Self {
        Self {
            dry_run: r.dry_run,
            moves: r
                .moves
                .iter()
                .map(|(src, dst)| PathPair {
                    src: path_string(src),
                    dst: path_string(dst),
                })
                .collect(),
            skipped: r
                .skipped
                .iter()
                .map(|(path, reason)| PathReason {
                    path: path_string(path),
                    reason: reason.clone(),
                })
                .collect(),
            errors: r
                .errors
                .iter()
                .map(|(path, reason)| PathReason {
                    path: path_string(path),
                    reason: reason.clone(),
                })
                .collect(),
            recycled: r.recycled.iter().map(|p| path_string(p)).collect(),
            bytes: r.bytes,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutedDto {
    pub run_id: String,
    pub report: RunReportDto,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionDto {
    pub path: String,
    pub kind: SuggestionKind,
    pub reason: String,
    pub size: u64,
    pub confidence: Confidence,
    pub group: Option<String>,
    pub last_access: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupReportDto {
    pub suggestions: Vec<SuggestionDto>,
    pub potential_savings: u64,
    pub scanned_files: u64,
    pub notes: Vec<String>,
}

impl CleanupReportDto {
    pub fn from_core(r: &CleanupReport) -> Self {
        Self {
            suggestions: r.suggestions.iter().map(suggestion).collect(),
            potential_savings: r.potential_savings,
            scanned_files: r.scanned_files as u64,
            notes: r.notes.clone(),
        }
    }
}

fn suggestion(s: &Suggestion) -> SuggestionDto {
    SuggestionDto {
        path: path_string(&s.path),
        kind: s.kind,
        reason: s.reason.clone(),
        size: s.size,
        confidence: s.confidence,
        group: s.group.clone(),
        last_access: s.last_access.map(iso),
        last_modified: s.last_modified.map(iso),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunInfo {
    pub run_id: String,
    pub started: String,
    pub status: String,
    pub root: String,
    pub origin: Option<String>,
    pub moves: u64,
    pub errors: u64,
    pub recycled: u64,
    pub bytes: u64,
    pub undone: bool,
    /// True when this journal contains at least one unparseable line. History
    /// marks the run as damaged and does not offer Undo.
    pub damaged: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoReportDto {
    pub dry_run: bool,
    pub reversed: Vec<PathPair>,
    pub manual_restore: Vec<String>,
    pub skipped: Vec<PathReason>,
    pub errors: Vec<PathReason>,
}

impl UndoReportDto {
    pub fn from_core(r: &UndoReport) -> Self {
        Self {
            dry_run: r.dry_run,
            reversed: r
                .reversed
                .iter()
                .map(|(from, to)| PathPair {
                    src: path_string(from),
                    dst: path_string(to),
                })
                .collect(),
            manual_restore: r.manual_restore.iter().map(|p| path_string(p)).collect(),
            skipped: r
                .skipped
                .iter()
                .map(|(path, reason)| PathReason {
                    path: path_string(path),
                    reason: reason.clone(),
                })
                .collect(),
            errors: r
                .errors
                .iter()
                .map(|(path, reason)| PathReason {
                    path: path_string(path),
                    reason: reason.clone(),
                })
                .collect(),
        }
    }
}

// ------------------------------------------------------------------ config

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleDto {
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    pub name_glob: Option<String>,
    pub name_regex: Option<String>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub modified_after: Option<String>,
    pub modified_before: Option<String>,
    pub created_after: Option<String>,
    pub created_before: Option<String>,
    pub source_under: Option<String>,
    pub destination: String,
}

impl RuleDto {
    pub fn from_core(r: &RuleConfig) -> Self {
        Self {
            name: r.name.clone(),
            extensions: r.extensions.clone(),
            name_glob: r.name_glob.clone(),
            name_regex: r.name_regex.clone(),
            min_size: r.min_size,
            max_size: r.max_size,
            modified_after: r.modified_after.clone(),
            modified_before: r.modified_before.clone(),
            created_after: r.created_after.clone(),
            created_before: r.created_before.clone(),
            source_under: r.source_under.as_ref().map(|p| path_string(p)),
            destination: r.destination.clone(),
        }
    }

    pub fn into_core(self) -> RuleConfig {
        RuleConfig {
            name: self.name,
            extensions: self.extensions,
            name_glob: self.name_glob,
            name_regex: self.name_regex,
            min_size: self.min_size,
            max_size: self.max_size,
            modified_after: self.modified_after,
            modified_before: self.modified_before,
            created_after: self.created_after,
            created_before: self.created_before,
            source_under: self.source_under.map(PathBuf::from),
            destination: self.destination,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDto {
    pub conflict: ConflictPolicy,
    pub include_hidden: bool,
    pub include_system: bool,
    pub protect_system: bool,
    pub extra_protected: Vec<String>,
    pub exclude_globs: Vec<String>,
}

impl SettingsDto {
    pub fn from_core(s: &Settings) -> Self {
        Self {
            conflict: s.conflict,
            include_hidden: s.include_hidden,
            include_system: s.include_system,
            protect_system: s.protect_system,
            extra_protected: s.extra_protected.iter().map(|p| path_string(p)).collect(),
            exclude_globs: s.exclude_globs.clone(),
        }
    }

    pub fn into_core(self) -> Settings {
        Settings {
            conflict: self.conflict,
            include_hidden: self.include_hidden,
            include_system: self.include_system,
            protect_system: self.protect_system,
            extra_protected: self
                .extra_protected
                .into_iter()
                .map(PathBuf::from)
                .collect(),
            exclude_globs: self.exclude_globs,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupDto {
    pub duplicates_min_size: u64,
    pub large_file_min_size: u64,
    pub cold_days: u64,
    pub installer_age_days: u64,
}

impl CleanupDto {
    pub fn from_core(c: &CleanupSettings) -> Self {
        Self {
            duplicates_min_size: c.duplicates_min_size,
            large_file_min_size: c.large_file_min_size,
            cold_days: c.cold_days,
            installer_age_days: c.installer_age_days,
        }
    }

    pub fn into_core(self) -> CleanupSettings {
        CleanupSettings {
            duplicates_min_size: self.duplicates_min_size,
            large_file_min_size: self.large_file_min_size,
            cold_days: self.cold_days,
            installer_age_days: self.installer_age_days,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDto {
    pub settings: SettingsDto,
    pub cleanup: CleanupDto,
    pub rules: Vec<RuleDto>,
    pub filetypes: BTreeMap<String, String>,
}

impl ConfigDto {
    pub fn from_core(c: &Config) -> Self {
        Self {
            settings: SettingsDto::from_core(&c.settings),
            cleanup: CleanupDto::from_core(&c.cleanup),
            rules: c.rules.iter().map(RuleDto::from_core).collect(),
            filetypes: c.filetypes.clone(),
        }
    }

    pub fn into_core(self) -> Config {
        Config {
            settings: self.settings.into_core(),
            cleanup: self.cleanup.into_core(),
            rules: self.rules.into_iter().map(RuleDto::into_core).collect(),
            filetypes: self.filetypes,
        }
    }
}

// ----------------------------------------------------------------- catalog

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExclusionFolderDto {
    pub name: String,
    pub path: String,
    pub hidden: bool,
    pub system: bool,
    /// `.git`, `Cargo.toml` or `package.json` is present. Badge only.
    pub project: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExclusionParentDto {
    pub parent: String,
    pub folders: Vec<ExclusionFolderDto>,
    /// Active scan/watch roots that are this folder or inside it.
    pub covers_active_roots: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExclusionHealthDto {
    pub total: u64,
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileTypeEntryDto {
    pub extension: String,
    pub label: String,
    pub destination: String,
    /// `catalog` | `user` | `override` | `disabled`
    pub source: String,
    pub category_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogDto {
    pub categories: Vec<Category>,
    pub entries: Vec<FileTypeEntryDto>,
    pub total_extensions: u64,
}

impl CatalogDto {
    /// Resolve every catalog extension against the live config so the screen
    /// shows what will actually happen, not just the shipped defaults.
    pub fn new(catalog: &Catalog, cfg: &Config) -> Self {
        let mut claimed: BTreeMap<String, (String, String)> = BTreeMap::new();
        for rule in &cfg.rules {
            for ext in &rule.extensions {
                let key = ext.trim().trim_start_matches('.').to_ascii_lowercase();
                if !key.is_empty() {
                    claimed
                        .entry(key)
                        .or_insert_with(|| (rule.destination.clone(), rule.name.clone()));
                }
            }
        }

        // The engine trims, drops a leading dot and lowercases override keys;
        // mirror that here so "SRT" / ".SRT" do not disagree with the label.
        let mut overrides: BTreeMap<String, String> = BTreeMap::new();
        for (ext, dest) in &cfg.filetypes {
            let key = ext.trim().trim_start_matches('.').to_ascii_lowercase();
            if !key.is_empty() {
                overrides.insert(key, dest.clone());
            }
        }

        let mut entries = Vec::new();
        for category in &catalog.categories {
            for ext in &category.extensions {
                let (source, destination) = if let Some((dest, _)) = claimed.get(ext) {
                    ("user".to_string(), dest.clone())
                } else if let Some(dest) = overrides.get(ext) {
                    if dest.trim().is_empty() {
                        ("disabled".to_string(), String::new())
                    } else {
                        ("override".to_string(), dest.clone())
                    }
                } else {
                    ("catalog".to_string(), category.destination.clone())
                };
                entries.push(FileTypeEntryDto {
                    extension: ext.clone(),
                    label: category.label.clone(),
                    destination,
                    source,
                    category_id: Some(category.id.clone()),
                });
            }
        }

        let total = entries.len() as u64;
        Self {
            categories: catalog.categories.clone(),
            entries,
            total_extensions: total,
        }
    }
}

// ------------------------------------------------------------------- watch

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchSettingsDto {
    pub enabled: bool,
    #[serde(default)]
    pub folders: Vec<String>,
    pub debounce_secs: u64,
}

impl WatchSettingsDto {
    pub fn into_core(self) -> WatchSettings {
        WatchSettings {
            enabled: self.enabled,
            folders: self.folders.into_iter().map(PathBuf::from).collect(),
            debounce_secs: self.debounce_secs.clamp(1, 3600),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchStatusDto {
    pub enabled: bool,
    pub folders: Vec<String>,
    pub debounce_secs: u64,
    /// Folders with a live watcher thread.
    pub active: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WatchEventDto {
    Started {
        at: String,
        root: String,
    },
    Organized {
        at: String,
        root: String,
        run_id: String,
        moves: u64,
    },
    Error {
        at: String,
        message: String,
    },
    Stopped {
        at: String,
        root: String,
    },
}

impl WatchEventDto {
    pub fn from_core(e: &WatchEvent) -> Self {
        let at = iso(SystemTime::now());
        match e {
            WatchEvent::Started(root) => WatchEventDto::Started {
                at,
                root: path_string(root),
            },
            WatchEvent::Organized {
                root,
                run_id,
                moves,
            } => WatchEventDto::Organized {
                at,
                root: path_string(root),
                run_id: run_id.clone(),
                moves: *moves as u64,
            },
            WatchEvent::Error(message) => WatchEventDto::Error {
                at,
                message: message.clone(),
            },
            WatchEvent::Stopped(root) => WatchEventDto::Stopped {
                at,
                root: path_string(root),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvInfo {
    pub machine: String,
    pub user: String,
    pub data_dir: String,
    pub config_path: String,
}

/// Journal file signature used by the analytics cache: path, mtime, len.
pub type JournalStamp = (PathBuf, SystemTime, u64);

pub fn stamp_of(path: &PathBuf) -> Option<JournalStamp> {
    let md = std::fs::metadata(path).ok()?;
    Some((path.clone(), md.modified().ok()?, md.len()))
}
