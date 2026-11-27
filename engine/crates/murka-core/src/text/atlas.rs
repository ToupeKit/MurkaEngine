//! The glyph atlas (`docs/ARCHITECTURE.md` §7.4): coverage bitmaps of glyphs packed on
//! shelves into `R8` pages of [`PAGE_SIZE`]², more pages when one is full.
//!
//! The atlas keeps the CPU copy of every page (a generated texture, §7.5): after a lost GL
//! context [`GlyphAtlas::requeue_all`] uploads them again. Changes reach the renderer as
//! row ranges ([`CoverageUpload`]), so adding a glyph uploads a few rows, not the page.
//!
//! Glyphs stay until the atlas is full: when a frame needs more than [`MAX_PAGES`] pages
//! (a text whose size changes smoothly makes new sizes every frame), the frame still gets
//! its extra page, and the next frame starts the atlas over ([`GlyphAtlas::needs_reset`]).

use crate::texture::{TextureId, TextureStore};

/// Width and height of a page in pixels.
pub const PAGE_SIZE: u32 = 1024;
/// Pages kept before the atlas starts over (1 MB of memory each, on the CPU and the GPU).
pub const MAX_PAGES: usize = 4;
/// Empty pixels around every glyph, so linear filtering never reads a neighbor.
pub const PAD: u32 = 1;

/// Rows of a coverage (`R8`) texture for the renderer: `rows` rows from row `y` (from the
/// top) of a `width`×`height` texture, `width` bytes each. The texture samples as
/// `(c, c, c, c)` (swizzle RRRR): white with premultiplied alpha `c`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverageUpload {
    pub id: TextureId,
    pub width: u32,
    pub height: u32,
    pub y: u32,
    pub rows: u32,
    pub pixels: Vec<u8>,
}

/// Where a glyph was put: a rectangle of the page (with its padding), in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasRect {
    pub texture: TextureId,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl AtlasRect {
    /// u0, v0 (top-left), u1, v1 (bottom-right) of the whole rectangle.
    pub fn uv(&self) -> [f32; 4] {
        let s = PAGE_SIZE as f32;
        [
            self.x as f32 / s,
            self.y as f32 / s,
            (self.x + self.width) as f32 / s,
            (self.y + self.height) as f32 / s,
        ]
    }
}

struct Shelf {
    y: u32,
    height: u32,
    /// The next free column.
    x: u32,
}

struct Page {
    texture: TextureId,
    pixels: Vec<u8>,
    shelves: Vec<Shelf>,
    /// The first row below the last shelf.
    bottom: u32,
    /// Rows changed since the last upload (`start..end`).
    dirty: Option<(u32, u32)>,
}

impl Page {
    fn clear(&mut self) {
        self.pixels.fill(0);
        self.shelves.clear();
        self.bottom = 0;
        self.dirty = Some((0, PAGE_SIZE));
    }

    fn mark(&mut self, y: u32, rows: u32) {
        let (start, end) = self.dirty.unwrap_or((y, y));
        self.dirty = Some((start.min(y), end.max(y + rows)));
    }

    /// A free spot for `w`×`h` pixels: the shelf that fits it most snugly, else a new shelf.
    fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let best = self
            .shelves
            .iter_mut()
            // A shelf much taller than the glyph would waste its height.
            .filter(|s| s.height >= h && s.height <= h + h / 4 + 2 && s.x + w <= PAGE_SIZE)
            .min_by_key(|s| s.height);
        if let Some(shelf) = best {
            let x = shelf.x;
            shelf.x += w;
            return Some((x, shelf.y));
        }
        if self.bottom + h > PAGE_SIZE {
            return None;
        }
        let y = self.bottom;
        self.shelves.push(Shelf { y, height: h, x: w });
        self.bottom += h;
        Some((0, y))
    }
}

/// The pages of glyph bitmaps.
#[derive(Default)]
pub struct GlyphAtlas {
    pages: Vec<Page>,
    /// Pages in use (the others are kept for their texture ids, empty).
    in_use: usize,
    /// A frame needed more than [`MAX_PAGES`] pages.
    overflowed: bool,
}

impl GlyphAtlas {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pages in use.
    pub fn pages(&self) -> usize {
        self.in_use
    }

