// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Premultiplied RGBA float images and PNG input/output.

use std::path::Path;

/// One pixel, premultiplied, components 0..1 in sRGB space (no gamma
/// conversion, like Mischief's OpenGL blending).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Px {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Px {
    pub const TRANSPARENT: Px = Px { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    pub fn opaque(r: u8, g: u8, b: u8) -> Px {
        Px { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
    }

    pub fn scale(self, k: f32) -> Px {
        Px { r: self.r * k, g: self.g * k, b: self.b * k, a: self.a * k }
    }

    /// Premultiplied "over": `self` on top of `under`
    /// (GL blend ONE, ONE_MINUS_SRC_ALPHA).
    pub fn over(self, under: Px) -> Px {
        let k = 1.0 - self.a;
        Px { r: self.r + under.r * k, g: self.g + under.g * k, b: self.b + under.b * k, a: self.a + under.a * k }
    }

    /// Rounds to 8 bits per channel, as an RGBA8 framebuffer would.
    pub fn quantized(self) -> Px {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() / 255.0;
        Px { r: q(self.r), g: q(self.g), b: q(self.b), a: q(self.a) }
    }
}

#[derive(Debug, Clone)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Px>,
}

impl Image {
    pub fn new(width: usize, height: usize, fill: Px) -> Self {
        Image { width, height, pixels: vec![fill; width * height] }
    }

    pub fn get(&self, x: usize, y: usize) -> Px {
        self.pixels[y * self.width + x]
    }

    pub fn get_mut(&mut self, x: usize, y: usize) -> &mut Px {
        &mut self.pixels[y * self.width + x]
    }

    /// Straight-alpha RGBA8 bytes, as stored in PNG.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for p in &self.pixels {
            let a = p.a.clamp(0.0, 1.0);
            let un = |v: f32| if a > 0.0 { (v / a).clamp(0.0, 1.0) } else { 0.0 };
            for v in [un(p.r), un(p.g), un(p.b), a] {
                out.push((v * 255.0).round() as u8);
            }
        }
        out
    }

    pub fn from_rgba8(width: usize, height: usize, bytes: &[u8]) -> Self {
        let pixels = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| {
                let a = c[3] as f32 / 255.0;
                Px { r: c[0] as f32 / 255.0 * a, g: c[1] as f32 / 255.0 * a, b: c[2] as f32 / 255.0 * a, a }
            })
            .collect();
        Image { width, height, pixels }
    }

    pub fn save_png(&self, path: &Path) -> std::io::Result<()> {
        write_png(path, self.width, self.height, &self.to_rgba8())
    }

    pub fn load_png(path: &Path) -> std::io::Result<Self> {
        let (w, h, rgba) = read_png(path)?;
        Ok(Self::from_rgba8(w, h, &rgba))
    }
}

pub fn write_png(path: &Path, width: usize, height: usize, rgba: &[u8]) -> std::io::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, width as u32, height as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(std::io::Error::other)?;
    w.write_image_data(rgba).map_err(std::io::Error::other)
}

/// Reads any 8-bit PNG file and returns straight-alpha RGBA8.
pub fn read_png(path: &Path) -> std::io::Result<(usize, usize, Vec<u8>)> {
    decode_png(std::io::BufReader::new(std::fs::File::open(path)?))
}

/// Decodes an image embedded in an .art file (PNG or JPEG, by content).
pub fn decode_embedded(data: &[u8]) -> std::io::Result<Image> {
    let (w, h, rgba) = if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        decode_png(std::io::Cursor::new(data))?
    } else if data.starts_with(&[0xff, 0xd8]) {
        decode_jpeg(data)?
    } else {
        return Err(std::io::Error::other("embedded image is neither PNG nor JPEG"));
    };
    Ok(Image::from_rgba8(w, h, &rgba))
}

/// The most decoded bytes an embedded image may take: the PNG decoder's
/// own default limit (16 megapixels as RGBA). A file's image header can
/// claim any size, and decoding allocates it up front.
const MAX_IMAGE_BYTES: usize = 64 << 20;

fn decode_jpeg(data: &[u8]) -> std::io::Result<(usize, usize, Vec<u8>)> {
    let mut dec = jpeg_decoder::Decoder::new(data);
    dec.read_info().map_err(std::io::Error::other)?;
    let info = dec.info().ok_or_else(|| std::io::Error::other("JPEG without header"))?;
    if (info.width as usize) * (info.height as usize) * 4 > MAX_IMAGE_BYTES {
        return Err(std::io::Error::other(format!("JPEG too large ({} × {})", info.width, info.height)));
    }
    dec.set_max_decoding_buffer_size(MAX_IMAGE_BYTES);
    let pixels = dec.decode().map_err(std::io::Error::other)?;
    let info = dec.info().ok_or_else(|| std::io::Error::other("JPEG without header"))?;
    let rgba = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => pixels.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        jpeg_decoder::PixelFormat::L8 => pixels.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        other => return Err(std::io::Error::other(format!("unsupported JPEG pixel format {other:?}"))),
    };
    Ok((info.width as usize, info.height as usize, rgba))
}

fn decode_png(reader: impl std::io::BufRead + std::io::Seek) -> std::io::Result<(usize, usize, Vec<u8>)> {
    let mut dec = png::Decoder::new_with_limits(reader, png::Limits { bytes: MAX_IMAGE_BYTES });
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(std::io::Error::other)?;
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buf).map_err(std::io::Error::other)?;
    let (w, h) = (info.width as usize, info.height as usize);
    let src = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => src.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => src.as_chunks::<2>().0.iter().flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => src.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        other => return Err(std::io::Error::other(format!("unsupported PNG color type {other:?}"))),
    };
    Ok((w, h, rgba))
}

#[cfg(test)]
mod size_limit_tests {
    use super::*;

    /// A JPEG header (start of image, then a baseline frame of three
    /// components) claiming `w` × `h`, with no image data.
    fn jpeg_header(w: u16, h: u16) -> Vec<u8> {
        let mut b = vec![0xff, 0xd8, 0xff, 0xc0, 0, 17, 8];
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 0xff, 0xd9]);
        b
    }

    /// An image header claiming gigapixels is refused before anything is
    /// allocated for it.
    #[test]
    fn huge_embedded_images_are_refused() {
        let started = std::time::Instant::now();
        let err = decode_embedded(&jpeg_header(65535, 65535)).unwrap_err();
        assert!(err.to_string().contains("too large"), "{err}");
        assert!(started.elapsed().as_secs_f64() < 0.5);
    }
}
