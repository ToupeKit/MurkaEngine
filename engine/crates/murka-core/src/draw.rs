//! `DrawList`: what one frame shows, as plain data (`docs/ARCHITECTURE.md` §1 principle 3,
//! §7.3). The renderer consumes it; headless tests compare its text snapshot.
//!
//! Coordinates are world coordinates of the engine API (game pixels, origin at the screen
//! center when the camera is at rest, y up, rotation in degrees clockwise). Items in
//! [`Space::Screen`] ignore the camera (`fixed` objects and drawings). The renderer applies
//! the camera, the stretch mode and the flip to screen pixels.
//!
//! Order (`engine-api.md` §5.1, §6.6): world objects in tree order, each followed by its own
//! `draw()` output; then the scene's drawings; then `fixed` objects; then `fixed` drawings.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::manifest::{Stretch, TextureFilter};
use crate::node::{NodeKind, ObjectData, Shape};
use crate::texture::TextureId;
use crate::tree::{NodeId, SceneTree};
use crate::value::Color;
use crate::vfs::ResPath;

/// A color with 0–1 channels, straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl DrawColor {
    /// From engine-API units, with an extra alpha factor (the object's `alpha`, 0–1).
    pub fn from_color(c: Color, alpha: f64) -> DrawColor {
        let c = c.clamped();
        DrawColor {
            r: (c.r / 255.0) as f32,
            g: (c.g / 255.0) as f32,
            b: (c.b / 255.0) as f32,
            a: ((c.a / 100.0) * alpha.clamp(0.0, 1.0)) as f32,
        }
    }

    /// `#rrggbbaa`, for snapshots.
    pub fn hex(self) -> String {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            byte(self.r),
            byte(self.g),
            byte(self.b),
            byte(self.a)
        )
    }
}

/// Where an item is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    /// Moves with the camera.
    World,
    /// Stays on the screen (`fixed`); same coordinates as an unmoved camera.
    Screen,
}

/// One glyph of a text: a rectangle of a glyph atlas page (`crate::text`), placed
/// relative to the text's center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphQuad {
    /// The atlas page (an `R8` coverage texture).
    pub texture_id: TextureId,
    /// The quad's center from the text's center, before the text's rotation, y up, in the
    /// layer's game pixels (the text's scale is applied).
    pub offset: [f32; 2],
    pub size: [f32; 2],
    /// u0, v0 (top-left), u1, v1 (bottom-right) in the page.
    pub uv: [f32; 4],
}

/// One drawing command.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawCmd {
    /// A filled rectangle around `center` (`create.Square`, `draw.rect` after conversion).
    Rect {
        center: [f32; 2],
        size: [f32; 2],
        rotation: f32,
        rounding: f32,
        color: DrawColor,
    },
    /// A filled circle.
    Circle {
        center: [f32; 2],
        radius: f32,
        color: DrawColor,
    },
    /// A texture stretched over `size` around `center`, then scaled by `texture_scale`.
    /// `texture_id` is `None` while the picture is not decoded (nothing is drawn then).
    Sprite {
        texture: ResPath,
        texture_id: Option<TextureId>,
        center: [f32; 2],
        size: [f32; 2],
        rotation: f32,
        rounding: f32,
        texture_scale: f32,
        tint: DrawColor,
        /// `flipX`: the picture is mirrored left to right inside the same quad.
        flip_x: bool,
    },
    /// A text centered on `center`; `scale` 1 = a font size of 32 game pixels. `size` (the
    /// text's box, scale applied) and `glyphs` are filled in by the engine after the list
    /// is built (`crate::text::TextSystem::prepare`), when the screen's pixel density is
    /// known; glyphs are left out while their atlas page is not uploaded.
    Text {
        text: String,
        font: Option<ResPath>,
        center: [f32; 2],
        rotation: f32,
        scale: f32,
        color: DrawColor,
        size: [f32; 2],
        glyphs: Vec<GlyphQuad>,
    },
    /// A line (`draw.line`).
    Line {
        from: [f32; 2],
        to: [f32; 2],
        width: f32,
        color: DrawColor,
    },
    /// From here on, only the part inside `rect` (left, bottom, right, top in the item's
    /// space) is drawn, until the matching [`DrawCmd::PopClip`]; nested clips intersect
    /// (the members of a `Scroll`, `docs/m15.1.md` §6). The renderer uses a scissor.
    PushClip { rect: [f32; 4] },
    /// Ends the last [`DrawCmd::PushClip`].
    PopClip,
}

