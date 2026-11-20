//! Opt-in watch mode: debounce filesystem events, then run the normal
//! scan -> plan -> execute pipeline. Watch runs only ever MOVE files
//! (plan::build never emits Delete), apply the same safety policy, and
//! journal every non-empty run.

use crate::config::Config;
use crate::execute::{self, WindowsBin};
use crate::journal::{self, Journal};
use crate::safety::SafetyPolicy;
use crate::{plan, rules, scan, Error, Result};
use notify::{EventKind, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub folders: Vec<PathBuf>,
    #[serde(default = "default_debounce")]
    pub debounce_secs: u64,
}

fn default_debounce() -> u64 {
    5
}

impl Default for WatchSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            folders: Vec::new(),
            debounce_secs: default_debounce(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum WatchEvent {
    Started(PathBuf),
    Organized {
        root: PathBuf,
        run_id: String,
        moves: usize,
    },
    Error(String),
    Stopped(PathBuf),
}

/// One organize pass. Returns (run_id, moves); run_id is empty when there
/// was nothing to move (no journal is created for empty passes).
pub fn organize_once(root: &Path, cfg: &Config, data_dir: &Path) -> Result<(String, usize)> {
    organize_once_impl(root, cfg, data_dir, None)
}

fn organize_once_impl(
    root: &Path,
    cfg: &Config,
    data_dir: &Path,
    config_path: Option<&Path>,
) -> Result<(String, usize)> {
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    let rs = rules::compile(cfg, &policy)?;
    let root_c = crate::safety::canonical_lossy(root);
    if !root_c.is_dir() {
        return Err(Error::Other(format!(
            "{} is not an existing directory",
            root_c.display()
        )));
    }
    let mut exclude_paths = vec![data_dir.to_path_buf()];
    let cfg_path = crate::config::locate_config();
    if !exclude_paths
        .iter()
        .any(|p| crate::safety::path_eq(p, &cfg_path))
    {
        exclude_paths.push(cfg_path);
    }
    // A custom --config path may live inside the watched root; never move the
    // file the pass is reading its exclusions from.
    if let Some(custom) = config_path {
        if !exclude_paths
            .iter()
            .any(|p| crate::safety::path_eq(p, custom))
        {
            exclude_paths.push(custom.to_path_buf());
        }
    }
    let scanned = scan::scan(
        &root_c,
        &policy,
        &cfg.settings.exclude_globs,
        &exclude_paths,
    )?;
    let p = plan::build(&root_c, &scanned, &rs, cfg.settings.conflict);
    if p.move_count() == 0 {
        return Ok((String::new(), 0));
    }
    let runs = data_dir.join("runs");
    let run_id = journal::new_run_id(&runs);
    let mut j = Journal::create_tagged(&runs, &run_id, &root_c, Some("watch"))?;
    let report = execute::execute(&p, &policy, &WindowsBin, &mut j, false)?;
    Ok((run_id, report.moves.len()))
}

/// Refresh only the exclusion list from disk. A missing config means the
/// default (no exclusions); an unreadable one is an error so the pass is
/// skipped instead of running with a stale list.
pub fn reload_exclusions(cfg: &mut Config, config_path: &Path) -> Result<()> {
    match Config::load(config_path) {
        Ok(fresh) => {
            cfg.settings.extra_protected = fresh.settings.extra_protected;
            Ok(())
        }
        Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            cfg.settings.extra_protected.clear();
            Ok(())
        }
        Err(error) => Err(error),
    }
}

/// Organize once after re-reading the live exclusion list, so a settings save
/// takes effect on the next debounce pass without restarting the watcher.
pub fn organize_once_reloading(
    root: &Path,
    cfg: &Config,
    data_dir: &Path,
    config_path: &Path,
) -> Result<(String, usize)> {
    let mut cfg = cfg.clone();
    reload_exclusions(&mut cfg, config_path)?;
    organize_once_impl(root, &cfg, data_dir, Some(config_path))
}

