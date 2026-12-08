// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Parser for the `.art` container and the decompressed document.
//! Layout follows m1el's `artparser.py` (MIT, see NOTICE.md).

use crate::Error;
use crate::decompress::decompress;
use crate::model::*;

const MAGIC_E9: [u8; 4] = [0xc5, 0xb3, 0x8b, 0xe9];
const MAGIC_E7: [u8; 4] = [0xc5, 0xb3, 0x8b, 0xe7];

/// Layer names are stored in a fixed 256-byte, NUL-padded field.
const LAYER_NAME_LEN: usize = 256;

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    /// Which part of the file this reader covers, for error messages.
    section: &'static str,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], section: &'static str) -> Self {
        Reader { data, pos: 0, section }
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len());
        let Some(end) = end else {
            return Err(Error::Truncated { section: self.section, offset: self.pos, wanted: n });
        };
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.bytes(N)?.try_into().expect("length checked"))
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn f32(&mut self) -> Result<f32, Error> {
        Ok(f32::from_le_bytes(self.array()?))
    }

    fn rgb(&mut self) -> Result<Rgb, Error> {
        let [r, g, b] = self.array()?;
        Ok(Rgb { r, g, b })
    }

    fn matrix(&mut self) -> Result<Matrix, Error> {
        let mut m = [0.0; 16];
        for v in &mut m {
            *v = self.f32()?;
        }
        Ok(m)
    }

    fn rect(&mut self) -> Result<[f32; 4], Error> {
        Ok([self.f32()?, self.f32()?, self.f32()?, self.f32()?])
    }

    /// A `u32` count, checked against the bytes left so a corrupt count
    /// can't trigger a huge allocation.
    fn count(&mut self, min_item_size: usize) -> Result<usize, Error> {
        let offset = self.pos;
        let n = self.u32()? as usize;
        let remaining = self.data.len() - self.pos;
        if n.saturating_mul(min_item_size.max(1)) > remaining {
            return Err(Error::BadCount { section: self.section, offset, count: n });
        }
        Ok(n)
    }

    fn shape_point(&mut self) -> Result<ShapePoint, Error> {
        Ok(ShapePoint { x: self.f32()?, y: self.f32()?, pressure: self.f32()? })
    }
}

/// Text stored with a fixed size or length prefix, cut at the first NUL.
/// Invalid UTF-8 is replaced rather than rejected.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Parses a complete `.art` file.
pub fn parse(file: &[u8]) -> Result<ArtFile, Error> {
    let mut r = Reader::new(file, "header");
    let magic = match r.array::<4>()? {
        MAGIC_E9 => Magic::E9,
        MAGIC_E7 => Magic::E7,
        other => return Err(Error::BadMagic(other)),
    };
    let container_version = r.u32()?;
    let unknown_len = match container_version {
        v if v & 0xff == 0 => 0x08,
        0x81 => 0x1c,
        0x82 => 0x21,
        v => return Err(Error::UnknownVersion(v)),
    };
    let header_unknown = r.bytes(unknown_len)?.to_vec();

    let mut pins = Vec::new();
    if container_version == 0x82 {
        let n = r.count(0x44)?;
        for _ in 0..n {
            let matrix = r.matrix()?;
            let name_len = r.u32()? as usize;
            let name_bytes = r.bytes(name_len)?.to_vec();
            pins.push(Pin { matrix, name: text(&name_bytes).trim().to_string(), name_bytes });
        }
    }

    let compressed_len = r.u32()? as usize;
    let compressed = r.bytes(compressed_len)?;
    let body = decompress(compressed)?;
    let document = parse_document(&body)?;

    Ok(ArtFile { magic, container_version, header_unknown, pins, document })
}