/// A command plus where it is drawn and which object made it.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawItem {
    pub space: Space,
    /// The object that drew it (its look, or its `draw()`), `None` for scene drawings.
    pub node: Option<NodeId>,
    pub cmd: DrawCmd,
}

/// What the camera shows (world coordinates).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Default for CameraView {
    fn default() -> Self {
        CameraView {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        }
    }
}

/// Everything one frame shows, in drawing order (later items on top).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawList {
    pub clear_color: DrawColor,
    /// Design size in game pixels.
    pub design_size: [u32; 2],
    /// How the design size is fitted to the screen ([`crate::view::fit`]).
    pub stretch: Stretch,
    /// How textures are sampled (the project's `rendering.defaultFilter`).
    pub filter: TextureFilter,
    pub camera: CameraView,
    pub items: Vec<DrawItem>,
}

impl Default for DrawList {
    fn default() -> Self {
        DrawList {
            clear_color: DrawColor::from_color(Color::BLACK, 1.0),
            design_size: [720, 1280],
            stretch: Stretch::Expand,
            filter: TextureFilter::Linear,
            camera: CameraView::default(),
            items: Vec::new(),
        }
    }
}

/// Where `draw()` code (and the engine) adds drawings. Drawings go to the world part, or to
/// the `fixed` drawings at the end when [`DrawSink::fixed`] is set (`draw.fixed = true`).
pub struct DrawSink<'a> {
    normal: &'a mut Vec<DrawItem>,
    fixed_items: &'a mut Vec<DrawItem>,
    node: Option<NodeId>,
    /// `draw.fixed`: every `draw()` call starts with `false`.
    pub fixed: bool,
}

impl DrawSink<'_> {
    pub fn push(&mut self, cmd: DrawCmd) {
        let item = DrawItem {
            space: if self.fixed {
                Space::Screen
            } else {
                Space::World
            },
            node: self.node,
            cmd,
        };
        if self.fixed {
            self.fixed_items.push(item);
        } else {
            self.normal.push(item);
        }
    }
}

/// Lets the script layer add `draw()` output while the list is built (step 7).
pub trait DrawHooks {
    /// The `draw()` of one object, called right after the object's own look.
    fn draw_object(&mut self, _tree: &SceneTree, _node: NodeId, _sink: &mut DrawSink<'_>) {}
    /// The scene script's `draw()`, after all world objects.
    fn draw_scene(&mut self, _tree: &SceneTree, _sink: &mut DrawSink<'_>) {}
}

/// No `draw()` callbacks.
pub struct NoDrawHooks;

impl DrawHooks for NoDrawHooks {}

/// A 2D transform: translate, then rotate clockwise, then scale (y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Xform {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) rotation: f64,
    pub(crate) scale: f64,
}

impl Xform {
    pub(crate) const IDENTITY: Xform = Xform {
        x: 0.0,
        y: 0.0,
        rotation: 0.0,
        scale: 1.0,
    };

    /// `child` (in this transform's space) in the outer space.
    pub(crate) fn then(self, child: Xform) -> Xform {
        let (sin, cos) = sin_cos_degrees(self.rotation);
        // Clockwise rotation with y up: (1, 0) turned by 90° becomes (0, -1).
        let lx = child.x * self.scale;
        let ly = child.y * self.scale;
        Xform {
            x: self.x + lx * cos + ly * sin,
            y: self.y - lx * sin + ly * cos,
            rotation: self.rotation + child.rotation,
            scale: self.scale * child.scale,
        }
    }

