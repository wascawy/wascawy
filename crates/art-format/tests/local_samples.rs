// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Parses every `.art` file in the repo's `testdata/` folder, plus the
//! uncommitted `samples/` folder when it's present (files with other
//! people's pictures, or your own drawings).

use std::path::{Path, PathBuf};

use art_format::{ActionKind, parse};

/// The `.art` files in testdata/ (which must exist) and samples/ (optional).
fn sample_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("testdata")).expect("testdata/ folder").map(|e| e.unwrap().path()).collect();
    if let Ok(entries) = std::fs::read_dir(root.join("samples")) {
        files.extend(entries.map(|e| e.unwrap().path()));
    }
    files.retain(|p| p.extension().is_some_and(|e| e == "art"));
    assert!(!files.is_empty(), "no .art files in testdata/");
    files
}

#[test]
fn all_local_samples_parse() {
    let mut checked = 0;
    for path in sample_files() {
        let bytes = std::fs::read(&path).unwrap();
        let art = parse(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(art.document.trailing.is_empty(), "{}: unparsed bytes at the end", path.display());
        for action in &art.document.actions {
            if let ActionKind::Stroke(stroke) = &action.kind {
                for (x, y, p) in stroke.points() {
                    assert!(x.is_finite() && y.is_finite(), "{}: bad point", path.display());
                    assert!((0.0..=1.0).contains(&p), "{}: pressure {p}", path.display());
                }
            }
        }
        checked += 1;
    }
    eprintln!("parsed {checked} sample files");
}

/// Writing must be the exact inverse of reading: the re-serialised body is
/// byte-identical to what Mischief wrote, and a full write → parse cycle
/// gives back the same document.
#[test]
fn all_local_samples_round_trip() {
    for path in sample_files() {
        let bytes = std::fs::read(&path).unwrap();
        let art = parse(&bytes).unwrap();

        // Body bytes: decompress the original block and compare.
        let block_at = bytes.len() - compressed_len(&bytes);
        let original_body = art_format::decompress(&bytes[block_at..]).unwrap();
        let ours = art_format::write_document(&art.document);
        if ours != original_body {
            let first = ours.iter().zip(&original_body).position(|(a, b)| a != b);
            panic!("{}: body differs (lengths {} vs {}, first difference at {first:?})", path.display(), ours.len(), original_body.len());
        }

        let rewritten = art_format::write(&art);
        assert_eq!(parse(&rewritten).unwrap(), art, "{}: write → parse changed the document", path.display());
    }
}

/// Length of the compressed block at the end of the file (it's the last
/// thing in the container, preceded by its length).
fn compressed_len(bytes: &[u8]) -> usize {
    // The block length field precedes the block; find it by scanning back
    // for a u32 equal to the bytes remaining after it.
    (4..bytes.len())
        .rev()
        .find(|&at| u32::from_le_bytes(bytes[at - 4..at].try_into().unwrap()) as usize == bytes.len() - at)
        .map(|at| bytes.len() - at)
        .expect("block length not found")
}
