//! Reading skin archives: `.wsz`, `.wal` and `.zip` are all ZIP files.
//!
//! Entries are held in memory, keyed by a normalized, case-insensitive name.
//! Entry count, per-entry size and total uncompressed size are capped so a
//! hostile archive cannot exhaust memory; entries whose path contains a `..`
//! component are dropped. Nothing is extracted to disk.

use std::collections::BTreeMap;
use std::io::Read;

use crate::SkinError;

/// Maximum number of entries in a skin archive.
pub const MAX_ENTRIES: usize = 256;
/// Maximum uncompressed size of a single entry, in bytes.
pub const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum total uncompressed size of all entries, in bytes.
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// A skin archive read into memory, keyed by normalized entry name.
#[derive(Debug, Clone)]
pub struct Archive {
    entries: BTreeMap<String, Vec<u8>>,
}

impl Archive {
    /// Open a ZIP archive from bytes.
    pub fn open(bytes: &[u8]) -> Result<Self, SkinError> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .map_err(|error| SkinError::Zip(error.to_string()))?;
        if zip.len() > MAX_ENTRIES {
            return Err(SkinError::TooManyEntries {
                count: zip.len(),
                limit: MAX_ENTRIES,
            });
        }
        let mut entries = BTreeMap::new();
        let mut total: u64 = 0;
        for index in 0..zip.len() {
            let mut entry = zip
                .by_index(index)
                .map_err(|error| SkinError::Zip(error.to_string()))?;
            let raw_name = entry
                .name()
                .map_err(|error| SkinError::Zip(error.to_string()))?
                .into_owned();
            let normalized = normalize_name(&raw_name);
            if normalized.is_empty() || normalized.ends_with('/') {
                continue;
            }
            if normalized.split('/').any(|component| component == "..") {
                continue;
            }
            let size = entry.size();
            if size > MAX_ENTRY_BYTES {
                return Err(SkinError::EntryTooLarge {
                    name: raw_name,
                    size,
                    limit: MAX_ENTRY_BYTES,
                });
            }
            let mut buffer = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
            entry
                .read_to_end(&mut buffer)
                .map_err(|error| SkinError::Zip(error.to_string()))?;
            // Enforce the caps on the bytes actually read, not only on the
            // header-declared size.
            if u64::try_from(buffer.len()).is_ok_and(|len| len > MAX_ENTRY_BYTES) {
                return Err(SkinError::EntryTooLarge {
                    name: raw_name,
                    size: u64::try_from(buffer.len()).unwrap_or(u64::MAX),
                    limit: MAX_ENTRY_BYTES,
                });
            }
            total = total
                .checked_add(u64::try_from(buffer.len()).unwrap_or(u64::MAX))
                .ok_or(SkinError::TotalTooLarge {
                    size: u64::MAX,
                    limit: MAX_TOTAL_BYTES,
                })?;
            if total > MAX_TOTAL_BYTES {
                return Err(SkinError::TotalTooLarge {
                    size: total,
                    limit: MAX_TOTAL_BYTES,
                });
            }
            entries.insert(normalized, buffer);
        }
        Ok(Self { entries })
    }

    /// Entry bytes by name. Lookup is case-insensitive and normalizes
    /// backslashes to `/`.
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.entries.get(&normalize_name(name)).map(Vec::as_slice)
    }

    /// All entry names, sorted.
    pub fn names(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the archive has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Normalize an entry path: backslashes to `/`, empty components dropped,
/// lowercased.
fn normalize_name(name: &str) -> String {
    name.replace('\\', "/")
        .split('/')
        .filter(|component| !component.is_empty())
        .collect::<Vec<_>>()
        .join("/")
        .to_lowercase()
}
