//! Text (`docs/ARCHITECTURE.md` §7.4): fonts, layout, the glyph atlas, and turning the
//! `Text` items of a [`DrawList`] into glyph quads.
//!
//! - Fonts are loaded once per path ([`TextSystem::load_font`], `load.font`) and parsed by
//!   `fontdue`; the default font (Noto Sans) is a separate file found at run time
//!   ([`DefaultFont`]), never compiled into the binary (its license, the OFL, must stay a
//!   separate file next to it, §17).
//! - Sizes: scale 1 is a font size of [`BASE_FONT_SIZE`] game pixels (pixels per em). A
//!   `Text` object's `size` is its measured box at scale 1 ([`TextSystem::measure`]).
//! - Drawing: after the engine built the frame's list, [`TextSystem::prepare`] lays out
//!   every text and rasterizes its glyphs at the **physical** size (font size × real pixels
//!   per game pixel × camera zoom for world texts), so text is sharp on dense screens; the
//!   renderer draws the quads with its sprite shader (the atlas samples as premultiplied
//!   white × coverage).

mod atlas;
mod font;
mod layout;

use murka_i18n::t;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

pub use atlas::{AtlasRect, CoverageUpload, GlyphAtlas, MAX_PAGES, PAD, PAGE_SIZE};
pub use font::{Font, FontData, GlyphBitmap, KernCache, LineMetrics};
pub use layout::{CachedFont, Layout, LayoutFont, PlacedGlyph, TAB_SPACES, layout};

use crate::draw::{DrawCmd, DrawList, GlyphQuad, Space};
use crate::texture::TextureStore;
use crate::vfs::{ResPath, Vfs};

/// The font size (pixels per em) of a text with scale 1 (`docs/engine-api.md` §5.2).
pub const BASE_FONT_SIZE: f64 = 32.0;
/// Glyphs are never rasterized larger than this many real pixels per em; larger texts are
/// drawn from these bitmaps, stretched (and a little soft), so the atlas stays small.
pub const MAX_RASTER_SIZE: f32 = 256.0;
/// The file name of the default font.
pub const DEFAULT_FONT_FILE: &str = "NotoSans-Regular.ttf";
/// The folder of the engine's fonts inside an engine `assets` folder (also inside the
/// player APK's `assets/engine/`), next to their license `OFL.txt`.
pub const FONTS_DIR: &str = "fonts";

/// Where the default font comes from.
#[derive(Clone, Debug, Default)]
pub enum DefaultFont {
    /// Look for the file on disk ([`default_font_candidates`]): desktop runs and tests.
    #[default]
    Search,
    /// The host read the file (Android: from the APK's assets).
    Data(FontData),
    /// No default font: texts are measured roughly and not drawn.
    None,
}

/// Where [`DefaultFont::Search`] looks for the default font, in order:
/// `<folder of the running program>/assets/fonts/`, then the engine's source tree
/// (`engine/assets/fonts/`, compiled in from the crate's location, for `cargo run` and
/// tests).
pub fn default_font_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        out.push(dir.join("assets").join(FONTS_DIR).join(DEFAULT_FONT_FILE));
    }
    out.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets")
            .join(FONTS_DIR)
            .join(DEFAULT_FONT_FILE),
    );
    out
}

/// The first existing file of [`default_font_candidates`].
pub fn find_default_font_file() -> Option<PathBuf> {
    default_font_candidates().into_iter().find(|p| p.is_file())
}

/// The searched default font, read and parsed once per process (tests open many games).
fn searched_default_font() -> Result<Arc<Font>, String> {
    static FONT: OnceLock<Result<Arc<Font>, String>> = OnceLock::new();
    FONT.get_or_init(|| {
        let Some(path) = find_default_font_file() else {
            let looked: Vec<String> = default_font_candidates()
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            return Err(match looked.as_slice() {
                [first, second, ..] => t!(
                    CoreFontDefaultNotFound,
                    file = DEFAULT_FONT_FILE,
                    first = first,
                    second = second
                ),
                _ => t!(
                    CoreFontDefaultNotFoundOne,
                    file = DEFAULT_FONT_FILE,
                    first = looked.first().map_or("", String::as_str)
                ),
            });
        };
        let bytes = std::fs::read(&path).map_err(|e| {
            t!(
                CoreFontCannotReadDefault,
                path = path.display().to_string(),
                error = e.to_string()
            )
        })?;
        Font::parse(FontData::from(bytes))
            .map(Arc::new)
            .map_err(|e| {
                t!(
                    CoreFontCannotUseDefault,
                    path = path.display().to_string(),
                    reason = e
                )
            })
    })
    .clone()
}

/// A loaded font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GlyphKey {
    font: FontId,
    glyph: u16,
    /// Real pixels per em.
    px: u16,
}

/// A glyph in the atlas: its rectangle and where the bitmap sits on the pen position.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CachedGlyph {
    rect: AtlasRect,
    xmin: i32,
    ymin: i32,
}

struct LoadedFont {
    font: Arc<Font>,
    kern: KernCache,
}

