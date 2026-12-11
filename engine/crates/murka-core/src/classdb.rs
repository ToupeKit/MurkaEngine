//! Class registry (`docs/ARCHITECTURE.md` §6.1, `docs/engine-api.md` §18): the engine's node
//! classes, value types and modules as data.
//!
//! It is the single source of truth for property names, types, defaults, ranges and units.
//! The `.mscn` loader and writer use it today; the VM bindings, the compiler's range checks,
//! the editor inspector and generated docs use it later.
//!
//! Units follow `engine-api.md` §1.4: positions in game pixels with the origin at the screen
//! center and y up, angles in degrees with positive = clockwise, `alpha`/`volume`/`gravity`
//! in percent, color channels 0–255 (color alpha 0–100).

use murka_i18n::t;
use std::collections::HashMap;

use crate::value::{Color, DataValue, clamp_finite};
use crate::vfs::ResPath;

/// Index of a class in the registry. The built-in classes have fixed ids (constants on
/// [`ClassRegistry`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClassId(pub u32);

/// What a registry class describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassKind {
    /// A node type of the scene tree (can appear in `.mscn` node blocks).
    Node,
    /// An engine value type (`Texture`, `Color`, ...).
    Value,
    /// An engine module, a singleton native object (`game`, `camera`, ...).
    Module,
}

/// The unit of a numeric property, for the inspector and docs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    None,
    /// Game pixels of the design size (world space: center origin, y up).
    Pixels,
    /// Degrees, positive = clockwise.
    Degrees,
    /// 0–100 (or more where there is no upper bound, like `gravity`).
    Percent,
    /// A multiplier: 1 = normal.
    Factor,
    Seconds,
    /// A color channel, 0–255.
    Channel,
}

/// What kind of file a resource property refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResKind {
    Texture,
    Font,
    Script,
    Scene,
    Audio,
    /// A `.mcol` file of the collision editor (M14.1).
    Collision,
}

impl ResKind {
    /// Accepted file extensions (lowercase).
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            ResKind::Texture => &["png", "jpg", "jpeg"],
            ResKind::Font => &["ttf", "otf"],
            ResKind::Script => &["murka", "mpl"],
            ResKind::Scene => &["mscn"],
            ResKind::Audio => &["wav", "ogg", "mp3"],
            ResKind::Collision => &["mcol"],
        }
    }

    fn what(self) -> String {
        match self {
            ResKind::Texture => t!(CorePropWhatPicture),
            ResKind::Font => t!(CorePropWhatFont),
            ResKind::Script => t!(CorePropWhatScript),
            ResKind::Scene => t!(CorePropWhatScene),
            ResKind::Audio => t!(CorePropWhatSound),
            ResKind::Collision => t!(CorePropWhatCollision),
        }
    }
}

/// The value type of a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropType {
    Bool,
    Int,
    /// Ints convert to floats on load.
    Float,
    String,
    /// `[x, y]` (pairs are lists in the API: `size = 100, 500`).
    Pair,
    Color,
    Resource(ResKind),
    /// One of these strings (`type = "dynamic"`).
    Choice(&'static [&'static str]),
    /// A list of object names (`objects = ["Skin1", "Skin2"]` of a `Scroll`); one text is a
    /// list of one, `nil` an empty list.
    Names,
}

/// A typed property value (what nodes store and the VM bindings will exchange).
#[derive(Clone, Debug, PartialEq)]
pub enum PropValue {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Pair([f64; 2]),
    Color(Color),
    Res(ResPath),
    /// Object names ([`PropType::Names`]).
    Names(Vec<String>),
}

impl PropValue {
    /// The canonical data form, as the `.mscn` writer stores it.
    pub fn to_data(&self) -> DataValue {
        match self {
            PropValue::Nil => DataValue::Nil,
            PropValue::Bool(b) => DataValue::Bool(*b),
            PropValue::Int(i) => DataValue::Int(*i),
            PropValue::Float(f) => DataValue::Float(*f),
            PropValue::Str(s) => DataValue::Str(s.clone()),
            PropValue::Pair([x, y]) => {
                DataValue::List(vec![DataValue::Float(*x), DataValue::Float(*y)])
            }
            PropValue::Color(c) => c.to_data(),
            PropValue::Res(path) => DataValue::Res(path.clone()),
            PropValue::Names(names) => {
                DataValue::List(names.iter().map(|n| DataValue::Str(n.clone())).collect())
            }
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            PropValue::Float(f) => Some(f),
            PropValue::Int(i) => Some(i as f64),
            _ => None,
        }
    }
}