    pub(crate) fn of(o: &ObjectData) -> Xform {
        Xform {
            x: o.x,
            y: o.y,
            rotation: o.rotation,
            scale: o.scale,
        }
    }
}

/// `sin` and `cos` of an angle in degrees, exact for multiples of 90° so that snapshots
/// and pixel positions do not pick up float noise from the common right angles.
pub(crate) fn sin_cos_degrees(degrees: f64) -> (f64, f64) {
    let turned = degrees.rem_euclid(360.0);
    if turned.fract() == 0.0 && turned % 90.0 == 0.0 {
        // A whole quarter turn: 0, 90, 180 or 270.
        return match turned as u32 {
            0 => (0.0, 1.0),
            90 => (1.0, 0.0),
            180 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
    }
    degrees.to_radians().sin_cos()
}

/// The look of one object (its shape, texture or text), or `None` if it shows nothing.
fn object_command(kind: &NodeKind, xf: Xform) -> Option<DrawCmd> {
    let o = kind.object()?;
    if o.alpha <= 0.0 {
        return None;
    }
    let alpha = o.alpha / 100.0;
    let center = [xf.x as f32, xf.y as f32];
    let [w, h] = o.effective_size();
    let size = [(w * xf.scale) as f32, (h * xf.scale) as f32];
    // Rounding is in the object's own pixels, so it grows with the object's scale.
    let scaled = |r: f64| (r * xf.scale.abs()) as f32;
    let rotation = xf.rotation as f32;
    if let NodeKind::Text(_, t) = kind {
        return Some(DrawCmd::Text {
            text: t.text.clone(),
            font: t.font.clone(),
            center,
            rotation,
            scale: xf.scale as f32,
            color: DrawColor::from_color(o.color, alpha),
            size: [0.0, 0.0],
            glyphs: Vec::new(),
        });
    }
    let is_scroll = matches!(kind, NodeKind::Scroll(..));
    if let Some(texture) = &o.texture {
        return Some(DrawCmd::Sprite {
            texture: texture.clone(),
            texture_id: o.texture_id,
            center,
            size,
            rotation,
            rounding: scaled(o.texture_rounding.max(o.rounding)),
            texture_scale: o.texture_scale as f32,
            tint: DrawColor::from_color(o.color, alpha),
            // Each switch mirrors once; two cancel (`docs/collision-editor.md` §3.2).
            flip_x: o.flip_x ^ o.texture_flip_x,
        });
    }
    let color = DrawColor::from_color(o.color, alpha);
    if is_scroll {
        // A scroll's background: its area in its color (see-through by default); its
        // rotation is ignored like for the clipping.
        return (color.a > 0.0).then_some(DrawCmd::Rect {
            center,
            size,
            rotation: 0.0,
            rounding: scaled(o.rounding),
            color,
        });
    }
    match o.shape? {
        Shape::Square => Some(DrawCmd::Rect {
            center,
            size,
            rotation,
            rounding: scaled(o.rounding),
            color,
        }),
        Shape::Circle => Some(DrawCmd::Circle {
            center,
            radius: size[0].min(size[1]) / 2.0,
            color,
        }),
    }
}

/// Where some objects are drawn instead of their own `x`, `y` and `rotation` (in their
/// parent's space): physics objects between their last two fixed steps (render
/// interpolation, `crate::physics::ScenePhysics::shown_poses`). Scripts never see these.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderPoses {
    poses: HashMap<NodeId, [f64; 3]>,
}

impl RenderPoses {
    /// No object is drawn anywhere but at its own values.
    pub fn none() -> RenderPoses {
        RenderPoses::default()
    }

    /// Draws `id` at local `x`, `y`, `rotation`.
    pub fn insert(&mut self, id: NodeId, pose: [f64; 3]) {
        self.poses.insert(id, pose);
    }

    pub fn get(&self, id: NodeId) -> Option<[f64; 3]> {
        self.poses.get(&id).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.poses.is_empty()
    }

    pub fn len(&self) -> usize {
        self.poses.len()
    }

