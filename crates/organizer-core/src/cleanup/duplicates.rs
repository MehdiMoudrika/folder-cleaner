use super::{Confidence, Suggestion, SuggestionKind};
use crate::config::CleanupSettings;
use crate::scan::{ScanResult, ScannedFile};
use crate::Result;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const CHUNK: usize = 65_536;

/// (volume serial, file index) identifies the same file across hardlinks.
type FileId = (u32, u64);

/// Size groups -> parallel partial hash (first+last 64 KiB) with hardlink
/// collapse -> parallel full blake3. Keeps the lexicographically-first path
/// of each identical group and suggests the rest. Unreadable (locked) files
/// are skipped with a note, never fatal. Cloud placeholders never reach here
/// (scan filters them), so opening candidates cannot trigger hydration.
pub fn find(
    scanned: &ScanResult,
    settings: &CleanupSettings,
    notes: &mut Vec<String>,
) -> Result<Vec<Suggestion>> {
    let mut by_size: HashMap<u64, Vec<&ScannedFile>> = HashMap::new();
    for f in &scanned.files {
        if f.size > 0 && f.size >= settings.duplicates_min_size {
            by_size.entry(f.size).or_default().push(f);
        }
    }
    let candidates: Vec<&ScannedFile> = by_size
        .into_values()
        .filter(|g| g.len() >= 2)
        .flatten()
        .collect();
    if candidates.is_empty() {
        return Ok(Vec::new());
    }

    type PartialResult = std::result::Result<(Option<FileId>, blake3::Hash), String>;
    let partial: Vec<(&ScannedFile, PartialResult)> = candidates
        .par_iter()
        .map(|f| {
            (
                *f,
                open_and_partial(&f.path, f.size).map_err(|e| e.to_string()),
            )
        })
        .collect();

    let mut by_partial: HashMap<(u64, blake3::Hash), Vec<(&ScannedFile, Option<FileId>)>> =
        HashMap::new();
    for (f, r) in partial {
        match r {
            Ok((id, h)) => {
                by_partial.entry((f.size, h)).or_default().push((f, id));
            }
            Err(e) => notes.push(format!(
                "could not read {} during hashing: {e}",
                f.path.display()
            )),
        }
    }

    let mut full_candidates: Vec<&ScannedFile> = Vec::new();
    for group in by_partial.into_values() {
        if group.len() < 2 {
            continue;
        }
        // Hardlink twins are the SAME file: deleting one link frees nothing.
        let mut seen_ids: HashSet<FileId> = HashSet::new();
        for (f, id) in group {
            if let Some(id) = id {
                if !seen_ids.insert(id) {
                    continue;
                }
            }
            full_candidates.push(f);
        }
    }
    if full_candidates.is_empty() {
        return Ok(Vec::new());
    }

    let full: Vec<(&ScannedFile, std::result::Result<blake3::Hash, String>)> = full_candidates
        .par_iter()
        .map(|f| {
            (
                *f,
                crate::execute::hash_file(&f.path).map_err(|e| e.to_string()),
            )
        })
        .collect();
    let mut by_full: HashMap<blake3::Hash, Vec<&ScannedFile>> = HashMap::new();
    for (f, r) in full {
        match r {
            Ok(h) => {
                by_full.entry(h).or_default().push(f);
            }
            Err(e) => notes.push(format!(
                "could not read {} during hashing: {e}",
                f.path.display()
            )),
        }
    }

    let mut out = Vec::new();
    for (hash, mut group) in by_full {
        if group.len() < 2 {
            continue;
        }
        group.sort_by(|a, b| a.path.cmp(&b.path));
        let keep = group[0];
        let hex = hash.to_hex();
        for f in group.iter().skip(1) {
            out.push(Suggestion {
                path: f.path.clone(),
                kind: SuggestionKind::Duplicate,
                reason: format!(
                    "identical to {} (blake3 {}...)",
                    keep.path.display(),
                    &hex.as_str()[..16]
                ),
                size: f.size,
                last_access: f.accessed,
                last_modified: Some(f.modified),
                confidence: Confidence::High,
                group: Some(hex.to_string()),
            });
        }
    }
    Ok(out)
}

/// One open per candidate: grab the hardlink id from the handle, then hash
/// the first and last 64 KiB (plus size) without reading the whole file.
fn open_and_partial(path: &Path, size: u64) -> Result<(Option<FileId>, blake3::Hash)> {
    let mut f = File::open(path).map_err(|e| crate::error::io(path, e))?;
    let id = file_id(&f);
    let mut hasher = blake3::Hasher::new();
    hasher.update(&size.to_le_bytes());
    let mut buf = vec![0u8; CHUNK];
    let n = f.read(&mut buf).map_err(|e| crate::error::io(path, e))?;
    hasher.update(&buf[..n]);
    if size > (CHUNK as u64) * 2 {
        f.seek(SeekFrom::End(-(CHUNK as i64)))
            .map_err(|e| crate::error::io(path, e))?;
        let n = f.read(&mut buf).map_err(|e| crate::error::io(path, e))?;
        hasher.update(&buf[..n]);
    }
    Ok((id, hasher.finalize()))
}

#[cfg(windows)]
fn file_id(f: &File) -> Option<FileId> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let res = unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle() as _), &mut info) };
    if res.is_ok() {
        Some((
            info.dwVolumeSerialNumber,
            ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
        ))
    } else {
        None
    }
}

#[cfg(not(windows))]
fn file_id(_: &File) -> Option<FileId> {
    None
}
