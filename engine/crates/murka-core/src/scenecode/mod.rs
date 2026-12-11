//! The visual scene editor's code reader and writer (`docs/scene-editor.md`, M14): the scene
//! is the scene script's top-level `create.*` lines, and every change the editor makes is a
//! small, verified text edit of the scripts.
//!
//! Texts in, texts out: the functions take the project (files with the editor's unsaved
//! texts laid over them, as a [`Vfs`]) and return the whole new text of every changed file
//! as JSON, so no line or column units cross the JNI boundary (§4.1). Nothing here runs
//! game code; the preview (`murka-runtime::ScenePreview`) builds its objects from
//! [`SceneCode`].
//!
//! - [`scene_json`]: the scene document (§5.4), also `murka scene <dir> <Scene>`.
//! - [`edit_json`]: one edit operation (§4.4) → new texts or an error.
//! - [`uses_json`]: where the project uses an object's name (§4.4 `sceneUses`).

mod edit;
mod json;
mod lit;
mod names;
mod order;
pub mod read;
mod rename;
pub(crate) mod text;
mod walk;

use std::rc::Rc;

use murka_i18n::t;

pub use edit::{EditError, EditResult, Op};
pub use json::{ObjectBox, scene_doc_json, scene_doc_json_full, scene_doc_json_with};
pub use lit::{ColorForm, Lit};
pub use read::{
    Applied, Arg, Attached, Camera, ClassSummary, Hidden, Kind, LockReason, MscnObject, Object,
    SceneCode, Source, Sources, Status, SyntaxError, Value,
};

use crate::manifest::{MANIFEST_FILE, Manifest};
use crate::vfs::{ResPath, Vfs};

/// A project as the scene editor reads it: the manifest and the texts of every script.
pub struct Project {
    pub vfs: Rc<dyn Vfs>,
    pub manifest: Manifest,
    pub sources: Sources,
}

impl Project {
    /// Reads `project.mproj` and every `.murka`/`.mpl` file of the project.
    pub fn open(vfs: Rc<dyn Vfs>) -> Result<Project, String> {
        let path = ResPath::new(MANIFEST_FILE).map_err(|e| e.to_string())?;
        let text = vfs.read_to_string(&path).map_err(|e| {
            t!(
                SceneProjectCannotRead,
                file = MANIFEST_FILE,
                error = e.to_string()
            )
        })?;
        let manifest = match Manifest::parse(murka_lang::SourceId(0), &text) {
            Ok((m, _)) => m,
            Err(d) => {
                return Err(match d.first() {
                    Some(d) => t!(
                        SceneProjectHasErrorsAt,
                        file = MANIFEST_FILE,
                        line = d.loc.line,
                        message = &d.message
                    ),
                    None => t!(SceneProjectHasErrors, file = MANIFEST_FILE),
                });
            }
        };
        let mut sources = Sources::default();
        for path in crate::script::list_project_files(vfs.as_ref(), &["murka", "mpl"]) {
            let Ok(res) = ResPath::new(&path) else {
                continue;
            };
            if let Ok(text) = vfs.read_to_string(&res) {
                sources.files.insert(path, text);
            }
        }
        Ok(Project {
            vfs,
            manifest,
            sources,
        })
    }

    /// The scene named `scene`, or the scene whose script is the path `scene`.
    pub fn scene_name(&self, scene: &str) -> Option<String> {
        if self.manifest.scene(scene).is_some() {
            return Some(scene.to_owned());
        }
        read::scenes_of_script(&self.manifest, scene)
            .into_iter()
            .next()
    }

    /// Reads a scene's code.
    pub fn read(&self, scene: &str) -> Result<SceneCode, String> {
        let name = self
            .scene_name(scene)
            .ok_or_else(|| t!(SceneReadNoScene, scene = scene, file = MANIFEST_FILE))?;
        read::read_scene(self.vfs.as_ref(), &self.manifest, &self.sources, &name)
    }

    /// Applies an edit operation (§4.4); the result holds the new texts of the changed
    /// files (nothing is written).
    pub fn edit(&self, scene: &str, op: &Op) -> Result<EditResult, EditError> {
        edit::run(self, scene, op)
    }
}

/// The scene document of `scene` as JSON (§5.4, without the preview's measured boxes).
pub fn scene_json(vfs: Rc<dyn Vfs>, scene: &str) -> String {
    match Project::open(vfs).and_then(|p| p.read(scene)) {
        Ok(code) => scene_doc_json(&code, None),
        Err(message) => json::error_json(&message, &[], None),
    }
}

/// Runs the edit operation `op` (in the data syntax, §4.4) on scene `scene`: `{"ok":true,
/// "files":{...},"focus":3,"note":"..."}` or `{"ok":false,"message":...,"hints":[...],
/// "line":14}`. `rename` with `check: true` returns the lists of places instead of texts.
pub fn edit_json(vfs: Rc<dyn Vfs>, scene: &str, op: &str) -> String {
    let project = match Project::open(vfs) {
        Ok(p) => p,
        Err(message) => return json::error_json(&message, &[], None),
    };
    let op = match Op::parse(op) {
        Ok(op) => op,
        Err(message) => return json::error_json(&message, &[], None),
    };
    match project.edit(scene, &op) {
        Ok(result) => result.to_json(),
        Err(e) => e.to_json(),
    }
}

/// The places of the project that use the object name `name` outside its blocks in scene
/// `scene` (the exact uses a rename would change, §4.7): `{"ok":true,"uses":[{"file":...,
/// "line":3,"text":"..."}]}`.
pub fn uses_json(vfs: Rc<dyn Vfs>, scene: &str, name: &str) -> String {
    let project = match Project::open(vfs) {
        Ok(p) => p,
        Err(message) => return json::error_json(&message, &[], None),
    };
    match rename::scene_uses(&project, scene, name) {
        Ok(places) => crate::json::Object::new()
            .bool("ok", true)
            .raw("uses", json::places_json(&places))
            .build(),
        Err(e) => e.to_json(),
    }
}
