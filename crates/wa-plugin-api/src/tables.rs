//! The `#[repr(C)]` plugin tables and the host-services table.
//!
//! Every table starts with a [`PluginHeader`]. Plugin strings are UTF-8
//! `(ptr, len)` pairs ([`Str`]); plugin-static strings live for the
//! library's lifetime and the host copies them before unloading.
//! Function pointers are `extern "C"`; the host validates `abi_version`
//! and `struct_size` (see [`crate::validate`]) before any call.
//!
//! This crate only defines the layout. Callers dereference the tables
//! and call the function pointers, so no `unsafe` is needed here.

use std::ffi::c_void;

/// The plugin ABI version this crate implements: major 1, minor 0.
pub const ABI_VERSION: u16 = 0x0100;

/// Export name of the input-plugin factory.
pub const INPUT_EXPORT: &str = "wa_plugin_input";

/// Export name of the output-plugin factory.
pub const OUTPUT_EXPORT: &str = "wa_plugin_output";

/// Export name of the DSP-plugin factory.
pub const DSP_EXPORT: &str = "wa_plugin_dsp";

/// Export name of the vis-plugin factory.
pub const VIS_EXPORT: &str = "wa_plugin_vis";

/// Export name of the general-plugin factory.
pub const GENERAL_EXPORT: &str = "wa_plugin_general";

/// A UTF-8 byte string as a `(ptr, len)` pair.
///
/// Plugin-static strings live for the library's lifetime; the host copies
/// them before unloading the library.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Str {
    /// Pointer to the first byte of the string.
    pub ptr: *const u8,
    /// Length of the string in bytes.
    pub len: u32,
}

/// Common header at the start of every plugin table.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PluginHeader {
    /// ABI version: `major << 8 | minor`. Only major 1, minor 0 is accepted.
    pub abi_version: u16,
    /// Size of the whole table in bytes.
    pub struct_size: u32,
    /// Plugin id, plugin-static UTF-8.
    pub id: Str,
    /// Human-readable plugin name, plugin-static UTF-8.
    pub name: Str,
    /// Human-readable plugin description, plugin-static UTF-8.
    pub description: Str,
}

/// Stream format reported by an input plugin.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputFormat {
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// Number of channels.
    pub channels: u16,
    /// Total frames in the stream, or `u64::MAX` when unknown.
    pub frames: u64,
}

/// Stream format handed to an output plugin when it is opened.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputFormat {
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// Number of channels.
    pub channels: u16,
    /// Sample width in bits.
    pub bits: u16,
}

/// Input plugin table: decodes a file into 16-bit PCM.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct InputPlugin {
    /// Common header.
    pub header: PluginHeader,
    /// NUL-separated list of claimed file extensions, plugin-static.
    pub extensions: Str,
    /// Opens `path`; returns an opaque handle, or `NULL` on failure.
    pub open: Option<extern "C" fn(path: Str) -> *mut c_void>,
    /// Reports the format of an open stream.
    pub format: Option<extern "C" fn(handle: *mut c_void) -> InputFormat>,
    /// Decodes up to `frames` frames into `buf`; returns the frames read,
    /// or `0` at end of stream.
    pub read: Option<extern "C" fn(handle: *mut c_void, buf: *mut i16, frames: u32) -> u32>,
    /// Seeks to `frame`; returns `true` on success.
    pub seek: Option<extern "C" fn(handle: *mut c_void, frame: u64) -> bool>,
    /// Closes a handle returned by `open`.
    pub close: Option<extern "C" fn(handle: *mut c_void)>,
}

/// Output plugin table: plays out 16-bit PCM.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct OutputPlugin {
    /// Common header.
    pub header: PluginHeader,
    /// Opens an output for `format`; returns an opaque handle, or `NULL`
    /// on failure.
    pub open:
        Option<extern "C" fn(format: OutputFormat, services: *const HostServices) -> *mut c_void>,
    /// Writes `frames` interleaved samples from `samples`.
    pub write: Option<extern "C" fn(handle: *mut c_void, samples: *const i16, frames: u32)>,
    /// Flushes pending output.
    pub flush: Option<extern "C" fn(handle: *mut c_void)>,
    /// Closes a handle returned by `open`.
    pub close: Option<extern "C" fn(handle: *mut c_void)>,
    /// Returns the current output position in frames.
    pub position: Option<extern "C" fn(handle: *mut c_void) -> u64>,
}