    /// The atlas went over [`MAX_PAGES`]; start over before the next frame's glyphs.
    pub fn needs_reset(&self) -> bool {
        self.overflowed
    }

    /// Forgets every glyph (the caller forgets where its glyphs were, too).
    pub fn reset(&mut self) {
        self.in_use = 0;
        self.overflowed = false;
    }

    /// Copies a `width`×`height` coverage bitmap (rows from the top) into a free spot with
    /// [`PAD`] empty pixels around it. `None` for a bitmap larger than a page.
    pub fn insert(
        &mut self,
        textures: &mut TextureStore,
        width: u32,
        height: u32,
        coverage: &[u8],
    ) -> Result<Option<AtlasRect>, String> {
        let (w, h) = (
            width.saturating_add(2 * PAD),
            height.saturating_add(2 * PAD),
        );
        if w > PAGE_SIZE || h > PAGE_SIZE || coverage.len() != (width * height) as usize {
            return Ok(None);
        }
        let mut found = None;
        for index in 0..self.in_use {
            if let Some((x, y)) = self.pages[index].place(w, h) {
                found = Some((index, x, y));
                break;
            }
        }
        let (index, x, y) = match found {
            Some(spot) => spot,
            None => {
                let index = self.open_page(textures)?;
                let Some((x, y)) = self.pages[index].place(w, h) else {
                    return Ok(None);
                };
                (index, x, y)
            }
        };
        let page = &mut self.pages[index];
        let stride = PAGE_SIZE as usize;
        for row in 0..height as usize {
            let src = &coverage[row * width as usize..][..width as usize];
            let start = (y as usize + PAD as usize + row) * stride + x as usize + PAD as usize;
            page.pixels[start..start + width as usize].copy_from_slice(src);
        }
        page.mark(y, h);
        Ok(Some(AtlasRect {
            texture: page.texture,
            x,
            y,
            width: w,
            height: h,
        }))
    }

    /// Takes the next page into use: a kept one (cleared) or a new one.
    fn open_page(&mut self, textures: &mut TextureStore) -> Result<usize, String> {
        if self.in_use >= MAX_PAGES {
            self.overflowed = true;
        }
        let index = self.in_use;
        if index < self.pages.len() {
            self.pages[index].clear();
        } else {
            let texture = textures.add_generated(PAGE_SIZE, PAGE_SIZE)?;
            self.pages.push(Page {
                texture,
                pixels: vec![0; (PAGE_SIZE * PAGE_SIZE) as usize],
                shelves: Vec::new(),
                bottom: 0,
                dirty: Some((0, PAGE_SIZE)),
            });
        }
        self.in_use += 1;
        Ok(index)
    }

    /// The rows changed since the last call, per page.
    pub fn take_uploads(&mut self) -> Vec<CoverageUpload> {
        let stride = PAGE_SIZE as usize;
        self.pages[..self.in_use]
            .iter_mut()
            .filter_map(|page| {
                let (start, end) = page.dirty.take()?;
                let end = end.min(PAGE_SIZE);
                (end > start).then(|| CoverageUpload {
                    id: page.texture,
                    width: PAGE_SIZE,
                    height: PAGE_SIZE,
                    y: start,
                    rows: end - start,
                    pixels: page.pixels[start as usize * stride..end as usize * stride].to_vec(),
                })
            })
            .collect()
    }

