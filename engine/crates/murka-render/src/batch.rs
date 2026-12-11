//! Turning a `DrawList` into quads and draw batches, without GL (`ARCHITECTURE.md` §7.3).
//!
//! Every command becomes one quad. Shapes (rectangles, rounded rectangles, circles, lines)
//! are drawn by a signed distance function in the fragment shader, which also smooths their
//! edges; for that each vertex carries its position inside the shape (`local`) and the
//! shape's half size and corner radius. Quads of shapes grow by one screen pixel on every
//! side so the smoothed edge is not cut off.
//!
//! A text becomes one quad per glyph, sampling the glyph atlas (an `R8` texture that
//! samples as premultiplied white × coverage, so it needs no other shader) without a shape
//! mask. Unrotated glyphs are moved onto whole screen pixels, so the bitmaps (rasterized at
//! the screen's real size by `murka-core`) are drawn texel for pixel and stay sharp.
//!
//! A batch is a run of quads with the same texture, the same space (world or screen) and
//! the same clip rectangle; a new batch starts when one of them changes or a batch is full.
//! `PushClip`/`PopClip` (the members of a `Scroll`) become scissor rectangles in
//! framebuffer pixels, intersected with the game area and with the clips around them.

use murka_core::TextureId;
use murka_core::draw::{DrawCmd, DrawColor, DrawList, GlyphQuad, Space};
use murka_core::view::ViewFit;

/// Most quads in one draw call: their vertices must be addressable with `u16` indices.
pub const MAX_QUADS_PER_BATCH: u32 = 16_384;

/// Bytes per vertex in the vertex buffer (see [`Vertex::write`]).
pub const VERTEX_SIZE: usize = 40;

/// One vertex of a quad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// Game pixels in the layer's space (world or screen), y up.
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    /// Position inside the shape, relative to its center, unrotated.
    pub local: [f32; 2],
    /// Half width, half height and corner radius of the shape; a negative radius turns the
    /// shape mask off.
    pub shape: [f32; 3],
    /// Premultiplied RGBA.
    pub color: [u8; 4],
}

impl Vertex {
    /// Appends the vertex in the buffer layout: 9 native-endian `f32` (pos, uv, local,
    /// shape), then 4 color bytes.
    pub fn write(&self, out: &mut Vec<u8>) {
        for v in self
            .pos
            .iter()
            .chain(&self.uv)
            .chain(&self.local)
            .chain(&self.shape)
        {
            out.extend_from_slice(&v.to_ne_bytes());
        }
        out.extend_from_slice(&self.color);
    }
}

/// What a batch samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureKey {
    /// The 1×1 white texture (shapes).
    White,
    Texture(TextureId),
    /// A glyph atlas page (always sampled with linear filtering).
    Glyphs(TextureId),
}

/// A run of quads drawn with one call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batch {
    pub texture: TextureKey,
    pub space: Space,
    /// The scissor rectangle (x, y from the bottom, width, height in framebuffer pixels),
    /// `None` = the game area.
    pub clip: Option<[i32; 4]>,
    pub first_quad: u32,
    pub quads: u32,
}

/// The quads and batches of one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    /// Four per quad: top-left, top-right, bottom-right, bottom-left.
    pub vertices: Vec<Vertex>,
    pub batches: Vec<Batch>,
    /// The clips open while building (innermost last).
    clips: Vec<[i32; 4]>,
}

/// The view transform of a space: `ndc = pos * scale + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    pub scale: [f32; 2],
    pub offset: [f32; 2],
}

impl Projection {
    /// World space shows what the camera sees; screen space is an unmoved camera.
    pub fn of(space: Space, list: &DrawList, fit: &ViewFit) -> Projection {
        let (x, y, zoom) = match space {
            Space::World => (list.camera.x, list.camera.y, list.camera.zoom),
            Space::Screen => (0.0, 0.0, 1.0),
        };
        let zoom = if zoom.is_finite() && zoom > 0.0 {
            zoom
        } else {
            1.0
        };
        let sx = 2.0 * zoom / (fit.visible[0].max(1.0) as f32);
        let sy = 2.0 * zoom / (fit.visible[1].max(1.0) as f32);
        Projection {
            scale: [sx, sy],
            offset: [-x * sx, -y * sy],
        }
    }

