//! Kurrawong's drawing engine: replays Mischief documents and renders them.
//!
//! For now this holds the CPU reference renderer used to compare against
//! images exported from Mischief (`examples/art-compare.rs`).

pub mod affine;
pub mod compare;
pub mod editor;
pub mod geometry;
pub mod gpu;
pub mod image;
pub mod paper;
pub mod render;
pub mod replay;
pub mod thumbnail;
