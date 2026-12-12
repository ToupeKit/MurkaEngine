//! The scene editor's preview (`docs/scene-editor.md` §5): the objects of a scene's code,
//! drawn by the game's own renderer with the editor's view instead of the game camera.
//! No script runs: the tree is built from what [`murka_core::scenecode`] reads (class body
//! values, create arguments, the first object's applied lines), plus the scene's `.mscn`
//! objects.

use std::rc::Rc;

use murka_core::DefaultFont;
use murka_core::classdb::ClassRegistry;
use murka_core::draw::{
    DrawCmd, DrawColor, DrawItem, DrawList, DrawOptions, Space, global_position,
};
use murka_core::engine::{Engine, NoHooks};
use murka_core::node::{NodeKind, ObjectData, Shape, TextData};
use murka_core::physics::{Geometry, body_outline};
use murka_core::scene::InstantiateOptions;
use murka_core::scenecode::{
    Kind, Lit, ObjectBox, Project, SceneCode, Status, scene_doc_json_full,
};
use murka_core::scroll::scroll_of;
use murka_core::tree::{NodeId, SceneTree};
use murka_core::value::{Color, DataValue};
use murka_core::vfs::{OverlayVfs, ResPath, Vfs};
use murka_core::view::ViewFit;
use murka_render::{RenderError, Renderer};

/// The size of an object that shows nothing (a class without shape or picture, a missing
/// picture without a size).
const PLACEHOLDER: [f64; 2] = [100.0, 100.0];

/// The start camera: where the frame is, and what `fixed` objects are relative to.
#[derive(Clone, Copy, Debug, PartialEq)]
struct StartCamera {
    x: f64,
    y: f64,
    zoom: f64,
}

/// A live drag: one object drawn at a temporary box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Override {
    pub index: usize,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub rotation: f64,
}

/// One scene's preview.
/// The editor's grid (docs/scene-editor.md §6.5), drawn by GL under the scene so objects
/// cover it. Colors are `0xAARRGGBB`; widths in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorGrid {
    /// Game pixels between drawn lines (already thinned out for the zoom); 0 = no grid.
    pub step: f64,
    /// The grid size the user set: every 4th of its lines (and the axes) is stronger.
    pub base: f64,
    pub weak: u32,
    pub strong: u32,
    pub axis: u32,
    pub line_px: f64,
    pub axis_px: f64,
}

fn argb(c: u32) -> DrawColor {
    let ch = |shift: u32| ((c >> shift) & 0xff) as f32 / 255.0;
    DrawColor {
        r: ch(16),
        g: ch(8),
        b: ch(0),
        a: ch(24),
    }
}

/// The grid lines that cover the view centered on `(cx, cy)` at `s` screen pixels per game
/// pixel on a `w` x `h` surface (world space, so the renderer places them like the scene).
pub fn grid_items(g: &EditorGrid, cx: f64, cy: f64, s: f64, w: u32, h: u32) -> Vec<DrawItem> {
    let mut out = Vec::new();
    if !(g.step.is_finite() && g.step > 0.0 && s.is_finite() && s > 0.0) {
        return out;
    }
    let hw = f64::from(w) / s / 2.0;
    let hh = f64::from(h) / s / 2.0;
    let (x0, x1, y0, y1) = (cx - hw, cx + hw, cy - hh, cy + hh);
    let base = if g.base > 0.0 { g.base } else { g.step };
    let line = |out: &mut Vec<DrawItem>, v: f64, from: [f32; 2], to: [f32; 2]| {
        let axis = v.abs() < 1e-9;
        let n = (v / base).round();
        let strong = (n % 4.0).abs() < 1e-9;
        let (color, px) = if axis {
            (g.axis, g.axis_px)
        } else if strong {
            (g.strong, g.line_px)
        } else {
            (g.weak, g.line_px)
        };
        out.push(DrawItem {
            space: Space::World,
            node: None,
            cmd: DrawCmd::Line {
                from,
                to,
                width: (px / s) as f32,
                color: argb(color),
            },
        });
    };
    // The step is a multiple of the base grid, so the axes (multiples of every step) are
    // always among the lines.
    const MAX: usize = 4000;
    let mut v = (x0 / g.step).floor() * g.step;
    while v <= x1 && out.len() < MAX {
        line(&mut out, v, [v as f32, y0 as f32], [v as f32, y1 as f32]);
        v += g.step;
    }
    let mut v = (y0 / g.step).floor() * g.step;
    while v <= y1 && out.len() < MAX {
        line(&mut out, v, [x0 as f32, v as f32], [x1 as f32, v as f32]);
        v += g.step;
    }
    out
}

