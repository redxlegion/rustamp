//! Sample vis plugin: draws 64 spectrum bars across the buffer with
//! `services.draw_rect`.
//!
//! Sample plugins are plugin code: they dereference the buffers the
//! host hands them, so this crate opts out of the workspace
//! `unsafe_code` warning.

#![allow(unsafe_code)]

use std::ffi::c_void;

use wa_plugin_api::{ABI_VERSION, HostServices, PluginHeader, Str, VisPlugin};

static ID: &[u8] = b"sample-vis";
static NAME: &[u8] = b"Sample vis";
static DESCRIPTION: &[u8] = b"Draws spectrum bars";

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
        struct_size: std::mem::size_of::<VisPlugin>() as u32,
        id: str_of(ID),
        name: str_of(NAME),
        description: str_of(DESCRIPTION),
    }
}

struct VisInstance;

extern "C" fn create(_services: *const HostServices) -> *mut c_void {
    Box::into_raw(Box::new(VisInstance)).cast::<c_void>()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
extern "C" fn render(
    _instance: *mut c_void,
    spectrum: *const f32,
    _waveform: *const f32,
    services: *const HostServices,
) {
    if services.is_null() {
        return;
    }
    // SAFETY: the host promises `services` points at a valid
    // `HostServices` table for this call.
    let services = unsafe { &*services };
    if let Some(clear) = services.clear {
        clear(0, 0, 0, 255);
    }
    let Some(draw_rect) = services.draw_rect else {
        return;
    };
    // SAFETY: the host promises `spectrum` points at `[2][576]` floats
    // for this call.
    let spectrum = unsafe { std::slice::from_raw_parts(spectrum, 2 * 576) };
    // 64 bars sampled evenly from channel 0, each 4 px wide with a
    // 1 px gap, full height at value 1.0.
    for bar in 0..64u32 {
        let value = spectrum[(bar * 9) as usize].clamp(0.0, 1.0);
        let height = (value * 200.0) as u32;
        if height > 0 {
            draw_rect(bar * 5, 200 - height, 4, height, 255, 0, 0, 255);
        }
    }
}

extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() {
        // SAFETY: `instance` came from this plugin's `create` and has
        // not been destroyed yet.
        drop(unsafe { Box::from_raw(instance.cast::<VisInstance>()) });
    }
}

struct TableHolder(VisPlugin);

// SAFETY: the table is a const, never mutated after
// initialization; the host only reads it through the factory.
unsafe impl Sync for TableHolder {}

static TABLE: TableHolder = TableHolder(VisPlugin {
    header: header(),
    create: Some(create),
    render: Some(render),
    destroy: Some(destroy),
});

/// Factory export for the vis plugin.
#[unsafe(no_mangle)]
pub extern "C" fn wa_plugin_vis() -> *const VisPlugin {
    &raw const TABLE.0
}