    /// The transform an object is drawn with in its parent's space.
    fn xform(&self, id: NodeId, o: &ObjectData) -> Xform {
        let mut xf = Xform::of(o);
        if let Some([x, y, rotation]) = self.get(id) {
            xf.x = x;
            xf.y = y;
            xf.rotation = rotation;
        }
        xf
    }
}

/// The position of an object in the world (through the transforms of the objects it is a
/// child of), or `None` if it is not an object.
pub fn global_position(tree: &SceneTree, id: NodeId) -> Option<[f64; 2]> {
    global_xform(tree, id).map(|xf| [xf.x, xf.y])
}

/// Where an object is drawn in the world with `poses` (see [`RenderPoses`]).
pub fn shown_position(tree: &SceneTree, id: NodeId, poses: &RenderPoses) -> Option<[f64; 2]> {
    shown_xform(tree, id, poses).map(|xf| [xf.x, xf.y])
}

/// The transform of an object in the world (through the objects it is a child of).
pub(crate) fn global_xform(tree: &SceneTree, id: NodeId) -> Option<Xform> {
    shown_xform(tree, id, &RenderPoses::none())
}

/// [`global_xform`] with the objects of `poses` where they are drawn. Members of a scroll
/// are placed by [`crate::scroll::child_space`].
pub(crate) fn shown_xform(tree: &SceneTree, id: NodeId, poses: &RenderPoses) -> Option<Xform> {
    let own = poses.xform(id, tree.get(id)?.kind.object()?);
    let mut ancestors = Vec::new();
    let mut parent = tree.get(id).and_then(|n| n.parent());
    while let Some(p) = parent {
        let node = tree.get(p)?;
        ancestors.push(p);
        parent = node.parent();
    }
    let mut xf = Xform::IDENTITY;
    for &a in ancestors.iter().rev() {
        let node = tree.get(a)?;
        if let Some(o) = node.kind.object() {
            xf = xf.then(poses.xform(a, o));
        }
        if let NodeKind::Scroll(_, s) = &node.kind {
            xf = crate::scroll::child_space(xf, s);
        }
    }
    Some(xf.then(own))
}

/// One step of the drawing walk.
enum Visit {
    /// Draw a node; `space` forces `fixed` (true) or not for the members of a scroll.
    Node {
        id: NodeId,
        parent_xf: Xform,
        hidden: bool,
        space: Option<bool>,
    },
    /// After the members of a scroll: end its clip.
    PopClip { fixed: bool, node: NodeId },
}

/// How a `DrawList` is built besides the tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawOptions {
    /// The scene editor's preview (`docs/m15.1.md` §11): things a game hides until they are
    /// touched (an untouched `dynamic`/`following` joystick) are drawn at half alpha at
    /// their resting place, so they can be found and selected.
    pub editor_preview: bool,
}

/// Builds the frame's items from the tree (`list`'s header fields are left as they are).
pub fn build_draw_list(tree: &SceneTree, hooks: &mut dyn DrawHooks, list: &mut DrawList) {
    build_draw_list_with(tree, hooks, list, &RenderPoses::none());
}

/// [`build_draw_list`] with the objects of `poses` drawn where `poses` says (their
/// children move with them).
pub fn build_draw_list_with(
    tree: &SceneTree,
    hooks: &mut dyn DrawHooks,
    list: &mut DrawList,
    poses: &RenderPoses,
) {
    build_draw_list_opts(tree, hooks, list, poses, DrawOptions::default());
}

