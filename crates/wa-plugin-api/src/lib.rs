//! Versioned C ABI for winamp-rs plugins.
//!
//! `wa-plugin-api` defines the `#[repr(C)]` tables for the five plugin
//! categories — input, output, DSP, vis and general — plus the
//! host-services table plugins call back through. Plugin strings are
//! UTF-8 `(ptr, len)` pairs and function pointers are `extern "C"`; the
//! host validates `abi_version` and `struct_size` ([`validate_header`]
//! and the per-table `validate_*` functions) before any call.
//!
//! This crate only defines the layout: callers dereference the tables
//! and call the function pointers, so the crate itself contains no
//! `unsafe` code.

#![forbid(unsafe_code)]

pub mod tables;
pub mod validate;

pub use tables::{
    ABI_VERSION, DSP_EXPORT, DspFactory, DspPlugin, GENERAL_EXPORT, GeneralFactory, GeneralPlugin,
    HostServices, INPUT_EXPORT, InputFactory, InputFormat, InputPlugin, OUTPUT_EXPORT,
    OutputFactory, OutputFormat, OutputPlugin, PluginHeader, Str, VIS_EXPORT, VisFactory,
    VisPlugin,
};
pub use validate::{
    PluginError, validate_dsp, validate_general, validate_header, validate_input, validate_output,
    validate_vis,
};
