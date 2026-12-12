//! Node kinds and their data (`docs/ARCHITECTURE.md` §6.1, `docs/engine-api.md` §1.3).
//!
//! The user-facing model is a "fat" [`ObjectData`] (transform, look, physics settings) shared
//! by `GameObject` and `Text`, plus `Node` (scene roots, no transform, so a 3D family can be
//! added later) and `Camera`. Properties are stored in typed fields; [`NodeKind::get`] and
//! [`NodeKind::set`] map the registry's property names onto them, and a test checks that the
//! two agree for every property.

use crate::animation::AnimState;
use crate::classdb::{ClassId, ClassRegistry, PropValue};
use crate::joystick::{JoystickData, Mode};
use crate::scroll::{Direction, Member, ScrollData};
use crate::shake::ShakeState;
use crate::texture::TextureId;
use crate::tree::NodeId;
use crate::value::Color;
use crate::vfs::ResPath;

/// `shape`: the look of an object without a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Square,
    Circle,
}

/// `type`: the physics body type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyType {
    Dynamic,
    Static,
    Kinematic,
}

/// `body.shape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyShape {
    /// The picture's outline for objects with a picture (not `create.Circle`), else a
    /// rectangle (circle) of the size; none for kinematic objects.
    Auto,
    Box,
    Circle,
    /// Always the picture's outline.
    Texture,
    /// The shapes of the object's `collision` file (M14.1).
    Collision,
}

macro_rules! str_enum {
    ($ty:ty { $($variant:ident = $text:literal),* $(,)? }) => {
        impl $ty {
            pub fn as_str(self) -> &'static str {
                match self { $(<$ty>::$variant => $text),* }
            }
            pub fn parse(text: &str) -> Option<Self> {
                match text { $($text => Some(<$ty>::$variant),)* _ => None }
            }
        }
    };
}

str_enum!(Shape { Square = "Square", Circle = "Circle" });
str_enum!(BodyType { Dynamic = "dynamic", Static = "static", Kinematic = "kinematic" });
str_enum!(BodyShape {
    Auto = "auto",
    Box = "box",
    Circle = "circle",
    Texture = "texture",
    Collision = "collision"
});

/// Data of every `GameObject` (and of `Text`).
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectData {
    pub x: f64,
    pub y: f64,
    /// Degrees, positive = clockwise.
    pub rotation: f64,
    pub scale: f64,
    /// `None`: the texture's size, or 100×100.
    pub size: Option<[f64; 2]>,
    /// 0–100.
    pub alpha: f64,
    pub color: Color,
    pub texture: Option<ResPath>,
    pub texture_scale: f64,
    pub texture_rounding: f64,
    /// `texture.flipX`: mirrors only the drawn picture (on top of `flipX`, exclusive or).
    pub texture_flip_x: bool,
    pub rounding: f64,
    pub shape: Option<Shape>,
    pub fixed: bool,
    /// `false`: neither the object nor its children are drawn or take touches; physics and
    /// scripts go on (`engine-api.md` §5.1).
    pub visible: bool,
    /// Mirrors the object's own picture left to right (not its children, not a text).
    pub flip_x: bool,
    pub body_type: Option<BodyType>,
    /// Percent of the world gravity.
    pub gravity: f64,
    /// `collision`: a `.mcol` file of the project (`docs/collision-editor.md` §3.1).
    pub collision: Option<ResPath>,
    /// `collision.flipX`: mirrors only the collision (on top of `flipX`, exclusive or).
    pub collision_flip_x: bool,
    pub body_rounding: f64,
    pub body_shape: Option<BodyShape>,
    pub body_can_rotate: bool,
    /// `body.sensor`: the body reports touches (collision handlers, `isTouching`) but
    /// never pushes or is pushed (Box2D sensor shapes, decision 74a).
    pub body_sensor: bool,
    /// Percent: 60 = Box2D's default friction 0.6, 0 = ice.
    pub body_friction: f64,
    /// Percent of the speed kept in a bounce (restitution × 100).
    pub body_bounce: f64,
    pub ground_check_distance: f64,
    pub ground_check_angle: f64,
    /// The decoded `texture` (not a property: filled from the texture store when the
    /// texture is set or the scene starts, see `World::resolve_texture`).
    pub texture_id: Option<TextureId>,
    /// The size of the decoded texture in pixels, the default `size` of the object.
    pub texture_size: Option<[f64; 2]>,
    /// The measured box of a `Text` object's text at scale 1 (not a property: measured by
    /// the world, `World::resolve_text`, and cleared when `text` or `font` change). It is
    /// the default `size` of a text.
    pub text_size: Option<[f64; 2]>,
    /// `obj.animation` (M12): what frame animation plays (not a property).
    pub animation: AnimState,
    /// The picture a `"auto"` / `"texture"` body traces (not a property): set when
    /// `texture` is set or an animation starts, kept while animation frames change, so the
    /// frames do not rebuild the body (68a).
    pub body_picture: Option<ResPath>,
    /// `obj.shake(...)`: what is drawn is moved, nothing else (not a property).
    pub shake: Option<ShakeState>,
}

