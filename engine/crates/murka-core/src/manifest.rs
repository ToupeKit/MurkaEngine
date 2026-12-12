//! The project manifest `project.mproj` (`docs/mscn.md` §8.1, `docs/engine-api.md` §15.1).
//!
//! Keys are camelCase like the rest of the API (decision E5). A scene is a name plus an
//! optional `.mscn` file and an optional scene script:
//!
//! ```text
//! mproj 1
//!
//! name = "Cat Runner"
//! mainScene = "Main"
//! scenes = {Main: {script: res("main.murka")}, Level1: {file: res("level1.mscn")}}
//! ```

use murka_i18n::t;
use murka_lang::{Diagnostic, SourceId};

use crate::format::{PropertyDesc, parse_flat, write_flat};
use crate::value::{Color, DataValue};
use crate::vfs::ResPath;

/// The manifest format version this engine writes and the newest it reads.
pub const MPROJ_VERSION: u32 = 1;
/// Where the manifest lives in a project.
pub const MANIFEST_FILE: &str = "project.mproj";

/// The `physics.pixelsPerMeter` range the physics accepts (murka-physics clamps to the same
/// bounds: Box2D is tuned for objects of 0.1–10 m).
pub const MIN_PIXELS_PER_METER: f64 = 0.1;
pub const MAX_PIXELS_PER_METER: f64 = 1.0e5;

/// `display.orientation`. `Auto` games rotate with the phone and their design size turns
/// with it (`docs/m15.1.md` §7): see [`DisplaySettings::design_size`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
    Auto,
}

impl Orientation {
    pub fn as_str(self) -> &'static str {
        match self {
            Orientation::Portrait => "portrait",
            Orientation::Landscape => "landscape",
            Orientation::Auto => "auto",
        }
    }

    /// The design size a new project gets (decision D16); auto projects store portrait
    /// numbers.
    pub fn default_size(self) -> (u32, u32) {
        match self {
            Orientation::Portrait | Orientation::Auto => (720, 1280),
            Orientation::Landscape => (1280, 720),
        }
    }
}

/// How the design size is fitted to the screen (`docs/ARCHITECTURE.md` §7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stretch {
    /// Letterbox.
    Keep,
    /// Keep the aspect and show more world on the longer axis.
    Expand,
    Stretch,
}

impl Stretch {
    pub fn as_str(self) -> &'static str {
        match self {
            Stretch::Keep => "keep",
            Stretch::Expand => "expand",
            Stretch::Stretch => "stretch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptExtension {
    Murka,
    Mpl,
}

impl ScriptExtension {
    /// With the dot, as the manifest stores it.
    pub fn as_str(self) -> &'static str {
        match self {
            ScriptExtension::Murka => ".murka",
            ScriptExtension::Mpl => ".mpl",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFilter {
    Linear,
    Nearest,
}

impl TextureFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            TextureFilter::Linear => "linear",
            TextureFilter::Nearest => "nearest",
        }
    }
}

/// One scene of the project.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneEntry {
    /// What `scene.switch("Name")` uses.
    pub name: String,
    /// Objects placed in the editor.
    pub file: Option<ResPath>,
    /// The scene script, run fresh every time the scene starts.
    pub script: Option<ResPath>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DisplaySettings {
    /// Design size in game pixels.
    pub width: u32,
    pub height: u32,
    pub stretch: Stretch,
    pub orientation: Orientation,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhysicsSettings {
    /// Fixed steps per second (`physicsUpdate`, `hold`, Box2D).
    pub tick_rate: u32,
    pub pixels_per_meter: f64,
}

/// Start values of the `game` module (`engine-api.md` §6.11).
#[derive(Clone, Debug, PartialEq)]
pub struct GameDefaults {
    /// Percent; 100 = normal.
    pub gravity: f64,
    pub time_scale: f64,
    /// 0 = no limit.
    pub fps_limit: u32,
    pub multitouch: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RenderingSettings {
    pub default_filter: TextureFilter,
    pub clear_color: Color,
}

/// A parsed `project.mproj`.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub name: String,
    /// Android package name of the exported APK (validated by the editor before export).
    pub package: String,
    pub version: String,
    pub version_code: i64,
    pub engine_version: String,
    pub main_scene: String,
    /// In manifest order; names are unique.
    pub scenes: Vec<SceneEntry>,
    /// Extension of newly created scripts (both are always accepted).
    pub script_extension: ScriptExtension,
    pub icon: Option<ResPath>,
    pub display: DisplaySettings,
    pub physics: PhysicsSettings,
    pub game: GameDefaults,
    pub rendering: RenderingSettings,
    /// Glob patterns of files that export leaves out.
    pub export_exclude: Vec<String>,
    /// Keys this engine does not know, kept so that saving never loses them.
    pub extra: Vec<(String, DataValue)>,
    /// Unknown keys inside known maps (`display`, `physics`, `game`, `rendering`) as
    /// `(map, key, value)`, kept for the same reason.
    pub extra_in_maps: Vec<(String, String, DataValue)>,
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        PhysicsSettings {
            tick_rate: 60,
            pixels_per_meter: 100.0,
        }
    }
}

