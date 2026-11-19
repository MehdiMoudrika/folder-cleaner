use crate::config::Settings;
use crate::safety::SafetyPolicy;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

const TOML: &str = include_str!("catalog.toml");

/// One catalog category: a stable id, a display label, the folder files are
/// moved into, and the extensions it claims.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub label: String,
    /// Relative folder name only; absolute and protected destinations are
    /// rejected by [`Catalog::validate`].
    pub destination: String,
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub categories: Vec<Category>,
}

impl Catalog {
    /// The embedded catalog, parsed once.
    pub fn builtin() -> &'static Catalog {
        static CATALOG: OnceLock<Catalog> = OnceLock::new();
        CATALOG.get_or_init(|| toml::from_str(TOML).expect("embedded catalog.toml is valid"))
    }

    /// Find the category claiming `ext`. Input is trimmed and lowercased;
    /// empty or dotted input never matches (callers pass a bare extension).
    pub fn lookup(&self, ext: &str) -> Option<&Category> {
        let key = ext.trim();
        if key.is_empty() || key.contains('.') {
            return None;
        }
        let key = key.to_ascii_lowercase();
        self.categories
            .iter()
            .find(|c| c.extensions.iter().any(|e| e == &key))
    }

    /// Every extension in catalog order.
    pub fn extensions(&self) -> impl Iterator<Item = &str> {
        self.categories
            .iter()
            .flat_map(|c| c.extensions.iter().map(|e| e.as_str()))
    }

    /// Reject a catalog that cannot be applied safely: an extension claimed
    /// twice, a malformed extension, or a destination that is empty,
    /// absolute, or under a protected root.
    pub fn validate(&self) -> Result<()> {
        let policy = SafetyPolicy::from_settings(&Settings::default());
        let mut seen: HashSet<&str> = HashSet::new();
        for category in &self.categories {
            if category.destination.trim().is_empty() {
                return Err(Error::Other(format!(
                    "catalog category '{}' has an empty destination",
                    category.id
                )));
            }
            let dest = Path::new(&category.destination);
            if dest.is_absolute() {
                return Err(Error::Other(format!(
                    "catalog category '{}' has an absolute destination",
                    category.id
                )));
            }
            if policy.is_protected(dest) {
                return Err(Error::Other(format!(
                    "catalog category '{}' targets a protected path",
                    category.id
                )));
            }
            for ext in &category.extensions {
                if ext.is_empty() || ext.contains('.') || ext.chars().any(|c| c.is_uppercase()) {
                    return Err(Error::Other(format!(
                        "catalog category '{}' has invalid extension '{ext}'",
                        category.id
                    )));
                }
                if !seen.insert(ext.as_str()) {
                    return Err(Error::Other(format!(
                        "extension '{ext}' is claimed by more than one category"
                    )));
                }
            }
        }
        Ok(())
    }
}
