//! The launcher icon (`docs/export.md` §8, user decision 72a "fill").
//!
//! The template's adaptive icon has two PNG layers of 432 × 432 pixels (108 dp at xxxhdpi).
//! The picture's middle square covers the visible 72 dp (the central 288 × 288 pixels) of the
//! **background** layer; the 72-pixel margin repeats the edge pixels, so parallax and masks
//! never show a gap. The foreground layer is transparent. A picture with transparency is laid
//! on white (the background layer of an adaptive icon must be opaque).

use murka_core::texture::{Image, decode_image};

use crate::{ErrorKind, ExportError};

/// The icon layers in the template (aapt2 adds `-v4` to density folders).
pub const BACKGROUND_ENTRY: &str = "res/mipmap-xxxhdpi-v4/ic_launcher_background.png";
pub const FOREGROUND_ENTRY: &str = "res/mipmap-xxxhdpi-v4/ic_launcher_foreground.png";

pub const LAYER_SIZE: u32 = 432;
/// The visible square of an adaptive icon (72 of 108 dp).
pub const VISIBLE_SIZE: u32 = 288;
const MARGIN: u32 = (LAYER_SIZE - VISIBLE_SIZE) / 2;

/// The two PNG files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconLayers {
    pub background: Vec<u8>,
    pub foreground: Vec<u8>,
}

/// Makes the layers from a PNG or JPEG file's bytes.
pub fn make_icon(bytes: &[u8], name: &str) -> Result<IconLayers, ExportError> {
    let image = decode_image(bytes, name).map_err(|e| {
        ExportError::new(ErrorKind::BadProject, format!("the game icon {name}: {e}")).hint(
            "hint: use a PNG or JPEG picture, best a square of 512 × 512 pixels: \
             icon = res(\"icon.png\") in project.mproj",
        )
    })?;
    let square = crop_square(&image);
    let visible = resample(&square, VISIBLE_SIZE);
    let mut rgb = Vec::with_capacity((LAYER_SIZE * LAYER_SIZE * 3) as usize);
    for y in 0..LAYER_SIZE {
        let sy = y.saturating_sub(MARGIN).min(VISIBLE_SIZE - 1);
        for x in 0..LAYER_SIZE {
            let sx = x.saturating_sub(MARGIN).min(VISIBLE_SIZE - 1);
            let at = ((sy * VISIBLE_SIZE + sx) * 4) as usize;
            let p = &visible[at..at + 4];
            // Premultiplied over white: c + (1 - a) * 255.
            let white = 255 - p[3] as u32;
            for c in &p[..3] {
                rgb.push((*c as u32 + white).min(255) as u8);
            }
        }
    }
    let background = encode_png(&rgb, png::ColorType::Rgb)?;
    let clear = vec![0u8; (LAYER_SIZE * LAYER_SIZE * 4) as usize];
    let foreground = encode_png(&clear, png::ColorType::Rgba)?;
    Ok(IconLayers {
        background,
        foreground,
    })
}

/// The middle square of a picture.
fn crop_square(image: &Image) -> Image {
    let side = image.width.min(image.height);
    let x0 = (image.width - side) / 2;
    let y0 = (image.height - side) / 2;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in y0..y0 + side {
        let start = ((y * image.width + x0) * 4) as usize;
        pixels.extend_from_slice(&image.pixels[start..start + (side * 4) as usize]);
    }
    Image {
        width: side,
        height: side,
        pixels,
    }
}

/// Resamples a square premultiplied RGBA picture to `size` × `size`: an area average when
/// shrinking, bilinear when growing.
fn resample(square: &Image, size: u32) -> Vec<u8> {
    let src = square.width;
    let mut out = vec![0u8; (size * size * 4) as usize];
    if src >= size {
        let scale = src as f64 / size as f64;
        // Per output pixel the covered source pixels and their weights, one axis at a time.
        let spans: Vec<Vec<(u32, f64)>> = (0..size)
            .map(|i| {
                let a = i as f64 * scale;
                let b = a + scale;
                let mut span = Vec::new();
                let mut s = a.floor() as u32;
                while (s as f64) < b && s < src {
                    let w = (b.min(s as f64 + 1.0) - a.max(s as f64)).max(0.0);
                    if w > 0.0 {
                        span.push((s, w / scale));
                    }
                    s += 1;
                }
                span
            })
            .collect();
        for (y, ys) in spans.iter().enumerate() {
            for (x, xs) in spans.iter().enumerate() {
                let mut acc = [0f64; 4];
                for &(sy, wy) in ys {
                    for &(sx, wx) in xs {
                        let at = ((sy * src + sx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += square.pixels[at + c] as f64 * wx * wy;
                        }
                    }
                }
                let at = (y * size as usize + x) * 4;
                for c in 0..4 {
                    out[at + c] = acc[c].round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    } else {
        let scale = src as f64 / size as f64;
        let max = (src - 1) as f64;
        for y in 0..size {
            let fy = ((y as f64 + 0.5) * scale - 0.5).clamp(0.0, max);
            let (y0, ty) = (fy.floor() as u32, fy - fy.floor());
            let y1 = (y0 + 1).min(src - 1);
            for x in 0..size {
                let fx = ((x as f64 + 0.5) * scale - 0.5).clamp(0.0, max);
                let (x0, tx) = (fx.floor() as u32, fx - fx.floor());
                let x1 = (x0 + 1).min(src - 1);
                let px = |xx: u32, yy: u32, c: usize| {
                    square.pixels[((yy * src + xx) * 4) as usize + c] as f64
                };
                let at = ((y * size + x) * 4) as usize;
                for c in 0..4 {
                    let top = px(x0, y0, c) * (1.0 - tx) + px(x1, y0, c) * tx;
                    let bottom = px(x0, y1, c) * (1.0 - tx) + px(x1, y1, c) * tx;
                    out[at + c] = (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    out
}

fn encode_png(pixels: &[u8], color: png::ColorType) -> Result<Vec<u8>, ExportError> {
    let mut out = Vec::new();
    let fail = |e: png::EncodingError| {
        ExportError::new(ErrorKind::Io, format!("cannot write the icon PNG: {e}"))
    };
    let mut encoder = png::Encoder::new(&mut out, LAYER_SIZE, LAYER_SIZE);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(fail)?;
    writer.write_image_data(pixels).map_err(fail)?;
    writer.finish().map_err(fail)?;
    Ok(out)
}
