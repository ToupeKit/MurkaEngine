//! One parsed font: outlines and metrics through `fontdue`, pair kerning from the font's
//! `GPOS` table through `ttf-parser` (fontdue only reads the old `kern` table, which modern
//! fonts such as Noto Sans no longer have).

use murka_i18n::t;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
use ttf_parser::{Face, GlyphId, Tag};

/// The bytes of a font file, shared cheaply (the default font is handed from the host to
/// every game it opens).
#[derive(Clone)]
pub struct FontData(Arc<[u8]>);

impl FontData {
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> FontData {
        FontData(bytes.into())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for FontData {
    fn from(bytes: Vec<u8>) -> Self {
        FontData::new(bytes)
    }
}

// The bytes themselves are of no use in a debug print (configs are printed in tests).
impl std::fmt::Debug for FontData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FontData({} bytes)", self.0.len())
    }
}

/// Vertical metrics of a font, in font units (y up: `descent` is negative).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
}

impl LineMetrics {
    /// From one baseline to the next.
    pub fn line_height(&self) -> f32 {
        self.ascent - self.descent + self.line_gap
    }
}

/// A rasterized glyph: coverage rows from the top, and where the bitmap sits relative to the
/// glyph's origin on the baseline (pixels, y up).
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphBitmap {
    pub width: u32,
    pub height: u32,
    pub xmin: i32,
    pub ymin: i32,
    pub coverage: Vec<u8>,
}

/// The largest glyph bitmap side [`Font::rasterize`] makes: a glyph atlas page
/// ([`super::PAGE_SIZE`]) cannot hold a bigger one.
const MAX_GLYPH_SIDE: usize = super::PAGE_SIZE as usize;

/// A font ready for layout and rasterization.
pub struct Font {
    raster: fontdue::Font,
    data: Arc<[u8]>,
    units_per_em: f32,
    line: LineMetrics,
    /// `GPOS` lookups of the `kern` feature, in lookup-list order.
    kern_lookups: Vec<u16>,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font")
            .field("name", &self.raster.name())
            .field("units_per_em", &self.units_per_em)
            .finish()
    }
}

/// Whether the bytes start like a font file; the reason in words for beginners if not.
fn check_kind(bytes: &[u8]) -> Result<(), String> {
    match bytes.get(..4) {
        Some([0, 1, 0, 0]) | Some(b"true") | Some(b"OTTO") | Some(b"ttcf") => Ok(()),
        Some(b"wOFF") | Some(b"wOF2") => Err(t!(CoreFontWoff)),
        None => Err(t!(CoreFontEmptyFile)),
        Some(_) => Err(t!(CoreFontNotTtf)),
    }
}

impl Font {
    /// Parses a TTF or OTF file (the first face of a collection).
    pub fn parse(data: FontData) -> Result<Font, String> {
        let data = data.0;
        check_kind(&data)?;
        let face =
            Face::parse(&data, 0).map_err(|e| t!(CoreFontDamagedWhy, why = e.to_string()))?;
        let line = LineMetrics {
            ascent: f32::from(face.ascender()),
            descent: f32::from(face.descender()),
            line_gap: f32::from(face.line_gap()),
        };
        let units_per_em = f32::from(face.units_per_em());
        if units_per_em.is_nan() || units_per_em <= 0.0 || line.line_height() <= 0.0 {
            return Err(t!(CoreFontDamagedNoSize));
        }
        let kern_lookups = kern_lookups(&face);
        let settings = fontdue::FontSettings {
            collection_index: 0,
            scale: 40.0,
            // No shaping in v1 (ARCHITECTURE.md §7.4): substituted glyphs are never drawn.
            load_substitutions: false,
        };
        // fontdue indexes its tables directly; a damaged file must not take the game down.
        let raster = catch_unwind(AssertUnwindSafe(|| {
            fontdue::Font::from_bytes(&*data, settings)
        }))
        .map_err(|_| t!(CoreFontDamaged))?
        .map_err(|e| t!(CoreFontDamagedWhy, why = e))?;
        if raster.glyph_count() == 0 {
            return Err(t!(CoreFontNoLetters));
        }
        Ok(Font {
            raster,
            data,
            units_per_em,
            line,
            kern_lookups,
        })
    }

    pub fn units_per_em(&self) -> f32 {
        self.units_per_em
    }

    pub fn line_metrics(&self) -> LineMetrics {
        self.line
    }

    /// The glyph of a character (0, the "missing" box, when the font does not have it).
    pub fn glyph(&self, c: char) -> u16 {
        self.raster.lookup_glyph_index(c)
    }

    pub fn has_glyph(&self, c: char) -> bool {
        self.raster.has_glyph(c)
    }

    /// How far the pen moves after `glyph`, in font units.
    pub fn advance(&self, glyph: u16) -> f32 {
        if glyph >= self.raster.glyph_count() {
            return 0.0;
        }
        self.raster
            .metrics_indexed(glyph, self.units_per_em)
            .advance_width
    }

    /// The horizontal kerning between two glyphs in font units (usually negative): the
    /// `GPOS` pair adjustments of the `kern` feature, else the old `kern` table.
    pub fn kerning(&self, left: u16, right: u16) -> f32 {
        if !self.kern_lookups.is_empty() {
            if let Some(units) = self.gpos_kerning(left, right) {
                return units;
            }
        }
        self.raster
            .horizontal_kern_indexed(left, right, self.units_per_em)
            .unwrap_or(0.0)
    }

