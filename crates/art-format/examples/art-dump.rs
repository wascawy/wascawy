// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Prints a summary of an `.art` file.
//!
//!   cargo run -p art-format --example art-dump -- drawing.art [--actions] [--points] [--raw out.bin]
//!
//! `--actions` lists every action; `--points` prints every stroke point;
//! `--raw` writes the decompressed document; `--images DIR` writes the
//! embedded images (paper texture, placed images) to DIR.

use std::collections::BTreeMap;

use art_format::{ActionKind, parse};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && (*i == 0 || args[i - 1] != "--images" && args[i - 1] != "--raw"))
        .map(|(_, a)| a)
    else {
        eprintln!("usage: art-dump <file.art> [--actions] [--raw out.bin]");
        std::process::exit(2);
    };
    let bytes = std::fs::read(path)?;

    if let Some(i) = args.iter().position(|a| a == "--raw") {
        let out = args.get(i + 1).ok_or("--raw needs an output path")?;
        let at = compressed_block_offset(&bytes).ok_or("can't locate compressed block")?;
        std::fs::write(out, art_format::decompress(&bytes[at..])?)?;
        eprintln!("wrote decompressed document to {out}");
    }

    let art = parse(&bytes)?;
    let d = &art.document;
    if let Some(i) = args.iter().position(|a| a == "--images") {
        let dir = std::path::Path::new(args.get(i + 1).ok_or("--images needs a directory")?);
        std::fs::create_dir_all(dir)?;
        for (n, img) in d.images.iter().enumerate() {
            let ext = match img.data.get(..4) {
                Some([0xff, 0xd8, ..]) => "jpg",
                Some([0x89, b'P', b'N', b'G']) => "png",
                _ => "bin",
            };
            let path = dir.join(format!("image{n}-kind{}.{ext}", img.kind));
            std::fs::write(&path, &img.data)?;
            eprintln!("wrote {}", path.display());
        }
    }
    println!("file: {path} ({} bytes)", bytes.len());
    println!("container: {:?} version {:#x}, {} pins", art.magic, art.container_version, art.pins.len());
    for pin in &art.pins {
        println!("  pin {:?} matrix {:?}", pin.name, pin.matrix);
    }
    println!(
        "document version {}, paper colour {:?}, texture {}, strength {}",
        d.version, d.background_color, d.paper_texture, d.paper_strength
    );
    println!(
        "unknown fields: 0x13 {}, 0x17 {}, 0x1b {}, 0x1f {}, 0x42 {}, 0x46 {:#x} ({}f)",
        d.unknown_13,
        d.unknown_17,
        d.unknown_1b,
        d.unknown_1f,
        d.unknown_42,
        d.unknown_46,
        f32::from_bits(d.unknown_46)
    );
    println!("pen: kind {} color {:?} {:?} eraser {}", d.pen.kind, d.pen.color, d.pen.settings, d.pen.is_eraser);
    println!("view zoom {}, matrix {:?}", d.view_zoom, d.view_matrix);
    println!("layers ({}), order {:?}:", d.layers.len(), d.layer_order);
    for (i, l) in d.layers.iter().enumerate() {
        println!("  #{i} {:?} visible {} opacity {} zoom {}, matrix {:?}", l.name, l.visible, l.opacity, l.zoom, l.matrix);
    }
    println!("images: {}", d.images.len());
    for (i, img) in d.images.iter().enumerate() {
        println!("  #{i} kind {} {} bytes, starts {:02x?}", img.kind, img.data.len(), &img.data[..img.data.len().min(4)]);
    }

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut points = 0;
    for a in &d.actions {
        if let ActionKind::Stroke(s) = &a.kind {
            points += s.len();
        }
        *counts.entry(kind_name(&a.kind)).or_default() += 1;
    }
    println!("actions: {} ({points} stroke points)", d.actions.len());
    for (name, n) in counts {
        println!("  {name}: {n}");
    }
    if args.iter().any(|a| a == "--points") {
        // One line per point: action index, x, y, pressure.
        for (i, a) in d.actions.iter().enumerate() {
            if let ActionKind::Stroke(s) = &a.kind {
                for (x, y, p) in s.points() {
                    println!("point {i} {x} {y} {p}");
                }
            }
        }
    }
    if args.iter().any(|a| a == "--actions") {
        for (i, a) in d.actions.iter().enumerate() {
            match &a.kind {
                ActionKind::Stroke(s) => println!("{i}: layer {} stroke, {} points, start {:?}", a.layer, s.len(), s.start),
                other => println!("{i}: layer {} {other:?}", a.layer),
            }
        }
    }
    for sk in &d.sketch_layers {
        println!("sketch layer {}: {} actions", sk.layer, sk.actions.len());
    }
    if !d.trailing.is_empty() {
        println!("trailing bytes: {:02x?}", d.trailing);
    }
    Ok(())
}

fn kind_name(kind: &ActionKind) -> &'static str {
    match kind {
        ActionKind::Stroke(_) => "stroke",
        ActionKind::Line(_) => "line",
        ActionKind::Polyline { .. } => "polyline",
        ActionKind::Rect { .. } => "rect",
        ActionKind::Ellipse { .. } => "ellipse",
        ActionKind::DrawImage { .. } => "draw_image",
        ActionKind::AddLayer(_) => "add_layer",
        ActionKind::MergeLayer { .. } => "merge_layer",
        ActionKind::LayerTransform { .. } => "layer_transform",
        ActionKind::Cut { .. } => "cut",
        ActionKind::Paste { .. } => "paste",
        ActionKind::PenTransform { .. } => "pen_transform",
        ActionKind::PenSettings { .. } => "pen_settings",
        ActionKind::PenColor(_) => "pen_color",
        ActionKind::PenEraser(_) => "pen_eraser",
    }
}

/// Re-walks the header to find where the compressed block starts.
fn compressed_block_offset(bytes: &[u8]) -> Option<usize> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let version = u32_at(4)?;
    let mut at = 8 + match version {
        v if v & 0xff == 0 => 0x08,
        0x81 => 0x1c,
        0x82 => 0x21,
        _ => return None,
    };
    if version == 0x82 {
        let pins = u32_at(at)?;
        at += 4;
        for _ in 0..pins {
            at += 64;
            at += 4 + u32_at(at)? as usize;
        }
    }
    Some(at + 4)
}