/// DSP plugin table: processes 16-bit PCM in place.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DspPlugin {
    /// Common header.
    pub header: PluginHeader,
    /// Creates a module instance; returns `NULL` on failure.
    pub create: Option<extern "C" fn(services: *const HostServices) -> *mut c_void>,
    /// Processes `frames` frames of interleaved `samples` in place and
    /// returns the number of frames to actually use, between
    /// `frames / 2` and `2 * frames`.
    pub process: Option<
        extern "C" fn(
            instance: *mut c_void,
            samples: *mut i16,
            frames: u32,
            channels: u32,
            sample_rate: u32,
        ) -> u32,
    >,
    /// Destroys an instance created by `create`.
    pub destroy: Option<extern "C" fn(instance: *mut c_void)>,
}

/// Vis plugin table: renders from spectrum and waveform data.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VisPlugin {
    /// Common header.
    pub header: PluginHeader,
    /// Creates a module instance; returns `NULL` on failure.
    pub create: Option<extern "C" fn(services: *const HostServices) -> *mut c_void>,
    /// Renders from `spectrum` and `waveform` (each `[2][576]` floats,
    /// interleaved by channel) by drawing through `services`.
    pub render: Option<
        extern "C" fn(
            instance: *mut c_void,
            spectrum: *const f32,
            waveform: *const f32,
            services: *const HostServices,
        ),
    >,
    /// Destroys an instance created by `create`.
    pub destroy: Option<extern "C" fn(instance: *mut c_void)>,
}

/// General-purpose plugin table: lifecycle only.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct GeneralPlugin {
    /// Common header.
    pub header: PluginHeader,
    /// Initialises the plugin; returns `0` on success.
    pub init: Option<extern "C" fn(services: *const HostServices) -> i32>,
    /// Shuts the plugin down.
    pub quit: Option<extern "C" fn()>,
}

/// Host services handed to plugins.
///
/// `version` is [`ABI_VERSION`] and `struct_size` is the size of this
/// table; both let a plugin detect a host built against a different
/// revision of the ABI.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct HostServices {
    /// Host ABI version: `major << 8 | minor`.
    pub version: u16,
    /// Size of this table in bytes.
    pub struct_size: u32,
    /// Logs `msg` at `level`: `0` = error, `1` = warn, `2` = info, `3` = debug.
    pub log: Option<extern "C" fn(level: u8, msg: Str)>,
    /// Reads setting `key` into `buf` (capacity `cap`); returns the
    /// number of bytes written, or a negative value on failure.
    pub get_setting: Option<extern "C" fn(key: Str, buf: *mut u8, cap: u32) -> i32>,
    /// Stores setting `key` with value `value`.
    pub set_setting: Option<extern "C" fn(key: Str, value: Str)>,
    /// Clears the vis buffer with the given RGBA colour.
    pub clear: Option<extern "C" fn(r: u8, g: u8, b: u8, a: u8)>,
    /// Draws a filled rectangle at `(x, y)` with size `(w, h)` and the
    /// given RGBA colour, clipped to the vis buffer bounds.
    pub draw_rect:
        Option<extern "C" fn(x: u32, y: u32, w: u32, h: u32, r: u8, g: u8, b: u8, a: u8)>,
}

/// Factory for the input-plugin table, exported as [`INPUT_EXPORT`].
pub type InputFactory = unsafe extern "C" fn() -> *const InputPlugin;

/// Factory for the output-plugin table, exported as [`OUTPUT_EXPORT`].
pub type OutputFactory = unsafe extern "C" fn() -> *const OutputPlugin;

/// Factory for the DSP-plugin table, exported as [`DSP_EXPORT`].
pub type DspFactory = unsafe extern "C" fn() -> *const DspPlugin;

/// Factory for the vis-plugin table, exported as [`VIS_EXPORT`].
pub type VisFactory = unsafe extern "C" fn() -> *const VisPlugin;

/// Factory for the general-plugin table, exported as [`GENERAL_EXPORT`].
pub type GeneralFactory = unsafe extern "C" fn() -> *const GeneralPlugin;
