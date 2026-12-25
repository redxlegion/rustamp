//! A [`DecoderOpener`] that tries loaded input plugins before the
//! built-in decoder.
//!
//! Input plugins claim files by extension; when a plugin's `open`
//! returns `NULL` (or the plugin cannot decode the file) the opener
//! falls through to the next claiming plugin, then to the symphonia
//! fallback.

use std::path::Path;

use wa_codec::{CodecError, Decoder};
use wa_player::{DecoderOpener, SymphoniaOpener};
use wa_plugin_api::Str;

use crate::adapters::PluginInputDecoder;
use crate::discover::Category;
use crate::registry::PluginHost;

/// Tries the input plugins of a [`PluginHost`] by file extension,
/// falling back to the built-in symphonia decoder.
#[derive(Debug)]
pub struct PluginDecoderOpener {
    host: PluginHost,
    fallback: SymphoniaOpener,
}

impl PluginDecoderOpener {
    /// Creates an opener backed by `host`.
    pub fn new(host: PluginHost) -> Self {
        Self {
            host,
            fallback: SymphoniaOpener,
        }
    }
}

impl DecoderOpener for PluginDecoderOpener {
    fn open(&self, path: &Path) -> Result<Box<dyn Decoder>, CodecError> {
        for plugin in self.host.by_category(Category::Input) {
            let Some(table) = plugin.table.as_input() else {
                continue;
            };
            if !claims(table.extensions, path) {
                continue;
            }
            if let Ok(decoder) = PluginInputDecoder::new(table, path) {
                return Ok(Box::new(decoder));
            }
            // The plugin declined the file (a `NULL` `open`, or a
            // format it cannot use): try the next plugin.
        }
        self.fallback.open(path)
    }
}

/// Whether a plugin claiming `extensions` claims `path`'s extension,
/// case-insensitively. The plugin's `extensions` string is a
/// NUL-separated list; commas and whitespace also separate entries.
fn claims(extensions: Str, path: &Path) -> bool {
    if extensions.ptr.is_null() || extensions.len == 0 {
        return false;
    }
    let Some(extension) = path.extension() else {
        return false;
    };
    let Some(extension) = extension.to_str() else {
        return false;
    };
    let extension = extension.to_ascii_lowercase();
    // SAFETY: the plugin promises `ptr` points to `len` bytes of
    // plugin-static data, valid while the library is loaded, which the
    // host keeps alive.
    let bytes = unsafe { std::slice::from_raw_parts(extensions.ptr, extensions.len as usize) };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    text.split(|separator: char| separator == ',' || separator == '\0' || separator.is_whitespace())
        .any(|claimed| claimed.eq_ignore_ascii_case(&extension))
}

#[cfg(test)]
mod tests {
    #![allow(unsafe_code)]

    use super::*;
    use crate::registry::{LoadedPlugin, TableRef};
    use std::ffi::c_void;
    use std::path::PathBuf;
    use wa_plugin_api::{ABI_VERSION, InputFormat, InputPlugin, PluginHeader};

    const EXTENSIONS: &[u8] = b"p16";

    fn header() -> PluginHeader {
        PluginHeader {
            abi_version: ABI_VERSION,
            struct_size: u32::try_from(std::mem::size_of::<InputPlugin>()).expect("size fits"),
            id: wa_plugin_api::Str {
                ptr: b"fake".as_ptr(),
                len: 4,
            },
            name: wa_plugin_api::Str {
                ptr: b"Fake input".as_ptr(),
                len: 10,
            },
            description: wa_plugin_api::Str {
                ptr: b"Fake".as_ptr(),
                len: 4,
            },
        }
    }

    fn table(open: extern "C" fn(wa_plugin_api::Str) -> *mut c_void) -> InputPlugin {
        InputPlugin {
            header: header(),
            extensions: wa_plugin_api::Str {
                ptr: EXTENSIONS.as_ptr(),
                len: 3,
            },
            open: Some(open),
            format: Some(fake_format),
            read: Some(fake_read),
            seek: Some(fake_seek),
            close: Some(fake_close),
        }
    }