/// The size of an object without an explicit size or texture (`engine-api.md` §5.1).
pub const DEFAULT_OBJECT_SIZE: [f64; 2] = [100.0, 100.0];

impl Default for ObjectData {
    fn default() -> Self {
        ObjectData {
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale: 1.0,
            size: None,
            alpha: 100.0,
            color: Color::WHITE,
            texture: None,
            texture_scale: 1.0,
            texture_rounding: 0.0,
            texture_flip_x: false,
            rounding: 0.0,
            shape: None,
            fixed: false,
            visible: true,
            flip_x: false,
            body_type: None,
            gravity: 100.0,
            collision: None,
            collision_flip_x: false,
            body_rounding: 0.0,
            body_shape: Some(BodyShape::Auto),
            body_can_rotate: true,
            body_sensor: false,
            body_friction: 60.0,
            body_bounce: 0.0,
            ground_check_distance: 2.0,
            ground_check_angle: 45.0,
            texture_id: None,
            texture_size: None,
            text_size: None,
            animation: AnimState::default(),
            body_picture: None,
            shake: None,
        }
    }
}

impl ObjectData {
    /// `size`, or else the measured text (a `Text`), or else the texture's size, or else
    /// 100×100 (`engine-api.md` §5.1, §22.5).
    pub fn effective_size(&self) -> [f64; 2] {
        self.size
            .or(self.text_size)
            .or(self.texture_size)
            .unwrap_or(DEFAULT_OBJECT_SIZE)
    }

    /// The picture an outline body is traced from: the one set by a script or scene (or the
    /// first frame of a started animation), else the shown one.
    pub fn outline_picture(&self) -> Option<&ResPath> {
        self.body_picture.as_ref().or(self.texture.as_ref())
    }

    /// Sets `collision`; a file also sets `body.shape = "collision"`, and `nil` while
    /// `body.shape` is `"collision"` sets it back to `"auto"` (`docs/collision-editor.md`
    /// §3.1, last write wins).
    pub fn set_collision(&mut self, collision: Option<ResPath>) {
        if collision.is_some() {
            self.body_shape = Some(BodyShape::Collision);
        } else if self.body_shape == Some(BodyShape::Collision) {
            self.body_shape = Some(BodyShape::Auto);
        }
        self.collision = collision;
    }
}

/// Data of a `Text` object on top of its [`ObjectData`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TextData {
    pub text: String,
    /// `None`: the default font.
    pub font: Option<ResPath>,
}

/// Data of the scene camera.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraData {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
    pub offset: [f64; 2],
    pub smooth: f64,
    pub limit_left: Option<f64>,
    pub limit_right: Option<f64>,
    pub limit_top: Option<f64>,
    pub limit_bottom: Option<f64>,
    /// `camera.follow(...)`: the object the camera follows (not a property).
    pub follow: Option<NodeId>,
    /// `camera.shake(...)`: moves the drawn view only (not a property).
    pub shake: Option<ShakeState>,
}

impl Default for CameraData {
    fn default() -> Self {
        CameraData {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            offset: [0.0, 0.0],
            smooth: 0.0,
            limit_left: None,
            limit_right: None,
            limit_top: None,
            limit_bottom: None,
            follow: None,
            shake: None,
        }
    }
}

/// The engine type of a node and its type-specific data.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    /// A plain node without a transform (scene roots).
    Node,
    GameObject(ObjectData),
    Text(ObjectData, TextData),
    Camera(CameraData),
    /// A scrolling area (`docs/m15.1.md` §6); its members are its children.
    Scroll(ObjectData, ScrollData),
    /// An on-screen joystick (`docs/m15.1.md` §8); the object data styles its base.
    Joystick(ObjectData, JoystickData),
}

/// Why [`NodeKind::set`] refused a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetError {
    /// The class has no such property (or it is handled by the tree, like `name`).
    Unknown,
    ReadOnly,
    /// The value has the wrong type (values must be converted by the registry first).
    WrongType,
}