/// [`build_draw_list_with`] with [`DrawOptions`].
pub fn build_draw_list_opts(
    tree: &SceneTree,
    hooks: &mut dyn DrawHooks,
    list: &mut DrawList,
    poses: &RenderPoses,
    options: DrawOptions,
) {
    let mut world = Vec::new();
    let mut fixed_objects = Vec::new();
    let mut fixed_drawings = Vec::new();
    list.camera = CameraView::default();
    let mut camera_found = false;
    // Depth-first with the accumulated transform of `GameObject` ancestors.
    let Some(root) = tree.root() else {
        list.items.clear();
        return;
    };
    let mut stack: Vec<Visit> = vec![Visit::Node {
        id: root,
        parent_xf: Xform::IDENTITY,
        hidden: false,
        space: None,
    }];
    while let Some(visit) = stack.pop() {
        let (id, parent_xf, parent_hidden, forced) = match visit {
            Visit::Node {
                id,
                parent_xf,
                hidden,
                space,
            } => (id, parent_xf, hidden, space),
            Visit::PopClip { fixed, node } => {
                let item = DrawItem {
                    space: if fixed { Space::Screen } else { Space::World },
                    node: Some(node),
                    cmd: DrawCmd::PopClip,
                };
                if fixed {
                    &mut fixed_objects
                } else {
                    &mut world
                }
                .push(item);
                continue;
            }
        };
        let Some(node) = tree.get(id) else { continue };
        let mut xf = parent_xf;
        let mut hidden = parent_hidden;
        // Members of a scroll are drawn in its space and inside its area.
        let mut child_forced = forced;
        let mut clip_after: Option<bool> = None;
        match &node.kind {
            kind @ (NodeKind::GameObject(o)
            | NodeKind::Text(o, _)
            | NodeKind::Scroll(o, _)
            | NodeKind::Joystick(o, _)) => {
                if hidden || !o.visible {
                    hidden = true;
                } else {
                    xf = parent_xf.then(poses.xform(id, o));
                    // Shake moves the drawn image (and, through `xf`, its children), after
                    // the physics pose: `x`, `y`, bodies and hit tests do not see it.
                    if let Some(shake) = &o.shake {
                        let [dx, dy] = shake.offset();
                        xf.x += dx;
                        xf.y += dy;
                    }
                    let fixed = forced.unwrap_or(o.fixed);
                    let target = if fixed {
                        &mut fixed_objects
                    } else {
                        &mut world
                    };
                    let space = if fixed { Space::Screen } else { Space::World };
                    if let NodeKind::Joystick(_, j) = kind {
                        for cmd in crate::joystick::draw_commands(o, j, xf, options.editor_preview)
                        {
                            target.push(DrawItem {
                                space,
                                node: Some(id),
                                cmd,
                            });
                        }
                    } else if let Some(cmd) = object_command(kind, xf) {
                        target.push(DrawItem {
                            space,
                            node: Some(id),
                            cmd,
                        });
                    }
                    let mut sink = DrawSink {
                        normal: target,
                        fixed_items: &mut fixed_drawings,
                        node: Some(id),
                        fixed: false,
                    };
                    hooks.draw_object(tree, id, &mut sink);
                    if let NodeKind::Scroll(_, s) = kind {
                        let [l, b, r, t] = crate::scroll::area(o, xf);
                        let target = if fixed {
                            &mut fixed_objects
                        } else {
                            &mut world
                        };
                        target.push(DrawItem {
                            space,
                            node: Some(id),
                            cmd: DrawCmd::PushClip {
                                rect: [l as f32, b as f32, r as f32, t as f32],
                            },
                        });
                        clip_after = Some(fixed);
                        child_forced = Some(fixed);
                        xf = crate::scroll::child_space(xf, s);
                    }
                }
            }
            NodeKind::Camera(c) if !camera_found => {
                camera_found = true;
                list.camera = CameraView {
                    x: c.x as f32,
                    y: c.y as f32,
                    zoom: c.zoom as f32,
                };
            }
            NodeKind::Camera(_) | NodeKind::Node => {}
        }
        if let Some(fixed) = clip_after {
            stack.push(Visit::PopClip { fixed, node: id });
        }
        let children: Vec<NodeId> = tree.children(id).collect();
        stack.extend(children.into_iter().rev().map(|c| Visit::Node {
            id: c,
            parent_xf: xf,
            hidden,
            space: child_forced,
        }));
    }
    let mut sink = DrawSink {
        normal: &mut world,
        fixed_items: &mut fixed_drawings,
        node: None,
        fixed: false,
    };
    hooks.draw_scene(tree, &mut sink);

    list.items.clear();
    list.items.extend(world);
    list.items.extend(fixed_objects);
    list.items.extend(fixed_drawings);
}