/// Parses an already-decompressed document body.
pub fn parse_document(body: &[u8]) -> Result<Document, Error> {
    let mut r = Reader::new(body, "document");
    let version = r.u32()?;
    let active_layer = r.u32()?;
    let paper_texture = r.u32()?;
    let background_color = r.rgb()?;
    let paper_strength = r.f32()?;
    let unknown_13 = r.u32()?;
    let unknown_17 = r.u32()?;
    let unknown_1b = r.u32()?;
    let unknown_1f = r.u32()?;
    let pen = Pen { kind: r.u32()?, color: r.rgb()?, settings: pen_settings(&mut r)?, is_eraser: r.u32()? != 0 };
    let unknown_42 = r.u32()?;
    let unknown_46 = r.u32()?;
    let view_matrix = r.matrix()?;
    let view_zoom = r.f32()?;

    let n = r.count(4)?;
    let layer_order = (0..n).map(|_| r.u32()).collect::<Result<_, _>>()?;

    let n = r.count(4 + 4 + LAYER_NAME_LEN + 4 + 64 + 4)?;
    let mut layers = Vec::with_capacity(n);
    for _ in 0..n {
        let visible = r.u32()? != 0;
        let opacity = r.f32()?;
        let name_bytes = r.bytes(LAYER_NAME_LEN)?.to_vec();
        layers.push(Layer {
            visible,
            opacity,
            name: text(&name_bytes),
            name_bytes,
            unknown_count: r.u32()?,
            matrix: r.matrix()?,
            zoom: r.f32()?,
        });
    }

    let n = r.count(8)?;
    let mut images = Vec::with_capacity(n);
    for _ in 0..n {
        let kind = r.u32()?;
        let len = r.u32()? as usize;
        images.push(Image { kind, data: r.bytes(len)?.to_vec() });
    }

    let n = r.count(8)?;
    let mut actions = Vec::with_capacity(n);
    for index in 0..n {
        actions.push(action(&mut r, index)?);
    }

    // Older or unusual files may not have the sketch-layer section; keep
    // whatever doesn't parse as raw bytes rather than failing.
    let before_sketch = r.pos;
    let (sketch, sketch_section) = match sketch_layers(&mut r) {
        Ok(layers) => (layers, true),
        Err(_) => {
            r.pos = before_sketch;
            (Vec::new(), false)
        }
    };
    let trailing = r.data[r.pos..].to_vec();
    Ok(Document {
        version,
        active_layer,
        paper_texture,
        background_color,
        paper_strength,
        unknown_13,
        unknown_17,
        unknown_1b,
        unknown_1f,
        pen,
        unknown_42,
        unknown_46,
        view_matrix,
        view_zoom,
        layer_order,
        layers,
        images,
        actions,
        sketch_layers: sketch,
        sketch_section,
        trailing,
    })
}

fn pen_settings(r: &mut Reader) -> Result<PenSettings, Error> {
    Ok(PenSettings { noise: r.f32()?, size: r.f32()?, size_min: r.f32()?, opacity: r.f32()?, opacity_min: r.f32()? })
}

fn action(r: &mut Reader, index: usize) -> Result<Action, Error> {
    let offset = r.pos;
    let layer = r.u32()?;
    let kind = action_kind(r, index, offset)?;
    Ok(Action { layer, kind })
}

