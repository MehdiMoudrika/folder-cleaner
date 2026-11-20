//! Tauri command layer: the only place that resolves paths, loads config and
//! touches the filesystem on behalf of the webview. Every long job runs on the
//! blocking pool and reports through `ipc::Channel<Progress>`.

use crate::dto::{
    stamp_of, CatalogDto, CleanupReportDto, ConfigDto, EnvInfo, ExecutedDto, ExclusionFolderDto,
    ExclusionHealthDto, ExclusionParentDto, JournalStamp, PlanDto, Progress, RuleDto, RunInfo,
    RunReportDto, ScanPlanDto, UndoReportDto, WatchEventDto, WatchSettingsDto, WatchStatusDto,
};
use crate::state::{AppState, CachedAnalytics};
use organizer_core::analytics::{self, Analytics};
use organizer_core::catalog::Catalog;
use organizer_core::cleanup;
use organizer_core::config::{self, Config};
use organizer_core::execute::{self, WindowsBin};
use organizer_core::journal::{self, Journal, OpRecord};
use organizer_core::safety::{self, SafetyPolicy};
use organizer_core::watch::{self, WatchEvent, WatchSettings};
use organizer_core::{plan, rules, scan, undo};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};

fn to_err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Missing config is the documented default; a read or parse failure is not.
/// Falling back to defaults would silently drop exclusions and other safety
/// settings, so callers must surface the error instead.
fn load_config_at(path: &Path) -> Result<Config, String> {
    match Config::load(path) {
        Ok(config) => Ok(config),
        Err(organizer_core::Error::Io { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            Ok(Config::default())
        }
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn load_config() -> Result<Config, String> {
    load_config_at(&config_path())
}

fn data_dir() -> PathBuf {
    config::default_data_dir()
}

fn config_path() -> PathBuf {
    config::locate_config()
}

fn emit_progress(channel: &Channel<Progress>, phase: &str, done: u64, total: u64) {
    let _ = channel.send(Progress {
        phase: phase.into(),
        done,
        total,
    });
}

/// Progress callback throttled to at most one message per 100ms, plus the
/// final tick so a bar always lands on 100%.
struct Throttled<'a> {
    channel: &'a Channel<Progress>,
    phase: &'static str,
    last: Instant,
}

impl<'a> Throttled<'a> {
    fn new(channel: &'a Channel<Progress>, phase: &'static str) -> Self {
        Self {
            channel,
            phase,
            last: Instant::now() - Duration::from_secs(5),
        }
    }

    fn tick(&mut self, done: usize, total: usize) {
        let now = Instant::now();
        if done >= total || now.duration_since(self.last) >= Duration::from_millis(100) {
            self.last = now;
            emit_progress(self.channel, self.phase, done as u64, total as u64);
        }
    }
}

// ------------------------------------------------------------------ catalog

#[tauri::command]
pub async fn catalog() -> Result<CatalogDto, String> {
    Ok(CatalogDto::new(Catalog::builtin(), &load_config()?))
}

// ---------------------------------------------------------------- analytics

fn journal_signature(runs: &Path) -> Vec<JournalStamp> {
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(runs) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("jsonl"))
            .collect(),
        Err(_) => Vec::new(),
    };
    paths.sort();
    paths.iter().filter_map(stamp_of).collect()
}

/// Real numbers from the run journals, cached until a journal changes.
#[tauri::command]
pub async fn analytics(state: State<'_, AppState>, days: u32) -> Result<Analytics, String> {
    let days = days.clamp(1, 365);
    let dir = data_dir();
    let signature = journal_signature(&dir.join("runs"));
    // Analytics windows are relative to the current UTC date; include it so a
    // long-running app does not serve yesterday's window past midnight.
    let day = chrono::Utc::now().date_naive().to_string();

    {
        let cache = state.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = cache.get(&(days, day.clone())) {
            if hit.signature == signature {
                return Ok(hit.value.clone());
            }
        }
    }

    let sig_for_cache = signature.clone();
    let value = tauri::async_runtime::spawn_blocking(move || analytics::compute(&dir, days))
        .await
        .map_err(to_err)?
        .map_err(to_err)?;

    {
        let mut cache = state.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.insert(
            (days, day),
            CachedAnalytics {
                signature: sig_for_cache,
                value: value.clone(),
            },
        );
        // Keep the three ranges the dashboard offers, nothing else.
        let today = chrono::Utc::now().date_naive().to_string();
        cache.retain(|(key, when), _| {
            when == &today && (matches!(key, 7 | 30 | 90) || *key == days)
        });
    }
    Ok(value)
}

