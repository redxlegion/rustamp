//! Loading plugin libraries with `libloading` and validating their
//! tables before registration.
//!
//! This is the only module in the crate that uses `unsafe`: opening a
//! library, resolving a factory export, calling it, and dereferencing
//! the returned table pointer all cross the plugin ABI boundary. The
//! factory's result is null-checked before any dereference, and the
//! table is validated with `wa_plugin_api::validate_*` before its
//! header strings are read or the plugin is registered.

use std::io;
use std::path::Path;
use thiserror::Error;
use wa_config::PluginsConfig;
use wa_plugin_api::{
    DSP_EXPORT, DspFactory, DspPlugin, GENERAL_EXPORT, GeneralFactory, GeneralPlugin, INPUT_EXPORT,
    InputFactory, InputPlugin, OUTPUT_EXPORT, OutputFactory, OutputPlugin, PluginError,
    PluginHeader, Str, VIS_EXPORT, VisFactory, VisPlugin,
};

use crate::discover::{Category, DiscoveredPlugin};
use crate::registry::{LoadFailure, LoadedPlugin, SkippedPlugin, TableRef, allowed};

/// Why loading a discovered plugin failed. A failure is recorded on
/// the host and loading continues with the remaining plugins.
#[derive(Debug, Error)]
pub enum HostError {
    /// The library file could not be opened.
    #[error("failed to load plugin library: {0}")]
    Load(io::Error),
    /// The library does not export the factory for its category.
    #[error("plugin is missing export {0}")]
    MissingExport(String),
    /// The factory returned a null table pointer.
    #[error("plugin factory returned a null table")]
    NullTable,
    /// The returned table failed header or function-pointer validation.
    #[error(transparent)]
    InvalidTable(#[from] PluginError),
    /// A plugin's `create` or `open` returned a null instance or handle.
    #[error("plugin returned a null instance")]
    NullInstance,
}

/// The outcome of attempting to load one discovered plugin.
pub(crate) enum LoadResult {
    /// Loaded and registered; the library must stay alive.
    Loaded {
        /// The validated plugin.
        plugin: LoadedPlugin,
        /// The library keeping the plugin's table alive.
        library: libloading::Library,
    },
    /// Rejected by the safe-mode allowlist.
    Skipped(SkippedPlugin),
    /// Failed to load.
    Failed(LoadFailure),
}

/// Attempts to load `discovered` and register it under `config`'s
/// safe-mode allowlist. The library is only kept when the plugin
/// loads; on a skip or failure it is dropped.
///
/// The allowlist names plugins by their file name without the
/// extension, because that is the only name the host knows before it
/// opens the library: a plugin that is not allowed is skipped without
/// its code ever running.
pub(crate) fn load_discovered(discovered: &DiscoveredPlugin, config: &PluginsConfig) -> LoadResult {
    let stem = filename_stem(&discovered.path);
    if !allowed(&stem, config) {
        let reason = format!("safe mode: plugin {stem:?} is not in the allowlist");
        return LoadResult::Skipped(SkippedPlugin {
            category: discovered.category,
            file_stem: stem,
            path: discovered.path.clone(),
            reason,
        });
    }

    // SAFETY: `discovered.path` is a plugin library file found by
    // discovery; loading it is the operation this crate exists for.
    let library = match unsafe { libloading::Library::new(&discovered.path) } {
        Ok(library) => library,
        Err(error) => {
            return LoadResult::Failed(LoadFailure {
                category: discovered.category,
                path: discovered.path.clone(),
                error: HostError::Load(io::Error::other(error.to_string())),
            });
        }
    };
    match attempt(&library, discovered) {
        Attempt::Loaded(plugin) => LoadResult::Loaded { plugin, library },
        Attempt::Failed(error) => LoadResult::Failed(LoadFailure {
            category: discovered.category,
            path: discovered.path.clone(),
            error,
        }),
    }
}

enum Attempt {
    Loaded(LoadedPlugin),
    Failed(HostError),
}

fn attempt(library: &libloading::Library, discovered: &DiscoveredPlugin) -> Attempt {
    let loaded: Result<(TableRef, PluginHeader), HostError> = match discovered.category {
        Category::Input => load_input(library).map(|(ptr, header)| (TableRef::Input(ptr), header)),
        Category::Output => {
            load_output(library).map(|(ptr, header)| (TableRef::Output(ptr), header))
        }
        Category::Dsp => load_dsp(library).map(|(ptr, header)| (TableRef::Dsp(ptr), header)),
        Category::Vis => load_vis(library).map(|(ptr, header)| (TableRef::Vis(ptr), header)),
        Category::General => {
            load_general(library).map(|(ptr, header)| (TableRef::General(ptr), header))
        }
    };
    let (table, header) = match loaded {
        Ok((table, header)) => (table, header),
        Err(error) => return Attempt::Failed(error),
    };

    let header_id = read_str(header.id);
    let id = if header_id.is_empty() {
        filename_stem(&discovered.path)
    } else {
        header_id
    };
    let header_name = read_str(header.name);
    let name = if header_name.is_empty() {
        id.clone()
    } else {
        header_name
    };
    Attempt::Loaded(LoadedPlugin {
        category: discovered.category,
        id,
        name,
        path: discovered.path.clone(),
        table,
    })
}

// Accessors for the tables of loaded plugins, so host code can build
// adapters from a `LoadedPlugin`.
impl TableRef {
    /// The input table, or `None` for other categories.
    pub fn as_input(&self) -> Option<&InputPlugin> {
        match self {
            TableRef::Input(ptr) => {
                // SAFETY: the pointer was validated at load and the
                // owning `PluginHost` keeps the library alive while any
                // `LoadedPlugin` borrowed from it lives.
                Some(unsafe { &**ptr })
            }
            _ => None,
        }
    }