/// Rough measures without any font: an average letter is about half as wide as the font
/// size, a line about 1.36 times as high (Noto Sans).
const ROUGH_ADVANCE: f64 = 0.55;
const ROUGH_LINE: f64 = 1.36;

/// Fonts, the glyph atlas and text layout of one game.
#[derive(Default)]
pub struct TextSystem {
    default_source: DefaultFont,
    /// The default font once looked for (`Err`: why it is missing).
    default: Option<Result<FontId, String>>,
    /// The missing default font was reported (once per game).
    reported_missing: bool,
    fonts: Vec<LoadedFont>,
    by_path: HashMap<ResPath, FontId>,
    /// Font files that could not be loaded, so each is reported once.
    failed: HashMap<ResPath, String>,
    atlas: GlyphAtlas,
    glyphs: HashMap<GlyphKey, Option<CachedGlyph>>,
}

impl TextSystem {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets where the default font comes from (before the first text is measured).
    pub fn set_default_font(&mut self, source: DefaultFont) {
        self.default_source = source;
        self.default = None;
    }

    /// The default font, loaded on first use. `None` when it is missing; the reason is
    /// given once by [`TextSystem::take_missing_font_warning`].
    pub fn default_font(&mut self) -> Option<FontId> {
        if self.default.is_none() {
            let loaded = match &self.default_source {
                DefaultFont::Search => searched_default_font(),
                DefaultFont::Data(data) => Font::parse(data.clone()).map(Arc::new).map_err(|e| {
                    t!(
                        CoreFontCannotUseDefault,
                        path = DEFAULT_FONT_FILE,
                        reason = e
                    )
                }),
                DefaultFont::None => Err(t!(CoreFontNoDefaultGiven)),
            };
            self.default = Some(loaded.map(|font| self.add(font)));
        }
        self.default.as_ref().and_then(|r| r.as_ref().ok().copied())
    }

    /// Once per game, after the default font turned out to be missing: the warning.
    pub fn take_missing_font_warning(&mut self) -> Option<String> {
        let Some(Err(reason)) = &self.default else {
            return None;
        };
        if self.reported_missing {
            return None;
        }
        self.reported_missing = true;
        Some(t!(CoreFontMissingWarning, reason = reason, dir = FONTS_DIR))
    }

    fn add(&mut self, font: Arc<Font>) -> FontId {
        let id = FontId(self.fonts.len() as u32);
        self.fonts.push(LoadedFont {
            font,
            kern: KernCache::default(),
        });
        id
    }

    /// The font at `path` (TTF or OTF), read and parsed on first use.
    pub fn load_font(&mut self, vfs: &dyn Vfs, path: &ResPath) -> Result<FontId, String> {
        if let Some(&id) = self.by_path.get(path) {
            return Ok(id);
        }
        if let Some(message) = self.failed.get(path) {
            return Err(message.clone());
        }
        let loaded = vfs
            .read(path)
            .map_err(|e| {
                t!(
                    CoreFontCannotRead,
                    path = path.as_str(),
                    reason = e.to_string()
                )
            })
            .and_then(|bytes| {
                Font::parse(FontData::from(bytes))
                    .map_err(|e| t!(CoreFontCannotRead, path = path.as_str(), reason = e))
            });
        match loaded {
            Ok(font) => {
                let id = self.add(Arc::new(font));
                self.by_path.insert(path.clone(), id);
                Ok(id)
            }
            Err(message) => {
                self.failed.insert(path.clone(), message.clone());
                Err(message)
            }
        }
    }

    /// Whether `path` failed to load before.
    pub fn has_failed(&self, path: &ResPath) -> bool {
        self.failed.contains_key(path)
    }

    pub fn font(&self, id: FontId) -> Option<&Font> {
        self.fonts.get(id.0 as usize).map(|f| f.font.as_ref())
    }

    /// The font of a text: its own (if it loads), else the default one.
    fn font_of(&mut self, vfs: &dyn Vfs, path: Option<&ResPath>) -> Option<FontId> {
        path.and_then(|p| self.load_font(vfs, p).ok())
            .or_else(|| self.default_font())
    }

    /// Lays `text` out in `font`'s units.
    pub fn layout(&mut self, font: FontId, text: &str) -> Option<(Layout, f32)> {
        let f = self.fonts.get_mut(font.0 as usize)?;
        let upem = f.font.units_per_em();
        let mut cached = CachedFont {
            font: &f.font,
            kern: &mut f.kern,
        };
        Some((layout(&mut cached, text), upem))
    }

    /// The box of `text` at scale 1 ([`BASE_FONT_SIZE`]) in game pixels: the width of the
    /// longest line and the height of all lines. Without a font: a rough guess.
    pub fn measure(&mut self, font: Option<FontId>, text: &str) -> [f64; 2] {
        match font.and_then(|f| self.layout(f, text)) {
            Some((l, upem)) => {
                let k = BASE_FONT_SIZE / f64::from(upem);
                [f64::from(l.size[0]) * k, f64::from(l.size[1]) * k]
            }
            None => rough_size(text),
        }
    }