    fn gpos_kerning(&self, left: u16, right: u16) -> Option<f32> {
        // `Face` borrows the bytes, so it is parsed again here; callers cache the pairs.
        let face = Face::parse(&self.data, 0).ok()?;
        let gpos = face.tables().gpos?;
        let (l, r) = (GlyphId(left), GlyphId(right));
        let mut total = 0i32;
        for &index in &self.kern_lookups {
            let Some(lookup) = gpos.lookups.get(index) else {
                continue;
            };
            for sub in lookup.subtables.into_iter::<PositioningSubtable>() {
                let PositioningSubtable::Pair(pair) = sub else {
                    continue;
                };
                let Some(covered) = pair.coverage().get(l) else {
                    continue;
                };
                let record = match pair {
                    PairAdjustment::Format1 { sets, .. } => {
                        sets.get(covered).and_then(|s| s.get(r))
                    }
                    PairAdjustment::Format2 {
                        classes, matrix, ..
                    } => matrix.get((classes.0.get(l), classes.1.get(r))),
                };
                // The first subtable of a lookup that has the pair decides for that lookup.
                if let Some((first, _)) = record {
                    total += i32::from(first.x_advance);
                    break;
                }
            }
        }
        Some(total as f32)
    }

    /// Rasterizes `glyph` at `px` pixels per em. Empty glyphs (spaces) have a zero size.
    pub fn rasterize(&self, glyph: u16, px: f32) -> GlyphBitmap {
        if glyph >= self.raster.glyph_count() || px.is_nan() || px <= 0.0 {
            return GlyphBitmap {
                width: 0,
                height: 0,
                xmin: 0,
                ymin: 0,
                coverage: Vec::new(),
            };
        }
        let empty = || GlyphBitmap {
            width: 0,
            height: 0,
            xmin: 0,
            ymin: 0,
            coverage: Vec::new(),
        };
        // A damaged font can give a glyph a box far bigger than its em (coordinates up to
        // ±32767 font units): fontdue would allocate width × height floats before drawing,
        // gigabytes for one letter. Such a glyph could not go into the atlas anyway.
        let size = self.raster.metrics_indexed(glyph, px);
        if size.width > MAX_GLYPH_SIDE || size.height > MAX_GLYPH_SIDE {
            return empty();
        }
        // fontdue indexes its outline data directly, like in `parse`.
        let Ok((m, coverage)) = catch_unwind(AssertUnwindSafe(|| {
            self.raster.rasterize_indexed(glyph, px)
        })) else {
            return empty();
        };
        let width = u32::try_from(m.width).unwrap_or(0);
        let height = u32::try_from(m.height).unwrap_or(0);
        let consistent = coverage.len() == (width as usize) * (height as usize);
        GlyphBitmap {
            width: if consistent { width } else { 0 },
            height: if consistent { height } else { 0 },
            xmin: m.xmin,
            ymin: m.ymin,
            coverage: if consistent { coverage } else { Vec::new() },
        }
    }
}

/// The `GPOS` lookups of every `kern` feature (once each, in lookup-list order). Features of
/// several scripts usually share their lookups, so applying each lookup once does not count
/// a pair twice.
fn kern_lookups(face: &Face) -> Vec<u16> {
    let Some(gpos) = face.tables().gpos else {
        return Vec::new();
    };
    let kern = Tag::from_bytes(b"kern");
    let mut out: Vec<u16> = Vec::new();
    for feature in gpos.features {
        if feature.tag != kern {
            continue;
        }
        for index in feature.lookup_indices {
            if !out.contains(&index) {
                out.push(index);
            }
        }
    }
    out.sort_unstable();
    out
}

/// Kerning pairs already looked up, per font (`GPOS` lookups walk several tables).
#[derive(Default)]
pub struct KernCache {
    pairs: HashMap<u32, f32>,
}

/// More pairs than this and the cache starts over (a game showing ever new texts).
const MAX_KERN_PAIRS: usize = 65_536;

impl KernCache {
    pub fn get(&mut self, font: &Font, left: u16, right: u16) -> f32 {
        let key = (u32::from(left) << 16) | u32::from(right);
        if let Some(&units) = self.pairs.get(&key) {
            return units;
        }
        if self.pairs.len() >= MAX_KERN_PAIRS {
            self.pairs.clear();
        }
        let units = font.kerning(left, right);
        self.pairs.insert(key, units);
        units
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_files_that_are_no_fonts() {
        let e = Font::parse(FontData::new(b"hello world".to_vec())).unwrap_err();
        assert_eq!(e, "it is not a TTF or OTF font");
        let e = Font::parse(FontData::new(b"wOFF\0\0\0\0".to_vec())).unwrap_err();
        assert!(e.contains("WOFF"), "{e}");
        let e = Font::parse(FontData::new(Vec::new())).unwrap_err();
        assert!(e.contains("empty"), "{e}");
        // The right magic, but nothing after it.
        let e = Font::parse(FontData::new(vec![0, 1, 0, 0, 0, 0])).unwrap_err();
        assert!(e.starts_with("the font file is damaged"), "{e}");
        assert_eq!(
            format!("{:?}", FontData::new(vec![1, 2, 3])),
            "FontData(3 bytes)"
        );
    }

    #[test]
    fn glyphs_larger_than_an_atlas_page_are_not_rasterized() {
        let path = super::super::find_default_font_file().expect("NotoSans-Regular.ttf");
        let font = Font::parse(FontData::new(std::fs::read(path).unwrap())).unwrap();
        let w = font.glyph('W');
        let normal = font.rasterize(w, 64.0);
        assert!(normal.width > 0 && normal.height > 0);
        // A glyph box this big (what a damaged font's coordinates give at a normal size)
        // is refused before fontdue allocates it.
        let huge = font.rasterize(w, 100_000.0);
        assert_eq!((huge.width, huge.height, huge.coverage.len()), (0, 0, 0));
    }
}