    /// Real pixels per game pixel (the smaller of both axes).
    fn pixels_per_unit(&self, fit: &ViewFit) -> f32 {
        let px = self.scale[0] * fit.viewport[2].max(1) as f32 / 2.0;
        let py = self.scale[1] * fit.viewport[3].max(1) as f32 / 2.0;
        px.min(py).max(1e-6)
    }

    /// A rectangle (left, bottom, right, top in game pixels of this space) as framebuffer
    /// pixels (x, y from the bottom, width, height), cut to the viewport. Edges round to
    /// the nearest pixel, like the coverage of a shape's edge.
    pub fn clip_pixels(&self, rect: [f32; 4], fit: &ViewFit) -> [i32; 4] {
        let [vx, vy, vw, vh] = fit.viewport;
        let px = |v: f32, axis: usize| -> f64 {
            let size = f64::from(fit.viewport[2 + axis].max(1));
            let ndc = f64::from(v * self.scale[axis] + self.offset[axis]);
            let base = f64::from(fit.viewport[axis]);
            base + (ndc + 1.0) / 2.0 * size
        };
        let (x0, x1) = (px(rect[0], 0), px(rect[2], 0));
        let (y0, y1) = (px(rect[1], 1), px(rect[3], 1));
        let to_i = |v: f64| {
            if v.is_finite() {
                v.round()
                    .clamp(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32
            } else {
                0
            }
        };
        let left = to_i(x0.min(x1)).max(vx);
        let bottom = to_i(y0.min(y1)).max(vy);
        let right = to_i(x0.max(x1)).min(vx.saturating_add(vw));
        let top = to_i(y0.max(y1)).min(vy.saturating_add(vh));
        [left, bottom, (right - left).max(0), (top - bottom).max(0)]
    }

    /// Moves `p` (game pixels of this space) to the nearest corner of a real pixel.
    fn snap(&self, p: [f32; 2], fit: &ViewFit) -> [f32; 2] {
        let mut out = p;
        for axis in 0..2 {
            let size = fit.viewport[2 + axis].max(1) as f32 / 2.0;
            // Real pixels from the viewport's corner: p * a + b.
            let a = self.scale[axis] * size;
            let b = (self.offset[axis] + 1.0) * size;
            if a.abs() > 1e-6 {
                out[axis] = ((p[axis] * a + b).round() - b) / a;
            }
        }
        out
    }
}

/// Straight 0–1 color → premultiplied bytes.
pub fn premultiplied(c: DrawColor) -> [u8; 4] {
    let a = c.a.clamp(0.0, 1.0);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [byte(c.r * a), byte(c.g * a), byte(c.b * a), byte(a)]
}

/// `sin` and `cos` of a clockwise angle in degrees, exact for quarter turns.
fn sin_cos_degrees(degrees: f32) -> (f32, f32) {
    let turned = degrees.rem_euclid(360.0);
    if turned == 0.0 {
        return (0.0, 1.0);
    }
    if turned == 90.0 {
        return (1.0, 0.0);
    }
    if turned == 180.0 {
        return (0.0, -1.0);
    }
    if turned == 270.0 {
        return (-1.0, 0.0);
    }
    degrees.to_radians().sin_cos()
}

/// One quad to add.
struct Quad {
    center: [f32; 2],
    half: [f32; 2],
    /// Clockwise rotation as (sin, cos).
    rot: (f32, f32),
    /// Corner radius; negative = no shape mask (and no padding).
    radius: f32,
    /// u0, v0 (top-left), u1, v1 (bottom-right).
    uv: [f32; 4],
    color: [u8; 4],
}

impl Geometry {
    /// Builds the frame's quads. `has_texture` tells which textures the renderer has;
    /// sprites of other textures are left out.
    pub fn build(list: &DrawList, fit: &ViewFit, has_texture: impl Fn(TextureId) -> bool) -> Self {
        let mut g = Geometry::default();
        let world = Projection::of(Space::World, list, fit);
        let screen = Projection::of(Space::Screen, list, fit);
        let world_pad = 1.0 / world.pixels_per_unit(fit);
        let screen_pad = 1.0 / screen.pixels_per_unit(fit);
        for item in &list.items {
            let (pad, projection) = match item.space {
                Space::World => (world_pad, &world),
                Space::Screen => (screen_pad, &screen),
            };
            match &item.cmd {
                DrawCmd::PushClip { rect } => {
                    let mut r = projection.clip_pixels(*rect, fit);
                    if let Some(outer) = g.clips.last() {
                        r = intersect_pixels(r, *outer);
                    }
                    g.clips.push(r);
                    continue;
                }
                DrawCmd::PopClip => {
                    g.clips.pop();
                    continue;
                }
                _ => {}
            }
            if let DrawCmd::Text {
                center,
                rotation,
                color,
                glyphs,
                ..
            } = &item.cmd
            {
                g.push_text(
                    item.space,
                    projection,
                    fit,
                    *center,
                    *rotation,
                    premultiplied(*color),
                    glyphs,
                    &has_texture,
                );
                continue;
            }
            let Some((texture, quad)) = quad_of(&item.cmd, &has_texture) else {
                continue;
            };
            g.push(texture, item.space, &quad, pad);
        }
        g
    }