// ------------------------------------------------------------------- scan

#[tauri::command]
pub async fn scan_plan(
    root: String,
    on_progress: Channel<Progress>,
) -> Result<ScanPlanDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // Scanning has no per-file hook; send an indeterminate start instead
        // of inventing a percentage.
        emit_progress(&on_progress, "scan", 0, 0);

        let cfg = load_config()?;
        let policy = SafetyPolicy::from_settings(&cfg.settings);
        let compiled = rules::compile(&cfg, &policy).map_err(to_err)?;
        let root = organizer_core::safety::canonical_lossy(Path::new(&root));
        if !root.is_dir() {
            return Err(format!("{} is not an existing folder", root.display()));
        }
        let scanned = scan::scan(
            &root,
            &policy,
            &cfg.settings.exclude_globs,
            &[data_dir(), config_path()],
        )
        .map_err(to_err)?;
        let built = plan::build(&root, &scanned, &compiled, cfg.settings.conflict);
        let bytes = scanned.files.iter().map(|f| f.size).sum();
        let files = scanned.files.len() as u64;
        emit_progress(&on_progress, "done", 1, 1);
        Ok(ScanPlanDto {
            plan: PlanDto::from_core(&built),
            files,
            bytes,
            skipped: scanned.skipped.len() as u64,
            errors: scanned.errors.len() as u64,
        })
    })
    .await
    .map_err(to_err)?
}

// ---------------------------------------------------------------- plan guard

/// Preview and execute are a trust boundary: the webview sends a plan back, so
/// never trust its paths. Sources and cleanup targets must stay inside the
/// scan root, and every move destination must be exactly what the current
/// rules render for that file (which still allows configured absolute
/// destinations). Metadata failures are left to execute, which reports the
/// file as skipped.
fn validate_plan(
    core: &organizer_core::plan::Plan,
    cfg: &Config,
    policy: &SafetyPolicy,
) -> Result<(), String> {
    let compiled = rules::compile(cfg, policy).map_err(to_err)?;
    let root = organizer_core::safety::canonical_lossy(&core.root);
    if !root.is_dir() {
        return Err(format!("{} is not an existing folder", root.display()));
    }
    for action in &core.actions {
        match action {
            organizer_core::plan::Action::Move { src, dst, .. } => {
                let src_c = organizer_core::safety::canonical_lossy(src);
                if !src_c.starts_with(&root) {
                    return Err(format!("{} is outside the scan folder", src.display()));
                }
                let Ok(md) = std::fs::symlink_metadata(&src_c) else {
                    continue;
                };
                if !md.is_file() {
                    continue;
                }
                let file = organizer_core::scan::ScannedFile {
                    path: src_c.clone(),
                    size: md.len(),
                    modified: md.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH),
                    created: md.created().ok(),
                    accessed: md.accessed().ok(),
                    attrs: 0,
                };
                let Some(rule) = compiled.first_match(&file) else {
                    return Err(format!(
                        "no current rule matches {}; rescan before executing",
                        src.display()
                    ));
                };
                let folder = rules::render_destination(&rule.destination, &file, &root);
                let expected = file
                    .path
                    .file_name()
                    .map(|name| folder.join(name))
                    .unwrap_or_default();
                if organizer_core::safety::canonical_lossy(dst)
                    != organizer_core::safety::canonical_lossy(&expected)
                {
                    return Err(format!(
                        "destination for {} does not match the current rules; rescan before executing",
                        src.display()
                    ));
                }
            }
            organizer_core::plan::Action::Delete { path, .. } => {
                let path_c = organizer_core::safety::canonical_lossy(path);
                if !path_c.starts_with(&root) {
                    return Err(format!("{} is outside the scan folder", path.display()));
                }
                if path_c == root {
                    return Err("refusing to delete the scan folder itself".into());
                }
            }
            organizer_core::plan::Action::Skip { .. } => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- preview

#[tauri::command]
pub async fn preview(plan: PlanDto) -> Result<RunReportDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = load_config()?;
        let policy = SafetyPolicy::from_settings(&cfg.settings);
        let core = plan.into_core();
        validate_plan(&core, &cfg, &policy)?;
        let mut journal = Journal::memory("preview");
        execute::execute(&core, &policy, &WindowsBin, &mut journal, true)
            .map(|report| RunReportDto::from_core(&report))
            .map_err(to_err)
    })
    .await
    .map_err(to_err)?
}