/// An action's code and payload (`offset` is where the action began, for
/// error messages).
fn action_kind(r: &mut Reader, index: usize, offset: usize) -> Result<ActionKind, Error> {
    let code = r.u32()?;
    let kind = match code {
        0x01 => ActionKind::Stroke(stroke(r, index, offset)?),
        0x02 => ActionKind::Line([r.shape_point()?, r.shape_point()?]),
        0x03 | 0x04 => {
            let n = r.count(12)?;
            let points = (0..n).map(|_| r.shape_point()).collect::<Result<_, _>>()?;
            ActionKind::Polyline { code, points }
        }
        0x05 => ActionKind::Rect { x: r.f32()?, y: r.f32()?, w: r.f32()?, h: r.f32()?, angle: r.f32()? },
        0x06 => ActionKind::Ellipse { cx: r.f32()?, cy: r.f32()?, w: r.f32()?, h: r.f32()?, angle: r.f32()? },
        0x07 => ActionKind::DrawImage {
            dst_center: [r.f32()?, r.f32()?],
            dst_size: [r.f32()?, r.f32()?],
            unknown: r.u32()?,
            src_size: [r.u32()?, r.u32()?],
            image_id: r.u32()?,
        },
        0x08 => ActionKind::AddLayer(r.u32()?),
        0x0c => ActionKind::MergeLayer {
            from_layer: r.u32()?,
            opacity_src: r.f32()?,
            opacity_dst: r.f32()?,
            matrix: r.matrix()?,
            zoom: r.f32()?,
        },
        0x0d => ActionKind::LayerTransform { matrix: r.matrix()?, zoom: r.f32()? },
        0x0e => ActionKind::Cut { rect: r.rect()? },
        0x0f => ActionKind::Paste {
            from_layer: r.u32()?,
            rect: r.rect()?,
            matrix1: r.matrix()?,
            zoom1: r.f32()?,
            matrix2: r.matrix()?,
            zoom2: r.f32()?,
        },
        0x33 => ActionKind::PenTransform { matrix: r.matrix()?, zoom: r.f32()? },
        0x34 => ActionKind::PenSettings { kind: r.u32()?, settings: pen_settings(r)? },
        0x35 => ActionKind::PenColor(r.rgb()?),
        0x36 => ActionKind::PenEraser(r.u32()? != 0),
        // Action sizes aren't stored, so an unknown code means we can't
        // find the next action. Stop with enough detail to investigate.
        _ => return Err(Error::UnknownAction { index, offset, code }),
    };
    Ok(kind)
}

/// The section after the action list: the contents of "sketch layers",
/// the hidden layers that hold copies of strokes cut or copied with the
/// selection tool. Each entry is a layer index and its actions, stored
/// without the per-action layer field.
fn sketch_layers(r: &mut Reader) -> Result<Vec<SketchLayer>, Error> {
    let n = r.count(8)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let layer = r.u32()?;
        let count = r.count(4)?;
        let mut actions = Vec::with_capacity(count);
        for index in 0..count {
            let offset = r.pos;
            actions.push(action_kind(r, index, offset)?);
        }
        out.push(SketchLayer { layer, actions });
    }
    Ok(out)
}

/// Stroke step layout (5 bytes): a `u32` then a `u8`.
/// - bits 0..14: |dx|, bit 14: dx negative
/// - bits 15..29: |dy|, bit 29: dy negative
/// - 10-bit pressure: bits 30..32 are the top 2 bits, the `u8` the low 8.
///   (m1el's parsers have these swapped; that makes pressure jump between
///   neighbouring points, which renders as blobs and necks.)
fn stroke(r: &mut Reader, index: usize, offset: usize) -> Result<Stroke, Error> {
    let count = r.count(5)?;
    if count == 0 {
        // Neither reference agrees on whether a first point follows, and
        // no sample has shown it. Fail loudly rather than misread.
        return Err(Error::EmptyStroke { index, offset });
    }
    let start = r.shape_point()?;
    let mut steps = Vec::with_capacity(count - 1);
    for _ in 1..count {
        let bits = r.u32()?;
        let low = r.u8()? as u16;
        let magnitude_x = (bits & 0x3fff) as i16;
        let magnitude_y = ((bits >> 15) & 0x3fff) as i16;
        let (neg_x, neg_y) = (bits & (1 << 14) != 0, bits & (1 << 29) != 0);
        steps.push(StrokeStep {
            dx: if neg_x { -magnitude_x } else { magnitude_x },
            dy: if neg_y { -magnitude_y } else { magnitude_y },
            pressure: ((bits >> 30) as u16) << 8 | low,
            sign_bits: neg_x as u8 | (neg_y as u8) << 1,
        });
    }
    Ok(Stroke { start, steps })
}