/// A number for snapshots: at most 3 decimals, no trailing zeros, no `-0`, so tiny float
/// differences between platforms do not change the text.
fn num(v: f32) -> String {
    let text = format!("{v:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

fn pair(p: [f32; 2]) -> String {
    format!("({}, {})", num(p[0]), num(p[1]))
}

impl DrawList {
    /// A deterministic text form, one line per item, for snapshot tests. Object names come
    /// from `tree`.
    pub fn snapshot(&self, tree: &SceneTree) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "clear {} design {}x{} camera {} zoom {}",
            self.clear_color.hex(),
            self.design_size[0],
            self.design_size[1],
            pair([self.camera.x, self.camera.y]),
            num(self.camera.zoom)
        );
        for item in &self.items {
            let space = match item.space {
                Space::World => "world",
                Space::Screen => "fixed",
            };
            let who = match item.node {
                Some(id) => tree
                    .get(id)
                    .map_or("?".to_owned(), |n| format!("{:?}", n.name())),
                None => "scene".to_owned(),
            };
            let cmd = match &item.cmd {
                DrawCmd::Rect {
                    center,
                    size,
                    rotation,
                    rounding,
                    color,
                } => format!(
                    "rect at {} size {} rot {} round {} {}",
                    pair(*center),
                    pair(*size),
                    num(*rotation),
                    num(*rounding),
                    color.hex()
                ),
                DrawCmd::Circle {
                    center,
                    radius,
                    color,
                } => {
                    format!(
                        "circle at {} r {} {}",
                        pair(*center),
                        num(*radius),
                        color.hex()
                    )
                }
                DrawCmd::Sprite {
                    texture,
                    texture_id: _,
                    center,
                    size,
                    rotation,
                    rounding,
                    texture_scale,
                    tint,
                    flip_x,
                } => format!(
                    "sprite {:?} at {} size {} rot {} round {} tscale {} {}{}",
                    texture.as_str(),
                    pair(*center),
                    pair(*size),
                    num(*rotation),
                    num(*rounding),
                    num(*texture_scale),
                    tint.hex(),
                    // Only when set, so snapshots of unmirrored pictures stay as they were.
                    if *flip_x { " flipX" } else { "" }
                ),
                DrawCmd::Text {
                    text,
                    font,
                    center,
                    rotation,
                    scale,
                    color,
                    size,
                    glyphs: _,
                } => format!(
                    "text {text:?} font {} at {} size {} rot {} scale {} {}",
                    font.as_ref()
                        .map_or("default".to_owned(), |f| format!("{:?}", f.as_str())),
                    pair(*center),
                    pair([size[0].round(), size[1].round()]),
                    num(*rotation),
                    num(*scale),
                    color.hex()
                ),
                DrawCmd::Line {
                    from,
                    to,
                    width,
                    color,
                } => format!(
                    "line {} -> {} width {} {}",
                    pair(*from),
                    pair(*to),
                    num(*width),
                    color.hex()
                ),
                DrawCmd::PushClip { rect } => format!(
                    "clip {} to {}",
                    pair([rect[0], rect[1]]),
                    pair([rect[2], rect[3]])
                ),
                DrawCmd::PopClip => "end clip".to_owned(),
            };
            let _ = writeln!(out, "{space} {who} {cmd}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_composition() {
        let parent = Xform {
            x: 100.0,
            y: 0.0,
            rotation: 90.0,
            scale: 2.0,
        };
        let child = Xform {
            x: 10.0,
            y: 0.0,
            rotation: 0.0,
            scale: 1.0,
        };
        let w = parent.then(child);
        // 90° clockwise turns +x into -y; the parent's scale doubles the offset.
        assert!((w.x - 100.0).abs() < 1e-9);
        assert!((w.y + 20.0).abs() < 1e-9);
        assert_eq!(w.rotation, 90.0);
        assert_eq!(w.scale, 2.0);
    }

    #[test]
    fn quarter_turns_are_exact() {
        assert_eq!(sin_cos_degrees(90.0), (1.0, 0.0));
        assert_eq!(sin_cos_degrees(-90.0), (-1.0, 0.0));
        assert_eq!(sin_cos_degrees(540.0), (0.0, -1.0));
        let (s, c) = sin_cos_degrees(45.0);
        assert!((s - c).abs() < 1e-12);
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(1.23456), "1.235");
        assert_eq!(num(100.0), "100");
    }

    #[test]
    fn colors() {
        let c = DrawColor::from_color(
            Color {
                a: 50.0,
                ..Color::rgb(255.0, 0.0, 0.0)
            },
            0.5,
        );
        assert_eq!(c.hex(), "#ff000040");
    }

    #[test]
    fn sink_routes_fixed_drawings() {
        let mut normal = Vec::new();
        let mut fixed = Vec::new();
        let mut sink = DrawSink {
            normal: &mut normal,
            fixed_items: &mut fixed,
            node: None,
            fixed: false,
        };
        let line = DrawCmd::Line {
            from: [0.0, 0.0],
            to: [1.0, 1.0],
            width: 2.0,
            color: DrawColor::from_color(Color::WHITE, 1.0),
        };
        sink.push(line.clone());
        sink.fixed = true;
        sink.push(line);
        assert_eq!(normal.len(), 1);
        assert_eq!(normal[0].space, Space::World);
        assert_eq!(fixed[0].space, Space::Screen);
    }
    fn object(x: f64, texture: Option<&str>) -> NodeKind {
        NodeKind::GameObject(ObjectData {
            x,
            size: Some([10.0, 10.0]),
            shape: Some(Shape::Square),
            texture: texture.map(|t| ResPath::new(t).unwrap()),
            ..ObjectData::default()
        })
    }

    fn snapshot_of(tree: &SceneTree) -> String {
        let mut list = DrawList::default();
        build_draw_list(tree, &mut NoDrawHooks, &mut list);
        list.snapshot(tree)
    }

    #[test]
    fn hidden_objects_hide_their_children_but_not_the_camera() {
        let mut tree = SceneTree::new();
        let root = tree.create("Main", NodeKind::Node).unwrap();
        tree.set_root(root).unwrap();
        let parent = tree.create("Parent", object(0.0, None)).unwrap();
        tree.add_child(root, parent).unwrap();
        let child = tree.create("Child", object(5.0, None)).unwrap();
        tree.add_child(parent, child).unwrap();
        let cam = tree
            .create(
                "Cam",
                NodeKind::Camera(crate::node::CameraData {
                    x: 7.0,
                    ..Default::default()
                }),
            )
            .unwrap();
        tree.add_child(parent, cam).unwrap();
        let other = tree.create("Other", object(50.0, None)).unwrap();
        tree.add_child(root, other).unwrap();
        let shown = snapshot_of(&tree);
        assert!(
            shown.contains("\"Parent\"") && shown.contains("\"Child\""),
            "{shown}"
        );
        tree.get_mut(parent)
            .unwrap()
            .kind
            .set("visible", crate::PropValue::Bool(false))
            .unwrap();
        let hidden = snapshot_of(&tree);
        assert!(
            !hidden.contains("\"Parent\"") && !hidden.contains("\"Child\""),
            "{hidden}"
        );
        assert!(hidden.contains("\"Other\""), "{hidden}");
        assert!(
            hidden.starts_with("clear #000000ff design 720x1280 camera (7, 0)"),
            "{hidden}"
        );
        // A hidden child alone leaves its parent drawn.
        tree.get_mut(parent)
            .unwrap()
            .kind
            .set("visible", crate::PropValue::Bool(true))
            .unwrap();
        tree.get_mut(child)
            .unwrap()
            .kind
            .set("visible", crate::PropValue::Bool(false))
            .unwrap();
        let one = snapshot_of(&tree);
        assert!(
            one.contains("\"Parent\"") && !one.contains("\"Child\""),
            "{one}"
        );
    }

    #[test]
    fn flip_x_mirrors_only_the_own_picture() {
        let mut tree = SceneTree::new();
        let root = tree.create("Main", NodeKind::Node).unwrap();
        tree.set_root(root).unwrap();
        let cat = tree.create("Cat", object(0.0, Some("cat.png"))).unwrap();
        tree.add_child(root, cat).unwrap();
        let hat = tree.create("Hat", object(3.0, Some("hat.png"))).unwrap();
        tree.add_child(cat, hat).unwrap();
        let box_ = tree.create("Box", object(-3.0, None)).unwrap();
        tree.add_child(root, box_).unwrap();
        let before = snapshot_of(&tree);
        assert!(!before.contains("flipX"), "{before}");
        for id in [cat, box_] {
            tree.get_mut(id)
                .unwrap()
                .kind
                .set("flipX", crate::PropValue::Bool(true))
                .unwrap();
        }
        let after = snapshot_of(&tree);
        let line = |name: &str| {
            after
                .lines()
                .find(|l| l.contains(&format!("\"{name}\"")))
                .unwrap()
                .to_owned()
        };
        assert!(line("Cat").ends_with(" flipX"), "{after}");
        // Children keep their own picture, and the position of the child is not mirrored.
        assert!(
            !line("Hat").contains("flipX") && line("Hat").contains("at (3, 0)"),
            "{after}"
        );
        // A shape has no picture to mirror.
        assert!(!line("Box").contains("flipX"), "{after}");
        // texture.flipX mirrors the picture once more: flipX xor texture.flipX.
        for (flip, texture_flip, mirrored) in [
            (false, false, false),
            (true, false, true),
            (false, true, true),
            (true, true, false),
        ] {
            let kind = &mut tree.get_mut(cat).unwrap().kind;
            kind.set("flipX", crate::PropValue::Bool(flip)).unwrap();
            kind.set("texture.flipX", crate::PropValue::Bool(texture_flip))
                .unwrap();
            let shown = snapshot_of(&tree);
            let cat_line = shown.lines().find(|l| l.contains("\"Cat\"")).unwrap();
            assert_eq!(cat_line.ends_with(" flipX"), mirrored, "{shown}");
        }
    }
}