// ---------------------------------------------------------------- execute

#[tauri::command]
pub async fn execute(
    app: AppHandle,
    state: State<'_, AppState>,
    plan: PlanDto,
    on_progress: Channel<Progress>,
) -> Result<ExecutedDto, String> {
    let op_lock = state.op_lock.clone();
    let core = plan.into_core();
    if core.actions.is_empty() {
        return Err("Nothing selected: tick at least one action.".into());
    }

    let result = tauri::async_runtime::spawn_blocking(move || {
        let _guard = op_lock.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = load_config()?;
        let policy = SafetyPolicy::from_settings(&cfg.settings);
        validate_plan(&core, &cfg, &policy)?;
        let dir = data_dir();
        let runs = dir.join("runs");
        let run_id = journal::new_run_id(&runs);
        let mut journal =
            Journal::create_tagged(&runs, &run_id, &core.root, Some("manual")).map_err(to_err)?;
        let mut throttle = Throttled::new(&on_progress, "execute");
        let report = execute::execute_with_progress(
            &core,
            &policy,
            &WindowsBin,
            &mut journal,
            false,
            &mut |done, total| throttle.tick(done, total),
        )
        .map_err(to_err)?;
        Ok(ExecutedDto {
            run_id,
            report: RunReportDto::from_core(&report),
        })
    })
    .await
    .map_err(to_err)?;

    app.state::<AppState>().clear_cache();
    let _ = app.emit("op://done", "execute");
    result
}

// ----------------------------------------------------------------- suggest

#[tauri::command]
pub async fn suggest(
    root: String,
    on_progress: Channel<Progress>,
) -> Result<CleanupReportDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        emit_progress(&on_progress, "scan", 0, 0);
        let cfg = load_config()?;
        let policy = SafetyPolicy::from_settings(&cfg.settings);
        let root = organizer_core::safety::canonical_lossy(Path::new(&root));
        if !root.is_dir() {
            return Err(format!("{} is not an existing folder", root.display()));
        }
        let exclude = vec![data_dir(), config_path()];
        let scanned =
            scan::scan(&root, &policy, &cfg.settings.exclude_globs, &exclude).map_err(to_err)?;
        emit_progress(&on_progress, "analyze", 0, 0);
        let report = cleanup::suggest(
            &root,
            &policy,
            &cfg.cleanup,
            &scanned,
            &cfg.settings.exclude_globs,
            &exclude,
        )
        .map_err(to_err)?;
        emit_progress(&on_progress, "done", 1, 1);
        Ok(CleanupReportDto::from_core(&report))
    })
    .await
    .map_err(to_err)?
}

// ----------------------------------------------------------------- history

/// Tolerant journal read: one corrupt line must never hide a whole run.
/// Returns whether any non-empty line failed to parse so History can surface a
/// damaged journal instead of offering an undo it cannot perform.
fn read_tolerant(path: &Path) -> (Vec<OpRecord>, bool) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (Vec::new(), true);
    };
    let mut records = Vec::new();
    let mut damaged = false;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        match serde_json::from_str::<OpRecord>(line) {
            Ok(record) => records.push(record),
            Err(_) => damaged = true,
        }
    }
    (records, damaged)
}

fn reject_damaged(path: &Path) -> Result<(), String> {
    let (_, damaged) = read_tolerant(path);
    if damaged {
        return Err(
            "This journal has unreadable lines, so the run cannot be undone safely.".into(),
        );
    }
    Ok(())
}