    /// Fills in the glyphs of every `Text` item of `list`. `pixels_per_unit` is how many
    /// real pixels one game pixel covers on the screen (world items also get the camera
    /// zoom). Returns warnings (fonts or glyphs that could not be prepared).
    pub fn prepare(
        &mut self,
        vfs: &dyn Vfs,
        textures: &mut TextureStore,
        list: &mut DrawList,
        pixels_per_unit: f64,
    ) -> Vec<String> {
        if self.atlas.needs_reset() {
            self.atlas.reset();
            self.glyphs.clear();
        }
        let zoom = f64::from(list.camera.zoom);
        let zoom = if zoom.is_finite() && zoom > 0.0 {
            zoom
        } else {
            1.0
        };
        let mut warnings = Vec::new();
        for item in &mut list.items {
            let ppu = match item.space {
                Space::World => pixels_per_unit * zoom,
                Space::Screen => pixels_per_unit,
            };
            if let DrawCmd::Text {
                text,
                font,
                scale,
                size,
                glyphs,
                ..
            } = &mut item.cmd
            {
                let k = f64::from(scale.abs());
                let font_px = BASE_FONT_SIZE * k;
                glyphs.clear();
                let laid_out = self
                    .font_of(vfs, font.as_ref())
                    .and_then(|id| self.layout(id, text).map(|l| (id, l)));
                let Some((id, (l, upem))) = laid_out else {
                    let [w, h] = rough_size(text);
                    *size = [(w * k) as f32, (h * k) as f32];
                    continue;
                };
                let to_game = (font_px / f64::from(upem)) as f32;
                *size = [l.size[0] * to_game, l.size[1] * to_game];
                if let Err(e) = self.place_glyphs(textures, id, &l, font_px, ppu, upem, glyphs) {
                    warnings.push(format!("warning: {e}\n"));
                }
            }
        }
        warnings
    }

    #[allow(clippy::too_many_arguments)]
    fn place_glyphs(
        &mut self,
        textures: &mut TextureStore,
        font: FontId,
        l: &Layout,
        font_px: f64,
        ppu: f64,
        upem: f32,
        out: &mut Vec<GlyphQuad>,
    ) -> Result<(), String> {
        let physical = font_px * ppu;
        // Smaller than half a real pixel: nothing to see.
        if !(physical.is_finite() && physical >= 0.5) {
            return Ok(());
        }
        let raster_px = (physical.round() as f32).clamp(1.0, MAX_RASTER_SIZE);
        // Game pixels per bitmap pixel, and per font unit.
        let k = (font_px / f64::from(raster_px)) as f32;
        let to_game = (font_px / f64::from(upem)) as f32;
        for g in &l.glyphs {
            let key = GlyphKey {
                font,
                glyph: g.glyph,
                px: raster_px as u16,
            };
            let cached = match self.glyphs.get(&key) {
                Some(c) => *c,
                None => {
                    let made = self.rasterize(textures, key)?;
                    self.glyphs.insert(key, made);
                    made
                }
            };
            let Some(c) = cached else { continue };
            let pad = PAD as f32;
            let w = c.rect.width as f32 * k;
            let h = c.rect.height as f32 * k;
            let left = g.origin[0] * to_game + (c.xmin as f32 - pad) * k;
            let bottom = g.origin[1] * to_game + (c.ymin as f32 - pad) * k;
            out.push(GlyphQuad {
                texture_id: c.rect.texture,
                offset: [left + w / 2.0, bottom + h / 2.0],
                size: [w, h],
                uv: c.rect.uv(),
            });
        }
        Ok(())
    }

    fn rasterize(
        &mut self,
        textures: &mut TextureStore,
        key: GlyphKey,
    ) -> Result<Option<CachedGlyph>, String> {
        let Some(font) = self.font(key.font) else {
            return Ok(None);
        };
        let bitmap = font.rasterize(key.glyph, f32::from(key.px));
        if bitmap.width == 0 || bitmap.height == 0 {
            return Ok(None);
        }
        let rect = self
            .atlas
            .insert(textures, bitmap.width, bitmap.height, &bitmap.coverage)?;
        Ok(rect.map(|rect| CachedGlyph {
            rect,
            xmin: bitmap.xmin,
            ymin: bitmap.ymin,
        }))
    }

    /// Atlas rows changed since the last call, for the renderer.
    pub fn take_uploads(&mut self) -> Vec<CoverageUpload> {
        self.atlas.take_uploads()
    }

    /// A new GL context: upload every atlas page again.
    pub fn requeue_all(&mut self) {
        self.atlas.requeue_all();
    }

    /// Atlas pages in use.
    pub fn atlas_pages(&self) -> usize {
        self.atlas.pages()
    }
}

/// The size of a text without a font (see [`ROUGH_ADVANCE`]).
fn rough_size(text: &str) -> [f64; 2] {
    let lines: Vec<&str> = text.split('\n').collect();
    let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    [
        BASE_FONT_SIZE * ROUGH_ADVANCE * longest as f64,
        BASE_FONT_SIZE * ROUGH_LINE * lines.len().max(1) as f64,
    ]
}