/// An allowed range (inclusive). Running games clamp to it; the code editor reports literals
/// outside it (`engine-api.md` §4.3, compile check in a later part of M5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Range {
    pub const PERCENT: Range = Range {
        min: Some(0.0),
        max: Some(100.0),
    };
    pub const NON_NEGATIVE: Range = Range {
        min: Some(0.0),
        max: None,
    };

    pub fn contains(&self, v: f64) -> bool {
        self.min.is_none_or(|m| v >= m) && self.max.is_none_or(|m| v <= m)
    }

    /// `0 to 100`, `0 or more`, `at most 5` (for messages).
    pub fn describe(&self) -> String {
        let num = |v: f64| {
            if v.fract() == 0.0 && v.abs() < 1e15 {
                format!("{}", v as i64)
            } else {
                format!("{v}")
            }
        };
        match (self.min, self.max) {
            (Some(lo), Some(hi)) => t!(CoreRangeBetween, min = num(lo), max = num(hi)),
            (Some(lo), None) => t!(CoreRangeAtLeast, min = num(lo)),
            (None, Some(hi)) => t!(CoreRangeAtMost, max = num(hi)),
            (None, None) => t!(CoreRangeAny),
        }
    }

    pub fn clamp(&self, v: f64) -> f64 {
        let lo = self.min.unwrap_or(f64::NEG_INFINITY);
        let hi = self.max.unwrap_or(f64::INFINITY);
        clamp_finite(v, lo, hi)
    }
}

/// In unranged float properties non-finite numbers (NaN, infinity) become 0, so no node
/// ever holds one. Ranged properties clamp instead (NaN becomes the minimum).
fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// One property of a class.
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyInfo {
    /// The name as scripts and `.mscn` files write it; parts use dots (`texture.scale`).
    pub name: &'static str,
    pub ty: PropType,
    /// `nil` is allowed (`texture = nil`, `type = nil`).
    pub nullable: bool,
    pub default: PropValue,
    pub range: Option<Range>,
    pub unit: Unit,
    /// Can be changed with `.smooth` (tweens).
    pub smooth: bool,
    /// Stored in `.mscn` files (`x` and `y` are, `xy` and `name` are not).
    pub saved: bool,
    pub read_only: bool,
    pub doc: &'static str,
}

impl PropertyInfo {
    fn new(name: &'static str, ty: PropType, default: PropValue, doc: &'static str) -> Self {
        PropertyInfo {
            name,
            ty,
            nullable: false,
            default,
            range: None,
            unit: Unit::None,
            smooth: false,
            saved: true,
            read_only: false,
            doc,
        }
    }

    fn float(name: &'static str, default: f64, unit: Unit, doc: &'static str) -> Self {
        PropertyInfo {
            unit,
            smooth: true,
            ..PropertyInfo::new(name, PropType::Float, PropValue::Float(default), doc)
        }
    }

    fn range(mut self, range: Range) -> Self {
        self.range = Some(range);
        self
    }

    fn nullable(mut self) -> Self {
        self.nullable = true;
        self
    }

    fn not_saved(mut self) -> Self {
        self.saved = false;
        self
    }

    fn read_only(mut self) -> Self {
        self.read_only = true;
        self.saved = false;
        self
    }

    fn no_smooth(mut self) -> Self {
        self.smooth = false;
        self
    }

    /// Converts a data value to this property's type, then clamps it into the range (games
    /// clamp, they never fail on a range). Errors describe a wrong type.
    pub fn convert(&self, value: &DataValue) -> Result<PropValue, String> {
        let converted = self.convert_unclamped(value)?;
        Ok(self.clamp(converted))
    }