impl Default for GameDefaults {
    fn default() -> Self {
        GameDefaults {
            gravity: 100.0,
            time_scale: 1.0,
            fps_limit: 60,
            multitouch: true,
        }
    }
}

impl Default for RenderingSettings {
    fn default() -> Self {
        RenderingSettings {
            default_filter: TextureFilter::Linear,
            clear_color: Color::rgb(29.0, 29.0, 38.0),
        }
    }
}

impl DisplaySettings {
    pub fn for_orientation(orientation: Orientation) -> Self {
        let (width, height) = orientation.default_size();
        DisplaySettings {
            width,
            height,
            stretch: Stretch::Expand,
            orientation,
        }
    }

    /// The orientation the game is shown in on a `surface` (real pixels): the manifest's
    /// for portrait and landscape games (the platform locks the screen to it), and for auto
    /// games landscape when the surface is wider than tall, else portrait. Never `Auto`
    /// (`screen.orientation`).
    pub fn current_orientation(&self, surface: [u32; 2]) -> Orientation {
        match self.orientation {
            Orientation::Auto if surface[0] > surface[1] => Orientation::Landscape,
            Orientation::Auto => Orientation::Portrait,
            fixed => fixed,
        }
    }

    /// The design size in effect on a `surface`: the manifest's `width` × `height`, but for
    /// auto games turned with the phone (answer 89a): the shorter side across in portrait,
    /// the longer side across in landscape (720×1280 ↔ 1280×720), so objects keep their
    /// pixel size.
    pub fn design_size(&self, surface: [u32; 2]) -> [u32; 2] {
        let (w, h) = (self.width, self.height);
        if self.orientation != Orientation::Auto {
            return [w, h];
        }
        match self.current_orientation(surface) {
            Orientation::Landscape => [w.max(h), w.min(h)],
            _ => [w.min(h), w.max(h)],
        }
    }
}

/// Collects manifest problems; each one points at the line of its top-level key.
struct Reader {
    source: SourceId,
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
    /// Unknown keys inside known maps, `(map, key, value)`.
    in_maps: Vec<(String, String, DataValue)>,
}

impl Reader {
    fn error(&mut self, at: &PropertyDesc, message: String) {
        self.errors
            .push(Diagnostic::error(self.source, at.pos.0, message));
    }

    fn warn(&mut self, at: &PropertyDesc, message: String) {
        self.warnings
            .push(Diagnostic::warning(self.source, at.pos.0, message));
    }

    fn string(&mut self, at: &PropertyDesc, path: &str, v: &DataValue) -> Option<String> {
        match v {
            DataValue::Str(s) => Some(s.clone()),
            other => {
                self.error(
                    at,
                    t!(CoreMprojNeedsText, path = path, found = other.type_name()),
                );
                None
            }
        }
    }

    fn int(
        &mut self,
        at: &PropertyDesc,
        path: &str,
        v: &DataValue,
        min: i64,
        max: i64,
    ) -> Option<i64> {
        match v {
            DataValue::Int(i) if (min..=max).contains(i) => Some(*i),
            DataValue::Int(i) => {
                self.error(
                    at,
                    t!(
                        CoreMprojIntRange,
                        path = path,
                        min = min,
                        max = max,
                        found = i
                    ),
                );
                None
            }
            other => {
                self.error(
                    at,
                    t!(CoreMprojNeedsInt, path = path, found = other.type_name()),
                );
                None
            }
        }
    }