pub struct ScenePreview {
    /// The project files (texts the editor has not saved are laid over them per load).
    base: Rc<dyn Vfs>,
    engine: Option<Engine>,
    renderer: Option<Renderer>,
    surface: [u32; 2],
    code: Option<SceneCode>,
    /// Per shown object: its node.
    nodes: Vec<Option<NodeId>>,
    /// Per shown object: drawn as a placeholder (dashed outline).
    placeholder: Vec<bool>,
    /// Per shown object: why its picture cannot be shown (the scene document's warning).
    picture_errors: Vec<Option<String>>,
    /// Per shown object: its collision outline JSON (`docs/collision-editor.md` §6).
    outlines: Vec<Option<String>>,
    camera: StartCamera,
    over: Option<Override>,
    /// The object data before the override, to put back.
    saved: Option<(NodeId, ObjectData)>,
    log: Vec<String>,
    /// Where texts get the default font (Android: read from the APK's assets).
    default_font: DefaultFont,
    grid: Option<EditorGrid>,
}

impl ScenePreview {
    pub fn new(base: Rc<dyn Vfs>) -> ScenePreview {
        ScenePreview {
            base,
            engine: None,
            renderer: None,
            surface: [1, 1],
            code: None,
            nodes: Vec::new(),
            placeholder: Vec::new(),
            picture_errors: Vec::new(),
            outlines: Vec::new(),
            camera: StartCamera {
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
            },
            over: None,
            saved: None,
            log: Vec::new(),
            default_font: DefaultFont::default(),
            grid: None,
        }
    }

    /// Sets where texts get the default font (before the first [`ScenePreview::load`]; the
    /// desktop searches for the file, Android passes the font from the APK's assets).
    pub fn set_default_font(&mut self, font: DefaultFont) {
        self.default_font = font;
    }

    /// Reads the scene from the project with `texts` (path, unsaved text) laid over it,
    /// rebuilds the tree and returns the scene document JSON (§5.4) with measured boxes.
    pub fn load(&mut self, texts: &[(String, String)], scene: &str) -> String {
        let mut overlay = OverlayVfs::new(Box::new(self.base.clone()));
        for (path, text) in texts {
            if let Ok(p) = ResPath::new(path) {
                overlay.insert(p, text.as_bytes().to_vec());
            }
        }
        let vfs: Rc<dyn Vfs> = Rc::new(overlay);
        let project = match Project::open(vfs.clone()) {
            Ok(p) => p,
            Err(e) => return error_json(&e),
        };
        let code = match project.read(scene) {
            Ok(c) => c,
            Err(e) => return error_json(&e),
        };
        self.over = None;
        self.saved = None;
        if let Err(e) = self.build(&project, vfs, &code) {
            self.log.push(format!("warning: {e}\n"));
        }
        let boxes = self.boxes();
        let json = scene_doc_json_full(&code, Some(&boxes), &self.picture_errors, &self.outlines);
        self.code = Some(code);
        json
    }

