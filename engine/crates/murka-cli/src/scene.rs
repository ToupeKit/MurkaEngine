//! `murka scene`: the scene editor's code reader and edits from the command line
//! (`docs/scene-editor.md` §5.2), for debugging and tests.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use murka_core::DirVfs;
use murka_core::scenecode::{Op, Project, edit_json, scene_json, uses_json};
use murka_core::vfs::Vfs;
use murka_runtime::ScenePreview;

/// `murka scene` options.
#[derive(Debug, PartialEq)]
pub(crate) struct SceneOptions {
    pub dir: PathBuf,
    pub scene: String,
    /// `--op '{op: "set", ...}'`: run an edit and print its result.
    pub op: Option<String>,
    /// `--write`: with `--op`, also write the changed files.
    pub write: bool,
    /// `--uses NAME`: where the project uses an object name.
    pub uses: Option<String>,
    /// `--screenshot OUT.png`: draw the preview offscreen.
    pub screenshot: Option<PathBuf>,
    /// `--view CX,CY,S`: the editor view (center in game pixels, screen pixels per game pixel).
    pub view: Option<[f64; 3]>,
    /// `--size WxH` of the screenshot.
    pub size: Option<(u32, u32)>,
}

fn utf8(arg: &OsString, what: &str) -> Result<String, String> {
    arg.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{what} must be UTF-8 text"))
}

/// `scene <dir> <Scene> [--op OP [--write]] [--uses NAME] [--screenshot OUT.png
/// [--view CX,CY,S] [--size WxH]]`.
pub(crate) fn parse_scene_args(args: &[OsString]) -> Result<SceneOptions, String> {
    let mut positional: Vec<&OsString> = Vec::new();
    let mut o = SceneOptions {
        dir: PathBuf::new(),
        scene: String::new(),
        op: None,
        write: false,
        uses: None,
        screenshot: None,
        view: None,
        size: None,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--op") => {
                let v = args.next().ok_or("'--op' needs an operation")?;
                o.op = Some(utf8(v, "the operation")?);
            }
            Some("--write") => o.write = true,
            Some("--uses") => {
                let v = args.next().ok_or("'--uses' needs a name")?;
                o.uses = Some(utf8(v, "the name")?);
            }
            Some("--screenshot") => {
                let v = args.next().ok_or("'--screenshot' needs a file")?;
                o.screenshot = Some(PathBuf::from(v));
            }
            Some("--view") => {
                let v = args.next().ok_or("'--view' needs CX,CY,S")?;
                let v = utf8(v, "the view")?;
                let parts: Vec<f64> = v
                    .split(',')
                    .map(|p| p.trim().parse::<f64>())
                    .collect::<Result<_, _>>()
                    .map_err(|_| format!("'--view {v}' must be three numbers CX,CY,S"))?;
                match parts.as_slice() {
                    [cx, cy, s] if cx.is_finite() && cy.is_finite() && *s > 0.0 => {
                        o.view = Some([*cx, *cy, *s])
                    }
                    _ => return Err(format!("'--view {v}' must be CX,CY,S with S above 0")),
                }
            }
            Some("--size") => {
                let v = args.next().ok_or("'--size' needs WxH")?;
                let v = utf8(v, "the size")?;
                o.size =
                    Some(crate::parse_size(&v).ok_or_else(|| format!("'--size {v}' must be WxH"))?);
            }
            Some(a) if a.starts_with("--") => return Err(format!("unknown option {a:?}")),
            _ => positional.push(arg),
        }
    }
    match positional.as_slice() {
        [dir, scene] => {
            o.dir = PathBuf::from(dir);
            o.scene = utf8(scene, "the scene name")?;
        }
        [_] | [] => return Err("'scene' needs <game_dir> <Scene>".to_owned()),
        [_, _, extra, ..] => return Err(format!("unexpected argument {extra:?}")),
    }
    if o.write && o.op.is_none() {
        return Err("'--write' needs '--op'".to_owned());
    }
    if (o.view.is_some() || o.size.is_some()) && o.screenshot.is_none() {
        return Err("'--view' and '--size' need '--screenshot'".to_owned());
    }
    Ok(o)
}