fn run_info(run_id: String, records: &[OpRecord], damaged: bool) -> Option<RunInfo> {
    let start = records.iter().find(|r| r.op == "run_start")?;
    let undone_sources: HashSet<&PathBuf> = records
        .iter()
        .filter(|r| r.op == "undo_move" && r.status == "done")
        .filter_map(|r| r.dst.as_ref())
        .collect();
    let undone = records.iter().any(|r| r.op == "undo_end");
    let done_moves: Vec<&OpRecord> = records
        .iter()
        .filter(|r| r.op == "move" && r.status == "done")
        .collect();
    let effective = done_moves
        .iter()
        .filter(|r| r.src.as_ref().is_none_or(|s| !undone_sources.contains(s)))
        .count() as u64;
    let bytes = done_moves
        .iter()
        .filter(|r| r.src.as_ref().is_none_or(|s| !undone_sources.contains(s)))
        .filter_map(|r| r.size)
        .sum();
    let end = records.iter().rev().find(|r| r.op == "run_end");
    let status = if undone {
        "undone".to_string()
    } else {
        end.map(|r| r.status.clone())
            .unwrap_or_else(|| "incomplete".into())
    };
    Some(RunInfo {
        run_id,
        started: start.ts.clone(),
        status,
        root: start
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .or_else(|| start.detail.clone())
            .unwrap_or_default(),
        origin: start.origin.clone(),
        moves: effective,
        errors: records.iter().filter(|r| r.status == "error").count() as u64,
        recycled: records
            .iter()
            .filter(|r| r.op == "recycle" && r.status == "done")
            .count() as u64,
        bytes,
        undone,
        damaged,
    })
}

#[tauri::command]
pub async fn history() -> Result<Vec<RunInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let runs = data_dir().join("runs");
        let mut paths: Vec<PathBuf> = match std::fs::read_dir(&runs) {
            Ok(entries) => entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("jsonl"))
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("read {}: {e}", runs.display())),
        };
        paths.sort();
        let mut out: Vec<RunInfo> = paths
            .iter()
            .filter_map(|p| {
                let run_id = p.file_stem()?.to_str()?.to_string();
                let (records, damaged) = read_tolerant(p);
                run_info(run_id, &records, damaged)
            })
            .collect();
        // Newest first; run ids are timestamp-sortable.
        out.sort_by(|a, b| {
            b.started
                .cmp(&a.started)
                .then_with(|| b.run_id.cmp(&a.run_id))
        });
        Ok(out)
    })
    .await
    .map_err(to_err)?
}

// -------------------------------------------------------------------- undo

fn journal_path(run_id: &str) -> Result<PathBuf, String> {
    if !valid_run_id(run_id) {
        return Err("Invalid run id.".into());
    }
    let path = data_dir().join("runs").join(format!("{run_id}.jsonl"));
    if !path.is_file() {
        return Err(format!("No journal for run '{run_id}'."));
    }
    Ok(path)
}

/// Run ids are generated as `YYYYMMDD-HHMMSS` with an optional `-N` suffix.
/// Validate the exact shape so a webview cannot address files outside
/// `data/runs` with drive-relative or traversal components.
fn valid_run_id(id: &str) -> bool {
    let mut parts = id.split('-');
    let (Some(date), Some(time)) = (parts.next(), parts.next()) else {
        return false;
    };
    let suffix = parts.next();
    if parts.next().is_some() {
        return false;
    }
    let digits = |value: &str, len: usize| {
        value.len() == len && value.chars().all(|c| c.is_ascii_digit())
    };
    if !digits(date, 8) || !digits(time, 6) {
        return false;
    }
    match suffix {
        None => true,
        Some(extra) => !extra.is_empty() && extra.chars().all(|c| c.is_ascii_digit()),
    }
}

#[tauri::command]
pub async fn undo_preview(run_id: String) -> Result<UndoReportDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = journal_path(&run_id)?;
        reject_damaged(&path)?;
        let cfg = load_config()?;
        let policy = SafetyPolicy::from_settings(&cfg.settings);
        undo::undo(&path, &policy, true)
            .map(|r| UndoReportDto::from_core(&r))
            .map_err(to_err)
    })
    .await
    .map_err(to_err)?
}