    fn build(
        &mut self,
        project: &Project,
        vfs: Rc<dyn Vfs>,
        code: &SceneCode,
    ) -> Result<(), String> {
        self.engine = None;
        self.nodes.clear();
        self.placeholder.clear();
        self.picture_errors.clear();
        self.outlines.clear();
        self.camera = StartCamera {
            x: code.camera.x,
            y: code.camera.y,
            zoom: if code.camera.zoom > 0.0 {
                code.camera.zoom
            } else {
                1.0
            },
        };
        // Only the scene's `.mscn` file: its script is read, never run.
        let mut manifest = project.manifest.clone();
        manifest.main_scene = code.scene.clone();
        for s in &mut manifest.scenes {
            s.script = None;
        }
        let mut engine = Engine::new(manifest, Box::new(vfs));
        engine
            .world
            .text
            .set_default_font(self.default_font.clone());
        engine.set_instantiate_options(InstantiateOptions {
            missing_resource: murka_core::scene::Severity::Warning,
        });
        // Joysticks hidden until touched are drawn as ghosts (`docs/m15.1.md` §11).
        engine.set_draw_options(DrawOptions {
            editor_preview: true,
        });
        engine.start(&mut NoHooks).map_err(|e| e.to_string())?;
        if code.status == Status::Ok {
            for o in &code.objects {
                let (node, placeholder, mut warning) =
                    make_object(&mut engine, code, o, &mut self.log);
                let (outline, collision_error) =
                    node.map_or((None, None), |id| outline_of(&mut engine, id, self.camera));
                warning = warning.or(collision_error);
                self.nodes.push(node);
                self.placeholder.push(placeholder);
                self.picture_errors.push(warning);
                self.outlines.push(outline);
            }
        }
        for w in engine.world.take_warnings() {
            self.log.push(w);
        }
        self.engine = Some(engine);
        self.refresh();
        Ok(())
    }