pub(crate) fn run_scene(o: &SceneOptions) -> ExitCode {
    let vfs = match DirVfs::new(&o.dir) {
        Ok(vfs) => Rc::new(vfs),
        Err(e) => {
            eprintln!("murka: {}: {e}", o.dir.display());
            return ExitCode::FAILURE;
        }
    };
    if let Some(out) = &o.screenshot {
        return screenshot(vfs, &o.scene, out, o.view, o.size);
    }
    let json = if let Some(op) = &o.op {
        if o.write {
            match edit_and_write(o, vfs, op) {
                Ok(json) => json,
                Err(e) => {
                    eprintln!("murka: {e}");
                    return ExitCode::FAILURE;
                }
            }
        } else {
            edit_json(vfs, &o.scene, op)
        }
    } else if let Some(name) = &o.uses {
        uses_json(vfs, &o.scene, name)
    } else {
        scene_json(vfs, &o.scene)
    };
    println!("{json}");
    if json.starts_with("{\"ok\":false") {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Runs the edit and writes the changed files; returns the result JSON.
fn edit_and_write(o: &SceneOptions, vfs: Rc<DirVfs>, op: &str) -> Result<String, String> {
    let project = Project::open(vfs)?;
    let op = Op::parse(op)?;
    match project.edit(&o.scene, &op) {
        Ok(result) => {
            for (path, text) in &result.files {
                let file = crate::project_file_for_write(&o.dir, path.as_str())?;
                std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
            }
            Ok(result.to_json())
        }
        Err(e) => Ok(e.to_json()),
    }
}

/// Draws the scene editor's preview offscreen and writes it as a PNG; prints the scene
/// document (with the measured boxes) on stdout. Exit code 3 without OpenGL.
fn screenshot(
    vfs: Rc<DirVfs>,
    scene: &str,
    out: &Path,
    view: Option<[f64; 3]>,
    size: Option<(u32, u32)>,
) -> ExitCode {
    let base: Rc<dyn Vfs> = vfs;
    let mut preview = ScenePreview::new(base);
    let json = preview.load(&[], scene);
    println!("{json}");
    for line in preview.take_log() {
        eprint!("{line}");
    }
    if json.starts_with("{\"ok\":false") {
        return ExitCode::FAILURE;
    }
    let (design_w, design_h) = design_of(&json).unwrap_or((1280, 720));
    let (width, height) = size.unwrap_or((design_w, design_h));
    let [cx, cy, s] = view.unwrap_or_else(|| {
        let (x, y, zoom) = camera_of(&json).unwrap_or((0.0, 0.0, 1.0));
        // The start camera's frame fills the picture (with a margin).
        let s = (f64::from(width) / f64::from(design_w))
            .min(f64::from(height) / f64::from(design_h))
            * zoom
            * 0.9;
        [x, y, s]
    });
    let offscreen = match crate::gpu::Offscreen::new(crate::gpu::GlApi::Gl33, width, height) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("murka: no OpenGL 3.3 for --screenshot: {e}");
            return ExitCode::from(crate::EXIT_NO_GL);
        }
    };
    if let Err(e) = preview.surface_created(offscreen.gl()) {
        eprintln!("murka: cannot set up the renderer: {e}");
        return ExitCode::from(crate::EXIT_NO_GL);
    }
    preview.surface_changed(width, height);
    preview.draw(cx, cy, s);
    let pixels = preview.read_pixels().unwrap_or_default();
    preview.destroy();
    drop(offscreen);
    for line in preview.take_log() {
        eprint!("{line}");
    }
    if let Err(e) = crate::write_png(out, width, height, &pixels) {
        eprintln!("murka: cannot write {}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// A number field of the scene document (`"key":12.5`) after `from`.
fn json_number(json: &str, from: &str, key: &str) -> Option<f64> {
    let rest = &json[json.find(from)?..];
    let pat = format!("\"{key}\":");
    let rest = &rest[rest.find(&pat)? + pat.len()..];
    let end = rest.find([',', '}'])?;
    rest[..end].parse().ok()
}

fn design_of(json: &str) -> Option<(u32, u32)> {
    let w = json_number(json, "\"design\"", "w")?;
    let h = json_number(json, "\"design\"", "h")?;
    Some((w as u32, h as u32)).filter(|(w, h)| *w > 0 && *h > 0)
}

fn camera_of(json: &str) -> Option<(f64, f64, f64)> {
    Some((
        json_number(json, "\"camera\"", "x")?,
        json_number(json, "\"camera\"", "y")?,
        json_number(json, "\"camera\"", "zoom")?,
    ))
}
