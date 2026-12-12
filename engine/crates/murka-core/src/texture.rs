//! Textures: image decoding (PNG, JPEG) and the texture store (`docs/ARCHITECTURE.md` §7.3).
//!
//! `load.texture` and objects placed in scenes decode their picture here once per path. The
//! store gives every picture a [`TextureId`], remembers its size (the default size of an
//! object with that texture) and queues the pixels for the renderer, which takes them with
//! [`TextureStore::take_uploads`]; the CPU copy is dropped then. Pixels are RGBA8 with
//! **premultiplied** alpha, as the renderer blends with `ONE, ONE_MINUS_SRC_ALPHA`.
//!
//! No GL here: after a lost GL context the runtime calls [`TextureStore::requeue_all`], which
//! decodes the pictures again from their files.
//!
//! Generated textures (the glyph atlas pages of [`crate::text`]) only take an id and a size
//! here ([`TextureStore::add_generated`]); their owner keeps the CPU copy and queues its own
//! uploads, also after a lost context.

use murka_i18n::t;
use std::collections::HashMap;
use std::io::Cursor;

use crate::vfs::{ResPath, Vfs};

/// The largest width or height of a picture we agree to decode (a guard against
/// decompression bombs, not a GPU limit: a picture the GPU cannot hold is shrunk on upload,
/// see [`TextureStore::set_gpu_max_size`]).
pub const MAX_PICTURE_SIDE: u32 = 16384;

/// The largest number of pixels of a picture we agree to decode (RGBA8: 200 MB).
pub const MAX_PICTURE_PIXELS: u64 = 50_000_000;

/// A decoded picture in the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureId(pub u32);

/// What a texture is, without its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureInfo {
    pub id: TextureId,
    pub width: u32,
    pub height: u32,
}

/// A decoded image: RGBA8, premultiplied alpha, rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Pixels for the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureUpload {
    pub id: TextureId,
    pub image: Image,
}

/// Decodes a PNG or JPEG file (chosen by its content, not its name) into premultiplied
/// RGBA8. `name` is only used in messages.
pub fn decode_image(bytes: &[u8], name: &str) -> Result<Image, String> {
    let image = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes)
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        decode_jpeg(bytes)
    } else {
        Err(t!(CorePictureNotPngJpeg))
    }
    .map_err(|e| t!(CorePictureCannotRead, name = name, reason = e))?;
    check_header_size(u64::from(image.width), u64::from(image.height))
        .map_err(|e| t!(CorePictureCannotRead, name = name, reason = e))?;
    if image.width == 0 || image.height == 0 {
        return Err(t!(CorePictureEmpty, name = name));
    }
    Ok(image)
}

/// The `(width, height)` of a PNG or JPEG file from its header only (nothing is decoded),
/// or `None` when it is neither or the header is broken.
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        // The IHDR chunk comes first: length, "IHDR", width, height (big-endian).
        if bytes.get(12..16)? != b"IHDR" {
            return None;
        }
        let w = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let h = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        return Some((w, h));
    }
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    // JPEG: walk the markers to the first start-of-frame.
    let mut i = 2;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xff {
            return None;
        }
        let marker = bytes[i + 1];
        if marker == 0xff {
            i += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]));
        let is_sof = (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc);
        if is_sof {
            let h = u16::from_be_bytes([*bytes.get(i + 5)?, *bytes.get(i + 6)?]);
            let w = u16::from_be_bytes([*bytes.get(i + 7)?, *bytes.get(i + 8)?]);
            return Some((u32::from(w), u32::from(h)));
        }
        i += 2 + len;
    }
    None
}

/// Checks the header size before decoding, so a hostile file cannot make us allocate a
/// huge buffer.
fn check_header_size(width: u64, height: u64) -> Result<(), String> {
    let max = u64::from(MAX_PICTURE_SIDE);
    if width > max || height > max || width * height > MAX_PICTURE_PIXELS {
        Err(t!(
            CorePictureTooLargeDimensions,
            width = width,
            height = height,
            max = max,
            million = MAX_PICTURE_PIXELS / 1_000_000
        ))
    } else {
        Ok(())
    }
}