    /// Builds the frame's `DrawList` again (after a change of the tree).
    fn refresh(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            if let Err(e) = engine.frame(0.0, &mut NoHooks) {
                self.log.push(format!("warning: {e}\n"));
            }
        }
    }

    /// The drawn box of every shown object (game pixels, y up; `fixed` ones relative to
    /// the start camera). A scroll member is where it is drawn with the scroll at its start
    /// (in the scroll's space); a scroll's or a joystick's box is its upright area.
    pub fn boxes(&self) -> Vec<ObjectBox> {
        let Some(engine) = &self.engine else {
            return Vec::new();
        };
        let tree = &engine.world.tree;
        self.nodes
            .iter()
            .map(|id| {
                let node = id.and_then(|id| tree.get(id).map(|n| (id, n)));
                match node.and_then(|(id, n)| n.kind.object().map(|o| (id, n, o))) {
                    Some((id, n, o)) => {
                        let [w, h] = o.effective_size();
                        let [px, py] = global_position(tree, id).unwrap_or([o.x, o.y]);
                        let (x, y, w, h) = if shown_fixed(tree, id) {
                            let c = self.camera;
                            (
                                c.x + px / c.zoom,
                                c.y + py / c.zoom,
                                w * o.scale / c.zoom,
                                h * o.scale / c.zoom,
                            )
                        } else {
                            (px, py, w * o.scale, h * o.scale)
                        };
                        let upright =
                            matches!(n.kind, NodeKind::Scroll(..) | NodeKind::Joystick(..));
                        ObjectBox {
                            x,
                            y,
                            w: w.abs(),
                            h: h.abs(),
                            rotation: if upright { 0.0 } else { o.rotation },
                            circle: o.shape == Some(Shape::Circle) && !upright,
                        }
                    }
                    None => ObjectBox {
                        x: 0.0,
                        y: 0.0,
                        w: 0.0,
                        h: 0.0,
                        rotation: 0.0,
                        circle: false,
                    },
                }
            })
            .collect()
    }

    /// Draws object `index` at a temporary box (a drag) without touching the text. A Text
    /// gets the `scale` that gives the box's height.
    pub fn set_override(&mut self, o: Override) {
        self.clear_override();
        let Some(Some(id)) = self.nodes.get(o.index).copied() else {
            return;
        };
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let c = self.camera;
        let fixed = shown_fixed(&engine.world.tree, id);
        // A scroll member's node is relative to its scroll.
        let origin = scroll_of(&engine.world.tree, id)
            .and_then(|s| global_position(&engine.world.tree, s))
            .unwrap_or([0.0, 0.0]);
        let Some(node) = engine.world.tree.get_mut(id) else {
            return;
        };
        let is_text = matches!(node.kind, NodeKind::Text(..));
        let Some(data) = node.kind.object_mut() else {
            return;
        };
        self.saved = Some((id, data.clone()));
        let (x, y, w, h) = if fixed {
            (
                (o.x - c.x) * c.zoom,
                (o.y - c.y) * c.zoom,
                o.w * c.zoom,
                o.h * c.zoom,
            )
        } else {
            (o.x, o.y, o.w, o.h)
        };
        data.x = x - origin[0];
        data.y = y - origin[1];
        data.rotation = o.rotation;
        if is_text {
            if let Some([_, th]) = data.text_size {
                if th > 0.0 {
                    data.scale = (h / th).max(0.0);
                }
            }
        } else {
            let scale = if data.scale > 0.0 { data.scale } else { 1.0 };
            data.size = Some([(w / scale).max(0.0), (h / scale).max(0.0)]);
        }
        self.over = Some(o);
        self.refresh();
    }

    pub fn clear_override(&mut self) {
        if let (Some((id, data)), Some(engine)) = (self.saved.take(), self.engine.as_mut()) {
            if let Some(o) = engine
                .world
                .tree
                .get_mut(id)
                .and_then(|n| n.kind.object_mut())
            {
                *o = data;
            }
        }
        if self.over.take().is_some() {
            self.refresh();
        }
    }

    /// Forgets decoded pictures and fonts (a picture was imported or changed on disk): the
    /// next [`ScenePreview::load`] decodes them again.
    pub fn reload_files(&mut self) {
        self.engine = None;
        if let Some(r) = self.renderer.take() {
            r.destroy();
        }
    }

    /// A GL context is current (a second call means the old one was lost).
    pub fn surface_created(&mut self, gl: glow::Context) -> Result<(), RenderError> {
        // The old renderer's GL names died with its context: it goes even when the new
        // one cannot be made (see `Player::surface_created`).
        if self.renderer.take().is_some() {
            if let Some(engine) = self.engine.as_mut() {
                let problems = engine.world.requeue_textures();
                self.log
                    .extend(problems.into_iter().map(|p| format!("warning: {p}\n")));
            }
        }
        self.renderer = Some(Renderer::new(gl)?);
        Ok(())
    }

    pub fn surface_changed(&mut self, width: u32, height: u32) {
        self.surface = [width.max(1), height.max(1)];
    }

    /// The grid drawn under the scene from the next [`ScenePreview::draw`] (`None`: no grid).
    pub fn set_grid(&mut self, grid: Option<EditorGrid>) {
        self.grid = grid;
    }

    pub fn surface_lost(&mut self) {
        self.renderer = None;
    }

    /// The `DrawList` of the editor view: centered on `(cx, cy)` (game pixels), `s` screen
    /// pixels per game pixel; `fixed` items are placed relative to the start camera and
    /// placeholders get a dashed outline.
    pub fn view_list(&self, cx: f64, cy: f64) -> Option<DrawList> {
        let engine = self.engine.as_ref()?;
        let mut list = engine.draw_list().clone();
        let c = self.camera;
        for item in &mut list.items {
            if item.space == Space::Screen {
                screen_to_world(&mut item.cmd, c);
                item.space = Space::World;
            }
        }
        // Dashed outlines right after their objects, so they keep the draw order.
        let boxes = self.boxes();
        for (i, b) in boxes.iter().enumerate().rev() {
            if !self.placeholder.get(i).copied().unwrap_or(false) {
                continue;
            }
            let node = self.nodes.get(i).copied().flatten();
            let at = list
                .items
                .iter()
                .rposition(|it| it.node.is_some() && it.node == node)
                .map_or(list.items.len(), |k| k + 1);
            let mut outline = Vec::new();
            dashed_box(&mut outline, b, node);
            list.items.splice(at..at, outline);
        }
        list.camera.x = cx as f32;
        list.camera.y = cy as f32;
        list.camera.zoom = 1.0;
        Some(list)
    }

    /// Text snapshot of [`ScenePreview::view_list`] (tests, `murka scene`).
    pub fn snapshot(&self, cx: f64, cy: f64) -> String {
        match (self.view_list(cx, cy), self.engine.as_ref()) {
            (Some(list), Some(engine)) => list.snapshot(&engine.world.tree),
            _ => String::new(),
        }
    }

    /// Draws with the editor view into the current framebuffer.
    pub fn draw(&mut self, cx: f64, cy: f64, s: f64) {
        let s = if s.is_finite() && s > 0.0 { s } else { 1.0 };
        let [w, h] = self.surface;
        // Glyphs are rasterized for the pixels they cover on this surface.
        if let (Some(engine), Some(code)) = (self.engine.as_mut(), self.code.as_ref()) {
            let sw = (f64::from(code.design[0]) * s).round().clamp(1.0, 16384.0) as u32;
            let sh = (f64::from(code.design[1]) * s).round().clamp(1.0, 16384.0) as u32;
            engine.world.set_surface_size(sw, sh);
        }
        let Some(mut list) = self.view_list(cx, cy) else {
            return;
        };
        if let Some(g) = &self.grid {
            // Under everything: the scene's own drawing covers it.
            let lines = grid_items(g, cx, cy, s, w, h);
            list.items.splice(0..0, lines);
        }
        let (Some(renderer), Some(engine)) = (self.renderer.as_mut(), self.engine.as_mut()) else {
            return;
        };
        let world = &mut engine.world;
        if let Err(e) = renderer.upload_pending(&mut world.textures) {
            self.log.push(format!("warning: {e}\n"));
        }
        if let Err(e) = renderer.upload_glyphs(&mut world.text) {
            self.log.push(format!("warning: {e}\n"));
        }
        let fit = ViewFit {
            viewport: [0, 0, to_i32(w), to_i32(h)],
            visible: [f64::from(w) / s, f64::from(h) / s],
        };
        renderer.render_with_fit(&list, self.surface, &fit);
    }

    /// The framebuffer as RGBA8 rows from the top, or `None` without a surface.
    pub fn read_pixels(&self) -> Option<Vec<u8>> {
        let [w, h] = self.surface;
        self.renderer.as_ref().map(|r| r.read_pixels(w, h))
    }

    /// Warnings since the last call (missing pictures, values the engine refused).
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Drops the renderer while its context is still current.
    pub fn destroy(&mut self) {
        if let Some(r) = self.renderer.take() {
            r.destroy();
        }
    }
}

