// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Writer for `.art` files: the exact inverse of `parse`, so that
//! parse → write → parse gives the same document and the same body bytes.

use crate::compress::compress;
use crate::model::*;

#[derive(Default)]
struct Writer {
    out: Vec<u8>,
}

impl Writer {
    fn bytes(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
    }
    fn u8(&mut self, v: u8) {
        self.out.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.bytes(&v.to_le_bytes());
    }
    fn bool(&mut self, v: bool) {
        self.u32(v as u32);
    }
    fn rgb(&mut self, c: Rgb) {
        self.bytes(&[c.r, c.g, c.b]);
    }
    fn matrix(&mut self, m: &Matrix) {
        m.iter().for_each(|&v| self.f32(v));
    }
    fn rect(&mut self, r: &[f32; 4]) {
        r.iter().for_each(|&v| self.f32(v));
    }
    fn count(&mut self, n: usize) {
        self.u32(n as u32);
    }
    fn shape_point(&mut self, p: &ShapePoint) {
        self.f32(p.x);
        self.f32(p.y);
        self.f32(p.pressure);
    }
    fn pen_settings(&mut self, s: &PenSettings) {
        for v in [s.noise, s.size, s.size_min, s.opacity, s.opacity_min] {
            self.f32(v);
        }
    }
}

/// Writes a complete `.art` file.
pub fn write(art: &ArtFile) -> Vec<u8> {
    let mut w = Writer::default();
    w.bytes(match art.magic {
        Magic::E9 => &[0xc5, 0xb3, 0x8b, 0xe9],
        Magic::E7 => &[0xc5, 0xb3, 0x8b, 0xe7],
    });
    w.u32(art.container_version);
    w.bytes(&art.header_unknown);
    if art.container_version == 0x82 {
        w.count(art.pins.len());
        for pin in &art.pins {
            w.matrix(&pin.matrix);
            w.count(pin.name_bytes.len());
            w.bytes(&pin.name_bytes);
        }
    }
    let block = compress(&write_document(&art.document));
    w.count(block.len());
    w.bytes(&block);
    w.out
}

/// Writes the decompressed document body.
pub fn write_document(d: &Document) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(d.version);
    w.u32(d.active_layer);
    w.u32(d.paper_texture);
    w.rgb(d.background_color);
    w.f32(d.paper_strength);
    for v in [d.unknown_13, d.unknown_17, d.unknown_1b, d.unknown_1f] {
        w.u32(v);
    }
    w.u32(d.pen.kind);
    w.rgb(d.pen.color);
    w.pen_settings(&d.pen.settings);
    w.bool(d.pen.is_eraser);
    w.u32(d.unknown_42);
    w.u32(d.unknown_46);
    w.matrix(&d.view_matrix);
    w.f32(d.view_zoom);

    w.count(d.layer_order.len());
    d.layer_order.iter().for_each(|&i| w.u32(i));

    w.count(d.layers.len());
    for l in &d.layers {
        w.bool(l.visible);
        w.f32(l.opacity);
        w.bytes(&l.name_bytes);
        w.u32(l.unknown_count);
        w.matrix(&l.matrix);
        w.f32(l.zoom);
    }

    w.count(d.images.len());
    for img in &d.images {
        w.u32(img.kind);
        w.count(img.data.len());
        w.bytes(&img.data);
    }

    w.count(d.actions.len());
    for a in &d.actions {
        w.u32(a.layer);
        action_kind(&mut w, &a.kind);
    }

    if d.sketch_section || !d.sketch_layers.is_empty() {
        w.count(d.sketch_layers.len());
        for sk in &d.sketch_layers {
            w.u32(sk.layer);
            w.count(sk.actions.len());
            sk.actions.iter().for_each(|k| action_kind(&mut w, k));
        }
    }
    w.bytes(&d.trailing);
    w.out
}

fn action_kind(w: &mut Writer, kind: &ActionKind) {
    match kind {
        ActionKind::Stroke(s) => {
            w.u32(0x01);
            w.count(s.steps.len() + 1);
            w.shape_point(&s.start);
            for step in &s.steps {
                let mut bits = step.dx.unsigned_abs() as u32 & 0x3fff;
                if step.sign_bits & 1 != 0 {
                    bits |= 1 << 14;
                }
                bits |= (step.dy.unsigned_abs() as u32 & 0x3fff) << 15;
                if step.sign_bits & 2 != 0 {
                    bits |= 1 << 29;
                }
                bits |= ((step.pressure >> 8) as u32 & 0b11) << 30;
                w.u32(bits);
                w.u8(step.pressure as u8);
            }
        }
        ActionKind::Line(points) => {
            w.u32(0x02);
            points.iter().for_each(|p| w.shape_point(p));
        }
        ActionKind::Polyline { code, points } => {
            w.u32(*code);
            w.count(points.len());
            points.iter().for_each(|p| w.shape_point(p));
        }
        ActionKind::Rect { x, y, w: width, h, angle } => {
            w.u32(0x05);
            [*x, *y, *width, *h, *angle].iter().for_each(|&v| w.f32(v));
        }
        ActionKind::Ellipse { cx, cy, w: width, h, angle } => {
            w.u32(0x06);
            [*cx, *cy, *width, *h, *angle].iter().for_each(|&v| w.f32(v));
        }
        ActionKind::DrawImage { dst_center, dst_size, unknown, src_size, image_id } => {
            w.u32(0x07);
            dst_center.iter().chain(dst_size).for_each(|&v| w.f32(v));
            w.u32(*unknown);
            src_size.iter().for_each(|&v| w.u32(v));
            w.u32(*image_id);
        }
        ActionKind::AddLayer(v) => {
            w.u32(0x08);
            w.u32(*v);
        }
        ActionKind::MergeLayer { from_layer, opacity_src, opacity_dst, matrix, zoom } => {
            w.u32(0x0c);
            w.u32(*from_layer);
            w.f32(*opacity_src);
            w.f32(*opacity_dst);
            w.matrix(matrix);
            w.f32(*zoom);
        }
        ActionKind::LayerTransform { matrix, zoom } => {
            w.u32(0x0d);
            w.matrix(matrix);
            w.f32(*zoom);
        }
        ActionKind::Cut { rect } => {
            w.u32(0x0e);
            w.rect(rect);
        }
        ActionKind::Paste { from_layer, rect, matrix1, zoom1, matrix2, zoom2 } => {
            w.u32(0x0f);
            w.u32(*from_layer);
            w.rect(rect);
            w.matrix(matrix1);
            w.f32(*zoom1);
            w.matrix(matrix2);
            w.f32(*zoom2);
        }
        ActionKind::PenTransform { matrix, zoom } => {
            w.u32(0x33);
            w.matrix(matrix);
            w.f32(*zoom);
        }
        ActionKind::PenSettings { kind, settings } => {
            w.u32(0x34);
            w.u32(*kind);
            w.pen_settings(settings);
        }
        ActionKind::PenColor(c) => {
            w.u32(0x35);
            w.rgb(*c);
        }
        ActionKind::PenEraser(e) => {
            w.u32(0x36);
            w.bool(*e);
        }
    }
}