impl NodeKind {
    /// A node of a registry node class with every property at its default, or `None` if the
    /// class is not a node class.
    pub fn for_class(class: ClassId) -> Option<NodeKind> {
        Some(match class {
            ClassRegistry::NODE => NodeKind::Node,
            ClassRegistry::GAME_OBJECT => NodeKind::GameObject(ObjectData::default()),
            ClassRegistry::TEXT => NodeKind::Text(ObjectData::default(), TextData::default()),
            ClassRegistry::CAMERA => NodeKind::Camera(CameraData::default()),
            ClassRegistry::SCROLL => NodeKind::Scroll(
                // See-through until it gets a color or a picture (the registry's default).
                ObjectData {
                    color: Color {
                        a: 0.0,
                        ..Color::WHITE
                    },
                    ..ObjectData::default()
                },
                ScrollData::default(),
            ),
            ClassRegistry::JOYSTICK => NodeKind::Joystick(
                // A translucent white base (the registry's default).
                ObjectData {
                    color: Color {
                        a: crate::joystick::BASE_ALPHA,
                        ..Color::WHITE
                    },
                    ..ObjectData::default()
                },
                JoystickData::default(),
            ),
            _ => return None,
        })
    }

    /// The registry class of this kind.
    pub fn class(&self) -> ClassId {
        match self {
            NodeKind::Node => ClassRegistry::NODE,
            NodeKind::GameObject(_) => ClassRegistry::GAME_OBJECT,
            NodeKind::Text(..) => ClassRegistry::TEXT,
            NodeKind::Camera(_) => ClassRegistry::CAMERA,
            NodeKind::Scroll(..) => ClassRegistry::SCROLL,
            NodeKind::Joystick(..) => ClassRegistry::JOYSTICK,
        }
    }

    pub fn object(&self) -> Option<&ObjectData> {
        match self {
            NodeKind::GameObject(o)
            | NodeKind::Text(o, _)
            | NodeKind::Scroll(o, _)
            | NodeKind::Joystick(o, _) => Some(o),
            _ => None,
        }
    }

    pub fn object_mut(&mut self) -> Option<&mut ObjectData> {
        match self {
            NodeKind::GameObject(o)
            | NodeKind::Text(o, _)
            | NodeKind::Scroll(o, _)
            | NodeKind::Joystick(o, _) => Some(o),
            _ => None,
        }
    }

