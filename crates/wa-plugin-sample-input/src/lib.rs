//! Sample input plugin: decodes `.p16` files — raw interleaved
//! s16le stereo PCM at 44.1 kHz, no header.
//!
//! Sample plugins are plugin code: they dereference the buffers the
//! host hands them, so this crate opts out of the workspace
//! `unsafe_code` warning.

#![allow(unsafe_code)]

use std::ffi::c_void;

use wa_plugin_api::{ABI_VERSION, InputFormat, InputPlugin, PluginHeader, Str};

static ID: &[u8] = b"sample-input";
static NAME: &[u8] = b"Sample input";
static DESCRIPTION: &[u8] = b"Decodes .p16 raw s16le stereo files";
static EXTENSIONS: &[u8] = b"p16";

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
        struct_size: std::mem::size_of::<InputPlugin>() as u32,
        id: str_of(ID),
        name: str_of(NAME),
        description: str_of(DESCRIPTION),
    }
}

struct InputHandle {
    data: Vec<u8>,
    position: usize,
}

extern "C" fn open(path: Str) -> *mut c_void {
    if path.ptr.is_null() || path.len == 0 {
        return std::ptr::null_mut();
    }
    // SAFETY: the host promises `path.ptr` points to `path.len` bytes
    // of UTF-8 for this call.
    let bytes = unsafe { std::slice::from_raw_parts(path.ptr, path.len as usize) };
    let Ok(path_str) = std::str::from_utf8(bytes) else {
        return std::ptr::null_mut();
    };
    let Ok(data) = std::fs::read(path_str) else {
        return std::ptr::null_mut();
    };
    Box::into_raw(Box::new(InputHandle { data, position: 0 })).cast::<c_void>()
}

extern "C" fn format(handle: *mut c_void) -> InputFormat {
    // SAFETY: `handle` came from this plugin's `open` and is still
    // open.
    let handle = unsafe { &*handle.cast::<InputHandle>() };
    InputFormat {
        sample_rate: 44_100,
        channels: 2,
        frames: (handle.data.len() / 4) as u64,
    }
}

#[allow(clippy::cast_possible_truncation)]
extern "C" fn read(handle: *mut c_void, buf: *mut i16, frames: u32) -> u32 {
    // SAFETY: `handle` came from this plugin's `open` and is still
    // open; `buf` has `frames * 2` writable samples.
    let handle = unsafe { &mut *handle.cast::<InputHandle>() };
    let available = handle.data.len().saturating_sub(handle.position) / 4;
    let frames = (frames as usize).min(available);
    let out = unsafe { std::slice::from_raw_parts_mut(buf, frames * 2) };
    for (index, sample) in out.iter_mut().enumerate() {
        let offset = handle.position + index * 2;
        *sample = i16::from_le_bytes([handle.data[offset], handle.data[offset + 1]]);
    }
    handle.position += frames * 4;
    frames as u32
}

#[allow(clippy::cast_possible_truncation)]
extern "C" fn seek(handle: *mut c_void, frame: u64) -> bool {
    // SAFETY: `handle` came from this plugin's `open` and is still
    // open.
    let handle = unsafe { &mut *handle.cast::<InputHandle>() };
    let byte = frame as usize * 4;
    if byte > handle.data.len() {
        return false;
    }
    handle.position = byte;
    true
}

extern "C" fn close(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: `handle` came from this plugin's `open` and has not
        // been closed yet.
        drop(unsafe { Box::from_raw(handle.cast::<InputHandle>()) });
    }
}

struct TableHolder(InputPlugin);

// SAFETY: the table is a const, never mutated after
// initialization; the host only reads it through the factory.
unsafe impl Sync for TableHolder {}

static TABLE: TableHolder = TableHolder(InputPlugin {
    header: header(),
    extensions: str_of(EXTENSIONS),
    open: Some(open),
    format: Some(format),
    read: Some(read),
    seek: Some(seek),
    close: Some(close),
});

/// Factory export for the input plugin.
#[unsafe(no_mangle)]
pub extern "C" fn wa_plugin_input() -> *const InputPlugin {
    &raw const TABLE.0
}
