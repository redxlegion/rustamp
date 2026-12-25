//! Header and table validation for plugin tables.
//!
//! Validation runs before any plugin function is called: a bad
//! `abi_version`, a too-small `struct_size`, or a null required
//! function pointer rejects the table with a typed [`PluginError`].

use crate::tables::{DspPlugin, GeneralPlugin, InputPlugin, OutputPlugin, PluginHeader, VisPlugin};
use std::mem::size_of;
use thiserror::Error;

/// Why a plugin table was rejected.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PluginError {
    /// The plugin's `abi_version` is not major 1, minor 0: either an
    /// unknown major or a future minor this build does not understand.
    #[error("unsupported plugin ABI version 0x{abi_version:04X}")]
    UnsupportedVersion {
        /// The rejected `abi_version`.
        abi_version: u16,
    },
    /// The header's `struct_size` is smaller than the table this build
    /// expects.
    #[error("plugin struct_size {struct_size} is smaller than expected {expected}")]
    StructTooSmall {
        /// The header's `struct_size`.
        struct_size: u32,
        /// The expected table size in bytes.
        expected: usize,
    },
    /// A required function pointer in the table is null.
    #[error("plugin table is missing function {0}")]
    MissingFunction(&'static str),
    /// The factory returned a null table.
    #[error("plugin factory returned a null table")]
    NullTable,
}

/// Validates a plugin header against the table size this build expects.
///
/// Rejects an `abi_version` whose major is not 1 or whose minor exceeds
/// 0, and a `struct_size` smaller than `expected_size`. A larger
/// `struct_size` is accepted: future revisions append fields to the
/// end of a table, and the host reads only the prefix it knows.
///
/// # Errors
///
/// Returns [`PluginError::UnsupportedVersion`] or
/// [`PluginError::StructTooSmall`].
pub fn validate_header(header: &PluginHeader, expected_size: usize) -> Result<(), PluginError> {
    let major = header.abi_version >> 8;
    let minor = header.abi_version & 0x00FF;
    if major != 1 || minor > 0 {
        return Err(PluginError::UnsupportedVersion {
            abi_version: header.abi_version,
        });
    }
    let too_small = match u32::try_from(expected_size) {
        Ok(expected) => header.struct_size < expected,
        // An expected size beyond `u32` can never fit in `struct_size`.
        Err(_) => true,
    };
    if too_small {
        return Err(PluginError::StructTooSmall {
            struct_size: header.struct_size,
            expected: expected_size,
        });
    }
    Ok(())
}

fn require(name: &'static str, present: bool) -> Result<(), PluginError> {
    if present {
        Ok(())
    } else {
        Err(PluginError::MissingFunction(name))
    }
}

/// Validates an input plugin table: its header and every function pointer.
///
/// # Errors
///
/// Returns the first [`PluginError`] found, in field order.
pub fn validate_input(table: &InputPlugin) -> Result<(), PluginError> {
    validate_header(&table.header, size_of::<InputPlugin>())?;
    require("open", table.open.is_some())?;
    require("format", table.format.is_some())?;
    require("read", table.read.is_some())?;
    require("seek", table.seek.is_some())?;
    require("close", table.close.is_some())
}

/// Validates an output plugin table: its header and every function pointer.
///
/// # Errors
///
/// Returns the first [`PluginError`] found, in field order.
pub fn validate_output(table: &OutputPlugin) -> Result<(), PluginError> {
    validate_header(&table.header, size_of::<OutputPlugin>())?;
    require("open", table.open.is_some())?;
    require("write", table.write.is_some())?;
    require("flush", table.flush.is_some())?;
    require("close", table.close.is_some())?;
    require("position", table.position.is_some())
}

/// Validates a DSP plugin table: its header and every function pointer.
///
/// # Errors
///
/// Returns the first [`PluginError`] found, in field order.
pub fn validate_dsp(table: &DspPlugin) -> Result<(), PluginError> {
    validate_header(&table.header, size_of::<DspPlugin>())?;
    require("create", table.create.is_some())?;
    require("process", table.process.is_some())?;
    require("destroy", table.destroy.is_some())
}

/// Validates a vis plugin table: its header and every function pointer.
///
/// # Errors
///
/// Returns the first [`PluginError`] found, in field order.
pub fn validate_vis(table: &VisPlugin) -> Result<(), PluginError> {
    validate_header(&table.header, size_of::<VisPlugin>())?;
    require("create", table.create.is_some())?;
    require("render", table.render.is_some())?;
    require("destroy", table.destroy.is_some())
}

