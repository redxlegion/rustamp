//! Sample output plugin: writes a 16-bit WAV file. The path comes
//! from the `output_file` host setting, defaulting to `output.wav` in
//! the current directory; the header is patched on `flush`/`close`.
//!
//! Sample plugins are plugin code: they dereference the buffers the
//! host hands them, so this crate opts out of the workspace
//! `unsafe_code` warning.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io::{Seek, SeekFrom, Write};

use wa_plugin_api::{ABI_VERSION, HostServices, OutputFormat, OutputPlugin, PluginHeader, Str};

static ID: &[u8] = b"sample-output";
static NAME: &[u8] = b"Sample output";
static DESCRIPTION: &[u8] = b"Writes a 16-bit WAV file";

#[allow(clippy::cast_possible_truncation)]
const fn str_of(bytes: &[u8]) -> Str {
    Str {
        ptr: bytes.as_ptr(),
        len: bytes.len() as u32,
    }
}

#[allow(clippy::cast_possible_truncation)]
const fn header() -> PluginHeader {
    PluginHeader {
        abi_version: ABI_VERSION,
        struct_size: std::mem::size_of::<OutputPlugin>() as u32,
        id: str_of(ID),
        name: str_of(NAME),
        description: str_of(DESCRIPTION),
    }
}

struct OutputHandle {
    file: std::fs::File,
    frames_written: u64,
    channels: u16,
}

fn write_u32_le(file: &mut std::fs::File, value: u32) -> std::io::Result<()> {
    file.write_all(&value.to_le_bytes())
}

fn write_u16_le(file: &mut std::fs::File, value: u16) -> std::io::Result<()> {
    file.write_all(&value.to_le_bytes())
}

/// Writes the 44-byte WAV header with placeholder sizes; the real
/// sizes are patched by `patch_header` on `flush`/`close`.
fn write_header(file: &mut std::fs::File, format: OutputFormat) -> std::io::Result<()> {
    file.write_all(b"RIFF")?;
    write_u32_le(file, 0)?;
    file.write_all(b"WAVE")?;
    file.write_all(b"fmt ")?;
    write_u32_le(file, 16)?;
    write_u16_le(file, 1)?;
    write_u16_le(file, format.channels)?;
    write_u32_le(file, format.sample_rate)?;
    write_u32_le(file, format.sample_rate * u32::from(format.channels) * 2)?;
    write_u16_le(file, format.channels * 2)?;
    write_u16_le(file, 16)?;
    file.write_all(b"data")?;
    write_u32_le(file, 0)?;
    Ok(())
}

fn patch_header(handle: &mut OutputHandle) {
    let data_len = handle.frames_written * u64::from(handle.channels) * 2;
    if handle.file.seek(SeekFrom::Start(4)).is_err() {
        return;
    }
    if write_u32_le(
        &mut handle.file,
        u32::try_from(36 + data_len).unwrap_or(u32::MAX),
    )
    .is_err()
    {
        return;
    }
    if handle.file.seek(SeekFrom::Start(40)).is_err() {
        return;
    }
    let _ = write_u32_le(
        &mut handle.file,
        u32::try_from(data_len).unwrap_or(u32::MAX),
    );
    let _ = handle.file.seek(SeekFrom::End(0));
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn setting_path(services: *const HostServices) -> String {
    if services.is_null() {
        return "output.wav".to_owned();
    }
    // SAFETY: the host promises `services` points at a valid
    // `HostServices` table for this call.
    let services = unsafe { &*services };
    let Some(get_setting) = services.get_setting else {
        return "output.wav".to_owned();
    };
    let mut buf = [0u8; 256];
    let key = b"output_file";
    let written = get_setting(
        Str {
            ptr: key.as_ptr(),
            len: key.len() as u32,
        },
        buf.as_mut_ptr(),
        256,
    );
    if written <= 0 {
        return "output.wav".to_owned();
    }
    let len = (written as usize).min(buf.len());
    match std::str::from_utf8(&buf[..len]) {
        Ok(path) if !path.is_empty() => path.to_owned(),
        _ => "output.wav".to_owned(),
    }
}

extern "C" fn open(format: OutputFormat, services: *const HostServices) -> *mut c_void {
    let Ok(mut file) = std::fs::File::create(setting_path(services)) else {
        return std::ptr::null_mut();
    };
    if write_header(&mut file, format).is_err() {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(OutputHandle {
        file,
        frames_written: 0,
        channels: format.channels,
    }))
    .cast::<c_void>()
}

extern "C" fn write(handle: *mut c_void, samples: *const i16, frames: u32) {
    // SAFETY: `handle` came from this plugin's `open` and is still
    // open; `samples` has `frames * channels` readable samples.
    let handle = unsafe { &mut *handle.cast::<OutputHandle>() };
    let samples =
        unsafe { std::slice::from_raw_parts(samples, frames as usize * handle.channels as usize) };
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    if handle.file.write_all(&bytes).is_ok() {
        handle.frames_written += u64::from(frames);
    }
}

extern "C" fn flush(handle: *mut c_void) {
    // SAFETY: `handle` came from this plugin's `open` and is still
    // open.
    patch_header(unsafe { &mut *handle.cast::<OutputHandle>() });
}

extern "C" fn position(handle: *mut c_void) -> u64 {
    // SAFETY: `handle` came from this plugin's `open` and is still
    // open.
    (unsafe { &*handle.cast::<OutputHandle>() }).frames_written
}

extern "C" fn close(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: `handle` came from this plugin's `open` and has not
        // been closed yet.
        let mut handle = unsafe { Box::from_raw(handle.cast::<OutputHandle>()) };
        patch_header(&mut handle);
    }
}

struct TableHolder(OutputPlugin);

// SAFETY: the table is a const, never mutated after
// initialization; the host only reads it through the factory.
unsafe impl Sync for TableHolder {}

static TABLE: TableHolder = TableHolder(OutputPlugin {
    header: header(),
    open: Some(open),
    write: Some(write),
    flush: Some(flush),
    close: Some(close),
    position: Some(position),
});

/// Factory export for the output plugin.
#[unsafe(no_mangle)]
pub extern "C" fn wa_plugin_output() -> *const OutputPlugin {
    &raw const TABLE.0
}