    /// One quad per glyph whose atlas page the renderer has.
    #[allow(clippy::too_many_arguments)]
    fn push_text(
        &mut self,
        space: Space,
        projection: &Projection,
        fit: &ViewFit,
        center: [f32; 2],
        rotation: f32,
        color: [u8; 4],
        glyphs: &[GlyphQuad],
        has_texture: &impl Fn(TextureId) -> bool,
    ) {
        let rot = sin_cos_degrees(rotation);
        let upright = rot == (0.0, 1.0);
        let (sin, cos) = rot;
        for glyph in glyphs {
            if !has_texture(glyph.texture_id) {
                continue;
            }
            let [ox, oy] = glyph.offset;
            let mut c = [
                center[0] + ox * cos + oy * sin,
                center[1] - ox * sin + oy * cos,
            ];
            let half = [glyph.size[0].abs() / 2.0, glyph.size[1].abs() / 2.0];
            if upright {
                let corner = [c[0] - half[0], c[1] + half[1]];
                let snapped = projection.snap(corner, fit);
                c = [snapped[0] + half[0], snapped[1] - half[1]];
            }
            let quad = Quad {
                center: c,
                half,
                rot,
                radius: -1.0,
                uv: glyph.uv,
                color,
            };
            self.push(TextureKey::Glyphs(glyph.texture_id), space, &quad, 0.0);
        }
    }

    fn push(&mut self, texture: TextureKey, space: Space, q: &Quad, pad: f32) {
        let [hx, hy] = q.half;
        if !(hx > 0.0 && hy > 0.0 && hx.is_finite() && hy.is_finite()) || q.color[3] == 0 {
            return;
        }
        // Nothing of it can show through an empty clip.
        if self.clips.last().is_some_and(|c| c[2] == 0 || c[3] == 0) {
            return;
        }
        let pad = if q.radius < 0.0 { 0.0 } else { pad };
        let radius = if q.radius < 0.0 {
            -1.0
        } else {
            q.radius.min(hx).min(hy)
        };
        let (sin, cos) = q.rot;
        let [u0, v0, u1, v1] = q.uv;
        // Corners in the shape's own frame: top-left, top-right, bottom-right, bottom-left.
        let (ex, ey) = (hx + pad, hy + pad);
        for (lx, ly) in [(-ex, ey), (ex, ey), (ex, -ey), (-ex, -ey)] {
            // Clockwise rotation with y up: local +x turns towards -y.
            let x = q.center[0] + lx * cos + ly * sin;
            let y = q.center[1] - lx * sin + ly * cos;
            let u = u0 + (lx + hx) / (2.0 * hx) * (u1 - u0);
            let v = v0 + (hy - ly) / (2.0 * hy) * (v1 - v0);
            self.vertices.push(Vertex {
                pos: [x, y],
                uv: [u, v],
                local: [lx, ly],
                shape: [hx, hy, radius],
                color: q.color,
            });
        }
        let quad_index = (self.vertices.len() / 4 - 1) as u32;
        let clip = self.clips.last().copied();
        match self.batches.last_mut() {
            Some(b)
                if b.texture == texture
                    && b.space == space
                    && b.clip == clip
                    && b.quads < MAX_QUADS_PER_BATCH =>
            {
                b.quads += 1;
            }
            _ => self.batches.push(Batch {
                texture,
                space,
                clip,
                first_quad: quad_index,
                quads: 1,
            }),
        }
    }

    /// The vertex buffer contents.
    pub fn vertex_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.vertices.len() * VERTEX_SIZE);
        for v in &self.vertices {
            v.write(&mut out);
        }
        out
    }
}

