//! C++ bridge for the Kurrawong app (via `cxx`): opens a document and
//! hands the GPU renderer its scene (see `kurrawong_engine::gpu`).

use kurrawong_engine::affine::Affine;
use kurrawong_engine::gpu::{self, Brush, GpuOp, GpuScene};

#[cxx::bridge(namespace = "kw")]
mod ffi {
    /// `x' = a·x + c·y + tx`, `y' = b·x + d·y + ty`.
    #[derive(Clone, Copy)]
    struct Xf {
        a: f32,
        b: f32,
        c: f32,
        d: f32,
        tx: f32,
        ty: f32,
    }

    #[derive(Clone, Copy)]
    struct Rgba {
        r: f32,
        g: f32,
        b: f32,
        a: f32,
    }

    struct Layer {
        visible: bool,
        opacity: f32,
        /// Layer → canvas.
        matrix: Xf,
    }

    /// One operation. `kind`: 0 stroke, 1 clear (fill vertices
    /// `first..first + 6`), 2 merge `from` into `layer`, 3 draw image
    /// `from` on `layer` (`geom_to_layer` maps the unit square, v down).
    struct Op {
        kind: u8,
        layer: u32,
        /// 0 marker, 1 pencil, 2 chisel.
        brush: u8,
        eraser: bool,
        color: Rgba,
        size: f32,
        size_ratio: f32,
        opacity_ratio: f32,
        noise: f32,
        strong: bool,
        first: u32,
        count: u32,
        geom_to_layer: Xf,
        has_clip: bool,
        /// x, y, w, h in geom units.
        clip: Rgba,
        from: u32,
        opacity_src: f32,
        opacity_dst: f32,
    }

    extern "Rust" {
        type Scene;
        /// Opens an .art file and builds its GPU scene.
        fn open_scene(path: &str) -> Result<Box<Scene>>;
        fn paper(self: &Scene) -> Rgba;
        /// Canvas → output pixels (y up) for the saved view.
        fn view(self: &Scene) -> Xf;
        fn layers(self: &Scene) -> Vec<Layer>;
        /// Display order, bottom first.
        fn order(self: &Scene) -> Vec<u32>;
        fn ops(self: &Scene) -> Vec<Op>;
        fn marker_vertices(self: &Scene) -> &[f32];
        fn chisel_vertices(self: &Scene) -> &[f32];
        fn pencil_vertices(self: &Scene) -> &[f32];
        fn fill_vertices(self: &Scene) -> &[f32];
        fn warnings(self: &Scene) -> Vec<String>;
        fn image_count(self: &Scene) -> usize;
        /// 0 × 0 if the image couldn't be decoded.
        fn image_width(self: &Scene, index: usize) -> u32;
        fn image_height(self: &Scene, index: usize) -> u32;
        /// 8-bit premultiplied RGBA, rows top to bottom.
        fn image_pixels(self: &Scene, index: usize) -> &[u8];
        /// Index of the paper texture image, or -1 for plain colour.
        fn paper_image(self: &Scene) -> i32;
        /// Paper texture passes as (scale, alpha) pairs, flattened.
        fn paper_passes(self: &Scene) -> Vec<f32>;
        fn paper_strength(self: &Scene) -> f32;
    }
}

pub struct Scene(GpuScene);

fn xf(a: &Affine) -> ffi::Xf {
    ffi::Xf { a: a.a as f32, b: a.b as f32, c: a.c as f32, d: a.d as f32, tx: a.tx as f32, ty: a.ty as f32 }
}

fn open_scene(path: &str) -> Result<Box<Scene>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let doc = art_format::parse(&bytes).map_err(|e| format!("{path}: {e}"))?.document;
    let replay = kurrawong_engine::replay::replay(&doc);
    let px_per_unit = Affine::from_matrix(&doc.view_matrix).scale();
    Ok(Box::new(Scene(gpu::build(&doc, &replay, px_per_unit))))
}

impl Scene {
    fn paper(&self) -> ffi::Rgba {
        let [r, g, b] = self.0.paper;
        ffi::Rgba { r, g, b, a: 1.0 }
    }

