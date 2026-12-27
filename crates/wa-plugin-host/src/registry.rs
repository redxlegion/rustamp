//! The host registry: validated, loaded plugins and the safe-mode
//! allowlist gate.

use std::path::{Path, PathBuf};
use wa_config::PluginsConfig;
use wa_plugin_api::{DspPlugin, GeneralPlugin, InputPlugin, OutputPlugin, VisPlugin};

use crate::discover::Category;
use crate::loader::HostError;

/// A validated plugin table, as a pointer into the loaded library.
///
/// The pointer stays valid while the owning [`PluginHost`] lives: the
/// host keeps the `libloading::Library` handles alive for its whole
/// lifetime.
#[derive(Debug, Clone, Copy)]
pub enum TableRef {
    /// An input plugin table.
    Input(*const InputPlugin),
    /// An output plugin table.
    Output(*const OutputPlugin),
    /// A DSP plugin table.
    Dsp(*const DspPlugin),
    /// A vis plugin table.
    Vis(*const VisPlugin),
    /// A general plugin table.
    General(*const GeneralPlugin),
}

/// A plugin that was discovered, loaded and validated.
#[derive(Debug, Clone)]
pub struct LoadedPlugin {
    /// The category of the directory the plugin was found in.
    pub category: Category,
    /// The plugin's header id, or its filename stem when the header
    /// id is empty.
    pub id: String,
    /// The plugin's header name.
    pub name: String,
    /// Path to the library file.
    pub path: PathBuf,
    /// The validated table pointer into the loaded library.
    pub table: TableRef,
}

/// A discovered plugin that was not loaded because the safe-mode
/// allowlist rejected it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedPlugin {
    /// The category of the directory the plugin was found in.
    pub category: Category,
    /// The file name of the plugin without its extension.
    pub file_stem: String,
    /// Path to the library file.
    pub path: PathBuf,
    /// Why the plugin was skipped.
    pub reason: String,
}

/// A discovered plugin that failed to load.
#[derive(Debug)]
pub struct LoadFailure {
    /// The category of the directory the plugin was found in.
    pub category: Category,
    /// Path to the library file.
    pub path: PathBuf,
    /// Why loading failed.
    pub error: HostError,
}

/// The registry of loaded plugins plus the libraries keeping their
/// tables alive, and the records of plugins skipped or failed.
#[derive(Debug)]
pub struct PluginHost {
    plugins: Vec<LoadedPlugin>,
    // Kept only so the loaded libraries (and the tables they contain)
    // stay alive for as long as the host lives.
    #[allow(dead_code)]
    libraries: Vec<libloading::Library>,
    skipped: Vec<SkippedPlugin>,
    errors: Vec<LoadFailure>,
}

// SAFETY: the host's tables are read-only data (function pointers and
// header strings) validated at load, and the host keeps the libraries
// alive for its whole lifetime, so sharing the host across threads
// only ever reads immutable plugin data.
unsafe impl Send for PluginHost {}
unsafe impl Sync for PluginHost {}

#[cfg(test)]
impl PluginHost {
    /// Builds a host from already-loaded plugins, for tests.
    pub(crate) fn from_plugins(plugins: Vec<LoadedPlugin>) -> Self {
        Self {
            plugins,
            libraries: Vec::new(),
            skipped: Vec::new(),
            errors: Vec::new(),
        }
    }
}

impl PluginHost {
    /// Discovers plugins under `root` and loads every one that passes
    /// validation and the safe-mode allowlist. Load failures and
    /// allowlist rejections are recorded on the returned host; they
    /// never abort loading the remaining plugins.
    pub fn load_all(root: &Path, config: &PluginsConfig) -> PluginHost {
        let mut host = PluginHost {
            plugins: Vec::new(),
            libraries: Vec::new(),
            skipped: Vec::new(),
            errors: Vec::new(),
        };
        for discovered in crate::discover::discover(root) {
            match crate::loader::load_discovered(&discovered, config) {
                crate::loader::LoadResult::Loaded { plugin, library } => {
                    host.plugins.push(plugin);
                    host.libraries.push(library);
                }
                crate::loader::LoadResult::Skipped(skipped) => {
                    host.skipped.push(skipped);
                }
                crate::loader::LoadResult::Failed(failure) => {
                    host.errors.push(failure);
                }
            }
        }
        host
    }

    /// Every loaded plugin, in discovery order.
    pub fn plugins(&self) -> &[LoadedPlugin] {
        &self.plugins
    }

    /// Loaded plugins of one category, in discovery order.
    pub fn by_category(&self, category: Category) -> Vec<&LoadedPlugin> {
        self.plugins
            .iter()
            .filter(|plugin| plugin.category == category)
            .collect()
    }

    /// The loaded plugin with this category and id, if any.
    pub fn find(&self, category: Category, id: &str) -> Option<&LoadedPlugin> {
        self.plugins
            .iter()
            .find(|plugin| plugin.category == category && plugin.id == id)
    }

    /// Plugins skipped by the safe-mode allowlist.
    pub fn skipped(&self) -> &[SkippedPlugin] {
        &self.skipped
    }

    /// Plugins that failed to load.
    pub fn errors(&self) -> &[LoadFailure] {
        &self.errors
    }
}

/// Whether a plugin may load under `config`: everything when safe mode
/// is off, only allowlisted names when it is on.
///
/// The name is the plugin's file name without its extension, which the
/// host knows before it opens the library.
pub fn allowed(name: &str, config: &PluginsConfig) -> bool {
    !config.safe_mode || config.allowlist.iter().any(|allowed| allowed == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(safe_mode: bool, allowlist: &[&str]) -> PluginsConfig {
        PluginsConfig {
            safe_mode,
            allowlist: allowlist.iter().map(|id| (*id).to_owned()).collect(),
            ..PluginsConfig::default()
        }
    }

    #[test]
    fn allowed_allows_everything_when_safe_mode_is_off() {
        let cfg = config(false, &[]);
        assert!(allowed("anything", &cfg));
        assert!(allowed("in_foo", &cfg));
    }

    #[test]
    fn allowed_only_allowlisted_ids_when_safe_mode_is_on() {
        let cfg = config(true, &["trusted"]);
        assert!(allowed("trusted", &cfg));
        assert!(!allowed("untrusted", &cfg));
    }
}