    extern "C" fn fake_format(_handle: *mut c_void) -> InputFormat {
        InputFormat {
            sample_rate: 44_100,
            channels: 2,
            frames: 4,
        }
    }

    extern "C" fn fake_read(_handle: *mut c_void, buf: *mut i16, frames: u32) -> u32 {
        // SAFETY: the adapter promises `buf` has `frames * 2` writable
        // samples.
        let slice = unsafe { std::slice::from_raw_parts_mut(buf, frames as usize * 2) };
        for (index, sample) in slice.iter_mut().enumerate() {
            *sample = if index % 2 == 0 { 16384 } else { -16384 };
        }
        frames
    }

    extern "C" fn fake_seek(_handle: *mut c_void, _frame: u64) -> bool {
        true
    }

    extern "C" fn fake_close(_handle: *mut c_void) {}

    extern "C" fn open_null(_path: wa_plugin_api::Str) -> *mut c_void {
        std::ptr::null_mut()
    }

    extern "C" fn open_handle(_path: wa_plugin_api::Str) -> *mut c_void {
        std::ptr::dangling_mut::<c_void>()
    }

    fn loaded(table: &InputPlugin, id: &str) -> LoadedPlugin {
        LoadedPlugin {
            category: Category::Input,
            id: id.to_owned(),
            name: id.to_owned(),
            path: PathBuf::from(format!("in_{id}.dylib")),
            table: TableRef::Input(std::ptr::from_ref(table)),
        }
    }

    #[test]
    fn null_open_falls_through_to_the_next_plugin() {
        let declining = table(open_null);
        let decoding = table(open_handle);
        let host = PluginHost::from_plugins(vec![
            loaded(&declining, "declining"),
            loaded(&decoding, "decoding"),
        ]);
        let opener = PluginDecoderOpener::new(host);
        let mut decoder = opener
            .open(Path::new("fixture.p16"))
            .expect("second plugin decodes");
        let mut out = [0.0f32; 8];
        assert_eq!(decoder.read(&mut out).expect("read succeeds"), 4);
        assert_eq!(out, [0.5, -0.5, 0.5, -0.5, 0.5, -0.5, 0.5, -0.5]);
    }

    #[test]
    fn declining_everywhere_falls_back_to_symphonia() {
        let declining = table(open_null);
        let host = PluginHost::from_plugins(vec![loaded(&declining, "declining")]);
        let opener = PluginDecoderOpener::new(host);
        // The fallback cannot decode raw `.p16` bytes, so opening
        // fails instead of returning a plugin decoder.
        assert!(opener.open(Path::new("fixture.p16")).is_err());
    }

    #[test]
    fn claims_matches_nul_separated_entries() {
        const EXTENSIONS: &[u8] = b"mp3\0ogg";
        let claimed = Str {
            ptr: EXTENSIONS.as_ptr(),
            len: 7,
        };
        assert!(claims(claimed, Path::new("track.ogg")));
        assert!(claims(claimed, Path::new("track.MP3")));
        assert!(!claims(claimed, Path::new("track.flac")));
    }

    #[test]
    fn claims_rejects_a_null_or_empty_string() {
        assert!(!claims(
            Str {
                ptr: std::ptr::null(),
                len: 4,
            },
            Path::new("track.mp3"),
        ));
        assert!(!claims(
            Str {
                ptr: b"mp3".as_ptr(),
                len: 0,
            },
            Path::new("track.mp3"),
        ));
    }

    #[test]
    fn unclaimed_extension_uses_the_fallback() {
        let host = PluginHost::from_plugins(Vec::new());
        let opener = PluginDecoderOpener::new(host);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/audio/chirp_44100_stereo.wav");
        let decoder = opener.open(&fixture).expect("symphonia decodes the WAV");
        assert_eq!(decoder.format().sample_rate(), 44_100);
    }
}
