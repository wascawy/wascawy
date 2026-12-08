// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Checks against output of the Python reference (`artparser.py`, m1el).

use art_format::*;

const EMPTY_ART: &[u8] = include_bytes!("data/empty.art");
/// The Python reference's decompressed output for `empty.art`.
const EMPTY_UNPACKED: &[u8] = include_bytes!("data/empty.unpacked.bin");
/// Offset of the compressed block in `empty.art` (container version 0x81).
const EMPTY_BLOCK_OFFSET: usize = 0x28;

#[test]
fn decompress_matches_python_reference() {
    let out = decompress(&EMPTY_ART[EMPTY_BLOCK_OFFSET..]).unwrap();
    assert_eq!(out.len(), 514);
    assert_eq!(out, EMPTY_UNPACKED);
}

/// `.art` compression is standard LZMA1 (lc=3, lp=0, pb=2). This block was
/// made by Python's `lzma` module from varied data (records, noise, runs,
/// long-distance repeats), so it covers code paths the empty sample doesn't.
#[test]
fn decompress_matches_standard_lzma() {
    let block = include_bytes!("data/lzma-mixed.block");
    let expected = include_bytes!("data/lzma-mixed.expected");
    let out = decompress(block).unwrap();
    assert_eq!(out.len(), expected.len());
    assert!(out == expected, "output differs from the LZMA input");
}

#[test]
fn parse_empty_document() {
    let art = parse(EMPTY_ART).unwrap();
    assert_eq!(art.magic, Magic::E9);
    assert_eq!(art.container_version, 0x81);
    assert_eq!(art.header_unknown.len(), 0x1c);
    assert!(art.pins.is_empty());

    let d = &art.document;
    assert_eq!(d.version, 2);
    assert_eq!(d.active_layer, 0);
    assert_eq!(d.background_color, Rgb { r: 220, g: 220, b: 220 });
    assert_eq!(d.paper_strength, 1.0);
    assert_eq!(d.paper_texture, 0);
    assert_eq!((d.unknown_13, d.unknown_17, d.unknown_1b, d.unknown_1f), (1, 1, 0, 0));
    assert_eq!(d.pen.kind, 1);
    assert_eq!(d.pen.color, Rgb { r: 105, g: 250, b: 206 });
    assert_eq!(d.pen.settings.noise, 0.2);
    assert_eq!(d.pen.settings.size, 46.270_367);
    assert_eq!(d.pen.settings.opacity, 0.8);
    assert!(!d.pen.is_eraser);
    assert_eq!(d.unknown_42, 4);
    assert_eq!(f32::from_bits(d.unknown_46), 1.0);
    assert_eq!(d.view_zoom, 1.0);
    assert_eq!(d.layer_order, vec![0]);
    assert_eq!(d.layers.len(), 1);
    assert_eq!(d.layers[0].name, "Layer 1");
    assert!(d.layers[0].visible);
    assert_eq!(d.layers[0].unknown_count, 392);
    assert!(d.images.is_empty());
    assert_eq!(d.actions, vec![Action { layer: 0, kind: ActionKind::AddLayer(0) }]);
    assert!(d.sketch_layers.is_empty());
    assert!(d.trailing.is_empty());
}

/// Builds a document body with one action appended to the empty sample.
fn document_with_action(action: &[u8]) -> Vec<u8> {
    let mut body = EMPTY_UNPACKED.to_vec();
    // The empty sample ends with: action count (1), the 0x08 action
    // (layer, code, argument), then the sketch-layer count (0).
    let actions_at = body.len() - 4 - 12 - 4;
    body.truncate(actions_at);
    body.extend_from_slice(&1u32.to_le_bytes());
    body.extend_from_slice(action);
    body.extend_from_slice(&0u32.to_le_bytes());
    body
}