/// The size a `width`×`height` picture is shrunk to so that it fits a GPU whose largest
/// texture side is `max`: the longer side becomes `max`, the aspect ratio is kept (no
/// side below 1). A picture that already fits keeps its size.
pub fn fit_size(width: u32, height: u32, max: u32) -> (u32, u32) {
    let long = width.max(height);
    if max == 0 || long <= max {
        return (width, height);
    }
    let scale = |side: u32| {
        let v = (u64::from(side) * u64::from(max) + u64::from(long) / 2) / u64::from(long);
        (v as u32).clamp(1, max)
    };
    (scale(width), scale(height))
}

/// Shrinks a premultiplied RGBA8 image to `new_w`×`new_h` by area averaging: every new
/// pixel is the exact coverage-weighted mean of the old pixels under it. Premultiplied
/// channels average correctly as they are (colors never bleed out of transparent pixels).
pub fn downscale(image: &Image, new_w: u32, new_h: u32) -> Image {
    let (w, h) = (image.width as usize, image.height as usize);
    let (nw, nh) = (
        (new_w as usize).clamp(1, w.max(1)),
        (new_h as usize).clamp(1, h.max(1)),
    );
    if (nw, nh) == (w, h) || w == 0 || h == 0 {
        return image.clone();
    }
    // For every new index: the old indices it covers with their weights (sum 1).
    let spans = |old: usize, new: usize| -> Vec<(usize, Vec<f32>)> {
        let ratio = old as f64 / new as f64;
        (0..new)
            .map(|i| {
                let (a, b) = (i as f64 * ratio, ((i + 1) as f64 * ratio).min(old as f64));
                let first = a.floor() as usize;
                let last = (b.ceil() as usize).clamp(first + 1, old);
                let mut weights: Vec<f32> = (first..last)
                    .map(|k| ((b.min((k + 1) as f64) - a.max(k as f64)).max(0.0)) as f32)
                    .collect();
                let total: f32 = weights.iter().sum();
                if total > 0.0 {
                    weights.iter_mut().for_each(|v| *v /= total);
                } else {
                    weights = vec![1.0];
                }
                (first, weights)
            })
            .collect()
    };
    let xs = spans(w, nw);
    let ys = spans(h, nh);
    // Horizontal pass: `nw` × `h` floats, then the vertical pass writes bytes.
    let mut mid = vec![0f32; nw * h * 4];
    for y in 0..h {
        let row = &image.pixels[y * w * 4..(y + 1) * w * 4];
        for (x, (first, weights)) in xs.iter().enumerate() {
            let mut acc = [0f32; 4];
            for (k, wt) in weights.iter().enumerate() {
                let p = &row[(first + k) * 4..][..4];
                for c in 0..4 {
                    acc[c] += f32::from(p[c]) * wt;
                }
            }
            mid[(y * nw + x) * 4..][..4].copy_from_slice(&acc);
        }
    }
    let mut pixels = vec![0u8; nw * nh * 4];
    for (y, (first, weights)) in ys.iter().enumerate() {
        for x in 0..nw {
            let mut acc = [0f32; 4];
            for (k, wt) in weights.iter().enumerate() {
                let p = &mid[((first + k) * nw + x) * 4..][..4];
                for c in 0..4 {
                    acc[c] += p[c] * wt;
                }
            }
            let out = &mut pixels[(y * nw + x) * 4..][..4];
            for c in 0..4 {
                out[c] = (acc[c] + 0.5).clamp(0.0, 255.0) as u8;
            }
            // Rounding must not leave a color above its alpha (premultiplied invariant).
            let a = out[3];
            for c in &mut out[..3] {
                *c = (*c).min(a);
            }
        }
    }
    Image {
        width: nw as u32,
        height: nh as u32,
        pixels,
    }
}

/// An empty buffer for `len` bytes. A picture within the caps still needs up to 200 MB,
/// which a 32-bit process (armeabi-v7a) may not find in one piece: that must be an error
/// for this picture, not an abort of the whole process.
fn reserved(len: usize) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    v.try_reserve_exact(len)
        .map_err(|_| t!(CorePictureTooLarge))?;
    Ok(v)
}

/// [`reserved`], filled with `len` zeros.
fn zeroed(len: usize) -> Result<Vec<u8>, String> {
    let mut v = reserved(len)?;
    v.resize(len, 0);
    Ok(v)
}

