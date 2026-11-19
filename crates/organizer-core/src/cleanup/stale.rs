use super::{Confidence, Suggestion, SuggestionKind};
use crate::config::CleanupSettings;
use crate::scan::{ScanResult, ScannedFile};
use std::time::{Duration, SystemTime};

/// Large files not accessed for a long time. LOW confidence: NTFS
/// last-access updates are commonly disabled system-wide, so the timestamp
/// may be stale. A caveat note is added to the report.
pub fn large_cold(
    scanned: &ScanResult,
    settings: &CleanupSettings,
    notes: &mut Vec<String>,
) -> Vec<Suggestion> {
    let now = SystemTime::now();
    let cold = Duration::from_secs(settings.cold_days.saturating_mul(86_400));
    let mut out = Vec::new();
    for f in &scanned.files {
        if f.size < settings.large_file_min_size {
            continue;
        }
        let Some(accessed) = f.accessed else {
            continue;
        };
        let Ok(age) = now.duration_since(accessed) else {
            continue;
        };
        if age >= cold {
            out.push(Suggestion {
                path: f.path.clone(),
                kind: SuggestionKind::LargeCold,
                reason: format!(
                    "large file ({} bytes) not accessed for >= {} days; verify last-access is meaningful on this volume",
                    f.size, settings.cold_days
                ),
                size: f.size,
                last_access: Some(accessed),
                last_modified: Some(f.modified),
                confidence: Confidence::Low,
                group: None,
            });
        }
    }
    if !out.is_empty() {
        notes.push(
            "last-access times on Windows are often stale (NTFS last-access updates disabled by default); verify before deleting large cold files".into(),
        );
    }
    out
}

/// .exe/.msi under a "Downloads" folder, not modified for N days.
/// LOW confidence heuristic: the installer may or may not have been run.
/// Registry uninstall-key matching is a later enhancement.
pub fn old_installers(scanned: &ScanResult, settings: &CleanupSettings) -> Vec<Suggestion> {
    let now = SystemTime::now();
    let age_limit = Duration::from_secs(settings.installer_age_days.saturating_mul(86_400));
    let mut out = Vec::new();
    for f in &scanned.files {
        if !is_installer(f) {
            continue;
        }
        let in_downloads = f.path.components().any(|c| {
            c.as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case("downloads")
        });
        if !in_downloads {
            continue;
        }
        let Ok(age) = now.duration_since(f.modified) else {
            continue;
        };
        if age >= age_limit {
            out.push(Suggestion {
                path: f.path.clone(),
                kind: SuggestionKind::OldInstaller,
                reason: format!(
                    "installer in Downloads not modified for >= {} days; probably already installed (heuristic)",
                    settings.installer_age_days
                ),
                size: f.size,
                last_access: f.accessed,
                last_modified: Some(f.modified),
                confidence: Confidence::Low,
                group: None,
            });
        }
    }
    out
}

fn is_installer(f: &ScannedFile) -> bool {
    matches!(
        f.path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("exe") | Some("msi")
    )
}