fn to_i32(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

fn error_json(message: &str) -> String {
    murka_core::json::Object::new()
        .bool("ok", false)
        .str("message", message)
        .build()
}

/// Makes the node of one object: the engine base, then the values in run-time order.
/// Returns the node, whether it shows nothing by itself (a placeholder) and why its picture
/// cannot be read (if it cannot).
fn make_object(
    engine: &mut Engine,
    code: &SceneCode,
    o: &murka_core::scenecode::Object,
    log: &mut Vec<String>,
) -> (Option<NodeId>, bool, Option<String>) {
    let kind = match o.base {
        "Text" => NodeKind::Text(ObjectData::default(), TextData::default()),
        // With the registry's defaults (a see-through scroll, a translucent joystick base).
        "Scroll" => NodeKind::for_class(ClassRegistry::SCROLL)
            .unwrap_or(NodeKind::GameObject(ObjectData::default())),
        "Joystick" => NodeKind::for_class(ClassRegistry::JOYSTICK)
            .unwrap_or(NodeKind::GameObject(ObjectData::default())),
        _ => NodeKind::GameObject(ObjectData::default()),
    };
    let world = &mut engine.world;
    let id = match world.create_object(&o.name, kind) {
        Ok(id) => id,
        Err(e) => {
            log.push(format!("warning: {}: {e}\n", o.name));
            return (None, false, None);
        }
    };
    for (prop, value) in o.preview_props(&code.classes) {
        let data = match (prop.as_str(), &value) {
            ("xy", Lit::Pair([x, y])) => {
                let _ = world
                    .tree
                    .set_property(&world.registry, id, "x", &DataValue::Float(*x));
                let _ = world
                    .tree
                    .set_property(&world.registry, id, "y", &DataValue::Float(*y));
                continue;
            }
            _ => value.to_data(),
        };
        if let Err(e) = world.tree.set_property(&world.registry, id, &prop, &data) {
            log.push(format!("warning: {}.{prop}: {e}\n", o.name));
        }
    }
    let _ = world.resolve_text(id);
    let mut placeholder = false;
    let mut picture_error = None;
    if o.base == "Joystick" {
        // The touch area is invisible in the game: the editor outlines it. A picture that
        // cannot be read leaves that part (base or knob) as its default circle.
        placeholder = true;
        for _ in 0..2 {
            let Err(e) = world.resolve_texture(id) else {
                break;
            };
            log.push(format!("warning: {e}\n"));
            picture_error.get_or_insert(e);
            if let Some(NodeKind::Joystick(data, j)) = world.tree.get_mut(id).map(|n| &mut n.kind) {
                if data.texture.is_some() && data.texture_id.is_none() {
                    data.texture = None;
                } else {
                    j.knob_texture = None;
                    j.knob_texture_id = None;
                }
            }
        }
        return (Some(id), placeholder, picture_error);
    }
    if let Err(e) = world.resolve_texture(id) {
        picture_error = Some(e.clone());
        // A missing or broken picture: a grey box of the object's size.
        log.push(format!("warning: {e}\n"));
        if let Some(data) = world.tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
            data.texture = None;
            data.texture_id = None;
            data.texture_size = None;
            data.shape = Some(Shape::Square);
            data.color = Color::rgb(160.0, 160.0, 160.0);
            data.size = data.size.or(Some(PLACEHOLDER));
        }
    }
    if o.base == "Scroll" {
        // A scroll without a background is invisible: the editor outlines its area.
        placeholder = world
            .tree
            .get(id)
            .and_then(|n| n.kind.object())
            .is_some_and(|d| d.texture.is_none() && (d.color.a <= 0.0 || d.alpha <= 0.0));
        return (Some(id), placeholder, picture_error);
    }
    if o.kind == Kind::Class {
        if let Some(data) = world.tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
            if data.shape.is_none() && data.texture.is_none() && o.base != "Text" {
                // A class without shape or picture: a faint box so it can be selected.
                data.shape = Some(Shape::Square);
                data.color = Color {
                    a: 25.0,
                    ..Color::rgb(128.0, 128.0, 128.0)
                };
                data.size = data.size.or(Some(PLACEHOLDER));
                placeholder = true;
            }
        }
    }
    (Some(id), placeholder, picture_error)
}

