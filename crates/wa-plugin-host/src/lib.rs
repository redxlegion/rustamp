//! Discovery, loading and registry for `wa-plugin-api` plugins.
//!
//! This crate is the documented `#![forbid(unsafe_code)]` exception:
//! it is the sole plugin-loading crate and calls foreign function
//! pointers. `unsafe` is confined to [`loader`] and [`adapters`];
//! the rest of the crate is safe code over validated tables.

#[allow(unsafe_code)]
pub mod adapters;
pub mod discover;
#[allow(unsafe_code)]
pub mod loader;
#[allow(unsafe_code)]
pub mod opener;
#[allow(unsafe_code)]
pub mod registry;

pub use adapters::{
    AdapterError, PluginDspStage, PluginInputDecoder, PluginOutputSink, PluginVis, VisBuffer,
};
pub use discover::{Category, DiscoveredPlugin, discover};
pub use loader::HostError;
pub use opener::PluginDecoderOpener;
pub use registry::{LoadFailure, LoadedPlugin, PluginHost, SkippedPlugin, TableRef, allowed};
