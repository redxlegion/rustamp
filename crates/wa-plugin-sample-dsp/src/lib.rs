//! Sample DSP plugin: a constant gain effect. The gain in decibels
//! is read from the `gain_db` host setting at `create` (default 0).
//!
//! Sample plugins are plugin code: they dereference the buffers the
//! host hands them, so this crate opts out of the workspace
//! `unsafe_code` warning.

#![allow(unsafe_code)]

use std::ffi::c_void;

use wa_plugin_api::{ABI_VERSION, DspPlugin, HostServices, PluginHeader, Str};

static ID: &[u8] = b"sample-dsp";
static NAME: &[u8] = b"Sample DSP";
static DESCRIPTION: &[u8] = b"Constant gain effect";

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
        struct_size: std::mem::size_of::<DspPlugin>() as u32,
        id: str_of(ID),
        name: str_of(NAME),
        description: str_of(DESCRIPTION),
    }
}

struct DspInstance {
    gain: f32,
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn setting_f32(services: *const HostServices, key: &[u8], default: f32) -> f32 {
    if services.is_null() {
        return default;
    }
    // SAFETY: the host promises `services` points at a valid
    // `HostServices` table for this call.
    let services = unsafe { &*services };
    let Some(get_setting) = services.get_setting else {
        return default;
    };
    let mut buf = [0u8; 64];
    let written = get_setting(
        Str {
            ptr: key.as_ptr(),
            len: key.len() as u32,
        },
        buf.as_mut_ptr(),
        64,
    );
    if written <= 0 {
        return default;
    }
    let len = (written as usize).min(buf.len());
    match std::str::from_utf8(&buf[..len]) {
        Ok(text) => text.parse::<f32>().unwrap_or(default),
        Err(_) => default,
    }
}

extern "C" fn create(services: *const HostServices) -> *mut c_void {
    let gain_db = setting_f32(services, b"gain_db", 0.0);
    Box::into_raw(Box::new(DspInstance {
        gain: 10f32.powf(gain_db / 20.0),
    }))
    .cast::<c_void>()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
extern "C" fn process(
    instance: *mut c_void,
    samples: *mut i16,
    frames: u32,
    channels: u32,
    _sample_rate: u32,
) -> u32 {
    // SAFETY: `instance` came from this plugin's `create` and is
    // still alive; `samples` has `frames * channels` writable
    // samples.
    let instance = unsafe { &*instance.cast::<DspInstance>() };
    let slice =
        unsafe { std::slice::from_raw_parts_mut(samples, frames as usize * channels as usize) };
    for sample in slice {
        let scaled = f32::from(*sample) * instance.gain;
        *sample = scaled.clamp(-32768.0, 32767.0) as i16;
    }
    frames
}

extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() {
        // SAFETY: `instance` came from this plugin's `create` and has
        // not been destroyed yet.
        drop(unsafe { Box::from_raw(instance.cast::<DspInstance>()) });
    }
}

struct TableHolder(DspPlugin);

// SAFETY: the table is a const, never mutated after
// initialization; the host only reads it through the factory.
unsafe impl Sync for TableHolder {}

static TABLE: TableHolder = TableHolder(DspPlugin {
    header: header(),
    create: Some(create),
    process: Some(process),
    destroy: Some(destroy),
});

/// Factory export for the DSP plugin.
#[unsafe(no_mangle)]
pub extern "C" fn wa_plugin_dsp() -> *const DspPlugin {
    &raw const TABLE.0
}
