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
    if !exclude_paths.contains(&cfg_path) {
        exclude_paths.push(cfg_path);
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
/// `data_dir` (journals) never retrigger.
pub fn spawn(
    root: PathBuf,
    cfg: Config,
    data_dir: PathBuf,
    debounce: Duration,
    tx: mpsc::Sender<WatchEvent>,
) -> Result<WatchHandle> {
    spawn_inner(root, cfg, data_dir, debounce, tx, None)
}

/// Same as [`spawn`], but every organize pass holds `lock` for its whole
/// duration so a watcher can never interleave with a manual execute or undo.
pub fn spawn_guarded(
    root: PathBuf,
    cfg: Config,
    data_dir: PathBuf,
    debounce: Duration,
    tx: mpsc::Sender<WatchEvent>,
    lock: Arc<Mutex<()>>,
) -> Result<WatchHandle> {
    spawn_inner(root, cfg, data_dir, debounce, tx, Some(lock))
}

fn spawn_inner(
    root: PathBuf,
    cfg: Config,
    data_dir: PathBuf,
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
                    if relevant(&ev, &data_dir) {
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
                            let result = match &lock {
                                Some(guard) => {
                                    let _held = guard.lock().unwrap_or_else(|e| e.into_inner());
                                    organize_once(&root, &cfg, &data_dir)
                                }
                                None => organize_once(&root, &cfg, &data_dir),
                            };
                            match result {
                                Ok((run_id, moves)) => {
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

fn relevant(ev: &notify::Event, data_dir: &Path) -> bool {
    let kind_ok = matches!(
        ev.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    );
    if !kind_ok {
        return false;
    }
    let data_c = crate::safety::canonical_lossy(data_dir);
    !ev.paths.iter().any(|p| {
        let pc = crate::safety::canonical_lossy(p);
        pc.starts_with(&data_c)
    })
}