    fn float(&mut self, at: &PropertyDesc, path: &str, v: &DataValue, min: f64) -> Option<f64> {
        match v.as_f64() {
            Some(f) if f >= min => Some(f),
            Some(f) => {
                self.error(at, t!(CoreMprojFloatMin, path = path, min = min, found = f));
                None
            }
            None => {
                self.error(
                    at,
                    t!(CoreMprojNeedsNumber, path = path, found = v.type_name()),
                );
                None
            }
        }
    }

    fn boolean(&mut self, at: &PropertyDesc, path: &str, v: &DataValue) -> Option<bool> {
        match v {
            DataValue::Bool(b) => Some(*b),
            other => {
                self.error(
                    at,
                    t!(CoreMprojNeedsBool, path = path, found = other.type_name()),
                );
                None
            }
        }
    }

    fn res(&mut self, at: &PropertyDesc, path: &str, v: &DataValue) -> Option<ResPath> {
        match v {
            DataValue::Res(p) => Some(p.clone()),
            other => {
                self.error(
                    at,
                    t!(CoreMprojNeedsRes, path = path, found = other.type_name()),
                );
                None
            }
        }
    }

    fn choice<T: Copy>(
        &mut self,
        at: &PropertyDesc,
        path: &str,
        v: &DataValue,
        options: &[(&str, T)],
    ) -> Option<T> {
        if let DataValue::Str(s) = v {
            if let Some((_, t)) = options.iter().find(|(name, _)| name == s) {
                return Some(*t);
            }
        }
        let names: Vec<String> = options.iter().map(|(n, _)| format!("\"{n}\"")).collect();
        self.error(
            at,
            t!(
                CoreMprojNeedsChoice,
                path = path,
                options = names.join(", "),
                found = crate::format::syntax::inline(v)
            ),
        );
        None
    }

    /// The entries of a map setting; unknown keys are warnings.
    fn map<'v>(
        &mut self,
        at: &PropertyDesc,
        v: &'v DataValue,
        known: &[&str],
    ) -> Vec<(&'v str, &'v DataValue)> {
        let DataValue::Map(entries) = v else {
            self.error(
                at,
                t!(CoreMprojNeedsMap, name = at.name, found = v.type_name()),
            );
            return Vec::new();
        };
        let mut out = Vec::new();
        for (key, value) in entries {
            if known.contains(&key.as_str()) {
                out.push((key.as_str(), value));
            } else {
                if matches!(
                    at.name.as_str(),
                    "display" | "physics" | "game" | "rendering"
                ) {
                    self.in_maps
                        .push((at.name.clone(), key.clone(), value.clone()));
                }
                self.warn(
                    at,
                    t!(
                        CoreMprojUnknownKey,
                        key = key,
                        name = at.name,
                        known = known.join(", ")
                    ),
                );
            }
        }
        out
    }
}

impl Manifest {
    /// The manifest the new-project dialog writes: one scene `Main` with the script
    /// `main.murka` (or `main.mpl`), design size from the orientation.
    pub fn new_project(
        name: &str,
        package: &str,
        extension: ScriptExtension,
        orientation: Orientation,
    ) -> Manifest {
        let script = ResPath::new(&format!("main{}", extension.as_str())).ok();
        Manifest {
            name: name.to_owned(),
            package: package.to_owned(),
            version: "1.0.0".to_owned(),
            version_code: 1,
            engine_version: crate::VERSION.to_owned(),
            main_scene: "Main".to_owned(),
            scenes: vec![SceneEntry {
                name: "Main".to_owned(),
                file: None,
                script,
            }],
            script_extension: extension,
            icon: None,
            display: DisplaySettings::for_orientation(orientation),
            physics: PhysicsSettings::default(),
            game: GameDefaults::default(),
            rendering: RenderingSettings::default(),
            export_exclude: Vec::new(),
            extra: Vec::new(),
            extra_in_maps: Vec::new(),
        }
    }

    pub fn scene(&self, name: &str) -> Option<&SceneEntry> {
        self.scenes.iter().find(|s| s.name == name)
    }