#[tauri::command]
pub async fn undo_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    run_id: String,
    on_progress: Channel<Progress>,
) -> Result<UndoReportDto, String> {
    let op_lock = state.op_lock.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let path = journal_path(&run_id)?;
        let _guard = op_lock.lock().unwrap_or_else(|e| e.into_inner());
        reject_damaged(&path)?;
        let cfg = load_config()?;
        let policy = SafetyPolicy::from_settings(&cfg.settings);
        emit_progress(&on_progress, "undo", 0, 0);
        let report = undo::undo(&path, &policy, false).map_err(to_err)?;
        emit_progress(&on_progress, "done", 1, 1);
        Ok(UndoReportDto::from_core(&report))
    })
    .await
    .map_err(to_err)?;

    app.state::<AppState>().clear_cache();
    let _ = app.emit("op://done", "undo");
    result
}

// ------------------------------------------------------------------ config

fn write_config(cfg: &Config) -> Result<(), String> {
    static WRITE_SEQ: AtomicU64 = AtomicU64::new(0);
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    // Compile first: an invalid regex or protected destination must never be
    // written to disk.
    rules::compile(cfg, &policy).map_err(to_err)?;
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(to_err)?;
    }
    // Atomic replacement: a crash or a concurrent reader must never see a
    // half-written config. The temp file lives beside the target so rename is
    // same-volume.
    let body = cfg.to_toml().map_err(to_err)?;
    let tmp = path.with_extension(format!(
        "toml.tmp-{}-{}",
        std::process::id(),
        WRITE_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&tmp, body).map_err(to_err)?;
    if let Err(error) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(to_err(error));
    }
    Ok(())
}

#[tauri::command]
pub async fn config_load() -> Result<ConfigDto, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let config = load_config()?;
        Ok(ConfigDto::from_core(&config))
    })
    .await
    .map_err(to_err)?
}

#[tauri::command]
pub async fn config_save(state: State<'_, AppState>, config: ConfigDto) -> Result<(), String> {
    let op_lock = state.op_lock.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = op_lock.lock().unwrap_or_else(|e| e.into_inner());
        // Do not overwrite a config that cannot be parsed: the user must fix
        // it (or delete it) instead of losing the current contents.
        load_config()?;
        write_config(&config.into_core())
    })
    .await
    .map_err(to_err)?
}

#[tauri::command]
pub async fn rules_save(state: State<'_, AppState>, rules: Vec<RuleDto>) -> Result<(), String> {
    let op_lock = state.op_lock.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = op_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = load_config()?;
        cfg.rules = rules.into_iter().map(RuleDto::into_core).collect();
        write_config(&cfg)
    })
    .await
    .map_err(to_err)?
}

// ------------------------------------------------------------------- watch

pub fn load_watch_settings() -> Result<WatchSettings, String> {
    let path = data_dir().join("watch.toml");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(WatchSettings::default())
        }
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn persist_watch(settings: &WatchSettings) -> Result<(), String> {
    static WRITE_SEQ: AtomicU64 = AtomicU64::new(0);
    let path = data_dir().join("watch.toml");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(to_err)?;
    }
    let body = toml::to_string_pretty(settings).map_err(to_err)?;
    let tmp = path.with_extension(format!(
        "toml.tmp-{}-{}",
        std::process::id(),
        WRITE_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&tmp, body).map_err(to_err)?;
    if let Err(error) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(to_err(error));
    }
    Ok(())
}

fn status_of(state: &AppState) -> WatchStatusDto {
    let watch = state.watch();
    WatchStatusDto {
        enabled: watch.settings.enabled,
        folders: watch
            .settings
            .folders
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        debounce_secs: watch.settings.debounce_secs,
        active: watch.active(),
    }
}

#[tauri::command]
pub async fn watch_status(state: State<'_, AppState>) -> Result<WatchStatusDto, String> {
    Ok(status_of(&state))
}