    /// Reads a property by its registry name. `name` is handled by the tree.
    pub fn get(&self, name: &str) -> Option<PropValue> {
        use PropValue as V;
        let opt_f = |v: Option<f64>| v.map_or(V::Nil, V::Float);
        let opt_res = |v: &Option<ResPath>| v.clone().map_or(V::Nil, V::Res);
        if let NodeKind::Text(_, t) = self {
            match name {
                "text" => return Some(V::Str(t.text.clone())),
                "font" => return Some(opt_res(&t.font)),
                _ => {}
            }
        }
        if let NodeKind::Scroll(_, s) = self {
            match name {
                "objects" => return Some(V::Names(s.names())),
                "deadzone" => return Some(V::Float(s.deadzone)),
                "direction" => return Some(V::Str(s.direction.as_str().to_owned())),
                "momentum" => return Some(V::Bool(s.momentum)),
                "scroll.x" => return Some(V::Float(s.offset[0])),
                "scroll.y" => return Some(V::Float(s.offset[1])),
                "scroll.maxX" => return Some(V::Float(s.max[0])),
                "scroll.maxY" => return Some(V::Float(s.max[1])),
                _ => {}
            }
        }
        if let NodeKind::Joystick(_, j) = self {
            match name {
                "type" => return Some(V::Str(j.mode.as_str().to_owned())),
                "radius" => return Some(V::Float(j.radius)),
                "deadzone" => return Some(V::Float(j.deadzone)),
                "knob.color" => return Some(V::Color(j.knob_color)),
                "knob.texture" => return Some(opt_res(&j.knob_texture)),
                "knob.size" => return Some(opt_f(j.knob_size)),
                "strength" => return Some(V::Int(j.strength)),
                "direction.x" => return Some(V::Float(j.direction[0])),
                "direction.y" => return Some(V::Float(j.direction[1])),
                "angle" => return Some(opt_f(j.angle)),
                "active" => return Some(V::Bool(j.pointer.is_some())),
                _ => {}
            }
        }
        if let NodeKind::Camera(c) = self {
            return Some(match name {
                "x" => V::Float(c.x),
                "y" => V::Float(c.y),
                "zoom" => V::Float(c.zoom),
                "offset" => V::Pair(c.offset),
                "smooth" => V::Float(c.smooth),
                "limit.left" => opt_f(c.limit_left),
                "limit.right" => opt_f(c.limit_right),
                "limit.top" => opt_f(c.limit_top),
                "limit.bottom" => opt_f(c.limit_bottom),
                _ => return None,
            });
        }
        let o = self.object()?;
        Some(match name {
            "x" => V::Float(o.x),
            "y" => V::Float(o.y),
            "xy" => V::Pair([o.x, o.y]),
            "rotation" => V::Float(o.rotation),
            "scale" => V::Float(o.scale),
            "size" => o.size.map_or(V::Nil, V::Pair),
            "alpha" => V::Float(o.alpha),
            "color" => V::Color(o.color),
            "texture" => opt_res(&o.texture),
            "texture.scale" => V::Float(o.texture_scale),
            "texture.rounding" => V::Float(o.texture_rounding),
            "texture.flipX" => V::Bool(o.texture_flip_x),
            "rounding" => V::Float(o.rounding),
            "shape" => o.shape.map_or(V::Nil, |s| V::Str(s.as_str().to_owned())),
            "fixed" => V::Bool(o.fixed),
            "visible" => V::Bool(o.visible),
            "flipX" => V::Bool(o.flip_x),
            "type" => o
                .body_type
                .map_or(V::Nil, |t| V::Str(t.as_str().to_owned())),
            "gravity" => V::Float(o.gravity),
            "collision" => opt_res(&o.collision),
            "collision.flipX" => V::Bool(o.collision_flip_x),
            "body.rounding" => V::Float(o.body_rounding),
            "body.shape" => o
                .body_shape
                .map_or(V::Nil, |s| V::Str(s.as_str().to_owned())),
            "body.canRotate" => V::Bool(o.body_can_rotate),
            "body.sensor" => V::Bool(o.body_sensor),
            "body.friction" => V::Float(o.body_friction),
            "body.bounce" => V::Float(o.body_bounce),
            "groundCheck.distance" => V::Float(o.ground_check_distance),
            "groundCheck.angle" => V::Float(o.ground_check_angle),
            _ => return None,
        })
    }

