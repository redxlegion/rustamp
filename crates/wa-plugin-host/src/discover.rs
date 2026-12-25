//! Discovery of plugin libraries under `root/<category>/`.

use std::path::{Path, PathBuf};

/// A plugin category: the directory under the plugin root and the
/// filename prefix its libraries carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    /// Input plugins: `input/`, prefix `in_`.
    Input,
    /// Output plugins: `output/`, prefix `out_`.
    Output,
    /// DSP plugins: `dsp/`, prefix `dsp_`.
    Dsp,
    /// Visualization plugins: `vis/`, prefix `vis_`.
    Vis,
    /// General plugins: `general/`, prefix `gen_`.
    General,
}

impl Category {
    /// The filename-stem prefix for this category, e.g. `in_` for
    /// [`Category::Input`].
    pub fn prefix(self) -> &'static str {
        match self {
            Category::Input => "in_",
            Category::Output => "out_",
            Category::Dsp => "dsp_",
            Category::Vis => "vis_",
            Category::General => "gen_",
        }
    }

    /// The category's name, as used in listings: `input`, `output`,
    /// `dsp`, `vis` or `general`.
    pub fn name(self) -> &'static str {
        self.dir_name()
    }

    /// The subdirectory name under the plugin root.
    pub(crate) fn dir_name(self) -> &'static str {
        match self {
            Category::Input => "input",
            Category::Output => "output",
            Category::Dsp => "dsp",
            Category::Vis => "vis",
            Category::General => "general",
        }
    }
}

/// A plugin library found by [`discover`], not yet loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPlugin {
    /// The category of the directory the file was found in.
    pub category: Category,
    /// Path to the library file.
    pub path: PathBuf,
}

/// The extensions a plugin library may carry.
const PLUGIN_EXTENSIONS: [&str; 3] = ["so", "dylib", "dll"];

/// Scans `root/<category>/` for files whose stem starts with the
/// category prefix and whose extension is `.so`, `.dylib` or `.dll`.
/// Within each category the results are sorted by filename. A missing
/// root (or missing category directory) yields no entries for it.
pub fn discover(root: &Path) -> Vec<DiscoveredPlugin> {
    let mut found = Vec::new();
    for category in [
        Category::Input,
        Category::Output,
        Category::Dsp,
        Category::Vis,
        Category::General,
    ] {
        let Ok(entries) = std::fs::read_dir(root.join(category.dir_name())) else {
            continue;
        };
        let mut paths = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !entry.file_type().is_ok_and(|file_type| file_type.is_file()) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if !stem.starts_with(category.prefix()) {
                continue;
            }
            let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
                continue;
            };
            if !PLUGIN_EXTENSIONS.contains(&extension) {
                continue;
            }
            paths.push(path);
        }
        paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
        found.extend(
            paths
                .into_iter()
                .map(|path| DiscoveredPlugin { category, path }),
        );
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        File::create(path).expect("create file");
    }

    #[test]
    fn discover_finds_only_prefixed_plugin_files_sorted() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        touch(&root.join("input/in_foo.so"));
        touch(&root.join("input/skip_me.so"));
        touch(&root.join("dsp/dsp_bar.dylib"));
        touch(&root.join("vis/vis_baz.dll"));

        let found = discover(root);
        assert_eq!(
            found,
            vec![
                DiscoveredPlugin {
                    category: Category::Input,
                    path: root.join("input/in_foo.so"),
                },
                DiscoveredPlugin {
                    category: Category::Dsp,
                    path: root.join("dsp/dsp_bar.dylib"),
                },
                DiscoveredPlugin {
                    category: Category::Vis,
                    path: root.join("vis/vis_baz.dll"),
                },
            ]
        );
    }

    #[test]
    fn discover_missing_root_returns_empty() {
        let dir = tempfile::tempdir().expect("temp dir");
        let missing = dir.path().join("no-such-root");
        assert_eq!(discover(&missing), Vec::<DiscoveredPlugin>::new());
    }
}