pub struct WatchHandle {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl WatchHandle {
    /// Signal stop and join. The worker polls the flag every <=300 ms.
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Spawn a watcher thread for one folder. Events are debounced: a burst
/// produces ONE organize pass after `debounce` of quiet. Writes inside
/// `data_dir`, the config file or an excluded folder never retrigger.
/// `config_path` enables re-reading `extra_protected` before every pass.
pub fn spawn(
    root: PathBuf,
    cfg: Config,
    data_dir: PathBuf,
    config_path: Option<PathBuf>,
    debounce: Duration,
    tx: mpsc::Sender<WatchEvent>,
) -> Result<WatchHandle> {
    spawn_inner(root, cfg, data_dir, config_path, debounce, tx, None)
}

/// Same as [`spawn`], but every organize pass holds `lock` for its whole
/// duration so a watcher can never interleave with a manual execute or undo.
pub fn spawn_guarded(
    root: PathBuf,
    cfg: Config,
    data_dir: PathBuf,
    config_path: Option<PathBuf>,
    debounce: Duration,
    tx: mpsc::Sender<WatchEvent>,
    lock: Arc<Mutex<()>>,
) -> Result<WatchHandle> {
    spawn_inner(root, cfg, data_dir, config_path, debounce, tx, Some(lock))
}

fn spawn_inner(
    root: PathBuf,
    cfg: Config,
    data_dir: PathBuf,
    config_path: Option<PathBuf>,
    debounce: Duration,
    tx: mpsc::Sender<WatchEvent>,
    lock: Option<Arc<Mutex<()>>>,
) -> Result<WatchHandle> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let (etx, erx) = mpsc::channel();
    // Create and register the OS watcher before returning the handle, so a
    // failed watcher is an immediate error instead of a handle that counts as
    // active while its thread has already exited.
    let mut watcher = notify::recommended_watcher(etx)
        .map_err(|e| Error::Other(format!("watcher init: {e}")))?;
    watcher
        .watch(&root, RecursiveMode::Recursive)
        .map_err(|e| Error::Other(format!("watch {}: {e}", root.display())))?;