/// Validates a general plugin table: its header and every function pointer.
///
/// # Errors
///
/// Returns the first [`PluginError`] found, in field order.
pub fn validate_general(table: &GeneralPlugin) -> Result<(), PluginError> {
    validate_header(&table.header, size_of::<GeneralPlugin>())?;
    require("init", table.init.is_some())?;
    require("quit", table.quit.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::{
        DspPlugin, GeneralPlugin, HostServices, InputFormat, InputPlugin, OutputFormat,
        OutputPlugin, PluginHeader, Str, VisPlugin,
    };
    use std::ffi::c_void;

    fn header(abi_version: u16, struct_size: usize) -> PluginHeader {
        PluginHeader {
            abi_version,
            struct_size: u32::try_from(struct_size).expect("struct_size fits in u32"),
            id: Str {
                ptr: std::ptr::null(),
                len: 0,
            },
            name: Str {
                ptr: std::ptr::null(),
                len: 0,
            },
            description: Str {
                ptr: std::ptr::null(),
                len: 0,
            },
        }
    }

    extern "C" fn dummy_input_open(_path: Str) -> *mut c_void {
        std::ptr::null_mut()
    }
    extern "C" fn dummy_input_format(_handle: *mut c_void) -> InputFormat {
        InputFormat {
            sample_rate: 44_100,
            channels: 2,
            frames: u64::MAX,
        }
    }
    extern "C" fn dummy_input_read(_handle: *mut c_void, _buf: *mut i16, _frames: u32) -> u32 {
        0
    }
    extern "C" fn dummy_input_seek(_handle: *mut c_void, _frame: u64) -> bool {
        false
    }
    extern "C" fn dummy_input_close(_handle: *mut c_void) {}

    extern "C" fn dummy_output_open(
        _format: OutputFormat,
        _services: *const HostServices,
    ) -> *mut c_void {
        std::ptr::null_mut()
    }
    extern "C" fn dummy_output_write(_handle: *mut c_void, _samples: *const i16, _frames: u32) {}
    extern "C" fn dummy_output_flush(_handle: *mut c_void) {}
    extern "C" fn dummy_output_close(_handle: *mut c_void) {}
    extern "C" fn dummy_output_position(_handle: *mut c_void) -> u64 {
        0
    }

    extern "C" fn dummy_dsp_create(_services: *const HostServices) -> *mut c_void {
        std::ptr::null_mut()
    }
    extern "C" fn dummy_dsp_process(
        _instance: *mut c_void,
        _samples: *mut i16,
        _frames: u32,
        _channels: u32,
        _sample_rate: u32,
    ) -> u32 {
        0
    }
    extern "C" fn dummy_dsp_destroy(_instance: *mut c_void) {}

    extern "C" fn dummy_vis_create(_services: *const HostServices) -> *mut c_void {
        std::ptr::null_mut()
    }
    extern "C" fn dummy_vis_render(
        _instance: *mut c_void,
        _spectrum: *const f32,
        _waveform: *const f32,
        _services: *const HostServices,
    ) {
    }
    extern "C" fn dummy_vis_destroy(_instance: *mut c_void) {}

    extern "C" fn dummy_general_init(_services: *const HostServices) -> i32 {
        0
    }
    extern "C" fn dummy_general_quit() {}

    fn input_table(abi_version: u16, struct_size: usize) -> InputPlugin {
        InputPlugin {
            header: header(abi_version, struct_size),
            extensions: Str {
                ptr: std::ptr::null(),
                len: 0,
            },
            open: Some(dummy_input_open),
            format: Some(dummy_input_format),
            read: Some(dummy_input_read),
            seek: Some(dummy_input_seek),
            close: Some(dummy_input_close),
        }
    }

    fn output_table(abi_version: u16, struct_size: usize) -> OutputPlugin {
        OutputPlugin {
            header: header(abi_version, struct_size),
            open: Some(dummy_output_open),
            write: Some(dummy_output_write),
            flush: Some(dummy_output_flush),
            close: Some(dummy_output_close),
            position: Some(dummy_output_position),
        }
    }

    fn dsp_table(abi_version: u16, struct_size: usize) -> DspPlugin {
        DspPlugin {
            header: header(abi_version, struct_size),
            create: Some(dummy_dsp_create),
            process: Some(dummy_dsp_process),
            destroy: Some(dummy_dsp_destroy),
        }
    }

    fn vis_table(abi_version: u16, struct_size: usize) -> VisPlugin {
        VisPlugin {
            header: header(abi_version, struct_size),
            create: Some(dummy_vis_create),
            render: Some(dummy_vis_render),
            destroy: Some(dummy_vis_destroy),
        }
    }

    fn general_table(abi_version: u16, struct_size: usize) -> GeneralPlugin {
        GeneralPlugin {
            header: header(abi_version, struct_size),
            init: Some(dummy_general_init),
            quit: Some(dummy_general_quit),
        }
    }

    #[test]
    fn accepts_abi_0100_with_exact_struct_size() {
        let table = input_table(0x0100, std::mem::size_of::<InputPlugin>());
        assert_eq!(validate_input(&table), Ok(()));
    }

    #[test]
    fn rejects_future_minor() {
        let table = input_table(0x0101, std::mem::size_of::<InputPlugin>());
        assert_eq!(
            validate_input(&table),
            Err(PluginError::UnsupportedVersion {
                abi_version: 0x0101
            })
        );
    }

    #[test]
    fn rejects_next_major() {
        let table = input_table(0x0200, std::mem::size_of::<InputPlugin>());
        assert_eq!(
            validate_input(&table),
            Err(PluginError::UnsupportedVersion {
                abi_version: 0x0200
            })
        );
    }

    #[test]
    fn rejects_major_zero() {
        let table = input_table(0x000F, std::mem::size_of::<InputPlugin>());
        assert_eq!(
            validate_input(&table),
            Err(PluginError::UnsupportedVersion {
                abi_version: 0x000F
            })
        );
    }

    #[test]
    fn rejects_struct_size_one_byte_too_small() {
        let size = std::mem::size_of::<InputPlugin>();
        let table = input_table(0x0100, size - 1);
        assert_eq!(
            validate_input(&table),
            Err(PluginError::StructTooSmall {
                struct_size: u32::try_from(size - 1).expect("size fits in u32"),
                expected: size,
            })
        );
    }

    #[test]
    fn rejects_table_with_null_read_pointer() {
        let mut table = input_table(0x0100, std::mem::size_of::<InputPlugin>());
        table.read = None;
        assert_eq!(
            validate_input(&table),
            Err(PluginError::MissingFunction("read"))
        );
    }

    #[test]
    fn accepts_larger_struct_size() {
        let size = std::mem::size_of::<InputPlugin>();
        let table = input_table(0x0100, size + 16);
        assert_eq!(validate_header(&table.header, size), Ok(()));
    }

    #[test]
    fn validates_all_five_tables_when_complete() {
        assert_eq!(
            validate_output(&output_table(0x0100, std::mem::size_of::<OutputPlugin>())),
            Ok(())
        );
        assert_eq!(
            validate_dsp(&dsp_table(0x0100, std::mem::size_of::<DspPlugin>())),
            Ok(())
        );
        assert_eq!(
            validate_vis(&vis_table(0x0100, std::mem::size_of::<VisPlugin>())),
            Ok(())
        );
        assert_eq!(
            validate_general(&general_table(0x0100, std::mem::size_of::<GeneralPlugin>())),
            Ok(())
        );
    }

    #[test]
    fn rejects_missing_function_in_each_category() {
        let mut output = output_table(0x0100, std::mem::size_of::<OutputPlugin>());
        output.position = None;
        assert_eq!(
            validate_output(&output),
            Err(PluginError::MissingFunction("position"))
        );

        let mut dsp = dsp_table(0x0100, std::mem::size_of::<DspPlugin>());
        dsp.process = None;
        assert_eq!(
            validate_dsp(&dsp),
            Err(PluginError::MissingFunction("process"))
        );

        let mut vis = vis_table(0x0100, std::mem::size_of::<VisPlugin>());
        vis.render = None;
        assert_eq!(
            validate_vis(&vis),
            Err(PluginError::MissingFunction("render"))
        );

        let mut general = general_table(0x0100, std::mem::size_of::<GeneralPlugin>());
        general.quit = None;
        assert_eq!(
            validate_general(&general),
            Err(PluginError::MissingFunction("quit"))
        );
    }
}