    fn view(&self) -> ffi::Xf {
        xf(&self.0.view.unwrap_or(Affine::IDENTITY))
    }

    fn layers(&self) -> Vec<ffi::Layer> {
        self.0.layers.iter().map(|l| ffi::Layer { visible: l.visible, opacity: l.opacity, matrix: xf(&l.matrix) }).collect()
    }

    fn order(&self) -> Vec<u32> {
        self.0.order.clone()
    }

    fn ops(&self) -> Vec<ffi::Op> {
        let blank = ffi::Op {
            kind: 0,
            layer: 0,
            brush: 0,
            eraser: false,
            color: ffi::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
            size: 0.0,
            size_ratio: 1.0,
            opacity_ratio: 1.0,
            noise: 0.0,
            strong: true,
            first: 0,
            count: 0,
            geom_to_layer: xf(&Affine::IDENTITY),
            has_clip: false,
            clip: ffi::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
            from: 0,
            opacity_src: 1.0,
            opacity_dst: 1.0,
        };
        self.0
            .ops
            .iter()
            .map(|op| match op {
                GpuOp::Stroke(s) => {
                    let [r, g, b, a] = s.color;
                    let clip = s.clip.unwrap_or_default();
                    ffi::Op {
                        kind: 0,
                        layer: s.layer,
                        brush: match s.brush {
                            Brush::Marker => 0,
                            Brush::Pencil => 1,
                            Brush::Chisel => 2,
                        },
                        eraser: s.eraser,
                        color: ffi::Rgba { r, g, b, a },
                        size: s.size,
                        size_ratio: s.size_ratio,
                        opacity_ratio: s.opacity_ratio,
                        noise: s.noise,
                        strong: s.strong,
                        first: s.first,
                        count: s.count,
                        geom_to_layer: xf(&s.geom_to_layer),
                        has_clip: s.clip.is_some(),
                        clip: ffi::Rgba { r: clip[0], g: clip[1], b: clip[2], a: clip[3] },
                        ..blank
                    }
                }
                GpuOp::Clear { layer, first } => ffi::Op { kind: 1, layer: *layer, first: *first, count: 6, ..blank },
                GpuOp::Image { layer, image, to_layer } => {
                    ffi::Op { kind: 3, layer: *layer, from: *image, count: 6, geom_to_layer: xf(to_layer), ..blank }
                }
                GpuOp::Merge { into, from, opacity_src, opacity_dst } => ffi::Op {
                    kind: 2,
                    layer: *into,
                    from: *from,
                    opacity_src: *opacity_src,
                    opacity_dst: *opacity_dst,
                    ..blank
                },
            })
            .collect()
    }

    fn marker_vertices(&self) -> &[f32] {
        &self.0.marker
    }
    fn chisel_vertices(&self) -> &[f32] {
        &self.0.chisel
    }
    fn pencil_vertices(&self) -> &[f32] {
        &self.0.pencil
    }
    fn fill_vertices(&self) -> &[f32] {
        &self.0.fill
    }
    fn warnings(&self) -> Vec<String> {
        self.0.warnings.clone()
    }
    fn image_count(&self) -> usize {
        self.0.images.len()
    }
    fn image_width(&self, index: usize) -> u32 {
        self.0.images.get(index).and_then(|i| i.as_ref()).map_or(0, |i| i.width)
    }
    fn image_height(&self, index: usize) -> u32 {
        self.0.images.get(index).and_then(|i| i.as_ref()).map_or(0, |i| i.height)
    }
    fn image_pixels(&self, index: usize) -> &[u8] {
        self.0.images.get(index).and_then(|i| i.as_ref()).map_or(&[], |i| &i.rgba)
    }
    fn paper_image(&self) -> i32 {
        self.0.paper_texture.as_ref().map_or(-1, |p| p.image as i32)
    }
    fn paper_passes(&self) -> Vec<f32> {
        self.0.paper_texture.as_ref().map_or(Vec::new(), |p| p.passes.iter().flat_map(|&(s, a)| [s, a]).collect())
    }
    fn paper_strength(&self) -> f32 {
        self.0.paper_texture.as_ref().map_or(1.0, |p| p.strength)
    }
}
