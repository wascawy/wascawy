// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Wascawy's drawing engine: replays Mischief documents and renders them.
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
pub mod playback;
pub mod pressure;
pub mod render;
pub mod replay;
pub mod thumbnail;