fn decode_png(bytes: &[u8]) -> Result<Image, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // Palettes and gray become RGB(A), 16-bit channels become 8-bit.
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    {
        let info = reader.info();
        check_header_size(u64::from(info.width), u64::from(info.height))?;
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| t!(CorePictureTooLarge))?;
    let mut buf = zeroed(size)?;
    let frame = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (width, height) = (frame.width, frame.height);
    let pixel_count = (width as usize) * (height as usize);
    let mut pixels = reserved(pixel_count * 4)?;
    for row in buf.chunks(frame.line_size).take(height as usize) {
        match frame.color_type {
            png::ColorType::Rgba => pixels.extend_from_slice(&row[..width as usize * 4]),
            png::ColorType::Rgb => {
                for p in row[..width as usize * 3].chunks_exact(3) {
                    pixels.extend_from_slice(&[p[0], p[1], p[2], 255]);
                }
            }
            png::ColorType::GrayscaleAlpha => {
                for p in row[..width as usize * 2].chunks_exact(2) {
                    pixels.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
                }
            }
            png::ColorType::Grayscale => {
                for &g in &row[..width as usize] {
                    pixels.extend_from_slice(&[g, g, g, 255]);
                }
            }
            png::ColorType::Indexed => {
                return Err(t!(CorePictureIndexedPng));
            }
        }
    }
    if pixels.len() != pixel_count * 4 {
        return Err(t!(CorePictureIncomplete));
    }
    premultiply(&mut pixels);
    Ok(Image {
        width,
        height,
        pixels,
    })
}