    /// Writes a property. The value must already have the property's type and be clamped
    /// ([`crate::classdb::PropertyInfo::convert`]); `name` is handled by the tree.
    pub fn set(&mut self, name: &str, value: PropValue) -> Result<(), SetError> {
        use PropValue as V;
        fn float(v: &PropValue) -> Result<f64, SetError> {
            v.as_f64().ok_or(SetError::WrongType)
        }
        fn opt_float(v: &PropValue) -> Result<Option<f64>, SetError> {
            match v {
                V::Nil => Ok(None),
                other => float(other).map(Some),
            }
        }
        fn opt_res(v: PropValue) -> Result<Option<ResPath>, SetError> {
            match v {
                V::Nil => Ok(None),
                V::Res(p) => Ok(Some(p)),
                _ => Err(SetError::WrongType),
            }
        }
        fn pair(v: &PropValue) -> Result<[f64; 2], SetError> {
            match v {
                V::Pair(p) => Ok(*p),
                _ => Err(SetError::WrongType),
            }
        }
        fn opt_choice<T>(
            v: &PropValue,
            parse: fn(&str) -> Option<T>,
        ) -> Result<Option<T>, SetError> {
            match v {
                V::Nil => Ok(None),
                V::Str(s) => parse(s).map(Some).ok_or(SetError::WrongType),
                _ => Err(SetError::WrongType),
            }
        }
        fn boolean(v: &PropValue) -> Result<bool, SetError> {
            match v {
                V::Bool(b) => Ok(*b),
                _ => Err(SetError::WrongType),
            }
        }

        if let NodeKind::Text(o, t) = self {
            match name {
                "text" => {
                    let V::Str(s) = value else {
                        return Err(SetError::WrongType);
                    };
                    if s != t.text {
                        // Measured again by the world (the node has no fonts).
                        o.text_size = None;
                    }
                    t.text = s;
                    return Ok(());
                }
                "font" => {
                    let font = opt_res(value)?;
                    if font != t.font {
                        o.text_size = None;
                    }
                    t.font = font;
                    return Ok(());
                }
                _ => {}
            }
        }
        if let NodeKind::Scroll(_, s) = self {
            match name {
                "objects" => {
                    let V::Names(names) = value else {
                        return Err(SetError::WrongType);
                    };
                    s.members = names.into_iter().map(Member::Name).collect();
                    return Ok(());
                }
                "deadzone" => {
                    s.deadzone = float(&value)?;
                    return Ok(());
                }
                "direction" => {
                    let V::Str(text) = &value else {
                        return Err(SetError::WrongType);
                    };
                    s.direction = Direction::parse(text).ok_or(SetError::WrongType)?;
                    return Ok(());
                }
                "momentum" => {
                    s.momentum = boolean(&value)?;
                    return Ok(());
                }
                // Kept inside the range by the world (`World::update_scroll_range`); a new
                // position stops a fling.
                "scroll.x" | "scroll.y" => {
                    let axis = usize::from(name == "scroll.y");
                    s.offset[axis] = float(&value)?.max(0.0);
                    s.velocity[axis] = 0.0;
                    return Ok(());
                }
                "scroll.maxX" | "scroll.maxY" => return Err(SetError::ReadOnly),
                _ => {}
            }
        }
        if let NodeKind::Joystick(_, j) = self {
            match name {
                "type" => {
                    let V::Str(text) = &value else {
                        return Err(SetError::WrongType);
                    };
                    j.mode = Mode::parse(text).ok_or(SetError::WrongType)?;
                    return Ok(());
                }
                "radius" => {
                    j.radius = float(&value)?;
                    return Ok(());
                }
                "deadzone" => {
                    j.deadzone = float(&value)?;
                    return Ok(());
                }
                "knob.color" => {
                    let V::Color(c) = value else {
                        return Err(SetError::WrongType);
                    };
                    j.knob_color = c;
                    return Ok(());
                }
                "knob.texture" => {
                    let texture = opt_res(value)?;
                    if texture != j.knob_texture {
                        // Decoded again by the world (the node cannot read files).
                        j.knob_texture_id = None;
                    }
                    j.knob_texture = texture;
                    return Ok(());
                }
                "knob.size" => {
                    j.knob_size = opt_float(&value)?;
                    return Ok(());
                }
                "strength" | "direction.x" | "direction.y" | "angle" | "active" => {
                    return Err(SetError::ReadOnly);
                }
                _ => {}
            }
        }
        if let NodeKind::Camera(c) = self {
            match name {
                "x" => c.x = float(&value)?,
                "y" => c.y = float(&value)?,
                "zoom" => c.zoom = float(&value)?,
                "offset" => c.offset = pair(&value)?,
                "smooth" => c.smooth = float(&value)?,
                "limit.left" => c.limit_left = opt_float(&value)?,
                "limit.right" => c.limit_right = opt_float(&value)?,
                "limit.top" => c.limit_top = opt_float(&value)?,
                "limit.bottom" => c.limit_bottom = opt_float(&value)?,
                _ => return Err(SetError::Unknown),
            }
            return Ok(());
        }
        let o = self.object_mut().ok_or(SetError::Unknown)?;
        match name {
            "x" => o.x = float(&value)?,
            "y" => o.y = float(&value)?,
            "xy" => [o.x, o.y] = pair(&value)?,
            "rotation" => o.rotation = float(&value)?,
            "scale" => o.scale = float(&value)?,
            "size" => {
                o.size = match value {
                    V::Nil => None,
                    other => Some(pair(&other)?),
                }
            }
            "alpha" => o.alpha = float(&value)?,
            "color" => {
                let V::Color(c) = value else {
                    return Err(SetError::WrongType);
                };
                o.color = c;
            }
            "texture" => {
                let texture = opt_res(value)?;
                if texture != o.texture {
                    // Decoded again by the world (the node cannot read files).
                    o.texture_id = None;
                    o.texture_size = None;
                }
                o.body_picture = texture.clone();
                o.texture = texture;
            }
            "texture.scale" => o.texture_scale = float(&value)?,
            "texture.rounding" => o.texture_rounding = float(&value)?,
            "texture.flipX" => o.texture_flip_x = boolean(&value)?,
            "rounding" => o.rounding = float(&value)?,
            "shape" => o.shape = opt_choice(&value, Shape::parse)?,
            "fixed" => o.fixed = boolean(&value)?,
            "visible" => o.visible = boolean(&value)?,
            "flipX" => o.flip_x = boolean(&value)?,
            "type" => o.body_type = opt_choice(&value, BodyType::parse)?,
            "gravity" => o.gravity = float(&value)?,
            "collision" => {
                let collision = opt_res(value)?;
                o.set_collision(collision);
            }
            "collision.flipX" => o.collision_flip_x = boolean(&value)?,
            "body.rounding" => o.body_rounding = float(&value)?,
            "body.shape" => o.body_shape = opt_choice(&value, BodyShape::parse)?,
            "body.canRotate" => o.body_can_rotate = boolean(&value)?,
            "body.sensor" => o.body_sensor = boolean(&value)?,
            "body.friction" => o.body_friction = float(&value)?,
            "body.bounce" => o.body_bounce = float(&value)?,
            "groundCheck.distance" => o.ground_check_distance = float(&value)?,
            "groundCheck.angle" => o.ground_check_angle = float(&value)?,
            _ => return Err(SetError::Unknown),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classdb::{PropType, ResKind};

    /// A non-default value of the property's type, to check that `set` reaches `get`.
    fn sample(ty: PropType, default: &PropValue) -> PropValue {
        match ty {
            // The opposite of the default, so set/get is really checked.
            PropType::Bool => PropValue::Bool(*default != PropValue::Bool(true)),
            PropType::Int => PropValue::Int(7),
            PropType::Float => PropValue::Float(42.5),
            PropType::String => PropValue::Str("hi".into()),
            PropType::Pair => PropValue::Pair([3.0, 4.0]),
            PropType::Color => PropValue::Color(Color::rgb(1.0, 2.0, 3.0)),
            PropType::Resource(ResKind::Font) => PropValue::Res(ResPath::new("f.ttf").unwrap()),
            PropType::Resource(ResKind::Collision) => {
                PropValue::Res(ResPath::new("c.mcol").unwrap())
            }
            PropType::Resource(_) => PropValue::Res(ResPath::new("a.png").unwrap()),
            PropType::Choice(options) => PropValue::Str(options[options.len() - 1].to_owned()),
            PropType::Names => PropValue::Names(vec!["A".to_owned(), "B".to_owned()]),
        }
    }

    // The registry and the typed node fields must describe the same properties.
    #[test]
    fn registry_and_node_fields_agree() {
        let r = ClassRegistry::builtin();
        for class in [
            ClassRegistry::GAME_OBJECT,
            ClassRegistry::TEXT,
            ClassRegistry::CAMERA,
            ClassRegistry::SCROLL,
            ClassRegistry::JOYSTICK,
        ] {
            for prop in r.properties(class) {
                if prop.name == "name" {
                    continue;
                }
                let mut kind = NodeKind::for_class(class).unwrap();
                let got = kind.get(prop.name);
                if prop.name == "xy" {
                    assert_eq!(got, Some(PropValue::Pair([0.0, 0.0])));
                } else {
                    assert_eq!(
                        got.as_ref(),
                        Some(r.default_of(class, prop)),
                        "default of {}",
                        prop.name
                    );
                }
                if prop.read_only {
                    assert_eq!(
                        kind.set(prop.name, prop.default.clone()),
                        Err(SetError::ReadOnly),
                        "{}",
                        prop.name
                    );
                    continue;
                }
                let value = sample(prop.ty, &prop.default);
                kind.set(prop.name, value.clone()).unwrap();
                assert_eq!(kind.get(prop.name), Some(value), "set/get of {}", prop.name);
                if prop.nullable {
                    kind.set(prop.name, PropValue::Nil).unwrap();
                    assert_eq!(kind.get(prop.name), Some(PropValue::Nil));
                }
            }
        }
    }

    #[test]
    fn set_errors() {
        let mut kind = NodeKind::GameObject(ObjectData::default());
        assert_eq!(kind.set("nope", PropValue::Nil), Err(SetError::Unknown));
        assert_eq!(
            kind.set("x", PropValue::Str("a".into())),
            Err(SetError::WrongType)
        );
        assert_eq!(
            kind.set("type", PropValue::Str("flying".into())),
            Err(SetError::WrongType)
        );
        assert_eq!(
            NodeKind::Node.set("x", PropValue::Float(1.0)),
            Err(SetError::Unknown)
        );
        kind.set("xy", PropValue::Pair([5.0, 6.0])).unwrap();
        assert_eq!(kind.get("x"), Some(PropValue::Float(5.0)));
        assert_eq!(kind.class(), ClassRegistry::GAME_OBJECT);
        assert!(NodeKind::for_class(ClassId(999)).is_none());
    }
}
