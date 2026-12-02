//! Parses every `.art` file in the repo's `samples/` folder, if present.
//! That folder holds personal drawings and is not committed, so this test
//! passes trivially on machines without it.

use std::path::Path;

use art_format::{ActionKind, parse};

#[test]
fn all_local_samples_parse() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("no samples/ folder; skipping");
        return;
    };
    let mut checked = 0;
    for entry in entries {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "art") {
            continue;
        }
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
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "art") {
            continue;
        }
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