    /// The output table, or `None` for other categories.
    pub fn as_output(&self) -> Option<&OutputPlugin> {
        match self {
            TableRef::Output(ptr) => {
                // SAFETY: the pointer was validated at load and the
                // owning `PluginHost` keeps the library alive while any
                // `LoadedPlugin` borrowed from it lives.
                Some(unsafe { &**ptr })
            }
            _ => None,
        }
    }

    /// The DSP table, or `None` for other categories.
    pub fn as_dsp(&self) -> Option<&DspPlugin> {
        match self {
            TableRef::Dsp(ptr) => {
                // SAFETY: the pointer was validated at load and the
                // owning `PluginHost` keeps the library alive while any
                // `LoadedPlugin` borrowed from it lives.
                Some(unsafe { &**ptr })
            }
            _ => None,
        }
    }

    /// The vis table, or `None` for other categories.
    pub fn as_vis(&self) -> Option<&VisPlugin> {
        match self {
            TableRef::Vis(ptr) => {
                // SAFETY: the pointer was validated at load and the
                // owning `PluginHost` keeps the library alive while any
                // `LoadedPlugin` borrowed from it lives.
                Some(unsafe { &**ptr })
            }
            _ => None,
        }
    }

    /// The general table, or `None` for other categories.
    pub fn as_general(&self) -> Option<&GeneralPlugin> {
        match self {
            TableRef::General(ptr) => {
                // SAFETY: the pointer was validated at load and the
                // owning `PluginHost` keeps the library alive while any
                // `LoadedPlugin` borrowed from it lives.
                Some(unsafe { &**ptr })
            }
            _ => None,
        }
    }
}

fn load_input(
    library: &libloading::Library,
) -> Result<(*const InputPlugin, PluginHeader), HostError> {
    // SAFETY: `INPUT_EXPORT` is the factory name for input plugins and
    // `InputFactory` is its ABI type, so the resolved symbol has the
    // right shape to call.
    let symbol = unsafe { library.get::<InputFactory>(INPUT_EXPORT.as_bytes()) }
        .map_err(|_| HostError::MissingExport(INPUT_EXPORT.to_owned()))?;
    // SAFETY: the factory is the plugin's exported entry point; calling
    // it while the library is loaded returns the plugin's table.
    let ptr = unsafe { (*symbol)() };
    if ptr.is_null() {
        return Err(HostError::NullTable);
    }
    // SAFETY: the factory returned a non-null table pointer; the table
    // lives in the loaded library, which is still open here.
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_input(table).map_err(HostError::InvalidTable)?;
    Ok((ptr, table.header))
}

fn load_output(
    library: &libloading::Library,
) -> Result<(*const OutputPlugin, PluginHeader), HostError> {
    // SAFETY: `OUTPUT_EXPORT` is the factory name for output plugins
    // and `OutputFactory` is its ABI type, so the resolved symbol has
    // the right shape to call.
    let symbol = unsafe { library.get::<OutputFactory>(OUTPUT_EXPORT.as_bytes()) }
        .map_err(|_| HostError::MissingExport(OUTPUT_EXPORT.to_owned()))?;
    // SAFETY: the factory is the plugin's exported entry point; calling
    // it while the library is loaded returns the plugin's table.
    let ptr = unsafe { (*symbol)() };
    if ptr.is_null() {
        return Err(HostError::NullTable);
    }
    // SAFETY: the factory returned a non-null table pointer; the table
    // lives in the loaded library, which is still open here.
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_output(table).map_err(HostError::InvalidTable)?;
    Ok((ptr, table.header))
}

fn load_dsp(library: &libloading::Library) -> Result<(*const DspPlugin, PluginHeader), HostError> {
    // SAFETY: `DSP_EXPORT` is the factory name for DSP plugins and
    // `DspFactory` is its ABI type, so the resolved symbol has the
    // right shape to call.
    let symbol = unsafe { library.get::<DspFactory>(DSP_EXPORT.as_bytes()) }
        .map_err(|_| HostError::MissingExport(DSP_EXPORT.to_owned()))?;
    // SAFETY: the factory is the plugin's exported entry point; calling
    // it while the library is loaded returns the plugin's table.
    let ptr = unsafe { (*symbol)() };
    if ptr.is_null() {
        return Err(HostError::NullTable);
    }
    // SAFETY: the factory returned a non-null table pointer; the table
    // lives in the loaded library, which is still open here.
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_dsp(table).map_err(HostError::InvalidTable)?;
    Ok((ptr, table.header))
}

fn load_vis(library: &libloading::Library) -> Result<(*const VisPlugin, PluginHeader), HostError> {
    // SAFETY: `VIS_EXPORT` is the factory name for vis plugins and
    // `VisFactory` is its ABI type, so the resolved symbol has the
    // right shape to call.
    let symbol = unsafe { library.get::<VisFactory>(VIS_EXPORT.as_bytes()) }
        .map_err(|_| HostError::MissingExport(VIS_EXPORT.to_owned()))?;
    // SAFETY: the factory is the plugin's exported entry point; calling
    // it while the library is loaded returns the plugin's table.
    let ptr = unsafe { (*symbol)() };
    if ptr.is_null() {
        return Err(HostError::NullTable);
    }
    // SAFETY: the factory returned a non-null table pointer; the table
    // lives in the loaded library, which is still open here.
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_vis(table).map_err(HostError::InvalidTable)?;
    Ok((ptr, table.header))
}

fn load_general(
    library: &libloading::Library,
) -> Result<(*const GeneralPlugin, PluginHeader), HostError> {
    // SAFETY: `GENERAL_EXPORT` is the factory name for general plugins
    // and `GeneralFactory` is its ABI type, so the resolved symbol has
    // the right shape to call.
    let symbol = unsafe { library.get::<GeneralFactory>(GENERAL_EXPORT.as_bytes()) }
        .map_err(|_| HostError::MissingExport(GENERAL_EXPORT.to_owned()))?;
    // SAFETY: the factory is the plugin's exported entry point; calling
    // it while the library is loaded returns the plugin's table.
    let ptr = unsafe { (*symbol)() };
    if ptr.is_null() {
        return Err(HostError::NullTable);
    }
    // SAFETY: the factory returned a non-null table pointer; the table
    // lives in the loaded library, which is still open here.
    let table = unsafe { &*ptr };
    wa_plugin_api::validate_general(table).map_err(HostError::InvalidTable)?;
    Ok((ptr, table.header))
}

/// Copies a plugin-static `(ptr, len)` string out of the library.
/// A null pointer, a zero length, or invalid UTF-8 yields an empty
/// string; the caller falls back to the filename stem for ids.
fn read_str(text: Str) -> String {
    if text.ptr.is_null() || text.len == 0 {
        return String::new();
    }
    // SAFETY: the plugin promises `ptr` points to `len` bytes of
    // plugin-static data, valid for the library's lifetime, which is
    // still loaded at this point.
    let bytes = unsafe { std::slice::from_raw_parts(text.ptr, text.len as usize) };
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => String::new(),
    }
}

fn filename_stem(path: &Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::PluginHost;
    use std::fs::File;
    use std::io::Write;

    #[test]
    fn load_all_records_a_bad_library_and_continues() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        let bad = root.join("input/in_bad.so");
        std::fs::create_dir_all(bad.parent().expect("parent")).expect("create input dir");
        let mut file = File::create(&bad).expect("create bad plugin");
        file.write_all(b"not a library").expect("write bad plugin");

        let config = PluginsConfig::default();
        let host = PluginHost::load_all(root, &config);
        assert_eq!(host.plugins().len(), 0);
        assert_eq!(host.errors().len(), 1);
        assert!(matches!(host.errors()[0].error, HostError::Load(_)));
        assert_eq!(host.errors()[0].path, bad);
    }

    #[test]
    fn load_all_on_a_missing_root_is_an_empty_host() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = PluginsConfig::default();
        let host = PluginHost::load_all(&dir.path().join("missing"), &config);
        assert_eq!(host.plugins().len(), 0);
        assert_eq!(host.skipped().len(), 0);
        assert_eq!(host.errors().len(), 0);
    }
}