    let thread = std::thread::spawn(move || {
        let _ = tx.send(WatchEvent::Started(root.clone()));

        let mut event_filter = event_excludes(&cfg, &data_dir, config_path.as_deref());
        let mut filter_cfg = cfg.clone();
        let mut last_config_stamp = config_path.as_deref().and_then(config_stamp);
        let mut deadline: Option<Instant> = None;
        loop {
            if stop2.load(Ordering::SeqCst) {
                break;
            }
            let wait = deadline
                .map(|d| d.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_millis(300))
                .min(Duration::from_millis(300));
            match erx.recv_timeout(wait) {
                Ok(Ok(ev)) => {
                    // A config write changes the exclusion set used for event
                    // filtering immediately, including removals.
                    if let Some(path) = config_path.as_deref() {
                        let stamp = config_stamp(path);
                        if stamp != last_config_stamp {
                            last_config_stamp = stamp;
                            if reload_exclusions(&mut filter_cfg, path).is_ok() {
                                event_filter = event_excludes(
                                    &filter_cfg,
                                    &data_dir,
                                    config_path.as_deref(),
                                );
                            }
                        }
                    }
                    if relevant(&ev, &event_filter) {
                        deadline = Some(Instant::now() + debounce);
                    }
                }
                Ok(Err(e)) => {
                    let _ = tx.send(WatchEvent::Error(e.to_string()));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(d) = deadline {
                        if Instant::now() >= d {
                            deadline = None;
                            let mut pass_cfg = cfg.clone();
                            let result = match &lock {
                                Some(guard) => {
                                    let _held = guard.lock().unwrap_or_else(|e| e.into_inner());
                                    organize_once_reloading_locked(
                                        &root,
                                        &mut pass_cfg,
                                        &data_dir,
                                        config_path.as_deref(),
                                    )
                                }
                                None => organize_once_reloading_locked(
                                    &root,
                                    &mut pass_cfg,
                                    &data_dir,
                                    config_path.as_deref(),
                                ),
                            };
                            match result {
                                Ok((run_id, moves)) => {
                                    event_filter = event_excludes(
                                        &pass_cfg,
                                        &data_dir,
                                        config_path.as_deref(),
                                    );
                                    last_config_stamp =
                                        config_path.as_deref().and_then(config_stamp);
                                    let _ = tx.send(WatchEvent::Organized {
                                        root: root.clone(),
                                        run_id,
                                        moves,
                                    });
                                }
                                Err(e) => {
                                    let _ = tx.send(WatchEvent::Error(format!(
                                        "organize {}: {e}",
                                        root.display()
                                    )));
                                }
                            }
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = watcher.unwatch(&root);
        let _ = tx.send(WatchEvent::Stopped(root.clone()));
    });
    Ok(WatchHandle {
        stop,
        thread: Some(thread),
    })
}

/// Reload inside the caller's lock so a config save cannot interleave with the
/// pass. Returns the refreshed exclusions through `cfg` for the event filter.
fn organize_once_reloading_locked(
    root: &Path,
    cfg: &mut Config,
    data_dir: &Path,
    config_path: Option<&Path>,
) -> Result<(String, usize)> {
    if let Some(path) = config_path {
        reload_exclusions(cfg, path)?;
    }
    organize_once_impl(root, cfg, data_dir, config_path)
}

fn event_excludes(cfg: &Config, data_dir: &Path, config_path: Option<&Path>) -> Vec<PathBuf> {
    let mut out = vec![crate::safety::canonical_lossy(data_dir)];
    if let Some(path) = config_path {
        let path = crate::safety::canonical_lossy(path);
        if !out.iter().any(|x| crate::safety::path_eq(x, &path)) {
            out.push(path);
        }
    }
    for path in &cfg.settings.extra_protected {
        let path = crate::safety::canonical_lossy(path);
        if !out.iter().any(|x| crate::safety::path_eq(x, &path)) {
            out.push(path);
        }
    }
    out
}

fn config_stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

fn relevant(ev: &notify::Event, excludes: &[PathBuf]) -> bool {
    let kind_ok = matches!(
        ev.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    );
    if !kind_ok || ev.paths.is_empty() {
        return false;
    }
    // Ignore a batch only when every path is in the data/config/excluded set.
    ev.paths.iter().any(|p| {
        let pc = crate::safety::canonical_lossy(p);
        !excludes
            .iter()
            .any(|x| crate::safety::path_starts_with(&pc, x))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::ModifyKind;

    fn ev(paths: &[&str]) -> notify::Event {
        notify::Event {
            kind: EventKind::Modify(ModifyKind::Any),
            paths: paths.iter().map(PathBuf::from).collect(),
            attrs: Default::default(),
        }
    }

    #[test]
    fn event_filter_ignores_excluded_and_data_paths_only() {
        let excludes = vec![
            crate::safety::canonical_lossy(Path::new(r"C:\root\build")),
            crate::safety::canonical_lossy(Path::new(r"C:\root\data")),
        ];
        assert!(!relevant(&ev(&[r"C:\root\build\out.bin"]), &excludes));
        assert!(!relevant(&ev(&[r"C:\ROOT\BUILD\OUT.BIN"]), &excludes));
        assert!(!relevant(&ev(&[r"C:\root\data\runs\a.jsonl"]), &excludes));
        assert!(relevant(&ev(&[r"C:\root\inbox\a.jpg"]), &excludes));
        assert!(relevant(
            &ev(&[r"C:\root\build\out.bin", r"C:\root\inbox\a.jpg"]),
            &excludes
        ));
        assert!(!relevant(&ev(&[]), &excludes));
    }
}
