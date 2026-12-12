//! Text layout (`docs/ARCHITECTURE.md` §7.4): lines broken at `\n`, glyphs placed with their
//! advances and pair kerning, lines one line height apart and centered in the text box
//! (the object's position is the center of its box, `docs/engine-api.md` §22.5).
//!
//! Everything is in font units with y up, relative to the center of the box; the caller
//! scales by `pixels / units_per_em`. No shaping (ligatures, Arabic joining): one character
//! is one glyph.

use super::font::{Font, KernCache, LineMetrics};

/// A tab moves the pen as far as this many spaces.
pub const TAB_SPACES: f32 = 4.0;

/// What layout needs from a font (a trait so the rules can be tested with made-up metrics).
pub trait LayoutFont {
    fn glyph(&mut self, c: char) -> u16;
    fn advance(&mut self, glyph: u16) -> f32;
    fn kerning(&mut self, left: u16, right: u16) -> f32;
    fn line_metrics(&self) -> LineMetrics;
}

/// A [`Font`] with its kerning cache.
pub struct CachedFont<'a> {
    pub font: &'a Font,
    pub kern: &'a mut KernCache,
}

impl LayoutFont for CachedFont<'_> {
    fn glyph(&mut self, c: char) -> u16 {
        self.font.glyph(c)
    }

    fn advance(&mut self, glyph: u16) -> f32 {
        self.font.advance(glyph)
    }

    fn kerning(&mut self, left: u16, right: u16) -> f32 {
        self.kern.get(self.font, left, right)
    }

    fn line_metrics(&self) -> LineMetrics {
        self.font.line_metrics()
    }
}

/// One glyph of a laid-out text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    pub glyph: u16,
    /// The glyph's origin (pen position on the baseline) from the center of the box.
    pub origin: [f32; 2],
}

/// A laid-out text, in font units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// Width (the longest line) and height (first ascent to last descent) of the box.
    pub size: [f32; 2],
    pub lines: usize,
    pub glyphs: Vec<PlacedGlyph>,
}

/// Lays `text` out. Every line ends at `\n` (a `\r` before it is dropped); a tab is
/// [`TAB_SPACES`] spaces wide; other control characters take no room. A character the font
/// does not have is drawn as the font's "missing" box (glyph 0).
pub fn layout(font: &mut impl LayoutFont, text: &str) -> Layout {
    let metrics = font.line_metrics();
    let line_height = metrics.line_height();
    let space = font.glyph(' ');
    let tab = font.advance(space) * TAB_SPACES;

    // Pass 1: glyphs and pen positions per line, from the line's left end.
    let mut lines: Vec<(f32, Vec<PlacedGlyph>)> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut pen = 0.0f32;
        let mut prev: Option<u16> = None;
        let mut glyphs = Vec::new();
        for c in line.chars() {
            if c == '\t' {
                pen += tab;
                prev = None;
                continue;
            }
            if c.is_control() {
                continue;
            }
            let g = font.glyph(c);
            if let Some(p) = prev {
                pen += font.kerning(p, g);
            }
            glyphs.push(PlacedGlyph {
                glyph: g,
                origin: [pen, 0.0],
            });
            pen += font.advance(g);
            prev = Some(g);
        }
        lines.push((pen.max(0.0), glyphs));
    }

    let count = lines.len().max(1);
    let width = lines.iter().map(|(w, _)| *w).fold(0.0f32, f32::max);
    let height = (metrics.ascent - metrics.descent) + (count - 1) as f32 * line_height;

    // Pass 2: center each line in the box; baselines go down from the top.
    let top = height / 2.0;
    let mut out = Vec::with_capacity(lines.iter().map(|(_, g)| g.len()).sum());
    for (i, (line_width, glyphs)) in lines.into_iter().enumerate() {
        let left = -line_width / 2.0;
        let baseline = top - metrics.ascent - i as f32 * line_height;
        out.extend(glyphs.into_iter().map(|g| PlacedGlyph {
            glyph: g.glyph,
            origin: [left + g.origin[0], baseline],
        }));
    }
    Layout {
        size: [width, height],
        lines: count,
        glyphs: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every glyph is 10 units wide, "AV" kerns by -3; ascent 8, descent -2, gap 1.
    struct Fake;

    impl LayoutFont for Fake {
        fn glyph(&mut self, c: char) -> u16 {
            if c == '?' { 0 } else { c as u16 }
        }
        fn advance(&mut self, _: u16) -> f32 {
            10.0
        }
        fn kerning(&mut self, l: u16, r: u16) -> f32 {
            if (l, r) == ('A' as u16, 'V' as u16) {
                -3.0
            } else {
                0.0
            }
        }
        fn line_metrics(&self) -> LineMetrics {
            LineMetrics {
                ascent: 8.0,
                descent: -2.0,
                line_gap: 1.0,
            }
        }
    }

    fn origins(l: &Layout) -> Vec<[f32; 2]> {
        l.glyphs.iter().map(|g| g.origin).collect()
    }

    #[test]
    fn one_line_is_centered_on_the_box() {
        let l = layout(&mut Fake, "abc");
        assert_eq!(l.size, [30.0, 10.0]);
        assert_eq!(l.lines, 1);
        // Top at +5, ascent 8: the baseline is at -3.
        assert_eq!(origins(&l), vec![[-15.0, -3.0], [-5.0, -3.0], [5.0, -3.0]]);
    }

    #[test]
    fn kerning_moves_the_next_glyph() {
        let l = layout(&mut Fake, "AVA");
        assert_eq!(l.size[0], 27.0);
        let xs: Vec<f32> = l.glyphs.iter().map(|g| g.origin[0]).collect();
        assert_eq!(xs, vec![-13.5, -6.5, 3.5]);
    }

    #[test]
    fn lines_break_at_newlines_and_are_centered() {
        let l = layout(&mut Fake, "abcd\nab\r\n\nx");
        assert_eq!(l.lines, 4);
        // Line height 11: 10 for the first line, 3 more lines of 11.
        assert_eq!(l.size, [40.0, 43.0]);
        let o = origins(&l);
        assert_eq!(o[0], [-20.0, 13.5]);
        assert_eq!(o[4], [-10.0, 2.5]);
        assert_eq!(o[5], [0.0, 2.5]);
        // The empty third line takes its room; "x" is on the fourth.
        assert_eq!(o[6], [-5.0, -19.5]);
        assert_eq!(o.len(), 7);
    }

    #[test]
    fn empty_text_has_one_line_of_height() {
        let l = layout(&mut Fake, "");
        assert_eq!(l.size, [0.0, 10.0]);
        assert!(l.glyphs.is_empty());
        let l = layout(&mut Fake, "\n");
        assert_eq!((l.lines, l.size), (2, [0.0, 21.0]));
    }

    #[test]
    fn tabs_controls_and_missing_glyphs() {
        // A tab is 4 spaces (40 units) and breaks kerning; a bell takes no room.
        let l = layout(&mut Fake, "A\tV\u{7}?");
        assert_eq!(l.size[0], 10.0 + 40.0 + 10.0 + 10.0);
        let g: Vec<u16> = l.glyphs.iter().map(|g| g.glyph).collect();
        assert_eq!(g, vec!['A' as u16, 'V' as u16, 0]);
        assert_eq!(l.glyphs[1].origin[0] - l.glyphs[0].origin[0], 50.0);
    }
}