fn decode_jpeg(bytes: &[u8]) -> Result<Image, String> {
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;
    // The decoder's own limit only has to let headers through (a JPEG side is a u16): the
    // size is checked by `check_header_size` before anything is allocated, so the message
    // is the same as for PNG.
    let max = usize::from(u16::MAX);
    // Decoded to RGB and widened here: zune-jpeg's CMYK and YCCK (Adobe) to RGBA conversions
    // walk the pixels 3 bytes at a time and scramble them, while every input colorspace
    // (gray, YCbCr, CMYK, YCCK) converts correctly to RGB.
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(max)
        .set_max_height(max);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(Cursor::new(bytes), options);
    decoder.decode_headers().map_err(|e| format!("{e:?}"))?;
    let info = decoder.info().ok_or_else(|| t!(CorePictureNoHeader))?;
    check_header_size(u64::from(info.width), u64::from(info.height))?;
    let rgb = decoder.decode().map_err(|e| format!("{e:?}"))?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    let pixel_count = (width as usize) * (height as usize);
    if rgb.len() != pixel_count * 3 {
        return Err(t!(CorePictureIncomplete));
    }
    // JPEG has no transparency: every alpha is 255, nothing to premultiply.
    let mut pixels = reserved(pixel_count * 4)?;
    for p in rgb.chunks_exact(3) {
        pixels.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    Ok(Image {
        width,
        height,
        pixels,
    })
}

/// Straight alpha → premultiplied alpha, rounding to nearest.
pub fn premultiply(pixels: &mut [u8]) {
    for p in pixels.chunks_exact_mut(4) {
        let a = u16::from(p[3]);
        if a == 255 {
            continue;
        }
        for c in &mut p[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
}

struct Entry {
    /// `None` for generated textures (no file behind them).
    path: Option<ResPath>,
    width: u32,
    height: u32,
    /// Waiting for the renderer.
    pending: Option<Image>,
}

/// Every texture the game loaded, by path. Textures stay loaded until the game ends.
#[derive(Default)]
pub struct TextureStore {
    entries: Vec<Entry>,
    by_path: HashMap<ResPath, TextureId>,
    /// Paths that failed to decode, so a broken picture is reported once, not every frame.
    failed: HashMap<ResPath, String>,
    /// The GPU's largest texture side, once a renderer told it (`None`: no GL, pictures are
    /// handed over at full size).
    gpu_max: Option<u32>,
}

impl TextureStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// The texture of `path`, decoding the file on first use.
    pub fn load(&mut self, vfs: &dyn Vfs, path: &ResPath) -> Result<TextureInfo, String> {
        if let Some(&id) = self.by_path.get(path) {
            return self.info(id).ok_or_else(|| t!(CorePictureLostTexture));
        }
        if let Some(message) = self.failed.get(path) {
            return Err(message.clone());
        }
        let result = vfs
            .read(path)
            .map_err(|e| {
                t!(
                    CorePictureCannotRead,
                    name = path.as_str(),
                    reason = e.to_string()
                )
            })
            .and_then(|bytes| decode_image(&bytes, path.as_str()));
        let image = match result {
            Ok(image) => image,
            Err(message) => {
                self.failed.insert(path.clone(), message.clone());
                return Err(message);
            }
        };
        let id = TextureId(u32::try_from(self.entries.len()).map_err(|_| "too many textures")?);
        let info = TextureInfo {
            id,
            width: image.width,
            height: image.height,
        };
        self.entries.push(Entry {
            path: Some(path.clone()),
            width: image.width,
            height: image.height,
            pending: Some(image),
        });
        self.by_path.insert(path.clone(), id);
        Ok(info)
    }

    /// Whether `path` failed to decode before (its message is returned by [`Self::load`]).
    pub fn has_failed(&self, path: &ResPath) -> bool {
        self.failed.contains_key(path)
    }

    pub fn info(&self, id: TextureId) -> Option<TextureInfo> {
        let e = self.entries.get(id.0 as usize)?;
        Some(TextureInfo {
            id,
            width: e.width,
            height: e.height,
        })
    }

    pub fn path(&self, id: TextureId) -> Option<&ResPath> {
        self.entries
            .get(id.0 as usize)
            .and_then(|e| e.path.as_ref())
    }

    /// An id for a texture made by the engine (a glyph atlas page). Its owner uploads the
    /// pixels; this store never queues or re-decodes it.
    pub fn add_generated(&mut self, width: u32, height: u32) -> Result<TextureId, String> {
        let id = TextureId(u32::try_from(self.entries.len()).map_err(|_| "too many textures")?);
        self.entries.push(Entry {
            path: None,
            width,
            height,
            pending: None,
        });
        Ok(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The largest texture side of the GPU (`GL_MAX_TEXTURE_SIZE`; the renderer reports it
    /// before it takes uploads). Pictures bigger than that are shrunk in [`Self::take_uploads`]
    /// with their aspect ratio kept; their [`TextureInfo`] size, which sizes the objects, stays
    /// the picture's own, so the game looks the same on every device, only less sharp.
    pub fn set_gpu_max_size(&mut self, max: u32) {
        self.gpu_max = Some(max);
    }

    /// The pixels the renderer has not received yet (their CPU copies are dropped), shrunk
    /// to fit the GPU when it is known and too small for them.
    pub fn take_uploads(&mut self) -> Vec<TextureUpload> {
        let gpu_max = self.gpu_max;
        self.entries
            .iter_mut()
            .enumerate()
            .filter_map(|(i, e)| {
                e.pending.take().map(|image| {
                    let (w, h) = gpu_max.map_or((image.width, image.height), |m| {
                        fit_size(image.width, image.height, m)
                    });
                    let image = if (w, h) == (image.width, image.height) {
                        image
                    } else {
                        downscale(&image, w, h)
                    };
                    TextureUpload {
                        id: TextureId(i as u32),
                        image,
                    }
                })
            })
            .collect()
    }

    /// A new GL context has none of our textures: decode every picture again and queue it.
    /// Returns the messages of pictures that could not be decoded again (their files changed
    /// or vanished); those textures stay empty.
    pub fn requeue_all(&mut self, vfs: &dyn Vfs) -> Vec<String> {
        let mut problems = Vec::new();
        for e in &mut self.entries {
            let Some(path) = &e.path else { continue };
            if e.pending.is_some() {
                continue;
            }
            let decoded = vfs
                .read(path)
                .map_err(|err| {
                    t!(
                        CorePictureCannotRead,
                        name = path.as_str(),
                        reason = err.to_string()
                    )
                })
                .and_then(|bytes| decode_image(&bytes, path.as_str()));
            match decoded {
                // The object sizes were taken from the old size; keep the texture only if
                // it still matches.
                Ok(image) if image.width == e.width && image.height == e.height => {
                    e.pending = Some(image);
                }
                Ok(_) => problems.push(t!(CorePictureChangedSize, path = path.as_str())),
                Err(message) => problems.push(message),
            }
        }
        problems
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::vfs::MemoryVfs;

    /// A PNG made by the `png` encoder (the decoder's counterpart).
    pub(crate) fn png_bytes(
        width: u32,
        height: u32,
        color: png::ColorType,
        data: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, width, height);
            enc.set_color(color);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(data).unwrap();
        }
        out
    }

    #[test]
    fn decodes_rgba_png_premultiplied() {
        let bytes = png_bytes(
            2,
            1,
            png::ColorType::Rgba,
            &[255, 0, 0, 255, 255, 255, 255, 128],
        );
        let image = decode_image(&bytes, "a.png").unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.pixels, vec![255, 0, 0, 255, 128, 128, 128, 128]);
    }

    #[test]
    fn sizes_from_headers() {
        let png = png_bytes(7, 3, png::ColorType::Rgba, &[0; 84]);
        assert_eq!(image_size(&png), Some((7, 3)));
        let jpg = include_bytes!("../../../tests/projects/two-buttons/sprites/player.jpg");
        let decoded = decode_image(jpg, "p.jpg").unwrap();
        assert_eq!(image_size(jpg), Some((decoded.width, decoded.height)));
        assert_eq!(image_size(b"hello"), None);
        assert_eq!(image_size(&png[..10]), None);
    }

    #[test]
    fn decodes_rgb_and_gray_png() {
        let rgb = png_bytes(1, 1, png::ColorType::Rgb, &[1, 2, 3]);
        assert_eq!(decode_image(&rgb, "a").unwrap().pixels, vec![1, 2, 3, 255]);
        let gray = png_bytes(2, 1, png::ColorType::Grayscale, &[7, 9]);
        assert_eq!(
            decode_image(&gray, "a").unwrap().pixels,
            vec![7, 7, 7, 255, 9, 9, 9, 255]
        );
        let ga = png_bytes(1, 1, png::ColorType::GrayscaleAlpha, &[255, 0]);
        assert_eq!(decode_image(&ga, "a").unwrap().pixels, vec![0, 0, 0, 0]);
    }

    #[test]
    fn rejects_bad_files() {
        let e = decode_image(b"hello", "x.png").unwrap_err();
        assert!(
            e.contains("'x.png'") && e.contains("not a PNG or JPEG"),
            "{e}"
        );
        let mut truncated = png_bytes(4, 4, png::ColorType::Rgba, &[9; 64]);
        truncated.truncate(40);
        assert!(decode_image(&truncated, "t.png").is_err());
        assert!(decode_image(&[0xff, 0xd8, 0, 0], "j.jpg").is_err());
    }

    #[test]
    fn pictures_over_2048_decode_at_full_size() {
        let wide = png_bytes(2340, 3, png::ColorType::Grayscale, &vec![9; 2340 * 3]);
        let image = decode_image(&wide, "w.png").unwrap();
        assert_eq!((image.width, image.height), (2340, 3));
    }

    #[test]
    fn rejects_pictures_over_the_hard_caps() {
        let wide = png_bytes(16385, 1, png::ColorType::Grayscale, &vec![0; 16385]);
        let e = decode_image(&wide, "w.png").unwrap_err();
        assert!(
            e.contains("'w.png'") && e.contains("16385×1") && e.contains("16384"),
            "{e}"
        );
        // Within the side cap but above the pixel cap: 8000×8000 = 64 Mpx.
        let big = png_bytes(8000, 8000, png::ColorType::Grayscale, &vec![0; 8000 * 8000]);
        let e = decode_image(&big, "b.png").unwrap_err();
        assert!(e.contains("8000×8000") && e.contains("50 million"), "{e}");
    }

    fn solid(w: u32, h: u32, px: [u8; 4]) -> Image {
        Image {
            width: w,
            height: h,
            pixels: px
                .iter()
                .copied()
                .cycle()
                .take((w * h * 4) as usize)
                .collect(),
        }
    }

    #[test]
    fn fit_size_keeps_aspect_ratio_and_small_pictures() {
        assert_eq!(fit_size(2340, 1080, 4096), (2340, 1080));
        assert_eq!(fit_size(2340, 1080, 2340), (2340, 1080));
        assert_eq!(fit_size(2340, 1080, 2048), (2048, 945));
        assert_eq!(fit_size(1080, 2340, 2048), (945, 2048));
        assert_eq!(fit_size(5000, 1, 2048), (2048, 1));
        assert_eq!(fit_size(1, 5000, 2048), (1, 2048));
        assert_eq!(fit_size(7, 5, 3), (3, 2));
        assert_eq!(fit_size(10, 3, 0), (10, 3));
    }

    #[test]
    fn downscale_averages_and_keeps_premultiplied_alpha() {
        // Opaque white and fully transparent (0,0,0,0) side by side: the mean is half-
        // transparent white in premultiplied form (128,128,128,128), not gray-black.
        let img = Image {
            width: 2,
            height: 1,
            pixels: vec![255, 255, 255, 255, 0, 0, 0, 0],
        };
        let out = downscale(&img, 1, 1);
        assert_eq!((out.width, out.height), (1, 1));
        assert_eq!(out.pixels, vec![128, 128, 128, 128]);
        assert!(out.pixels[..3].iter().all(|&c| c <= out.pixels[3]));
        // A solid picture stays solid.
        let out = downscale(&solid(9, 7, [10, 20, 30, 255]), 4, 3);
        assert_eq!((out.width, out.height), (4, 3));
        assert!(out.pixels.chunks(4).all(|p| p == [10, 20, 30, 255]));
    }

    #[test]
    fn downscale_odd_sizes_and_one_pixel_edges() {
        for (w, h, nw, nh) in [
            (5, 3, 2, 1),
            (3, 5, 1, 2),
            (7, 1, 3, 1),
            (1, 9, 1, 4),
            (1, 1, 1, 1),
        ] {
            let out = downscale(&solid(w, h, [200, 100, 50, 255]), nw, nh);
            assert_eq!((out.width, out.height), (nw, nh));
            assert_eq!(out.pixels.len(), (nw * nh * 4) as usize);
            assert!(
                out.pixels.chunks(4).all(|p| p == [200, 100, 50, 255]),
                "{w}x{h}"
            );
        }
        // A gradient keeps its order: left stays darker than right.
        let img = Image {
            width: 4,
            height: 1,
            pixels: vec![
                0, 0, 0, 255, 0, 0, 0, 255, 200, 200, 200, 255, 200, 200, 200, 255,
            ],
        };
        let out = downscale(&img, 2, 1);
        assert_eq!(out.pixels, vec![0, 0, 0, 255, 200, 200, 200, 255]);
        // Not a shrink: unchanged.
        assert_eq!(downscale(&img, 4, 1), img);
    }

    #[test]
    fn gpu_limit_shrinks_uploads_but_not_the_logical_size() {
        let png = png_bytes(300, 100, png::ColorType::Rgba, &[255; 300 * 100 * 4]);
        let vfs = MemoryVfs::new().with_file("big.png", png).unwrap();
        let path = ResPath::new("big.png").unwrap();

        // No GPU known (headless, `murka check`): full size.
        let mut store = TextureStore::new();
        let info = store.load(&vfs, &path).unwrap();
        let ups = store.take_uploads();
        assert_eq!((ups[0].image.width, ups[0].image.height), (300, 100));

        // The GPU is big enough: full size.
        let mut store = TextureStore::new();
        store.load(&vfs, &path).unwrap();
        store.set_gpu_max_size(300);
        let ups = store.take_uploads();
        assert_eq!((ups[0].image.width, ups[0].image.height), (300, 100));

        // The GPU is too small: the pixels shrink, the size objects get does not.
        let mut store = TextureStore::new();
        let info2 = store.load(&vfs, &path).unwrap();
        assert_eq!(info2, info);
        store.set_gpu_max_size(128);
        let ups = store.take_uploads();
        assert_eq!((ups[0].image.width, ups[0].image.height), (128, 43));
        assert_eq!(ups[0].image.pixels.len(), 128 * 43 * 4);
        let after = store.info(info.id).unwrap();
        assert_eq!((after.width, after.height), (300, 100));

        // After a lost context the picture is decoded again and shrinks again; a smaller
        // GPU on the new context is honored.
        store.set_gpu_max_size(64);
        assert!(store.requeue_all(&vfs).is_empty());
        let ups = store.take_uploads();
        assert_eq!((ups[0].image.width, ups[0].image.height), (64, 21));
        assert_eq!(store.info(info.id).unwrap().width, 300);
    }

    #[test]
    fn decodes_the_jpeg_fixture() {
        let bytes = include_bytes!("../../../tests/projects/two-buttons/sprites/player.jpg");
        let image = decode_image(bytes, "player.jpg").unwrap();
        assert!(image.width > 0 && image.height > 0);
        assert_eq!(
            image.pixels.len(),
            (image.width * image.height * 4) as usize
        );
        assert!(image.pixels.chunks(4).all(|p| p[3] == 255));
    }

    #[test]
    fn cmyk_and_gray_jpegs_decode_to_opaque_rgba() {
        // An Adobe CMYK 8×8 picture: quadrants (0,0,128), (254,0,128), (0,254,128),
        // (254,254,128) in RGB (as PIL converts it).
        let bytes = include_bytes!("../../../tests/projects/tester_m6_tex/cmyk.jpg");
        let image = decode_image(bytes, "cmyk.jpg").unwrap();
        assert_eq!((image.width, image.height), (8, 8));
        assert!(image.pixels.chunks(4).all(|p| p[3] == 255));
        let at = |x: usize, y: usize| &image.pixels[(y * 8 + x) * 4..][..4];
        for ((x, y), want) in [
            ((1, 1), [0, 0, 128]),
            ((6, 1), [254, 0, 128]),
            ((1, 6), [0, 254, 128]),
            ((6, 6), [254, 254, 128]),
        ] {
            let got = at(x, y);
            assert!(
                got.iter()
                    .zip(want)
                    .all(|(&g, w): (&u8, u8)| g.abs_diff(w) <= 12),
                "({x}, {y}): {got:?}, want {want:?}"
            );
        }
        let bytes = include_bytes!("../../../tests/projects/tester_m6_tex/grayj.jpg");
        let image = decode_image(bytes, "grayj.jpg").unwrap();
        assert!(
            image
                .pixels
                .chunks(4)
                .all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2])
        );
    }

    #[test]
    fn store_caches_and_queues_uploads() {
        let png = png_bytes(3, 2, png::ColorType::Rgb, &[0; 18]);
        let vfs = MemoryVfs::new()
            .with_file("a.png", png.clone())
            .unwrap()
            .with_file("bad.png", "nope")
            .unwrap();
        let mut store = TextureStore::new();
        let a = ResPath::new("a.png").unwrap();
        let first = store.load(&vfs, &a).unwrap();
        assert_eq!((first.width, first.height), (3, 2));
        assert_eq!(store.load(&vfs, &a).unwrap(), first);
        assert_eq!(store.len(), 1);
        let bad = ResPath::new("bad.png").unwrap();
        assert!(store.load(&vfs, &bad).is_err());
        assert!(store.has_failed(&bad));
        assert!(
            store
                .load(&vfs, &ResPath::new("none.png").unwrap())
                .is_err()
        );

        let ups = store.take_uploads();
        assert_eq!(ups.len(), 1);
        assert_eq!(ups[0].id, first.id);
        assert!(store.take_uploads().is_empty());
        assert!(store.requeue_all(&vfs).is_empty());
        assert_eq!(store.take_uploads().len(), 1);
        assert_eq!(store.path(first.id), Some(&a));

        // A generated texture takes the next id and is never queued or re-decoded.
        let page = store.add_generated(1024, 1024).unwrap();
        assert_eq!(page, TextureId(1));
        assert_eq!(
            store.info(page).map(|i| (i.width, i.height)),
            Some((1024, 1024))
        );
        assert_eq!(store.path(page), None);
        assert!(store.requeue_all(&vfs).is_empty());
        assert_eq!(store.take_uploads().len(), 1);
    }
}

#[cfg(test)]
mod big_jpeg_tests {
    use super::*;

    #[test]
    fn a_phone_screenshot_sized_jpeg_decodes_at_full_size() {
        let bytes = include_bytes!("../tests/data_shot_2340x1080.jpg");
        let image = decode_image(bytes, "shot.jpg").unwrap();
        assert_eq!((image.width, image.height), (2340, 1080));
        let p = &image.pixels[(540 * 2340 + 1000) * 4..][..4];
        assert!(p[0] > 150 && p[1] < 90 && p[3] == 255, "{p:?}");
        // On a GPU limited to 2048 it shrinks, keeping the ratio.
        let (w, h) = fit_size(image.width, image.height, 2048);
        let small = downscale(&image, w, h);
        assert_eq!((small.width, small.height), (2048, 945));
    }
}