/// Replace every running watcher with the requested settings. Guards the whole
/// organize pass with the same lock manual commands take.
pub fn apply_watch(app: &AppHandle, settings: WatchSettings) -> Result<WatchStatusDto, String> {
    if settings.enabled {
        if settings.folders.is_empty() {
            return Err("Add at least one folder before enabling watch mode.".into());
        }
        for folder in &settings.folders {
            if !folder.is_dir() {
                return Err(format!("{} is not an existing folder", folder.display()));
            }
        }
    }

    let state = app.state::<AppState>();

    // Load the config before touching the running watchers: a broken config
    // must not silently restart them with defaults, and must not leave the
    // persisted setting claiming a mode that could not start.
    let cfg = if settings.enabled {
        match load_config() {
            Ok(cfg) => Some(cfg),
            Err(error) => {
                {
                    let mut watch = state.watch();
                    watch.settings.enabled = false;
                }
                let mut disabled = settings.clone();
                disabled.enabled = false;
                let _ = persist_watch(&disabled);
                let _ = app.emit("watch://status", status_of(&state));
                return Err(error);
            }
        }
    } else {
        None
    };

    {
        let mut watch = state.watch();
        watch.stop_all();
        watch.settings = settings.clone();
    }
    persist_watch(&settings)?;
    let _ = app.emit("watch://status", status_of(&state));

    let Some(cfg) = cfg else {
        return Ok(status_of(&state));
    };

    let dir = data_dir();
    let op_lock = state.op_lock.clone();
    let (tx, rx) = mpsc::channel::<WatchEvent>();
    let mut handles = Vec::new();
    let mut first_error: Option<String> = None;
    for folder in &settings.folders {
        match watch::spawn_guarded(
            folder.clone(),
            cfg.clone(),
            dir.clone(),
            Some(config_path()),
            Duration::from_secs(settings.debounce_secs.clamp(1, 3600)),
            tx.clone(),
            op_lock.clone(),
        ) {
            Ok(handle) => handles.push((folder.clone(), handle)),
            Err(e) => {
                if first_error.is_none() {
                    first_error = Some(format!("{}: {e}", folder.display()));
                }
            }
        }
    }
    drop(tx);
    let active = handles.len();
    state.watch().handles = handles;

    // One forwarder per apply: it ends when every watcher sender is dropped.
    let app_events = app.clone();
    std::thread::spawn(move || {
        for event in rx {
            let _ = app_events.emit("watch://event", WatchEventDto::from_core(&event));
            if matches!(event, WatchEvent::Organized { .. }) {
                app_events.state::<AppState>().clear_cache();
                let _ = app_events.emit("op://done", "watch");
            }
        }
    });

    if active == 0 {
        // No watcher started: do not leave the mode looking enabled.
        {
            let mut watch = state.watch();
            watch.settings.enabled = false;
        }
        let mut disabled = settings;
        disabled.enabled = false;
        let _ = persist_watch(&disabled);
        return Err(first_error.unwrap_or_else(|| "No watchers could be started.".into()));
    }
    Ok(status_of(&state))
}

#[tauri::command]
pub async fn watch_apply(
    app: AppHandle,
    settings: WatchSettingsDto,
) -> Result<WatchStatusDto, String> {
    let settings = settings.into_core();
    tauri::async_runtime::spawn_blocking(move || apply_watch(&app, settings))
        .await
        .map_err(to_err)?
}

#[tauri::command]
pub async fn watch_stop(app: AppHandle) -> Result<WatchStatusDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut settings = state.watch().settings.clone();
        {
            let mut watch = state.watch();
            watch.stop_all();
            watch.settings.enabled = false;
        }
        settings.enabled = false;
        persist_watch(&settings)?;
        let status = status_of(&state);
        let _ = app.emit("watch://status", status.clone());
        Ok(status)
    })
    .await
    .map_err(to_err)?
}

/// Stop every watcher and persist `enabled = false`. Used by the tray.
pub fn stop_watching_from_tray(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let mut settings = state.watch().settings.clone();
    {
        let mut watch = state.watch();
        watch.stop_all();
        watch.settings.enabled = false;
    }
    settings.enabled = false;
    persist_watch(&settings)?;
    let _ = app.emit("watch://status", status_of(&state));
    Ok(())
}

// ------------------------------------------------------------------ system

#[tauri::command]
pub async fn env_info() -> EnvInfo {
    EnvInfo {
        machine: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".into()),
        user: std::env::var("USERNAME").unwrap_or_else(|_| "Local user".into()),
        data_dir: data_dir().display().to_string(),
        config_path: config_path().display().to_string(),
    }
}

