//! Errors returned by skin loading.

/// Error from reading a skin archive or decoding its contents.
#[derive(Debug, thiserror::Error)]
pub enum SkinError {
    /// The ZIP archive could not be opened or an entry could not be read.
    #[error("zip error: {0}")]
    Zip(String),
    /// The archive has more entries than the safety limit.
    #[error("archive has {count} entries (limit {limit})")]
    TooManyEntries {
        /// Entry count in the archive.
        count: usize,
        /// Maximum allowed entry count.
        limit: usize,
    },
    /// A single entry is larger than the safety limit.
    #[error("entry {name} is {size} bytes (limit {limit} bytes)")]
    EntryTooLarge {
        /// Name of the oversized entry.
        name: String,
        /// Uncompressed size of the entry.
        size: u64,
        /// Maximum allowed entry size.
        limit: u64,
    },
    /// The total uncompressed size exceeds the safety limit.
    #[error("total uncompressed size {size} bytes exceeds limit {limit} bytes")]
    TotalTooLarge {
        /// Total uncompressed size.
        size: u64,
        /// Maximum allowed total size.
        limit: u64,
    },
    /// The skin file on disk is larger than the safety limit.
    #[error("the skin file is {size} bytes (limit {limit} bytes)")]
    ArchiveTooLarge {
        /// Size of the skin file.
        size: u64,
        /// Maximum allowed file size.
        limit: u64,
    },
    /// A BMP sprite could not be decoded.
    #[error("bmp error: {0}")]
    Bmp(String),
    /// The images of the skin need more pixels than the budget allows.
    #[error("the skin needs {pixels} pixels (limit {limit})")]
    TooManyPixels {
        /// The number of pixels the skin asked for.
        pixels: u64,
        /// The largest number of pixels a skin may decode to.
        limit: u64,
    },
    /// A modern skin XML file could not be parsed.
    #[error("xml error: {0}")]
    Xml(String),
    /// The skin is understood but unsupported by this implementation.
    #[error("{0}")]
    Unsupported(String),
    /// Reading the skin file from disk failed.
    #[error("io error: {0}")]
    Io(String),
}