/// `a` ∩ `b` of two pixel rectangles (x, y, width, height).
fn intersect_pixels(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    let left = a[0].max(b[0]);
    let bottom = a[1].max(b[1]);
    let right = (a[0].saturating_add(a[2])).min(b[0].saturating_add(b[2]));
    let top = (a[1].saturating_add(a[3])).min(b[1].saturating_add(b[3]));
    [left, bottom, (right - left).max(0), (top - bottom).max(0)]
}

const FULL_UV: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const FLIPPED_X_UV: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

fn quad_of(cmd: &DrawCmd, has_texture: &impl Fn(TextureId) -> bool) -> Option<(TextureKey, Quad)> {
    Some(match cmd {
        DrawCmd::Rect {
            center,
            size,
            rotation,
            rounding,
            color,
        } => (
            TextureKey::White,
            Quad {
                center: *center,
                half: [size[0].abs() / 2.0, size[1].abs() / 2.0],
                rot: sin_cos_degrees(*rotation),
                radius: rounding.max(0.0),
                uv: FULL_UV,
                color: premultiplied(*color),
            },
        ),
        DrawCmd::Circle {
            center,
            radius,
            color,
        } => (
            TextureKey::White,
            Quad {
                center: *center,
                half: [radius.abs(), radius.abs()],
                rot: (0.0, 1.0),
                radius: radius.abs(),
                uv: FULL_UV,
                color: premultiplied(*color),
            },
        ),
        DrawCmd::Sprite {
            texture_id,
            center,
            size,
            rotation,
            rounding,
            texture_scale,
            tint,
            flip_x,
            ..
        } => {
            let id = (*texture_id).filter(|&id| has_texture(id))?;
            // `flipX` swaps u0 and u1: the same quad (and rounding mask, which is symmetric)
            // shows the picture mirrored.
            let uv = if *flip_x { FLIPPED_X_UV } else { FULL_UV };
            // `texture.scale` sizes the picture inside the object; the object stays as big.
            let s = texture_scale.abs();
            (
                TextureKey::Texture(id),
                Quad {
                    center: *center,
                    half: [size[0].abs() * s / 2.0, size[1].abs() * s / 2.0],
                    rot: sin_cos_degrees(*rotation),
                    radius: rounding.max(0.0),
                    uv,
                    color: premultiplied(*tint),
                },
            )
        }
        // Drawn glyph by glyph (`Geometry::push_text`); clips are no quads.
        DrawCmd::Text { .. } | DrawCmd::PushClip { .. } | DrawCmd::PopClip => return None,
        DrawCmd::Line {
            from,
            to,
            width,
            color,
        } => {
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let len = (dx * dx + dy * dy).sqrt();
            if len.is_nan() || len <= 0.0 {
                return None;
            }
            // Local +x along the line: with the clockwise convention (1, 0) turns into
            // (cos, -sin).
            (
                TextureKey::White,
                Quad {
                    center: [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0],
                    half: [len / 2.0, width.abs() / 2.0],
                    rot: (-dy / len, dx / len),
                    radius: 0.0,
                    uv: FULL_UV,
                    color: premultiplied(*color),
                },
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use murka_core::draw::{CameraView, DrawItem};
    use murka_core::manifest::Stretch;
    use murka_core::{ResPath, view};

    fn white() -> DrawColor {
        DrawColor {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        }
    }

    fn rect(space: Space, center: [f32; 2]) -> DrawItem {
        DrawItem {
            space,
            node: None,
            cmd: DrawCmd::Rect {
                center,
                size: [10.0, 4.0],
                rotation: 0.0,
                rounding: 0.0,
                color: white(),
            },
        }
    }

    fn sprite(id: u32) -> DrawItem {
        DrawItem {
            space: Space::World,
            node: None,
            cmd: DrawCmd::Sprite {
                texture: ResPath::new("a.png").unwrap(),
                texture_id: Some(TextureId(id)),
                center: [0.0, 0.0],
                size: [8.0, 8.0],
                rotation: 0.0,
                rounding: 0.0,
                texture_scale: 2.0,
                tint: white(),
                flip_x: false,
            },
        }
    }

    fn list(items: Vec<DrawItem>) -> DrawList {
        DrawList {
            design_size: [100, 100],
            items,
            ..DrawList::default()
        }
    }

    fn fit100() -> ViewFit {
        view::fit([100, 100], [100, 100], Stretch::Keep)
    }

    #[test]
    fn batches_break_on_texture_and_space() {
        let l = list(vec![
            rect(Space::World, [0.0, 0.0]),
            rect(Space::World, [1.0, 0.0]),
            sprite(3),
            sprite(3),
            sprite(4),
            rect(Space::World, [0.0, 0.0]),
            rect(Space::Screen, [0.0, 0.0]),
        ]);
        let g = Geometry::build(&l, &fit100(), |_| true);
        let summary: Vec<_> = g
            .batches
            .iter()
            .map(|b| (b.texture, b.space, b.first_quad, b.quads))
            .collect();
        use TextureKey::*;
        assert_eq!(
            summary,
            vec![
                (White, Space::World, 0, 2),
                (Texture(TextureId(3)), Space::World, 2, 2),
                (Texture(TextureId(4)), Space::World, 4, 1),
                (White, Space::World, 5, 1),
                (White, Space::Screen, 6, 1),
            ]
        );
        assert_eq!(g.vertices.len(), 28);
        assert_eq!(g.vertex_bytes().len(), 28 * VERTEX_SIZE);
    }

    #[test]
    fn missing_textures_and_invisible_items_are_skipped() {
        let mut invisible = rect(Space::World, [0.0, 0.0]);
        if let DrawCmd::Rect { color, .. } = &mut invisible.cmd {
            color.a = 0.0;
        }
        let l = list(vec![sprite(1), invisible, sprite(2)]);
        let g = Geometry::build(&l, &fit100(), |id| id == TextureId(2));
        assert_eq!(g.batches.len(), 1);
        assert_eq!(g.batches[0].texture, TextureKey::Texture(TextureId(2)));
    }

    #[test]
    fn full_batches_split() {
        let items = (0..MAX_QUADS_PER_BATCH + 5)
            .map(|_| rect(Space::World, [0.0, 0.0]))
            .collect();
        let g = Geometry::build(&list(items), &fit100(), |_| true);
        assert_eq!(g.batches.len(), 2);
        assert_eq!(g.batches[0].quads, MAX_QUADS_PER_BATCH);
        assert_eq!(g.batches[1].first_quad, MAX_QUADS_PER_BATCH);
        assert_eq!(g.batches[1].quads, 5);
    }

    #[test]
    fn quads_are_padded_and_rotated_clockwise() {
        let mut item = rect(Space::World, [20.0, 0.0]);
        if let DrawCmd::Rect { rotation, .. } = &mut item.cmd {
            *rotation = 90.0;
        }
        // 1 game pixel = 1 real pixel: one pixel of padding.
        let g = Geometry::build(&list(vec![item]), &fit100(), |_| true);
        let tl = g.vertices[0];
        // Top-left corner (-6, 3) of the padded 12×6 quad, turned 90° clockwise, is at
        // (3, 6) from the center.
        assert_eq!(tl.pos, [23.0, 6.0]);
        assert_eq!(tl.local, [-6.0, 3.0]);
        assert_eq!(tl.shape, [5.0, 2.0, 0.0]);
        // The UV runs past 0..1 by the padding.
        assert!((tl.uv[0] + 0.1).abs() < 1e-6 && (tl.uv[1] + 0.25).abs() < 1e-6);
    }

    #[test]
    fn flipped_sprites_mirror_the_uv_only() {
        let mut flipped = sprite(0);
        if let DrawCmd::Sprite { flip_x, .. } = &mut flipped.cmd {
            *flip_x = true;
        }
        let plain = Geometry::build(&list(vec![sprite(0)]), &fit100(), |_| true);
        let g = Geometry::build(&list(vec![flipped]), &fit100(), |_| true);
        for (a, b) in plain.vertices.iter().zip(&g.vertices) {
            assert_eq!((a.pos, a.local, a.shape), (b.pos, b.local, b.shape));
            // u mirrored around the middle, v unchanged (the padding stays outside 0..1).
            assert!(
                (a.uv[0] + b.uv[0] - 1.0).abs() < 1e-6,
                "{:?} {:?}",
                a.uv,
                b.uv
            );
            assert_eq!(a.uv[1], b.uv[1]);
        }
        // Top-left corner: the right edge of the picture.
        assert!(g.vertices[0].uv[0] > 1.0);
    }

    #[test]
    fn sprites_use_texture_scale() {
        let g = Geometry::build(&list(vec![sprite(0)]), &fit100(), |_| true);
        assert_eq!(g.vertices[0].shape[..2], [8.0, 8.0]);
    }

    fn text(rotation: f32, glyphs: Vec<GlyphQuad>) -> DrawItem {
        DrawItem {
            space: Space::Screen,
            node: None,
            cmd: DrawCmd::Text {
                text: "Hi".into(),
                font: None,
                center: [0.3, 0.0],
                rotation,
                scale: 1.0,
                color: DrawColor {
                    r: 1.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.5,
                },
                size: [20.0, 10.0],
                glyphs,
            },
        }
    }

    fn glyph(page: u32, offset: [f32; 2]) -> GlyphQuad {
        GlyphQuad {
            texture_id: TextureId(page),
            offset,
            size: [6.0, 8.0],
            uv: [0.0, 0.0, 0.25, 0.5],
        }
    }

    #[test]
    fn texts_draw_one_unmasked_quad_per_glyph() {
        let item = text(
            0.0,
            vec![
                glyph(7, [-4.0, 0.0]),
                glyph(7, [4.0, 0.0]),
                glyph(8, [0.0, 0.0]),
            ],
        );
        let g = Geometry::build(&list(vec![item.clone()]), &fit100(), |id| {
            id != TextureId(8)
        });
        // The glyph of the page the renderer does not have is left out.
        assert_eq!(g.vertices.len(), 8);
        assert_eq!(
            g.batches,
            vec![Batch {
                texture: TextureKey::Glyphs(TextureId(7)),
                space: Space::Screen,
                clip: None,
                first_quad: 0,
                quads: 2,
            }]
        );
        let tl = g.vertices[0];
        // No shape mask, no padding, premultiplied color, the glyph's UV.
        assert_eq!(tl.shape, [3.0, 4.0, -1.0]);
        assert_eq!(tl.color, [128, 0, 0, 128]);
        assert_eq!((tl.uv, g.vertices[2].uv), ([0.0, 0.0], [0.25, 0.5]));
        // The text at x = 0.3 is moved onto whole pixels: the top-left corner of the first
        // glyph is at (-6.7, 4) before and (-7, 4) after.
        assert_eq!(tl.pos, [-7.0, 4.0]);
        assert_eq!(g.vertices[4].pos, [1.0, 4.0]);
    }

    #[test]
    fn rotated_texts_are_not_snapped() {
        let g = Geometry::build(
            &list(vec![text(90.0, vec![glyph(1, [4.0, 0.0])])]),
            &fit100(),
            |_| true,
        );
        // The glyph's center (4, 0) from (0.3, 0) turned 90° clockwise is at (0.3, -4).
        let v = &g.vertices;
        let cx = (v[0].pos[0] + v[2].pos[0]) / 2.0;
        let cy = (v[0].pos[1] + v[2].pos[1]) / 2.0;
        assert!(
            (cx - 0.3).abs() < 1e-5 && (cy + 4.0).abs() < 1e-5,
            "{cx} {cy}"
        );
    }

    #[test]
    fn snapping_follows_the_real_pixels() {
        // 100 game pixels on 250 real ones: one game pixel is 2.5 real pixels.
        let fit = view::fit([100, 100], [250, 250], Stretch::Keep);
        let p = Projection::of(Space::Screen, &list(vec![]), &fit);
        let s = p.snap([0.3, -0.1], &fit);
        // 0.3 game pixels = 0.75 real pixels from the center (125): 125.75 rounds to 126.
        assert!(
            (s[0] - 0.4).abs() < 1e-5 && (s[1] - 0.0).abs() < 1e-5,
            "{s:?}"
        );
    }

    #[test]
    fn lines_run_from_start_to_end() {
        let line = DrawItem {
            space: Space::World,
            node: None,
            cmd: DrawCmd::Line {
                from: [0.0, 0.0],
                to: [0.0, 10.0],
                width: 2.0,
                color: white(),
            },
        };
        let g = Geometry::build(&list(vec![line]), &fit100(), |_| true);
        let v = &g.vertices;
        // Local +x points up the line: the corner at local (+x, +y) is near (to.x - w, to.y).
        assert_eq!(v[0].shape, [5.0, 1.0, 0.0]);
        let tr = v[1].pos;
        assert!(
            (tr[0] + 2.0).abs() < 1e-5 && (tr[1] - 11.0).abs() < 1e-5,
            "{tr:?}"
        );
    }

    #[test]
    fn projection_follows_the_camera() {
        let mut l = list(vec![]);
        l.camera = CameraView {
            x: 10.0,
            y: -20.0,
            zoom: 2.0,
        };
        let fit = fit100();
        let p = Projection::of(Space::World, &l, &fit);
        assert_eq!(p.scale, [0.04, 0.04]);
        assert!((p.offset[0] + 0.4).abs() < 1e-6 && (p.offset[1] - 0.8).abs() < 1e-6);
        let s = Projection::of(Space::Screen, &l, &fit);
        assert_eq!((s.scale, s.offset), ([0.02, 0.02], [0.0, 0.0]));
    }

    #[test]
    fn colors_are_premultiplied() {
        let c = DrawColor {
            r: 1.0,
            g: 0.5,
            b: 0.0,
            a: 0.5,
        };
        assert_eq!(premultiplied(c), [128, 64, 0, 128]);
    }

    fn clip(space: Space, rect: [f32; 4]) -> DrawItem {
        DrawItem {
            space,
            node: None,
            cmd: DrawCmd::PushClip { rect },
        }
    }

    fn pop(space: Space) -> DrawItem {
        DrawItem {
            space,
            node: None,
            cmd: DrawCmd::PopClip,
        }
    }

    #[test]
    fn clips_break_batches_and_become_scissors() {
        // 100 game pixels on 100 real ones, origin at the center.
        let l = list(vec![
            rect(Space::World, [0.0, 0.0]),
            clip(Space::World, [-10.0, -20.0, 30.0, 40.0]),
            rect(Space::World, [0.0, 0.0]),
            rect(Space::World, [1.0, 0.0]),
            // Nested: intersected with the outer clip.
            clip(Space::World, [0.0, 0.0, 100.0, 100.0]),
            rect(Space::World, [0.0, 0.0]),
            pop(Space::World),
            pop(Space::World),
            rect(Space::World, [0.0, 0.0]),
        ]);
        let g = Geometry::build(&l, &fit100(), |_| true);
        let clips: Vec<_> = g.batches.iter().map(|b| (b.clip, b.quads)).collect();
        assert_eq!(
            clips,
            vec![
                (None, 1),
                (Some([40, 30, 40, 60]), 2),
                (Some([50, 50, 30, 40]), 1),
                (None, 1),
            ]
        );
    }

    #[test]
    fn clips_follow_the_camera_and_the_viewport() {
        let mut l = list(vec![
            clip(Space::World, [-50.0, -50.0, 0.0, 0.0]),
            rect(Space::World, [0.0, 0.0]),
            pop(Space::World),
            clip(Space::Screen, [-50.0, -50.0, 0.0, 0.0]),
            rect(Space::Screen, [0.0, 0.0]),
            pop(Space::Screen),
            // Larger than the game area: cut to it.
            clip(Space::Screen, [-500.0, -500.0, 500.0, 500.0]),
            rect(Space::Screen, [0.0, 0.0]),
            pop(Space::Screen),
        ]);
        l.camera = CameraView {
            x: -25.0,
            y: 0.0,
            zoom: 2.0,
        };
        // A letterboxed area: 100×100 game pixels drawn at 200×200 from (50, 0).
        let fit = view::fit([100, 100], [300, 200], Stretch::Keep);
        assert_eq!(fit.viewport, [50, 0, 200, 200]);
        let g = Geometry::build(&l, &fit, |_| true);
        let clips: Vec<_> = g.batches.iter().map(|b| b.clip).collect();
        assert_eq!(
            clips,
            vec![
                // World: x -50..0 seen from -25 at zoom 2 is -50..+50 screen game pixels.
                Some([50, -100 + 100, 200, 100]),
                Some([50, 0, 100, 100]),
                Some([50, 0, 200, 200]),
            ]
        );
    }

    #[test]
    fn nothing_is_drawn_through_an_empty_clip() {
        let l = list(vec![
            clip(Space::World, [10.0, 10.0, 10.0, 20.0]),
            rect(Space::World, [0.0, 0.0]),
            pop(Space::World),
            rect(Space::World, [0.0, 0.0]),
        ]);
        let g = Geometry::build(&l, &fit100(), |_| true);
        assert_eq!(g.batches.len(), 1);
        assert_eq!(g.batches[0].clip, None);
    }
}