/// Whether an object is drawn relative to the screen: its own `fixed`, or for a scroll
/// member its scroll's (members are drawn in the scroll's space).
fn shown_fixed(tree: &SceneTree, id: NodeId) -> bool {
    let owner = scroll_of(tree, id).unwrap_or(id);
    tree.get(owner)
        .and_then(|n| n.kind.object())
        .is_some_and(|o| o.fixed)
}

/// The collision outline of a physics object as JSON (`docs/collision-editor.md` §6):
/// `{"kind","pieces":[[[x,y],...]],"circles":[[x,y,r]],"capsules":[[ax,ay,bx,by,r]]}` in
/// game pixels in the object's own frame (centered on it, before its rotation), so the
/// editor can draw it on a dragged object too. The second value is the object's warning when
/// its collision file cannot be read.
fn outline_of(
    engine: &mut Engine,
    id: NodeId,
    camera: StartCamera,
) -> (Option<String>, Option<String>) {
    let world = &mut engine.world;
    let has_body = world
        .tree
        .get(id)
        .and_then(|n| n.kind.object())
        .is_some_and(|o| o.body_type.is_some());
    if !has_body {
        return (None, None);
    }
    // Loads the file or traces the picture once (cached in the world's store).
    world.prepare_body(id);
    let Some(o) = world.tree.get(id).and_then(|n| n.kind.object()) else {
        return (None, None);
    };
    let missing = o
        .collision
        .as_ref()
        .filter(|_| o.body_shape == Some(murka_core::node::BodyShape::Collision))
        .and_then(|p| world.collisions.file_error(p));
    if missing.is_some() {
        return (None, missing);
    }
    // `fixed` objects are drawn relative to the start camera (like their boxes).
    let k = if o.fixed { 1.0 / camera.zoom } else { 1.0 };
    let Some(outline) = body_outline(o, o.scale, &world.collisions) else {
        return (None, None);
    };
    let p = |v: [f64; 2]| format!("[{},{}]", num(v[0] * k), num(v[1] * k));
    let mut pieces = Vec::new();
    let mut circles = Vec::new();
    let mut capsules = Vec::new();
    for g in &outline.shapes {
        match *g {
            Geometry::Box { half, .. } => {
                let [w, h] = half;
                pieces.push(format!(
                    "[{},{},{},{}]",
                    p([-w, -h]),
                    p([w, -h]),
                    p([w, h]),
                    p([-w, h])
                ));
            }
            Geometry::Polygon { points, count } => {
                let corners: Vec<String> = points
                    .iter()
                    .take(usize::from(count))
                    .map(|&v| p(v))
                    .collect();
                pieces.push(format!("[{}]", corners.join(",")));
            }
            Geometry::Circle { center, radius } => circles.push(format!(
                "[{},{},{}]",
                num(center[0] * k),
                num(center[1] * k),
                num(radius * k)
            )),
            Geometry::Capsule { a, b, radius } => capsules.push(format!(
                "[{},{},{},{},{}]",
                num(a[0] * k),
                num(a[1] * k),
                num(b[0] * k),
                num(b[1] * k),
                num(radius * k)
            )),
        }
    }
    let json = murka_core::json::Object::new()
        .str("kind", outline.kind)
        .raw("pieces", format!("[{}]", pieces.join(",")))
        .raw("circles", format!("[{}]", circles.join(",")))
        .raw("capsules", format!("[{}]", capsules.join(",")))
        .build();
    (Some(json), None)
}

