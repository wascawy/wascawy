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