fn le(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn stroke_steps_decode_signs_and_pressure() {
    let mut action = le(&[0, 0x01, 3]);
    for v in [10.0f32, 20.0, 0.5] {
        action.extend_from_slice(&v.to_le_bytes());
    }
    // Step 1: dx = +64, dy = -32, pressure = 0x3ff.
    let bits = 64 | (32 << 15) | (1 << 29) | (0b11 << 30);
    action.extend_from_slice(&(bits as u32).to_le_bytes());
    action.push(0xff);
    // Step 2: dx = -16, dy = +8, pressure = 0x280 (top bits 0b10, low byte 0x80).
    let bits = 16u32 | (1 << 14) | (8 << 15) | (0b10 << 30);
    action.extend_from_slice(&bits.to_le_bytes());
    action.push(0x80);

    let doc = parse_document(&document_with_action(&action)).unwrap();
    let ActionKind::Stroke(stroke) = &doc.actions[0].kind else {
        panic!("expected a stroke, got {:?}", doc.actions[0].kind);
    };
    assert_eq!(stroke.steps, vec![StrokeStep::new(64, -32, 0x3ff), StrokeStep::new(-16, 8, 0x280),]);
    let points: Vec<_> = stroke.points().collect();
    assert_eq!(points[0], (10.0, 20.0, 0.5));
    assert_eq!(points[1], (12.0, 19.0, 1.0));
    assert_eq!(points[2], (11.5, 19.25, 640.0 / 1023.0));
}

/// Pressure along a real stroke changes smoothly; the swapped bit order
/// used by older parsers made it jump by ~0.9 between neighbours.
#[test]
fn sample_pressure_is_continuous() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/brushes.art");
    let bytes = std::fs::read(path).unwrap();
    let doc = parse(&bytes).unwrap().document;
    for a in &doc.actions {
        if let ActionKind::Stroke(s) = &a.kind {
            let p: Vec<f64> = s.points().skip(1).map(|(_, _, p)| p).collect();
            let worst = p.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
            assert!(worst < 0.25, "pressure jumps by {worst}");
        }
    }
}

#[test]
fn unknown_action_reports_location() {
    let body = document_with_action(&le(&[0, 0x99, 0]));
    let err = parse_document(&body).unwrap_err();
    assert!(matches!(err, Error::UnknownAction { index: 0, code: 0x99, .. }), "{err}");
}

#[test]
fn rejects_bad_input_without_panicking() {
    assert!(matches!(parse(b"nope"), Err(Error::BadMagic(_))));
    for len in 0..EMPTY_ART.len() {
        assert!(parse(&EMPTY_ART[..len]).is_err(), "truncated to {len} bytes parsed");
    }
    // A huge declared size must fail cleanly, not allocate gigabytes.
    let mut huge = EMPTY_ART[EMPTY_BLOCK_OFFSET..].to_vec();
    huge[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decompress(&huge).is_err());
}

/// Code review finding 9: a body without the sketch-layer section (or
/// with bytes there that don't parse as one) writes back unchanged.
#[test]
fn bodies_without_a_sketch_section_round_trip() {
    let without = &EMPTY_UNPACKED[..EMPTY_UNPACKED.len() - 4]; // drop the sketch-layer count
    for tail in [&[][..], &[1, 2, 3][..]] {
        let body = [without, tail].concat();
        let d = parse_document(&body).unwrap();
        assert!(!d.sketch_section && d.sketch_layers.is_empty());
        assert_eq!(d.trailing, tail);
        assert_eq!(write_document(&d), body);
    }
    // With the section (even empty), it's kept.
    let d = parse_document(EMPTY_UNPACKED).unwrap();
    assert!(d.sketch_section);
    assert_eq!(write_document(&d), EMPTY_UNPACKED);
}

/// Code review finding 5: a body declaring far more than its size could
/// hold is refused before decoding, so a few bytes can't fill memory.
#[test]
fn implausible_decompressed_sizes_are_refused() {
    let mut block = compress(EMPTY_UNPACKED);
    assert_eq!(decompress(&block).unwrap(), EMPTY_UNPACKED);
    for declared in [u32::MAX, 100 << 20] {
        block[..4].copy_from_slice(&declared.to_le_bytes());
        let started = std::time::Instant::now();
        assert!(decompress(&block).is_err(), "{declared} bytes from {}", block.len());
        assert!(started.elapsed().as_secs_f64() < 0.1);
    }
}