    /// Parses a manifest. On success also returns warnings (unknown keys).
    pub fn parse(
        source: SourceId,
        text: &str,
    ) -> Result<(Manifest, Vec<Diagnostic>), Vec<Diagnostic>> {
        let doc = parse_flat(source, text, "mproj", MPROJ_VERSION)?;
        let mut r = Reader {
            source,
            errors: Vec::new(),
            warnings: Vec::new(),
            in_maps: Vec::new(),
        };
        let mut m = Manifest::new_project("", "", ScriptExtension::Murka, Orientation::Portrait);
        m.scenes.clear();
        m.main_scene.clear();
        m.version_code = 1;
        m.engine_version.clear();
        let mut seen_name = false;
        let mut seen_main = None;
        let mut seen_scenes = false;
        let mut display_orientation = None;
        let mut display_size = (None, None);
        for e in &doc.entries {
            let v = &e.value;
            match e.name.as_str() {
                "name" => {
                    seen_name = true;
                    if let Some(s) = r.string(e, "name", v) {
                        m.name = s;
                    }
                }
                "package" => m.package = r.string(e, "package", v).unwrap_or_default(),
                "version" => m.version = r.string(e, "version", v).unwrap_or_default(),
                "versionCode" => {
                    m.version_code = r.int(e, "versionCode", v, 1, 2_100_000_000).unwrap_or(1)
                }
                "engineVersion" => {
                    m.engine_version = r.string(e, "engineVersion", v).unwrap_or_default()
                }
                "mainScene" => {
                    seen_main = Some(e);
                    m.main_scene = r.string(e, "mainScene", v).unwrap_or_default();
                }
                "scenes" => {
                    seen_scenes = true;
                    let DataValue::Map(scenes) = v else {
                        r.error(e, t!(CoreMprojScenesNeedsMap, found = v.type_name()));
                        continue;
                    };
                    for (scene_name, desc) in scenes {
                        if scene_name.is_empty() {
                            r.error(e, t!(CoreMprojEmptySceneName));
                            continue;
                        }
                        let mut entry = SceneEntry {
                            name: scene_name.clone(),
                            file: None,
                            script: None,
                        };
                        let path = format!("scenes.{scene_name}");
                        for (key, value) in r.map(e, desc, &["file", "script"]) {
                            let what = format!("{path}.{key}");
                            let res = match value {
                                DataValue::Nil => None,
                                other => r.res(e, &what, other),
                            };
                            let ext_ok = |p: &ResPath, exts: &[&str]| {
                                p.extension().is_some_and(|x| exts.contains(&x))
                            };
                            match (key, res) {
                                ("file", Some(p)) if !ext_ok(&p, &["mscn"]) => {
                                    r.error(
                                        e,
                                        t!(CoreMprojSceneFileExt, what = what, path = p.as_str()),
                                    );
                                }
                                ("script", Some(p)) if !ext_ok(&p, &["murka", "mpl"]) => {
                                    r.error(
                                        e,
                                        t!(CoreMprojSceneScriptExt, what = what, path = p.as_str()),
                                    );
                                }
                                ("file", res) => entry.file = res,
                                (_, res) => entry.script = res,
                            }
                        }
                        m.scenes.push(entry);
                    }
                }
                "scriptExtension" => {
                    if let Some(x) = r.choice(
                        e,
                        "scriptExtension",
                        v,
                        &[
                            (".murka", ScriptExtension::Murka),
                            (".mpl", ScriptExtension::Mpl),
                        ],
                    ) {
                        m.script_extension = x;
                    }
                }
                "icon" => m.icon = r.res(e, "icon", v),
                "display" => {
                    for (key, value) in r.map(e, v, &["width", "height", "stretch", "orientation"])
                    {
                        let what = format!("display.{key}");
                        match key {
                            "width" => display_size.0 = r.int(e, &what, value, 1, 16384),
                            "height" => display_size.1 = r.int(e, &what, value, 1, 16384),
                            "stretch" => {
                                if let Some(s) = r.choice(
                                    e,
                                    &what,
                                    value,
                                    &[
                                        ("keep", Stretch::Keep),
                                        ("expand", Stretch::Expand),
                                        ("stretch", Stretch::Stretch),
                                    ],
                                ) {
                                    m.display.stretch = s;
                                }
                            }
                            _ => {
                                display_orientation = r.choice(
                                    e,
                                    &what,
                                    value,
                                    &[
                                        ("portrait", Orientation::Portrait),
                                        ("landscape", Orientation::Landscape),
                                        ("auto", Orientation::Auto),
                                    ],
                                );
                            }
                        }
                    }
                }
                "physics" => {
                    for (key, value) in r.map(e, v, &["tickRate", "pixelsPerMeter"]) {
                        let what = format!("physics.{key}");
                        if key == "tickRate" {
                            if let Some(t) = r.int(e, &what, value, 1, 1000) {
                                m.physics.tick_rate = t as u32;
                            }
                        } else if let Some(p) = r.float(e, &what, value, f64::MIN_POSITIVE) {
                            if (MIN_PIXELS_PER_METER..=MAX_PIXELS_PER_METER).contains(&p) {
                                m.physics.pixels_per_meter = p;
                            } else {
                                // The physics would clamp it anyway; say so instead of
                                // silently simulating another scale.
                                r.warn(
                                    e,
                                    t!(
                                        CoreMprojFloatRangeDefault,
                                        path = what,
                                        min = MIN_PIXELS_PER_METER,
                                        max = MAX_PIXELS_PER_METER,
                                        found = p,
                                        default = m.physics.pixels_per_meter
                                    ),
                                );
                            }
                        }
                    }
                }
                "game" => {
                    for (key, value) in
                        r.map(e, v, &["gravity", "timeScale", "fpsLimit", "multitouch"])
                    {
                        let what = format!("game.{key}");
                        match key {
                            "gravity" => {
                                if let Some(g) = r.float(e, &what, value, f64::MIN) {
                                    m.game.gravity = g;
                                }
                            }
                            "timeScale" => {
                                if let Some(t) = r.float(e, &what, value, 0.0) {
                                    m.game.time_scale = t;
                                }
                            }
                            "fpsLimit" => {
                                if let Some(f) = r.int(e, &what, value, 0, 1000) {
                                    m.game.fps_limit = f as u32;
                                }
                            }
                            _ => {
                                if let Some(b) = r.boolean(e, &what, value) {
                                    m.game.multitouch = b;
                                }
                            }
                        }
                    }
                }
                "rendering" => {
                    for (key, value) in r.map(e, v, &["defaultFilter", "clearColor"]) {
                        let what = format!("rendering.{key}");
                        if key == "defaultFilter" {
                            if let Some(f) = r.choice(
                                e,
                                &what,
                                value,
                                &[
                                    ("linear", TextureFilter::Linear),
                                    ("nearest", TextureFilter::Nearest),
                                ],
                            ) {
                                m.rendering.default_filter = f;
                            }
                        } else {
                            match Color::from_data(value) {
                                Ok(c) => m.rendering.clear_color = c,
                                Err(msg) => {
                                    r.error(e, t!(CorePropNameReason, name = what, reason = msg))
                                }
                            }
                        }
                    }
                }
                "exportExclude" => match v {
                    DataValue::List(items) => {
                        for item in items {
                            if let Some(s) = r.string(e, "exportExclude", item) {
                                m.export_exclude.push(s);
                            }
                        }
                    }
                    other => r.error(e, t!(CoreMprojNeedsTextList, found = other.type_name())),
                },
                other => {
                    r.warn(e, t!(CoreMprojUnknownSetting, name = other));
                    m.extra.push((other.to_owned(), v.clone()));
                }
            }
        }
        let orientation = display_orientation.unwrap_or(Orientation::Portrait);
        let (w, h) = orientation.default_size();
        m.display.orientation = orientation;
        m.display.width = display_size.0.map_or(w, |v| v as u32);
        m.display.height = display_size.1.map_or(h, |v| v as u32);

        let file_start = murka_lang::Span::new(1, 1, 1, 2);
        if !seen_name {
            r.errors.push(Diagnostic::error(
                source,
                file_start,
                t!(CoreMprojNeedsName),
            ));
        }
        if !seen_scenes || m.scenes.is_empty() {
            r.errors.push(Diagnostic::error(
                source,
                file_start,
                t!(CoreMprojNeedsScene),
            ));
        }
        match seen_main {
            None => r.errors.push(Diagnostic::error(
                source,
                file_start,
                t!(CoreMprojNeedsMainScene),
            )),
            Some(at) if !m.scenes.is_empty() && m.scene(&m.main_scene).is_none() => {
                let known: Vec<&str> = m.scenes.iter().map(|s| s.name.as_str()).collect();
                r.error(
                    at,
                    t!(
                        CoreMprojMainSceneUnknown,
                        name = m.main_scene,
                        known = known.join(", ")
                    ),
                );
            }
            Some(_) => {}
        }
        m.extra_in_maps = std::mem::take(&mut r.in_maps);
        if r.errors.is_empty() {
            Ok((m, r.warnings))
        } else {
            r.errors.sort_by_key(|d| (d.loc.line, d.loc.col));
            Err(r.errors)
        }
    }

