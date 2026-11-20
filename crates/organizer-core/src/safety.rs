use crate::config::Settings;
use std::path::{Path, PathBuf};

pub const FILE_ATTRIBUTE_READONLY: u32 = 0x0000_0001;
pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
pub const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
pub const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
pub const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

#[derive(Debug, Clone, Default)]
pub struct SafetyPolicy {
    /// Canonicalized roots that must never be touched.
    pub protected: Vec<PathBuf>,
    pub include_hidden: bool,
    pub include_system: bool,
}

impl SafetyPolicy {
    pub fn from_settings(s: &Settings) -> Self {
        let mut protected = Vec::new();
        if s.protect_system {
            for var in ["windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
                if let Ok(v) = std::env::var(var) {
                    push_canonical(&mut protected, Path::new(&v));
                }
            }
            if let Ok(home) = std::env::var("USERPROFILE") {
                push_canonical(&mut protected, &Path::new(&home).join("AppData"));
            }
        }
        for p in &s.extra_protected {
            push_canonical(&mut protected, p);
        }
        Self {
            protected,
            include_hidden: s.include_hidden,
            include_system: s.include_system,
        }
    }

    pub fn is_protected(&self, p: &Path) -> bool {
        let c = canonical_lossy(p);
        self.protected.iter().any(|root| path_starts_with(&c, root))
    }
}

fn push_canonical(list: &mut Vec<PathBuf>, p: &Path) {
    let c = dunce::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if !list.contains(&c) {
        list.push(c);
    }
}

/// Canonicalize the nearest existing ancestor and re-append the rest, so
/// not-yet-created destinations can still be checked against protected roots.
pub fn canonical_lossy(p: &Path) -> PathBuf {
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(c) = dunce::canonicalize(&cur) {
            let mut out = c;
            for t in tail.iter().rev() {
                out.push(t);
            }
            return normalize_lexical(&out);
        }
        match cur.file_name() {
            Some(n) => {
                tail.push(n.to_os_string());
                cur.pop();
            }
            None => return normalize_lexical(p),
        }
    }
}

/// Resolve `.` and `..` lexically so a destination like `root\..\Windows`
/// cannot slip past protected-root prefix checks. Reparse points are never
/// followed by this app, so lexical resolution is conservative and safe.
pub(crate) fn normalize_lexical(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Prefix test for canonical paths. Windows paths are case-insensitive, and
/// `canonical_lossy` preserves the caller's casing for a missing tail, so a
/// plain `starts_with` can miss an exclusion whose casing differs. Compare
/// normalized strings on Windows and keep component-based `Path::starts_with`
/// elsewhere. The separator check prevents `C:\foo` matching `C:\foobar`.
pub fn path_starts_with(path: &Path, base: &Path) -> bool {
    #[cfg(windows)]
    {
        let p = windows_key(path);
        let b = windows_key(base);
        if p == b {
            return true;
        }
        if b.is_empty() {
            return false;
        }
        p.strip_prefix(&b)
            .is_some_and(|rest| rest.starts_with('\\'))
    }
    #[cfg(not(windows))]
    {
        path.starts_with(base)
    }
}

/// Equality for canonical paths, using the same Windows case folding as
/// [`path_starts_with`].
pub fn path_eq(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        windows_key(a) == windows_key(b)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

#[cfg(windows)]
fn windows_key(p: &Path) -> String {
    let mut lowered = p.as_os_str().to_string_lossy().replace('/', "\\").to_lowercase();
    // Normalize verbatim forms so a walk rooted at `\\?\` compares with the
    // plain canonical roots used by config and exclusions.
    if lowered.starts_with(r"\\?\unc\") {
        lowered = format!(r"\\{}", &lowered[8..]);
    } else if lowered.starts_with(r"\\?\") {
        lowered = lowered[4..].to_string();
    }
    // A trailing separator is not a component; drop it so `C:\` and `C:` and
    // `C:\foo\` and `C:\foo` compare as expected.
    lowered.trim_end_matches('\\').to_string()
}

/// Verbatim (`\\?\`) form for long absolute paths; short paths unchanged.
pub fn long_path(p: &Path) -> PathBuf {
    let s = p.as_os_str().to_string_lossy();
    if s.starts_with(r"\\?\") {
        return p.to_path_buf();
    }
    if s.len() > 240 && p.is_absolute() {
        if let Some(rest) = s.strip_prefix(r"\\") {
            return PathBuf::from(format!(r"\\?\UNC\{rest}"));
        }
        return PathBuf::from(format!(r"\\?\{s}"));
    }
    p.to_path_buf()
}

/// Windows reserved device names (with or without an extension).
pub fn is_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn is_reparse(attrs: u32) -> bool {
    attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// OneDrive/cloud placeholder: metadata is safe to read, opening the file
/// would trigger hydration. Never open these.
pub fn is_cloud(attrs: u32) -> bool {
    attrs & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
}
