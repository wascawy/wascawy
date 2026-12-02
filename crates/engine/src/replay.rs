//! Replays a document's action log into drawable strokes.

use art_format::{ActionKind, Document, Matrix, PenSettings, Rgb};

/// Pen state that applies to a stroke.
#[derive(Debug, Clone, PartialEq)]
pub struct Pen {
    /// 0 marker, 1 pencil, 2 marker with 45° cells (chisel).
    pub kind: u32,
    pub color: Rgb,
    pub settings: PenSettings,
    pub eraser: bool,
}

/// A stroke ready to draw: canvas-space points with pressure 0..1.
#[derive(Debug, Clone)]
pub struct StrokeOp {
    /// Index into the action log, for reporting.
    pub action: usize,
    pub layer: u32,
    pub pen: Pen,
    pub points: Vec<(f64, f64, f64)>,
}

#[derive(Debug, Default)]
pub struct Replay {
    pub strokes: Vec<StrokeOp>,
    /// Actions that were skipped or only partly understood.
    pub warnings: Vec<String>,
}

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// Walks the action log, tracking pen state.
pub fn replay(doc: &Document) -> Replay {
    let mut out = Replay::default();
    let mut pen = Pen {
        kind: doc.pen.kind,
        color: doc.pen.color,
        settings: doc.pen.settings,
        eraser: doc.pen.is_eraser,
    };
    let mut transform = (IDENTITY, 1.0f32);

    for (i, action) in doc.actions.iter().enumerate() {
        match &action.kind {
            ActionKind::PenSettings { kind, settings } => {
                pen.kind = *kind;
                pen.settings = *settings;
            }
            ActionKind::PenColor(c) => pen.color = *c,
            ActionKind::PenEraser(e) => pen.eraser = *e,
            ActionKind::PenTransform { matrix, zoom } => {
                transform = (*matrix, *zoom);
                if *matrix != IDENTITY || *zoom != 1.0 {
                    out.warnings.push(format!(
                        "action {i}: pen transform isn't identity (zoom {zoom}); applied as a 2D affine map, width scaling not handled"
                    ));
                }
            }
            ActionKind::Stroke(stroke) => {
                let m = transform.0.map(f64::from);
                // Column-major 4x4 matrix applied to (x, y, 0, 1).
                let points = stroke
                    .points()
                    .map(|(x, y, p)| (m[0] * x + m[4] * y + m[12], m[1] * x + m[5] * y + m[13], p))
                    .collect();
                if pen.kind == 2 {
                    out.warnings.push(format!("action {i}: chisel pen (kind 2) drawn as a marker"));
                }
                out.strokes.push(StrokeOp { action: i, layer: action.layer, pen: pen.clone(), points });
            }
            ActionKind::Unknown08(_) => {}
            other => out.warnings.push(format!("action {i}: {} not rendered yet", kind_name(other))),
        }
    }
    out
}

fn kind_name(kind: &ActionKind) -> &'static str {
    match kind {
        ActionKind::Stroke(_) => "stroke",
        ActionKind::Line(_) => "line",
        ActionKind::Polyline { .. } => "polyline",
        ActionKind::Rect { .. } => "rectangle",
        ActionKind::Ellipse { .. } => "ellipse",
        ActionKind::DrawImage { .. } => "image",
        ActionKind::Unknown08(_) => "action 0x08",
        ActionKind::MergeLayer { .. } => "layer merge",
        ActionKind::LayerTransform { .. } => "layer transform",
        ActionKind::Cut { .. } => "cut",
        ActionKind::Paste { .. } => "paste",
        ActionKind::PenTransform { .. } => "pen transform",
        ActionKind::PenSettings { .. } => "pen settings",
        ActionKind::PenColor(_) => "pen color",
        ActionKind::PenEraser(_) => "eraser",
    }
}
