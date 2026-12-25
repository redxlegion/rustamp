//! Sample general plugin: lifecycle only. `init` logs a message
//! through the host services; `quit` is a no-op.
//!
//! Sample plugins are plugin code: they dereference the buffers the
//! host hands them, so this crate opts out of the workspace
//! `unsafe_code` warning.

#![allow(unsafe_code)]

use wa_plugin_api::{ABI_VERSION, GeneralPlugin, HostServices, PluginHeader, Str};

static ID: &[u8] = b"sample-general";
static NAME: &[u8] = b"Sample general";
static DESCRIPTION: &[u8] = b"Lifecycle-only general plugin";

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
        struct_size: std::mem::size_of::<GeneralPlugin>() as u32,
        id: str_of(ID),
        name: str_of(NAME),
        description: str_of(DESCRIPTION),
    }
}

#[allow(clippy::cast_possible_truncation)]
extern "C" fn init(services: *const HostServices) -> i32 {
    if !services.is_null() {
        // SAFETY: the host promises `services` points at a valid
        // `HostServices` table for this call.
        let services = unsafe { &*services };
        if let Some(log) = services.log {
            let msg = b"sample-general: init";
            log(
                2,
                Str {
                    ptr: msg.as_ptr(),
                    len: msg.len() as u32,
                },
            );
        }
    }
    0
}

extern "C" fn quit() {}

struct TableHolder(GeneralPlugin);

// SAFETY: the table is a const, never mutated after
// initialization; the host only reads it through the factory.
unsafe impl Sync for TableHolder {}

static TABLE: TableHolder = TableHolder(GeneralPlugin {
    header: header(),
    init: Some(init),
    quit: Some(quit),
});

/// Factory export for the general plugin.
#[unsafe(no_mangle)]
pub extern "C" fn wa_plugin_general() -> *const GeneralPlugin {
    &raw const TABLE.0
}
