//! Everything the commands share, owned by Tauri as managed state.

use crate::dto::JournalStamp;
use organizer_core::analytics::Analytics;
use organizer_core::watch::{WatchHandle, WatchSettings};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// One cached analytics result plus the journal signature it was computed
/// from. Recomputed only when a journal appears, grows or changes mtime.
pub struct CachedAnalytics {
    pub signature: Vec<JournalStamp>,
    pub value: Analytics,
}

pub struct WatchState {
    pub settings: WatchSettings,
    pub handles: Vec<(std::path::PathBuf, WatchHandle)>,
}

impl WatchState {
    pub fn new(settings: WatchSettings) -> Self {
        Self {
            settings,
            handles: Vec::new(),
        }
    }

    pub fn active(&self) -> u64 {
        self.handles.len() as u64
    }

    /// Ask every watcher to stop and join. Safe to call repeatedly.
    pub fn stop_all(&mut self) {
        for (_, handle) in self.handles.drain(..) {
            handle.stop();
        }
    }
}

pub struct AppState {
    /// Held for the whole duration of a manual scan/execute/undo/watch pass so
    /// two operations can never interleave on the same tree.
    pub op_lock: Arc<Mutex<()>>,
    pub cache: Mutex<HashMap<(u32, String), CachedAnalytics>>,
    pub watch: Mutex<WatchState>,
}

impl AppState {
    pub fn new(watch_settings: WatchSettings) -> Self {
        Self {
            op_lock: Arc::new(Mutex::new(())),
            cache: Mutex::new(HashMap::new()),
            watch: Mutex::new(WatchState::new(watch_settings)),
        }
    }

    pub fn watch(&self) -> MutexGuard<'_, WatchState> {
        self.watch.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn has_active_watchers(&self) -> bool {
        self.watch().active() > 0
    }

    pub fn clear_cache(&self) {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}