/// Reveal the data folder or open the config in the default editor. Only these
/// two targets exist, so the webview cannot ask for an arbitrary path.
#[tauri::command]
pub async fn open_path(which: String) -> Result<(), String> {
    let target = match which.as_str() {
        "data" => {
            let dir = data_dir();
            std::fs::create_dir_all(&dir).map_err(to_err)?;
            dir
        }
        "config" => {
            let path = config_path();
            if !path.exists() {
                organizer_core::config::init_config(&path).map_err(to_err)?;
            }
            path
        }
        other => return Err(format!("unknown target '{other}'")),
    };
    std::process::Command::new("explorer")
        .arg(&target)
        .spawn()
        .map(|_| ())
        .map_err(to_err)
}

/// Quit from the avatar menu: stop watchers, then exit. Unlike closing the
/// window while a watcher runs, this always ends the process.
#[tauri::command]
pub async fn quit(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(state) = app.try_state::<AppState>() {
            state.watch().stop_all();
        }
        app.exit(0);
    })
    .await
    .map_err(to_err)
}

// ------------------------------------------------------------- exclusions

#[cfg(windows)]
fn folder_flags(md: &std::fs::Metadata) -> (bool, bool) {
    use std::os::windows::fs::MetadataExt;
    let attrs = md.file_attributes();
    (
        attrs & organizer_core::safety::FILE_ATTRIBUTE_HIDDEN != 0,
        attrs & organizer_core::safety::FILE_ATTRIBUTE_SYSTEM != 0,
    )
}

#[cfg(not(windows))]
fn folder_flags(_md: &std::fs::Metadata) -> (bool, bool) {
    (false, false)
}

/// Immediate child directories of `parent`, sorted by display name. Hidden and
/// system folders are included with flags so the checklist can filter them.
/// Nothing is descended, so junctions are listed but never followed here.
fn list_immediate_subfolders(parent: &Path) -> Result<Vec<ExclusionFolderDto>, String> {
    let entries = std::fs::read_dir(safety::long_path(parent))
        .map_err(|e| format!("{}: {e}", parent.display()))?;
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(md) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !md.is_dir() {
            continue;
        }
        let (hidden, system) = folder_flags(&md);
        let project = path.join(".git").exists()
            || path.join("Cargo.toml").exists()
            || path.join("package.json").exists();
        out.push(ExclusionFolderDto {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: path.display().to_string(),
            hidden,
            system,
            project,
        });
    }
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(out)
}

/// Active roots that the chosen parent would cover (equal or ancestor).
fn covered_active_roots(parent: &Path, roots: &[String]) -> Vec<String> {
    let parent = safety::canonical_lossy(parent);
    let mut out: Vec<String> = Vec::new();
    for root in roots {
        if root.trim().is_empty() {
            continue;
        }
        let root = safety::canonical_lossy(Path::new(root));
        if safety::path_starts_with(&root, &parent) {
            let text = root.display().to_string();
            if !out.iter().any(|x| safety::path_eq(Path::new(x), &root)) {
                out.push(text);
            }
        }
    }
    out
}

/// Open the native picker and return that folder plus its child list. The
/// webview supplies no path, so it cannot enumerate arbitrary locations.
#[tauri::command]
pub async fn pick_exclusion_parent(
    window: tauri::Window,
    active_roots: Vec<String>,
) -> Result<Option<ExclusionParentDto>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("Choose a folder whose subfolders you want to exclude")
            .set_parent(&window)
            .pick_folder()
        else {
            return Ok(None);
        };
        let parent = safety::canonical_lossy(&folder);
        let folders = list_immediate_subfolders(&parent)?;
        let covers = covered_active_roots(&parent, &active_roots);
        Ok(Some(ExclusionParentDto {
            parent: parent.display().to_string(),
            folders,
            covers_active_roots: covers,
        }))
    })
    .await
    .map_err(to_err)?
}

fn missing_exclusions(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .filter(|path| std::fs::metadata(safety::long_path(path)).is_err())
        .map(|path| path.display().to_string())
        .collect()
}

/// Whether each saved exclusion path still exists. Missing paths remain in the
/// TOML but cannot protect anything until the folder is recreated or removed.
#[tauri::command]
pub async fn exclusion_health() -> Result<ExclusionHealthDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = load_config()?;
        Ok(ExclusionHealthDto {
            total: cfg.settings.extra_protected.len() as u64,
            missing: missing_exclusions(&cfg.settings.extra_protected),
        })
    })
    .await
    .map_err(to_err)?
}