    /// Writes the manifest in canonical form.
    pub fn to_text(&self) -> String {
        let s = |v: &str| DataValue::Str(v.to_owned());
        let f = DataValue::Float;
        let mut e: Vec<(String, DataValue)> = vec![
            ("name".into(), s(&self.name)),
            ("package".into(), s(&self.package)),
            ("version".into(), s(&self.version)),
            ("versionCode".into(), DataValue::Int(self.version_code)),
            ("engineVersion".into(), s(&self.engine_version)),
            ("mainScene".into(), s(&self.main_scene)),
        ];
        let scenes = self
            .scenes
            .iter()
            .map(|sc| {
                let mut entry = Vec::new();
                if let Some(p) = &sc.file {
                    entry.push(("file".to_owned(), DataValue::Res(p.clone())));
                }
                if let Some(p) = &sc.script {
                    entry.push(("script".to_owned(), DataValue::Res(p.clone())));
                }
                (sc.name.clone(), DataValue::Map(entry))
            })
            .collect();
        e.push(("scenes".into(), DataValue::Map(scenes)));
        e.push(("scriptExtension".into(), s(self.script_extension.as_str())));
        if let Some(icon) = &self.icon {
            e.push(("icon".into(), DataValue::Res(icon.clone())));
        }
        let d = &self.display;
        e.push((
            "display".into(),
            DataValue::Map(vec![
                ("width".into(), DataValue::Int(i64::from(d.width))),
                ("height".into(), DataValue::Int(i64::from(d.height))),
                ("stretch".into(), s(d.stretch.as_str())),
                ("orientation".into(), s(d.orientation.as_str())),
            ]),
        ));
        e.push((
            "physics".into(),
            DataValue::Map(vec![
                (
                    "tickRate".into(),
                    DataValue::Int(i64::from(self.physics.tick_rate)),
                ),
                ("pixelsPerMeter".into(), f(self.physics.pixels_per_meter)),
            ]),
        ));
        e.push((
            "game".into(),
            DataValue::Map(vec![
                ("gravity".into(), f(self.game.gravity)),
                ("timeScale".into(), f(self.game.time_scale)),
                (
                    "fpsLimit".into(),
                    DataValue::Int(i64::from(self.game.fps_limit)),
                ),
                ("multitouch".into(), DataValue::Bool(self.game.multitouch)),
            ]),
        ));
        e.push((
            "rendering".into(),
            DataValue::Map(vec![
                (
                    "defaultFilter".into(),
                    s(self.rendering.default_filter.as_str()),
                ),
                ("clearColor".into(), self.rendering.clear_color.to_data()),
            ]),
        ));
        if !self.export_exclude.is_empty() {
            e.push((
                "exportExclude".into(),
                DataValue::List(self.export_exclude.iter().map(|x| s(x)).collect()),
            ));
        }
        for (map, key, value) in &self.extra_in_maps {
            if let Some((_, DataValue::Map(entries))) = e.iter_mut().find(|(k, _)| k == map) {
                if !entries.iter().any(|(k, _)| k == key) {
                    entries.push((key.clone(), value.clone()));
                }
            }
        }
        e.extend(self.extra.iter().cloned());
        write_flat("mproj", MPROJ_VERSION, &e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<(Manifest, Vec<Diagnostic>), Vec<Diagnostic>> {
        Manifest::parse(SourceId(0), text)
    }

    fn first_error(text: &str) -> String {
        parse(text).unwrap_err()[0].message.clone()
    }

    #[test]
    fn new_project_round_trip() {
        let m = Manifest::new_project(
            "Cat Runner",
            "com.example.catrunner",
            ScriptExtension::Mpl,
            Orientation::Landscape,
        );
        let text = m.to_text();
        assert!(
            text.starts_with("mproj 1\n\nname = \"Cat Runner\"\n"),
            "{text}"
        );
        assert!(
            text.contains("scenes = {Main: {script: res(\"main.mpl\")}}\n"),
            "{text}"
        );
        assert!(text.contains("display = {width: 1280, height: 720, stretch: \"expand\", orientation: \"landscape\"}\n"), "{text}");
        let (back, warnings) = parse(&text).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(back, m);
        assert_eq!(back.to_text(), text);
    }

    #[test]
    fn minimal_manifest_gets_defaults() {
        let (m, _) =
            parse("mproj 1\nname = \"G\"\nmainScene = \"Main\"\nscenes = {Main: {}}\n").unwrap();
        assert_eq!(
            m.display,
            DisplaySettings::for_orientation(Orientation::Portrait)
        );
        assert_eq!(m.physics.tick_rate, 60);
        assert_eq!(m.game, GameDefaults::default());
        assert_eq!(m.scene("Main").unwrap().file, None);
        let (m, _) = parse("mproj 1\nname = \"G\"\nmainScene = \"A\"\nscenes = {A: {}}\ndisplay = {orientation: \"landscape\"}\n").unwrap();
        assert_eq!((m.display.width, m.display.height), (1280, 720));
    }

    #[test]
    fn pixels_per_meter_outside_the_physics_range_warns_and_keeps_the_default() {
        let base = "mproj 1\nname = \"G\"\nmainScene = \"Main\"\nscenes = {Main: {}}\n";
        for (value, kept) in [("0.1", 0.1), ("100000", 1.0e5), ("32.5", 32.5)] {
            let (m, warnings) =
                parse(&format!("{base}physics = {{pixelsPerMeter: {value}}}\n")).unwrap();
            assert!(warnings.is_empty(), "{value}: {warnings:?}");
            assert_eq!(m.physics.pixels_per_meter, kept);
        }
        for value in ["0.05", "1e-300", "100001", "1e300"] {
            let (m, warnings) =
                parse(&format!("{base}physics = {{pixelsPerMeter: {value}}}\n")).unwrap();
            assert_eq!(m.physics.pixels_per_meter, 100.0, "{value}");
            assert_eq!(warnings.len(), 1, "{value}");
            let message = &warnings[0].message;
            assert!(
                message.contains("physics.pixelsPerMeter")
                    && message.contains("0.1")
                    && message.contains("100000")
                    && message.contains("100 is used"),
                "{message}"
            );
        }
        // Zero and negative stay errors, as before.
        assert!(
            first_error(&format!("{base}physics = {{pixelsPerMeter: 0}}\n")).contains("at least")
        );
    }

    #[test]
    fn manifest_errors_and_warnings() {
        assert!(
            first_error("mproj 1\nmainScene = \"Main\"\nscenes = {Main: {}}\n")
                .contains("needs 'name")
        );
        assert!(
            first_error("mproj 1\nname = \"G\"\nscenes = {Main: {}}\n")
                .contains("needs 'mainScene")
        );
        let e = parse("mproj 1\nname = \"G\"\nmainScene = \"Menu\"\nscenes = {Main: {}}\n")
            .unwrap_err();
        assert!(
            e[0].message
                .contains("main scene 'Menu' is not in 'scenes'")
        );
        assert_eq!(e[0].loc.line, 3);
        assert!(first_error("mproj 1\nname = \"G\"\nmainScene = \"Main\"\nscenes = {Main: {file: res(\"a.png\")}}\n").contains("must be a .mscn file"));
        assert!(
            first_error("mproj 1\nname = 5\nmainScene = \"Main\"\nscenes = {Main: {}}\n")
                .contains("'name' needs a text")
        );
        assert!(first_error("mproj 1\nname = \"G\"\nmainScene = \"Main\"\nscenes = {Main: {}}\ngame = {fpsLimit: -1}\n").contains("between 0 and 1000"));
        assert!(first_error("mproj 1\nname = \"G\"\nmainScene = \"Main\"\nscenes = {Main: {}}\ndisplay = {stretch: \"zoom\"}\n").contains("one of \"keep\""));
        let (m, w) = parse("mproj 1\nname = \"G\"\nmainScene = \"Main\"\nscenes = {Main: {}}\nfuture = 1\ngame = {speed: 2}\n").unwrap();
        assert_eq!(w.len(), 2);
        assert!(w[0].message.contains("unknown setting 'future'"));
        assert_eq!(m.extra, vec![("future".to_owned(), DataValue::Int(1))]);
        assert!(m.to_text().ends_with("future = 1\n"));
    }
}
