//! Tauri command layer: the only place that resolves paths, loads config and
//! touches the filesystem on behalf of the webview. Every long job runs on the
//! blocking pool and reports through `ipc::Channel<Progress>`.

use crate::dto::{
    stamp_of, CatalogDto, CleanupReportDto, ConfigDto, EnvInfo, ExecutedDto, JournalStamp, PlanDto,
    Progress, RuleDto, RunInfo, RunReportDto, ScanPlanDto, UndoReportDto, WatchEventDto,
    WatchSettingsDto, WatchStatusDto,
};
use crate::state::{AppState, CachedAnalytics};
use organizer_core::analytics::{self, Analytics};
use organizer_core::catalog::Catalog;
use organizer_core::cleanup;
use organizer_core::config::{self, Config};
use organizer_core::execute::{self, WindowsBin};
use organizer_core::journal::{self, Journal, OpRecord};
use organizer_core::safety::SafetyPolicy;
use organizer_core::watch::{self, WatchEvent, WatchSettings};
use organizer_core::{plan, rules, scan, undo};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};

fn to_err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn load_config() -> Config {
    Config::load(&config::locate_config()).unwrap_or_default()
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
pub async fn catalog() -> CatalogDto {
    CatalogDto::new(Catalog::builtin(), &load_config())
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

    {
        let cache = state.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = cache.get(&days) {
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
            days,
            CachedAnalytics {
                signature: sig_for_cache,
                value: value.clone(),
            },
        );
        // Keep the three ranges the dashboard offers, nothing else.
        cache.retain(|key, _| matches!(key, 7 | 30 | 90) || *key == days);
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

        let cfg = load_config();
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

// ---------------------------------------------------------------- preview

#[tauri::command]
pub async fn preview(plan: PlanDto) -> Result<RunReportDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = load_config();
        let policy = SafetyPolicy::from_settings(&cfg.settings);
        let core = plan.into_core();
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
        let cfg = load_config();
        let policy = SafetyPolicy::from_settings(&cfg.settings);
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
        let cfg = load_config();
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
fn read_tolerant(path: &Path) -> Vec<OpRecord> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<OpRecord>(line).ok())
        .collect()
}

fn run_info(run_id: String, records: &[OpRecord]) -> Option<RunInfo> {
    let start = records.iter().find(|r| r.op == "run_start")?;
    let undone_sources: HashSet<&PathBuf> = records
        .iter()
        .filter(|r| r.op == "undo_move" && r.status == "done")
        .filter_map(|r| r.src.as_ref())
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
                run_info(run_id, &read_tolerant(p))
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
    let valid = !run_id.is_empty()
        && !run_id.contains('/')
        && !run_id.contains('\\')
        && !run_id.contains("..");
    if !valid {
        return Err("Invalid run id.".into());
    }
    let path = data_dir().join("runs").join(format!("{run_id}.jsonl"));
    if !path.is_file() {
        return Err(format!("No journal for run '{run_id}'."));
    }
    Ok(path)
}

#[tauri::command]
pub async fn undo_preview(run_id: String) -> Result<UndoReportDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = journal_path(&run_id)?;
        let cfg = load_config();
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
        let cfg = load_config();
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
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    // Compile first: an invalid regex or protected destination must never be
    // written to disk.
    rules::compile(cfg, &policy).map_err(to_err)?;
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(to_err)?;
    }
    std::fs::write(&path, cfg.to_toml().map_err(to_err)?).map_err(to_err)
}

#[tauri::command]
pub async fn config_load() -> Result<ConfigDto, String> {
    tauri::async_runtime::spawn_blocking(|| Ok(ConfigDto::from_core(&load_config())))
        .await
        .map_err(to_err)?
}

#[tauri::command]
pub async fn config_save(config: ConfigDto) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || write_config(&config.into_core()))
        .await
        .map_err(to_err)?
}

#[tauri::command]
pub async fn rules_save(rules: Vec<RuleDto>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut cfg = load_config();
        cfg.rules = rules.into_iter().map(RuleDto::into_core).collect();
        write_config(&cfg)
    })
    .await
    .map_err(to_err)?
}

// ------------------------------------------------------------------- watch

pub fn load_watch_settings() -> WatchSettings {
    let path = data_dir().join("watch.toml");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

fn persist_watch(settings: &WatchSettings) -> Result<(), String> {
    let path = data_dir().join("watch.toml");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(to_err)?;
    }
    std::fs::write(&path, toml::to_string_pretty(settings).map_err(to_err)?).map_err(to_err)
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
    {
        let mut watch = state.watch();
        watch.stop_all();
        watch.settings = settings.clone();
    }
    persist_watch(&settings)?;
    let _ = app.emit("watch://status", status_of(&state));

    if !settings.enabled {
        return Ok(status_of(&state));
    }

    let cfg = load_config();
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
        if let Some(error) = first_error {
            return Err(error);
        }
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