    /// A new GL context has none of the pages: upload every page in use again, whole.
    pub fn requeue_all(&mut self) {
        for page in &mut self.pages[..self.in_use] {
            page.dirty = Some((0, PAGE_SIZE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(w: u32, h: u32, value: u8) -> Vec<u8> {
        vec![value; (w * h) as usize]
    }

    #[test]
    fn glyphs_share_shelves_and_keep_padding() {
        let mut textures = TextureStore::new();
        let mut atlas = GlyphAtlas::new();
        let a = atlas
            .insert(&mut textures, 10, 20, &bitmap(10, 20, 200))
            .unwrap()
            .unwrap();
        assert_eq!((a.x, a.y, a.width, a.height), (0, 0, 12, 22));
        // Same height: next to it on the same shelf.
        let b = atlas
            .insert(&mut textures, 5, 20, &bitmap(5, 20, 100))
            .unwrap()
            .unwrap();
        assert_eq!((b.x, b.y), (12, 0));
        // Much smaller: a new shelf below (the tall one would waste room).
        let c = atlas
            .insert(&mut textures, 4, 4, &bitmap(4, 4, 50))
            .unwrap()
            .unwrap();
        assert_eq!((c.x, c.y), (0, 22));
        assert_eq!(a.texture, b.texture);
        assert_eq!(atlas.pages(), 1);

        let ups = atlas.take_uploads();
        assert_eq!(ups.len(), 1);
        // A new page goes up whole the first time.
        assert_eq!((ups[0].y, ups[0].rows), (0, PAGE_SIZE));
        let px = &ups[0].pixels;
        let at = |x: usize, y: usize| px[y * PAGE_SIZE as usize + x];
        assert_eq!(at(0, 0), 0, "padding");
        assert_eq!(at(1, 1), 200);
        assert_eq!(at(10, 20), 200);
        assert_eq!(at(11, 21), 0, "padding");
        assert_eq!(at(13, 1), 100);
        assert_eq!(at(1, 23), 50);
        assert!(atlas.take_uploads().is_empty());

        // Later glyphs upload only their rows.
        atlas
            .insert(&mut textures, 3, 3, &bitmap(3, 3, 9))
            .unwrap()
            .unwrap();
        let ups = atlas.take_uploads();
        assert_eq!((ups[0].y, ups[0].rows), (22, 5));
        assert_eq!(ups[0].pixels.len(), 5 * PAGE_SIZE as usize);

        atlas.requeue_all();
        assert_eq!(atlas.take_uploads()[0].rows, PAGE_SIZE);
        assert_eq!(a.uv(), [0.0, 0.0, 12.0 / 1024.0, 22.0 / 1024.0]);
    }

    #[test]
    fn full_pages_open_new_ones_and_overflow_resets() {
        let mut textures = TextureStore::new();
        let mut atlas = GlyphAtlas::new();
        // 500×500 glyphs (502 with padding): two per shelf, two shelves per page.
        let big = bitmap(500, 500, 1);
        let mut ids = Vec::new();
        for _ in 0..4 * MAX_PAGES {
            let r = atlas
                .insert(&mut textures, 500, 500, &big)
                .unwrap()
                .unwrap();
            ids.push(r.texture);
        }
        assert_eq!(atlas.pages(), MAX_PAGES);
        assert!(!atlas.needs_reset());
        ids.dedup();
        assert_eq!(ids.len(), MAX_PAGES);
        // One more page than allowed: this frame still gets it.
        let extra = atlas
            .insert(&mut textures, 500, 500, &big)
            .unwrap()
            .unwrap();
        assert_eq!(atlas.pages(), MAX_PAGES + 1);
        assert!(atlas.needs_reset());
        let _ = atlas.take_uploads();

        atlas.reset();
        assert_eq!(atlas.pages(), 0);
        let again = atlas
            .insert(&mut textures, 2, 2, &bitmap(2, 2, 7))
            .unwrap()
            .unwrap();
        // The first page is reused, cleared and uploaded whole.
        assert_eq!(again.texture, ids[0]);
        assert_eq!((again.x, again.y), (0, 0));
        let ups = atlas.take_uploads();
        assert_eq!(ups.len(), 1);
        assert_eq!(ups[0].rows, PAGE_SIZE);
        assert_eq!(ups[0].pixels[PAGE_SIZE as usize + 1], 7);
        assert_eq!(ups[0].pixels[600 * PAGE_SIZE as usize + 600], 0, "cleared");
        assert_eq!(textures.len(), MAX_PAGES + 1);
        assert_ne!(extra.texture, ids[0]);
    }

    #[test]
    fn too_large_or_inconsistent_bitmaps_are_skipped() {
        let mut textures = TextureStore::new();
        let mut atlas = GlyphAtlas::new();
        let huge = bitmap(PAGE_SIZE, 1, 1);
        assert_eq!(
            atlas.insert(&mut textures, PAGE_SIZE, 1, &huge).unwrap(),
            None
        );
        assert_eq!(atlas.insert(&mut textures, 4, 4, &[0; 3]).unwrap(), None);
        assert_eq!(atlas.pages(), 0);
    }
}