    fn convert_unclamped(&self, value: &DataValue) -> Result<PropValue, String> {
        if *value == DataValue::Nil && self.ty == PropType::Names {
            return Ok(PropValue::Names(Vec::new()));
        }
        if *value == DataValue::Nil {
            return if self.nullable {
                Ok(PropValue::Nil)
            } else {
                Err(t!(CorePropCannotBeNil, name = self.name))
            };
        }
        let wrong = |expected: String| {
            Err(t!(
                CorePropNeeds,
                name = self.name,
                expected = expected,
                found = value.type_name()
            ))
        };
        match self.ty {
            PropType::Bool => match value {
                DataValue::Bool(b) => Ok(PropValue::Bool(*b)),
                _ => wrong(t!(CorePropExpectBool)),
            },
            PropType::Int => match value {
                DataValue::Int(i) => Ok(PropValue::Int(*i)),
                _ => wrong(t!(CorePropExpectInt)),
            },
            PropType::Float => match value.as_f64() {
                Some(f) => Ok(PropValue::Float(f)),
                None => wrong(t!(CorePropExpectNumber)),
            },
            PropType::String => match value {
                DataValue::Str(s) => Ok(PropValue::Str(s.clone())),
                _ => wrong(t!(CorePropExpectText)),
            },
            // `A.xy = 1, 2, 3` packs the values into a list: name what was written, not
            // "a list" (`docs/engine-api.md` §22.4).
            PropType::Pair => match value {
                DataValue::List(items) if items.len() == 2 => {
                    match (items[0].as_f64(), items[1].as_f64()) {
                        (Some(x), Some(y)) => Ok(PropValue::Pair([x, y])),
                        _ => Err(t!(
                            CorePropPairTypes,
                            name = self.name,
                            first = items[0].type_name(),
                            second = items[1].type_name()
                        )),
                    }
                }
                DataValue::List(items) => {
                    Err(t!(CorePropPairCount, name = self.name, count = items.len()))
                }
                _ => Err(t!(
                    CorePropPairOne,
                    name = self.name,
                    found = value.type_name()
                )),
            },
            PropType::Color => Color::from_data(value)
                .map(PropValue::Color)
                .map_err(|e| t!(CorePropNameReason, name = self.name, reason = e)),
            PropType::Resource(kind) => match value {
                DataValue::Res(path) => {
                    let ext = path.extension().map(str::to_ascii_lowercase);
                    if ext
                        .as_deref()
                        .is_some_and(|e| kind.extensions().contains(&e))
                    {
                        Ok(PropValue::Res(path.clone()))
                    } else {
                        Err(t!(
                            CorePropNeedsResource,
                            name = self.name,
                            what = kind.what(),
                            extensions = kind.extensions().join(", "),
                            path = path.to_string()
                        ))
                    }
                }
                _ => wrong(t!(CorePropExpectRes)),
            },
            PropType::Names => match value {
                DataValue::Str(s) => Ok(PropValue::Names(vec![s.clone()])),
                DataValue::List(items) => items
                    .iter()
                    .map(|item| match item {
                        DataValue::Str(s) => Ok(s.clone()),
                        other => Err(t!(
                            CorePropNamesInQuotes,
                            name = self.name,
                            found = other.type_name()
                        )),
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map(PropValue::Names),
                _ => wrong(t!(CorePropExpectNames)),
            },
            PropType::Choice(options) => match value {
                DataValue::Str(s) if options.contains(&s.as_str()) => Ok(PropValue::Str(s.clone())),
                _ => {
                    let list: Vec<String> = options.iter().map(|o| format!("\"{o}\"")).collect();
                    let list = list.join(", ");
                    wrong(if self.nullable {
                        t!(CorePropExpectChoiceNil, list = list)
                    } else {
                        t!(CorePropExpectChoice, list = list)
                    })
                }
            },
        }
    }

    /// Clamps a value of this property's type into its range.
    pub fn clamp(&self, value: PropValue) -> PropValue {
        match (value, self.range) {
            (PropValue::Float(f), Some(r)) => PropValue::Float(r.clamp(f)),
            (PropValue::Int(i), Some(r)) => {
                // The clamped value lies between the original and an `i64` bound or a range
                // limit, so it fits after rounding.
                PropValue::Int(r.clamp(i as f64).round() as i64)
            }
            (PropValue::Pair([x, y]), Some(r)) => PropValue::Pair([r.clamp(x), r.clamp(y)]),
            (PropValue::Float(f), None) => PropValue::Float(finite_or_zero(f)),
            (PropValue::Pair([x, y]), None) => {
                PropValue::Pair([finite_or_zero(x), finite_or_zero(y)])
            }
            (PropValue::Color(c), _) => PropValue::Color(c.clamped()),
            (other, _) => other,
        }
    }
}

/// One class of the registry.
#[derive(Clone, Debug)]
pub struct ClassInfo {
    pub id: ClassId,
    pub name: &'static str,
    pub parent: Option<ClassId>,
    pub kind: ClassKind,
    /// Properties declared by this class (not inherited ones).
    pub properties: Vec<PropertyInfo>,
    /// Inherited properties with another default in this class (a `Scroll` is see-through:
    /// its `color` has alpha 0). See [`ClassRegistry::default_of`].
    pub default_overrides: Vec<(&'static str, PropValue)>,
    /// Some property of this class replaces an inherited one of the same name
    /// ([`ClassRegistry::properties`]).
    pub overrides: bool,
    pub doc: &'static str,
}

/// All engine classes.
#[derive(Clone, Debug)]
pub struct ClassRegistry {
    classes: Vec<ClassInfo>,
    by_name: HashMap<&'static str, ClassId>,
}

/// `type`: the physics body type (`engine-api.md` §10.1).
pub const BODY_TYPES: &[&str] = &["dynamic", "static", "kinematic"];
/// `shape`: the look of an object without a texture.
pub const SHAPES: &[&str] = &["Square", "Circle"];
/// `body.shape` (`engine-api.md` §10.2).
pub const BODY_SHAPES: &[&str] = &["auto", "box", "circle", "texture", "collision"];
/// `direction` of a `Scroll` (`docs/m15.1.md` §6).
pub const SCROLL_DIRECTIONS: &[&str] = &["vertical", "horizontal", "both"];
/// `type` of a `Joystick` (`docs/m15.1.md` §8): it replaces the body type there.
pub const JOYSTICK_TYPES: &[&str] = &["fixed", "dynamic", "following"];

impl ClassRegistry {
    pub const NODE: ClassId = ClassId(0);
    pub const GAME_OBJECT: ClassId = ClassId(1);
    pub const TEXT: ClassId = ClassId(2);
    pub const CAMERA: ClassId = ClassId(3);
    /// Registered after the value types and modules, so the older ids stay as they were.
    pub const SCROLL: ClassId = ClassId(23);
    pub const JOYSTICK: ClassId = ClassId(24);

    /// The built-in classes of `engine-api.md` §18. Properties that later milestones
    /// implement (drawing M6, text M9, physics M10) are registered now, so scenes can store
    /// them and the inspector can show them.
    pub fn builtin() -> ClassRegistry {
        let mut r = ClassRegistry {
            classes: Vec::new(),
            by_name: HashMap::new(),
        };
        use PropType as T;
        use PropValue as V;

        r.add(
            "Node",
            None,
            ClassKind::Node,
            "Scene roots (not visible to users in v1).",
            vec![
                PropertyInfo::new(
                    "name",
                    T::String,
                    V::Str(String::new()),
                    "The object's name; several objects may share one.",
                )
                .not_saved(),
            ],
        );
        r.add("GameObject", Some(Self::NODE), ClassKind::Node, "Every object; every class without 'extends'.", vec![
            PropertyInfo::float("x", 0.0, Unit::Pixels, "Center x; right is positive."),
            PropertyInfo::float("y", 0.0, Unit::Pixels, "Center y; up is positive."),
            PropertyInfo { unit: Unit::Pixels, smooth: true, ..PropertyInfo::new("xy", T::Pair, V::Pair([0.0, 0.0]), "[x, y] of the center.") }.not_saved(),
            PropertyInfo::float("rotation", 0.0, Unit::Degrees, "Degrees, positive = clockwise."),
            PropertyInfo::float("scale", 1.0, Unit::Factor, "Multiplies the size; 1 = normal."),
            PropertyInfo { unit: Unit::Pixels, smooth: true, ..PropertyInfo::new("size", T::Pair, V::Nil, "[width, height]; nil = the texture's size, or 100x100.") }
                .nullable()
                .range(Range::NON_NEGATIVE),
            PropertyInfo::float("alpha", 100.0, Unit::Percent, "0 = invisible, 100 = solid.").range(Range::PERCENT),
            PropertyInfo { smooth: true, ..PropertyInfo::new("color", T::Color, V::Color(Color::WHITE), "Fill color of shapes, tint of textures (white = no tint).") },
            PropertyInfo::new("texture", T::Resource(ResKind::Texture), V::Nil, "The picture.").nullable(),
            PropertyInfo::float("texture.scale", 1.0, Unit::Factor, "Picture size inside the object."),
            PropertyInfo::float("texture.rounding", 0.0, Unit::Pixels, "Rounds only the picture.").range(Range::NON_NEGATIVE),
            PropertyInfo::new("texture.flipX", T::Bool, V::Bool(false), "true mirrors only the picture (flipX mirrors the picture and the collision)."),
            PropertyInfo::float("rounding", 0.0, Unit::Pixels, "Rounds the corners of the shape, texture and body.").range(Range::NON_NEGATIVE),
            PropertyInfo::new("shape", T::Choice(SHAPES), V::Nil, "\"Square\", \"Circle\" or nil (no shape).").nullable(),
            PropertyInfo::new("fixed", T::Bool, V::Bool(false), "Stays on the screen and ignores the camera."),
            PropertyInfo::new("visible", T::Bool, V::Bool(true), "false hides the object and its children: not drawn, no touches; physics and scripts go on."),
            PropertyInfo::new("flipX", T::Bool, V::Bool(false), "true mirrors the picture left to right (not the children; texts ignore it)."),
            PropertyInfo::new("type", T::Choice(BODY_TYPES), V::Nil, "Physics body type; nil = no physics.").nullable(),
            PropertyInfo::float("gravity", 100.0, Unit::Percent, "Percent of the game's gravity; 100 = normal."),
            PropertyInfo::new("collision", T::Resource(ResKind::Collision), V::Nil, "The collision shapes (.mcol file); setting it sets body.shape = \"collision\".").nullable(),
            PropertyInfo::new("collision.flipX", T::Bool, V::Bool(false), "true mirrors only the collision (flipX mirrors the picture and the collision)."),
            PropertyInfo::float("body.rounding", 0.0, Unit::Pixels, "Rounds the corners of the body only.").range(Range::NON_NEGATIVE).no_smooth(),
            PropertyInfo::new("body.shape", T::Choice(BODY_SHAPES), V::Str("auto".to_owned()), "\"auto\": the picture's outline (a rectangle without a picture, a circle for circles) for dynamic and static bodies, none for kinematic; nil = no collision.").nullable(),
            PropertyInfo::new("body.canRotate", T::Bool, V::Bool(true), "false keeps a dynamic object upright."),
            PropertyInfo::new("body.sensor", T::Bool, V::Bool(false), "true: the body touches (collision events, isTouching) but never pushes or is pushed; it still falls."),
            PropertyInfo::float("body.friction", 60.0, Unit::Percent, "How much the body grips what it slides on: 0 = ice, 60 = normal, 100 = very grippy.").range(Range { min: Some(0.0), max: Some(200.0) }).no_smooth(),
            PropertyInfo::float("body.bounce", 0.0, Unit::Percent, "Percent of the speed kept when it bounces: 0 = no bounce, 100 = bounces forever.").range(Range::PERCENT).no_smooth(),
            PropertyInfo::float("groundCheck.distance", 2.0, Unit::Pixels, "How far below the object to look for ground.").range(Range::NON_NEGATIVE).no_smooth(),
            PropertyInfo::float("groundCheck.angle", 45.0, Unit::Degrees, "Steepest ground that still counts.").range(Range { min: Some(0.0), max: Some(90.0) }).no_smooth(),
        ]);
        r.add(
            "Text",
            Some(Self::GAME_OBJECT),
            ClassKind::Node,
            "A text object.",
            vec![
                PropertyInfo::new("text", T::String, V::Str(String::new()), "The shown text."),
                PropertyInfo::new(
                    "font",
                    T::Resource(ResKind::Font),
                    V::Nil,
                    "nil = the default font (Noto Sans).",
                )
                .nullable(),
            ],
        );
        r.add(
            "Camera",
            Some(Self::NODE),
            ClassKind::Node,
            "The scene's camera.",
            vec![
                PropertyInfo::float("x", 0.0, Unit::Pixels, "Camera center x."),
                PropertyInfo::float("y", 0.0, Unit::Pixels, "Camera center y."),
                PropertyInfo::float("zoom", 1.0, Unit::Factor, "2 = everything twice as big.")
                    .range(Range {
                        min: Some(0.01),
                        max: None,
                    }),
                PropertyInfo {
                    unit: Unit::Pixels,
                    smooth: true,
                    ..PropertyInfo::new(
                        "offset",
                        T::Pair,
                        V::Pair([0.0, 0.0]),
                        "Shift from the followed object.",
                    )
                },
                PropertyInfo::float(
                    "smooth",
                    0.0,
                    Unit::Seconds,
                    "How softly it follows; 0 = instantly.",
                )
                .range(Range::NON_NEGATIVE)
                .no_smooth(),
                PropertyInfo::new(
                    "limit.left",
                    T::Float,
                    V::Nil,
                    "Nothing left of this line is shown; nil = no limit.",
                )
                .nullable(),
                PropertyInfo::new("limit.right", T::Float, V::Nil, "nil = no limit.").nullable(),
                PropertyInfo::new("limit.top", T::Float, V::Nil, "nil = no limit.").nullable(),
                PropertyInfo::new("limit.bottom", T::Float, V::Nil, "nil = no limit.").nullable(),
            ],
        );

        for name in ["Texture", "Font", "Sound", "Animation"] {
            r.add(
                name,
                None,
                ClassKind::Value,
                "Engine value type.",
                Vec::new(),
            );
        }
        r.add(
            "Color",
            None,
            ClassKind::Value,
            "RGBA color.",
            vec![
                PropertyInfo::float("r", 255.0, Unit::Channel, "Red, 0-255.").range(Range {
                    min: Some(0.0),
                    max: Some(255.0),
                }),
                PropertyInfo::float("g", 255.0, Unit::Channel, "Green, 0-255.").range(Range {
                    min: Some(0.0),
                    max: Some(255.0),
                }),
                PropertyInfo::float("b", 255.0, Unit::Channel, "Blue, 0-255.").range(Range {
                    min: Some(0.0),
                    max: Some(255.0),
                }),
                PropertyInfo::float("a", 100.0, Unit::Percent, "Alpha, 0-100.")
                    .range(Range::PERCENT),
            ],
        );

        r.add("game", None, ClassKind::Module, "The running game.", vec![
            PropertyInfo::float("gravity", 100.0, Unit::Percent, "World gravity in percent; 100 = normal (980 px/s² down)."),
            PropertyInfo::new("paused", T::Bool, V::Bool(false), "Stops physics, update, animations, smooth changes, wait and sounds; touch still works."),
            PropertyInfo::float("timeScale", 1.0, Unit::Factor, "Slow motion (0.5) or fast (2).").range(Range::NON_NEGATIVE),
            PropertyInfo::new("fpsLimit", T::Int, V::Int(60), "Maximum frames per second; 0 = no limit.").range(Range::NON_NEGATIVE),
            PropertyInfo::new("multitouch", T::Bool, V::Bool(true), "false: the game sees only one finger."),
        ]);
        r.add(
            "screen",
            None,
            ClassKind::Module,
            "The visible game area.",
            vec![
                PropertyInfo {
                    unit: Unit::Pixels,
                    ..PropertyInfo::new(
                        "width",
                        T::Float,
                        V::Float(720.0),
                        "Visible width in game pixels.",
                    )
                }
                .read_only(),
                PropertyInfo {
                    unit: Unit::Pixels,
                    ..PropertyInfo::new(
                        "height",
                        T::Float,
                        V::Float(1280.0),
                        "Visible height in game pixels.",
                    )
                }
                .read_only(),
                PropertyInfo::new(
                    "orientation",
                    T::Choice(&["portrait", "landscape"]),
                    V::Str("portrait".to_owned()),
                    "The current orientation: set in the project settings, or the phone's for Auto.",
                )
                .read_only(),
                PropertyInfo::new("dpi", T::Float, V::Float(160.0), "Physical dots per inch.")
                    .read_only(),
            ],
        );
        let text =
            |name, doc| PropertyInfo::new(name, T::String, V::Str(String::new()), doc).read_only();
        r.add(
            "device",
            None,
            ClassKind::Module,
            "The phone or computer the game runs on.",
            vec![
                text("model", "Model name, e.g. \"Pixel 7\"."),
                text("manufacturer", "Manufacturer, e.g. \"Google\"."),
                text("os", "\"Android\" or \"Linux\"."),
                text("osVersion", "Version of the operating system, e.g. \"14\"."),
            ],
        );
        r.add(
            "hardware",
            None,
            ClassKind::Module,
            "The device's processor, graphics and memory.",
            vec![
                text(
                    "cpu",
                    "Processor (system on chip) name; on older Android versions often a code name.",
                ),
                text("gpu", "Graphics processor (OpenGL GL_RENDERER)."),
                PropertyInfo::new("ram", T::Int, V::Int(0), "Total memory in MB.").read_only(),
            ],
        );
        for name in [
            "create", "destroy", "find", "load", "save", "scene", "camera", "draw", "audio",
            "touch",
        ] {
            r.add(name, None, ClassKind::Module, "Engine module.", Vec::new());
        }
        r.add(
            "Scroll",
            Some(Self::GAME_OBJECT),
            ClassKind::Node,
            "A scrolling area: its objects move inside it and are cut off at its edges.",
            vec![
                PropertyInfo::new(
                    "objects",
                    T::Names,
                    V::Names(Vec::new()),
                    "Names of the objects inside; later objects with these names join too.",
                ),
                PropertyInfo::float(
                    "deadzone",
                    10.0,
                    Unit::Pixels,
                    "How far a finger moves before it scrolls instead of pressing.",
                )
                .range(Range::NON_NEGATIVE)
                .no_smooth(),
                PropertyInfo::new(
                    "direction",
                    T::Choice(SCROLL_DIRECTIONS),
                    V::Str("vertical".to_owned()),
                    "\"vertical\", \"horizontal\" or \"both\".",
                ),
                PropertyInfo::new(
                    "momentum",
                    T::Bool,
                    V::Bool(true),
                    "true: a quick swipe keeps it moving for a while (fling).",
                ),
                PropertyInfo::float(
                    "scroll.x",
                    0.0,
                    Unit::Pixels,
                    "Pixels scrolled to the right from the start.",
                )
                .range(Range::NON_NEGATIVE),
                PropertyInfo::float(
                    "scroll.y",
                    0.0,
                    Unit::Pixels,
                    "Pixels scrolled down from the start.",
                )
                .range(Range::NON_NEGATIVE),
                PropertyInfo {
                    unit: Unit::Pixels,
                    ..PropertyInfo::new(
                        "scroll.maxX",
                        T::Float,
                        V::Float(0.0),
                        "How far it can scroll to the right.",
                    )
                }
                .read_only(),
                PropertyInfo {
                    unit: Unit::Pixels,
                    ..PropertyInfo::new(
                        "scroll.maxY",
                        T::Float,
                        V::Float(0.0),
                        "How far it can scroll down.",
                    )
                }
                .read_only(),
            ],
        );
        debug_assert_eq!(r.id("Scroll"), Some(Self::SCROLL));
        r.set_default(
            Self::SCROLL,
            "color",
            V::Color(Color {
                a: 0.0,
                ..Color::WHITE
            }),
        );
        let read_float = |name, doc| {
            PropertyInfo {
                unit: Unit::Pixels,
                ..PropertyInfo::new(name, T::Float, V::Float(0.0), doc)
            }
            .read_only()
        };
        r.add(
            "Joystick",
            Some(Self::GAME_OBJECT),
            ClassKind::Node,
            "An on-screen joystick: its rectangle is where a finger can start it.",
            vec![
                // Replaces the body type: a joystick never has a physics body.
                PropertyInfo::new(
                    "type",
                    T::Choice(JOYSTICK_TYPES),
                    V::Str("fixed".to_owned()),
                    "\"fixed\" (always shown at the center), \"dynamic\" (appears where the \
                     finger lands) or \"following\" (dynamic, and follows a finger that goes \
                     further).",
                ),
                PropertyInfo::float(
                    "radius",
                    crate::joystick::DEFAULT_RADIUS,
                    Unit::Pixels,
                    "How far the knob moves from the center (the base circle's radius).",
                )
                .range(Range::NON_NEGATIVE),
                PropertyInfo::float(
                    "deadzone",
                    crate::joystick::DEFAULT_DEADZONE,
                    Unit::Pixels,
                    "How far the finger moves from the center before the joystick counts.",
                )
                .range(Range::NON_NEGATIVE)
                .no_smooth(),
                PropertyInfo::new(
                    "knob.color",
                    T::Color,
                    V::Color(Color {
                        a: crate::joystick::KNOB_ALPHA,
                        ..Color::WHITE
                    }),
                    "Fill color of the knob, tint of its picture.",
                ),
                PropertyInfo::new(
                    "knob.texture",
                    T::Resource(ResKind::Texture),
                    V::Nil,
                    "The knob's picture.",
                )
                .nullable(),
                PropertyInfo {
                    unit: Unit::Pixels,
                    ..PropertyInfo::new(
                        "knob.size",
                        T::Float,
                        V::Nil,
                        "The knob's diameter; nil = the radius (half the base).",
                    )
                }
                .nullable()
                .range(Range::NON_NEGATIVE),
                PropertyInfo::new(
                    "strength",
                    T::Int,
                    V::Int(0),
                    "How far it is pushed: 0 (inside the deadzone) to 100 (at the edge).",
                )
                .read_only(),
                read_float("direction.x", "-1 (left) to 1 (right), times the strength."),
                read_float("direction.y", "-1 (down) to 1 (up), times the strength."),
                PropertyInfo {
                    unit: Unit::Degrees,
                    ..PropertyInfo::new(
                        "angle",
                        T::Float,
                        V::Nil,
                        "Degrees clockwise, 0 = up, 90 = right; nil inside the deadzone.",
                    )
                }
                .nullable()
                .read_only(),
                PropertyInfo::new(
                    "active",
                    T::Bool,
                    V::Bool(false),
                    "true while a finger holds it.",
                )
                .read_only(),
            ],
        );
        debug_assert_eq!(r.id("Joystick"), Some(Self::JOYSTICK));
        r.set_default(
            Self::JOYSTICK,
            "color",
            V::Color(Color {
                a: crate::joystick::BASE_ALPHA,
                ..Color::WHITE
            }),
        );
        r
    }

    fn set_default(&mut self, class: ClassId, name: &'static str, value: PropValue) {
        self.classes[class.0 as usize]
            .default_overrides
            .push((name, value));
    }

    /// The default of property `prop` in `class`: the nearest override of the class or its
    /// parents, else the property's own default.
    pub fn default_of<'a>(&'a self, class: ClassId, prop: &'a PropertyInfo) -> &'a PropValue {
        let mut current = Some(class);
        while let Some(c) = current {
            let info = self.class(c);
            if let Some((_, v)) = info.default_overrides.iter().find(|(n, _)| *n == prop.name) {
                return v;
            }
            current = info.parent;
        }
        &prop.default
    }

    fn add(
        &mut self,
        name: &'static str,
        parent: Option<ClassId>,
        kind: ClassKind,
        doc: &'static str,
        properties: Vec<PropertyInfo>,
    ) {
        // The built-in table has a few dozen entries.
        let id = ClassId(self.classes.len() as u32);
        let overrides = parent.is_some_and(|p| {
            let inherited = self.properties(p);
            properties
                .iter()
                .any(|own| inherited.iter().any(|q| q.name == own.name))
        });
        self.by_name.insert(name, id);
        self.classes.push(ClassInfo {
            id,
            name,
            parent,
            kind,
            properties,
            default_overrides: Vec::new(),
            overrides,
            doc,
        });
    }

    pub fn id(&self, name: &str) -> Option<ClassId> {
        self.by_name.get(name).copied()
    }

    /// # Panics
    /// If `id` does not come from this registry (a program bug).
    pub fn class(&self, id: ClassId) -> &ClassInfo {
        &self.classes[id.0 as usize]
    }

    pub fn classes(&self) -> &[ClassInfo] {
        &self.classes
    }

    /// Is `class` the same as `base` or derived from it?
    pub fn is_subclass(&self, class: ClassId, base: ClassId) -> bool {
        let mut current = Some(class);
        while let Some(c) = current {
            if c == base {
                return true;
            }
            current = self.class(c).parent;
        }
        false
    }

    /// All properties of a class in registry order: base class properties first. This is
    /// also the order in which `.mscn` files list them (`docs/mscn.md` §5, rule 4).
    pub fn properties(&self, class: ClassId) -> Vec<&PropertyInfo> {
        let mut chain = Vec::new();
        let mut current = Some(class);
        while let Some(c) = current {
            chain.push(c);
            current = self.class(c).parent;
        }
        let mut out: Vec<&PropertyInfo> = chain
            .iter()
            .rev()
            .flat_map(|&c| self.class(c).properties.iter())
            .collect();
        if chain.iter().any(|&c| self.class(c).overrides) {
            // A class that declares an inherited name again replaces it in place
            // (`Joystick.type`), so the order of the base class stays.
            let mut merged: Vec<&PropertyInfo> = Vec::with_capacity(out.len());
            for p in out {
                match merged.iter_mut().find(|q| q.name == p.name) {
                    Some(slot) => *slot = p,
                    None => merged.push(p),
                }
            }
            out = merged;
        }
        out
    }

    /// A property by name (own or inherited) and its position in [`Self::properties`].
    pub fn property(&self, class: ClassId, name: &str) -> Option<(usize, &PropertyInfo)> {
        self.properties(class)
            .into_iter()
            .enumerate()
            .find(|(_, p)| p.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_ids_and_hierarchy() {
        let r = ClassRegistry::builtin();
        assert_eq!(r.id("Node"), Some(ClassRegistry::NODE));
        assert_eq!(r.id("GameObject"), Some(ClassRegistry::GAME_OBJECT));
        assert_eq!(r.id("Text"), Some(ClassRegistry::TEXT));
        assert_eq!(r.id("Camera"), Some(ClassRegistry::CAMERA));
        assert!(r.is_subclass(ClassRegistry::TEXT, ClassRegistry::GAME_OBJECT));
        assert!(r.is_subclass(ClassRegistry::TEXT, ClassRegistry::NODE));
        assert!(!r.is_subclass(ClassRegistry::CAMERA, ClassRegistry::GAME_OBJECT));
        for name in [
            "Texture",
            "Font",
            "Color",
            "Sound",
            "Animation",
            "game",
            "camera",
            "touch",
        ] {
            assert!(r.id(name).is_some(), "{name}");
        }
        assert_eq!(r.class(r.id("game").unwrap()).kind, ClassKind::Module);
    }

    #[test]
    fn properties_base_first_and_unique() {
        let r = ClassRegistry::builtin();
        let names: Vec<&str> = r
            .properties(ClassRegistry::TEXT)
            .iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names[0], "name");
        assert_eq!(names[1], "x");
        assert_eq!(*names.last().unwrap(), "font");
        for class in r.classes() {
            let props = r.properties(class.id);
            for (i, p) in props.iter().enumerate() {
                assert!(
                    props[..i].iter().all(|q| q.name != p.name),
                    "{} repeats {}",
                    class.name,
                    p.name
                );
                assert!(
                    p.nullable || p.default != PropValue::Nil,
                    "{}.{} default",
                    class.name,
                    p.name
                );
                if let (Some(r), Some(v)) = (p.range, p.default.as_f64()) {
                    assert!(
                        r.contains(v),
                        "{}.{} default outside its range",
                        class.name,
                        p.name
                    );
                }
            }
        }
        let (index, alpha) = r.property(ClassRegistry::TEXT, "alpha").unwrap();
        assert_eq!(alpha.unit, Unit::Percent);
        assert_eq!(names[index], "alpha");
    }

    #[test]
    fn a_joystick_replaces_the_inherited_type_in_place() {
        let r = ClassRegistry::builtin();
        let base: Vec<&str> = r
            .properties(ClassRegistry::GAME_OBJECT)
            .iter()
            .map(|p| p.name)
            .collect();
        let joy = r.properties(ClassRegistry::JOYSTICK);
        // Same position as in GameObject, the joystick's values.
        assert_eq!(
            joy[..base.len()].iter().map(|p| p.name).collect::<Vec<_>>(),
            base
        );
        let (index, ty) = r.property(ClassRegistry::JOYSTICK, "type").unwrap();
        assert_eq!(base[index], "type");
        assert_eq!(ty.ty, PropType::Choice(JOYSTICK_TYPES));
        assert!(ty.convert(&DataValue::Str("following".into())).is_ok());
        assert!(ty.convert(&DataValue::Str("static".into())).is_err());
        assert!(r.class(ClassRegistry::JOYSTICK).overrides);
        assert!(!r.class(ClassRegistry::SCROLL).overrides);
        // GameObject itself keeps the body types.
        let (_, body) = r.property(ClassRegistry::GAME_OBJECT, "type").unwrap();
        assert_eq!(body.ty, PropType::Choice(BODY_TYPES));
    }

    #[test]
    fn convert_and_clamp() {
        let r = ClassRegistry::builtin();
        let prop = |n: &str| r.property(ClassRegistry::TEXT, n).unwrap().1.clone();
        assert_eq!(
            prop("x").convert(&DataValue::Int(3)),
            Ok(PropValue::Float(3.0))
        );
        assert_eq!(
            prop("alpha").convert(&DataValue::Int(150)),
            Ok(PropValue::Float(100.0))
        );
        assert_eq!(
            prop("alpha").convert(&DataValue::Float(-5.0)),
            Ok(PropValue::Float(0.0))
        );
        assert_eq!(
            prop("gravity").convert(&DataValue::Int(300)),
            Ok(PropValue::Float(300.0))
        );
        assert!(
            prop("x")
                .convert(&DataValue::Str("a".into()))
                .unwrap_err()
                .contains("needs a number")
        );
        assert!(
            prop("x")
                .convert(&DataValue::Nil)
                .unwrap_err()
                .contains("cannot be nil")
        );
        assert_eq!(prop("type").convert(&DataValue::Nil), Ok(PropValue::Nil));
        assert!(
            prop("type")
                .convert(&DataValue::Str("Dynamic".into()))
                .is_err()
        );
        assert_eq!(
            prop("size").convert(&DataValue::List(vec![
                DataValue::Int(100),
                DataValue::Float(-1.0)
            ])),
            Ok(PropValue::Pair([100.0, 0.0]))
        );
        let png = DataValue::Res(ResPath::new("a.PNG").unwrap());
        assert!(prop("texture").convert(&png).is_ok());
        let wav = DataValue::Res(ResPath::new("a.wav").unwrap());
        assert!(
            prop("texture")
                .convert(&wav)
                .unwrap_err()
                .contains("a picture")
        );
        assert_eq!(
            prop("color").convert(&DataValue::Str("#ff0000".into())),
            Ok(PropValue::Color(Color::rgb(255.0, 0.0, 0.0)))
        );
        let game = r.id("game").unwrap();
        let fps = r.property(game, "fpsLimit").unwrap().1;
        assert_eq!(fps.convert(&DataValue::Int(-30)), Ok(PropValue::Int(0)));
        assert!(fps.convert(&DataValue::Float(1.5)).is_err());
    }
}
