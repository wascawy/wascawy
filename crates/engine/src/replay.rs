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

/// Something to draw with the pen: layer-space points with pressure 0..1.
/// Shapes are also drawn this way, as point lists at full pressure.
#[derive(Debug, Clone)]
pub struct StrokeOp {
    /// Index into the action log, for reporting.
    pub action: usize,
    pub layer: u32,
    pub pen: Pen,
    pub points: Vec<(f64, f64, f64)>,
    /// Freehand strokes get Mischief's curve fitting; shapes don't.
    pub freehand: bool,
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
                out.strokes.push(StrokeOp { action: i, layer: action.layer, pen: pen.clone(), points, freehand: true });
            }
            ActionKind::Line(_)
            | ActionKind::Polyline { .. }
            | ActionKind::Rect { .. }
            | ActionKind::Ellipse { .. } => {
                if let Some(points) = shape_points(&action.kind, i, &mut out.warnings) {
                    out.strokes.push(StrokeOp { action: i, layer: action.layer, pen: pen.clone(), points, freehand: false });
                }
            }
            // Layer moves are undo history; the document header holds each
            // layer's final matrix, which the renderer applies.
            ActionKind::Unknown08(_) | ActionKind::LayerTransform { .. } => {}
            other => out.warnings.push(format!("action {i}: {} not rendered yet", kind_name(other))),
        }
    }
    out
}

/// Point lists for shape actions, at full pressure, as built in Mischief's
/// `MakeCellVertices` (docs/re-notes.md, "Shapes").
fn shape_points(kind: &ActionKind, index: usize, warnings: &mut Vec<String>) -> Option<Vec<(f64, f64, f64)>> {
    let full = |x: f32, y: f32| (x as f64, y as f64, 1.0);
    let mut points: Vec<(f64, f64, f64)> = match kind {
        ActionKind::Line(p) => p.iter().map(|s| full(s.x, s.y)).collect(),
        ActionKind::Polyline { points, .. } => points.iter().map(|s| full(s.x, s.y)).collect(),
        ActionKind::Rect { x, y, w, h, .. } => {
            let (x0, x1, y0, y1) = (x - w / 2.0, x + w / 2.0, y - h / 2.0, y + h / 2.0);
            vec![full(x0, y0), full(x1, y0), full(x1, y1), full(x0, y1)]
        }
        ActionKind::Ellipse { cx, cy, w, h, .. } => (0..120)
            .map(|i| {
                let a = (i as f64 * 3.0).to_radians();
                (*cx as f64 + a.cos() * *w as f64 * 0.5, *cy as f64 + a.sin() * *h as f64 * 0.5, 1.0)
            })
            .collect(),
        _ => return None,
    };
    let (closed, angle) = match kind {
        // 0x04 is drawn closed in Mischief's export; 0x03 open.
        ActionKind::Polyline { code, .. } => (*code == 4, 0.0),
        ActionKind::Rect { angle, .. } | ActionKind::Ellipse { angle, .. } => (true, *angle),
        _ => (false, 0.0),
    };
    if angle != 0.0 {
        warnings.push(format!("action {index}: shape angle {angle} ignored (units and pivot unknown)"));
    }
    if closed && let Some(&first) = points.first() {
        points.push(first);
    }
    Some(points)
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
