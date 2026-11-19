#![allow(dead_code)]

use organizer_core::execute::Recycle;
use organizer_core::{Error, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Test double for the Recycle Bin: moves files into a plain directory
/// so tests never touch the real bin and can inspect what was "recycled".
pub struct FakeBin {
    pub dir: PathBuf,
}

impl FakeBin {
    pub fn new(dir: PathBuf) -> Self {
        fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }
}

impl Recycle for FakeBin {
    fn send_to_bin(&self, path: &Path) -> Result<()> {
        let name = path
            .file_name()
            .ok_or_else(|| Error::Other("no file name".into()))?
            .to_string_lossy()
            .into_owned();
        let mut dst = self.dir.join(&name);
        let mut n = 1;
        while dst.exists() {
            dst = self.dir.join(format!("{name} ({n})"));
            n += 1;
        }
        fs::rename(path, &dst)
            .map_err(|e| Error::Other(format!("FakeBin rename failed: {e}")))?;
        Ok(())
    }
}

pub fn write(path: &Path, content: &str) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(path, content).unwrap();
}

pub fn set_modified(path: &Path, t: SystemTime) {
    let f = fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_times(fs::FileTimes::new().set_modified(t)).unwrap();
}
