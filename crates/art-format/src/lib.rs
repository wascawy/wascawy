// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reader for Mischief `.art` drawing files.
//!
//! An `.art` file is a short header followed by a compressed document.
//! The document holds canvas settings, layers, embedded images and an
//! action log: every stroke and edit in the order it was made. Replaying
//! the log reproduces the drawing.
//!
//! ```no_run
//! let bytes = std::fs::read("drawing.art")?;
//! let art = art_format::parse(&bytes)?;
//! println!("{} actions", art.document.actions.len());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! [`write`] is the inverse of [`parse`]: parse → write → parse gives the
//! same document, with the same body bytes.
//!
//! Format notes live in `docs/art-format.md`. Credits: NOTICE.md.

mod compress;
mod decompress;
mod model;
mod parse;
mod write;

pub use compress::compress;
pub use decompress::decompress;
pub use model::*;
pub use parse::{parse, parse_document};
pub use write::{write, write_document};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadMagic([u8; 4]),
    UnknownVersion(u32),
    Truncated { section: &'static str, offset: usize, wanted: usize },
    BadCount { section: &'static str, offset: usize, count: usize },
    Decompress(&'static str),
    UnknownAction { index: usize, offset: usize, code: u32 },
    EmptyStroke { index: usize, offset: usize },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadMagic(m) => write!(f, "not an .art file (magic {m:02x?})"),
            Error::UnknownVersion(v) => write!(f, "unknown .art container version {v:#x}"),
            Error::Truncated { section, offset, wanted } => {
                write!(f, "{section} ends early: wanted {wanted} bytes at offset {offset:#x}")
            }
            Error::BadCount { section, offset, count } => {
                write!(f, "{section}: count {count} at offset {offset:#x} exceeds the data left")
            }
            Error::Decompress(why) => write!(f, "decompression failed: {why}"),
            Error::UnknownAction { index, offset, code } => {
                write!(f, "action #{index} at offset {offset:#x} has unknown code {code:#x}")
            }
            Error::EmptyStroke { index, offset } => {
                write!(f, "action #{index} at offset {offset:#x} is a stroke with no points")
            }
        }
    }
}

impl std::error::Error for Error {}