/// A JSON number rounded to 2 decimals (whole numbers without a fraction).
fn num(v: f64) -> String {
    let r = if v.is_finite() {
        (v * 100.0).round() / 100.0
    } else {
        0.0
    };
    if r.fract() == 0.0 && r.abs() < 1e15 {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

/// Moves a `fixed` drawing (screen game pixels) to where it is in the world when the
/// camera is at its start.
fn screen_to_world(cmd: &mut DrawCmd, c: StartCamera) {
    let z = c.zoom as f32;
    let at = |p: &mut [f32; 2]| {
        p[0] = c.x as f32 + p[0] / z;
        p[1] = c.y as f32 + p[1] / z;
    };
    match cmd {
        DrawCmd::Rect { center, size, .. } => {
            at(center);
            size[0] /= z;
            size[1] /= z;
        }
        DrawCmd::Circle { center, radius, .. } => {
            at(center);
            *radius /= z;
        }
        DrawCmd::Sprite { center, size, .. } => {
            at(center);
            size[0] /= z;
            size[1] /= z;
        }
        DrawCmd::Text {
            center,
            scale,
            size,
            glyphs,
            ..
        } => {
            at(center);
            *scale /= z;
            size[0] /= z;
            size[1] /= z;
            for g in glyphs {
                g.offset[0] /= z;
                g.offset[1] /= z;
                g.size[0] /= z;
                g.size[1] /= z;
            }
        }
        DrawCmd::Line {
            from, to, width, ..
        } => {
            at(from);
            at(to);
            *width /= z;
        }
        DrawCmd::PushClip { rect } => {
            let mut lo = [rect[0], rect[1]];
            let mut hi = [rect[2], rect[3]];
            at(&mut lo);
            at(&mut hi);
            *rect = [lo[0], lo[1], hi[0], hi[1]];
        }
        DrawCmd::PopClip => {}
    }
}

/// A dashed outline around a placeholder's box.
fn dashed_box(items: &mut Vec<DrawItem>, b: &ObjectBox, node: Option<NodeId>) {
    let color = DrawColor {
        r: 0.3,
        g: 0.3,
        b: 0.3,
        a: 0.9,
    };
    let (sin, cos) = (-b.rotation.to_radians()).sin_cos();
    let corner = |dx: f64, dy: f64| {
        [
            (b.x + dx * cos - dy * sin) as f32,
            (b.y + dx * sin + dy * cos) as f32,
        ]
    };
    let (hw, hh) = (b.w / 2.0, b.h / 2.0);
    let corners = [
        corner(-hw, -hh),
        corner(hw, -hh),
        corner(hw, hh),
        corner(-hw, hh),
    ];
    for k in 0..4 {
        let from = corners[k];
        let to = corners[(k + 1) % 4];
        let len = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let dashes = (len / 12.0).floor().max(1.0) as usize;
        for d in (0..dashes).step_by(2) {
            let t0 = d as f32 / dashes as f32;
            let t1 = ((d + 1) as f32 / dashes as f32).min(1.0);
            let p = |t: f32| {
                [
                    from[0] + (to[0] - from[0]) * t,
                    from[1] + (to[1] - from[1]) * t,
                ]
            };
            items.push(DrawItem {
                space: Space::World,
                node,
                cmd: DrawCmd::Line {
                    from: p(t0),
                    to: p(t1),
                    width: 2.0,
                    color,
                },
            });
        }
    }
}

#[cfg(test)]
mod grid_tests {
    use super::*;

    fn grid(step: f64, base: f64) -> EditorGrid {
        EditorGrid {
            step,
            base,
            weak: 0x40_10_20_30,
            strong: 0x80_10_20_30,
            axis: 0xff_00_00_ff,
            line_px: 1.0,
            axis_px: 2.0,
        }
    }

    fn lines(items: &[DrawItem]) -> Vec<([f32; 2], [f32; 2], f32, DrawColor)> {
        items
            .iter()
            .filter_map(|i| match &i.cmd {
                DrawCmd::Line {
                    from,
                    to,
                    width,
                    color,
                } => Some((*from, *to, *width, *color)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn grid_covers_the_view_with_screen_pixel_widths() {
        // 200 x 100 screen pixels at s = 2: x in -50..50, y in -25..25.
        let items = grid_items(&grid(32.0, 32.0), 0.0, 0.0, 2.0, 200, 100);
        let l = lines(&items);
        let xs: Vec<f32> = l
            .iter()
            .filter(|(f, t, ..)| f[0] == t[0])
            .map(|(f, ..)| f[0])
            .collect();
        let ys: Vec<f32> = l
            .iter()
            .filter(|(f, t, ..)| f[1] == t[1])
            .map(|(f, ..)| f[1])
            .collect();
        assert_eq!(xs, vec![-64.0, -32.0, 0.0, 32.0]);
        assert_eq!(ys, vec![-32.0, 0.0]);
        let axis = l
            .iter()
            .find(|(f, t, ..)| f[0] == 0.0 && t[0] == 0.0)
            .unwrap();
        assert_eq!(axis.2, 1.0); // 2 px at s = 2
        assert_eq!(axis.3, argb(0xff_00_00_ff));
        let weak = l.iter().find(|(f, ..)| f[0] == 32.0).unwrap();
        assert_eq!(weak.2, 0.5);
        assert!((weak.3.a - 0x40 as f32 / 255.0).abs() < 1e-6);
        assert!(
            items
                .iter()
                .all(|i| i.space == Space::World && i.node.is_none())
        );
    }

    #[test]
    fn thinned_grid_keeps_the_axes_and_strong_lines() {
        // Every 2nd base line drawn (step 64): 0 is still an axis, 128 still strong.
        let items = grid_items(&grid(64.0, 32.0), 0.0, 0.0, 1.0, 300, 100);
        let l = lines(&items);
        let at = |x: f32| {
            l.iter()
                .find(|(f, t, ..)| f[0] == t[0] && f[0] == x)
                .unwrap()
                .3
        };
        assert_eq!(at(0.0), argb(0xff_00_00_ff));
        assert_eq!(at(128.0), argb(0x80_10_20_30));
        assert_eq!(at(64.0), argb(0x40_10_20_30));
        assert!(
            l.iter()
                .all(|(f, t, ..)| f[0] != t[0] || f[0] % 64.0 == 0.0)
        );
    }

    #[test]
    fn no_grid_for_bad_input() {
        assert!(grid_items(&grid(0.0, 32.0), 0.0, 0.0, 1.0, 10, 10).is_empty());
        assert!(grid_items(&grid(32.0, 32.0), 0.0, 0.0, 0.0, 10, 10).is_empty());
        assert!(grid_items(&grid(f64::NAN, 32.0), 0.0, 0.0, 1.0, 10, 10).is_empty());
    }
}
