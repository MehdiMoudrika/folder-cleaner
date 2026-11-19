use crate::config::ConflictPolicy;
use crate::rules::{self, RuleSet};
use crate::scan::ScanResult;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One proposed operation. A Plan is a proposal: execute re-validates every
/// action against the live filesystem before touching anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Move {
        src: PathBuf,
        dst: PathBuf,
        rule: String,
    },
    Skip {
        src: PathBuf,
        reason: String,
    },
    /// Cleanup suggestion promoted to an action. Executes ONLY via the
    /// Recycle Bin, never permanent delete. `kind` is a free-form label
    /// (e.g. "duplicate", "temp_leftover") kept as a string so plans stay
    /// editable and forward-compatible.
    Delete {
        path: PathBuf,
        reason: String,
        kind: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub root: PathBuf,
    pub created_utc: String,
    pub conflict: ConflictPolicy,
    pub actions: Vec<Action>,
}

pub fn build(root: &Path, scan: &ScanResult, rules: &RuleSet, conflict: ConflictPolicy) -> Plan {
    let mut actions = Vec::new();
    for f in &scan.files {
        if let Some(r) = rules.first_match(f) {
            let folder = rules::render_destination(&r.destination, f, root);
            let name = f
                .path
                .file_name()
                .map(|n| n.to_os_string())
                .unwrap_or_default();
            let dst = folder.join(name);
            if folder == f.path.parent().unwrap_or(Path::new("")) {
                actions.push(Action::Skip {
                    src: f.path.clone(),
                    reason: "already in destination".into(),
                });
            } else {
                actions.push(Action::Move {
                    src: f.path.clone(),
                    dst,
                    rule: r.name.clone(),
                });
            }
        }
        // Unmatched files are left alone: no action recorded.
    }
    for s in &scan.skipped {
        actions.push(Action::Skip {
            src: s.path.clone(),
            reason: s.reason.clone(),
        });
    }
    Plan {
        root: root.to_path_buf(),
        created_utc: chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string(),
        conflict,
        actions,
    }
}

impl Plan {
    pub fn to_toml(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|e| Error::Config(e.to_string()))
    }

    pub fn from_toml(s: &str) -> Result<Plan> {
        toml::from_str(s).map_err(|e| Error::Config(e.to_string()))
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|e| Error::Other(e.to_string()))
    }

    pub fn from_json(s: &str) -> Result<Plan> {
        serde_json::from_str(s).map_err(|e| Error::Other(e.to_string()))
    }

    pub fn move_count(&self) -> usize {
        self.actions
            .iter()
            .filter(|a| matches!(a, Action::Move { .. }))
            .count()
    }

    pub fn skip_count(&self) -> usize {
        self.actions
            .iter()
            .filter(|a| matches!(a, Action::Skip { .. }))
            .count()
    }
}
