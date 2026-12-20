//! Desktop interface for winamp-rs.
//!
//! The interface is a retained model rendered through the [`Canvas`] trait. This crate
//! ships the CPU rasteriser that ADR-0008 specifies as the software backend; it is used
//! for tests, snapshots and window presentation.

#![forbid(unsafe_code)]

pub mod canvas;
pub mod error;
pub mod font;
pub mod snapshot;
pub mod software;

pub use canvas::{Canvas, Color, Rect, Sprite};
pub use error::UiError;
pub use snapshot::encode_png;
pub use software::SoftwareCanvas;