// ------------------------------------------------------------------ dialog
/// Folder picker owned by the Tauri window, so it can never open behind it.
#[tauri::command]
pub async fn pick_folder(window: tauri::Window) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title("Choose a folder")
            .set_parent(&window)
            .pick_folder()
            .map(|p| p.display().to_string())
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_defaults_and_corrupt_config_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("organizer.toml");
        let default = load_config_at(&path).expect("a missing config uses defaults");
        assert!(!default.rules.is_empty());
        std::fs::write(&path, "this is not = valid toml").unwrap();
        assert!(
            load_config_at(&path).is_err(),
            "corrupt config must not fall back silently"
        );
    }

    #[test]
    fn run_ids_are_strictly_shaped() {
        assert!(valid_run_id("20261120-111500"));
        assert!(valid_run_id("20261120-111500-2"));
        assert!(!valid_run_id("C:foo"));
        assert!(!valid_run_id("2026-11-20"));
        assert!(!valid_run_id("20261120-111500-"));
        assert!(!valid_run_id("../20261120-111500"));
        assert!(!valid_run_id("20261120-111500-abc"));
    }

    #[test]
    fn subfolder_listing_sorts_and_filters() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("beta")).unwrap();
        std::fs::create_dir_all(root.join("Alpha").join("nested")).unwrap();
        std::fs::write(root.join("file.txt"), "x").unwrap();
        std::fs::write(root.join("Alpha").join("package.json"), "{}").unwrap();
        let folders = list_immediate_subfolders(root).unwrap();
        let names: Vec<&str> = folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "beta"]);
        assert!(folders[0].project);
        assert!(!folders[1].project);
        assert!(folders.iter().all(|f| !f.name.contains("nested")));
    }

    #[cfg(windows)]
    #[test]
    fn subfolder_listing_reports_hidden_flag() {
        let dir = tempfile::tempdir().unwrap();
        let hidden = dir.path().join("secret");
        std::fs::create_dir(&hidden).unwrap();
        let status = std::process::Command::new("cmd")
            .args(["/C", "attrib", "+h", hidden.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(status.success());
        let folders = list_immediate_subfolders(dir.path()).unwrap();
        assert_eq!(folders.len(), 1);
        assert!(folders[0].hidden);
    }

    #[test]
    fn active_root_warning_covers_children_only() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("Projects");
        let child = parent.join("alpha");
        std::fs::create_dir_all(&child).unwrap();
        let outside = dir.path().join("Other");
        std::fs::create_dir_all(&outside).unwrap();
        let roots = vec![
            child.display().to_string(),
            outside.display().to_string(),
        ];
        let covers = covered_active_roots(&parent, &roots);
        assert_eq!(covers.len(), 1);
        assert!(covers[0].ends_with("alpha"));
    }

    #[test]
    fn missing_exclusions_accept_files_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("protected.txt");
        std::fs::write(&file, "x").unwrap();
        let folder = dir.path().join("project");
        std::fs::create_dir(&folder).unwrap();
        let missing = dir.path().join("gone");
        let paths = vec![file, folder, missing.clone()];
        let found = missing_exclusions(&paths);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0], missing.display().to_string());
    }

    #[test]
    fn plan_guard_rejects_paths_the_rules_did_not_produce() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), "a").unwrap();
        let cfg = Config::default();
        let policy = SafetyPolicy::from_settings(&cfg.settings);

        let escape_root = organizer_core::plan::Plan {
            root: root.clone(),
            created_utc: "test".into(),
            conflict: organizer_core::config::ConflictPolicy::Rename,
            actions: vec![organizer_core::plan::Action::Move {
                src: std::env::temp_dir().join("outside.txt"),
                dst: root.join("Code").join("outside.txt"),
                rule: "Code".into(),
            }],
        };
        assert!(validate_plan(&escape_root, &cfg, &policy).is_err());

        let wrong_destination = organizer_core::plan::Plan {
            root: root.clone(),
            created_utc: "test".into(),
            conflict: organizer_core::config::ConflictPolicy::Rename,
            actions: vec![organizer_core::plan::Action::Move {
                src: root.join("a.txt"),
                dst: root.join("Elsewhere").join("a.txt"),
                rule: "Code".into(),
            }],
        };
        assert!(validate_plan(&wrong_destination, &cfg, &policy).is_err());
    }
}
