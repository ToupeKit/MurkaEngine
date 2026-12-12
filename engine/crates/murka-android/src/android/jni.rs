//! JNI entry points of the player and the editor (`docs/ARCHITECTURE.md` §13.2).
//!
//! The natives are static methods of the Kotlin object
//! `com.kbs.murkaengine.player.core.NativeBridge`, registered in `JNI_OnLoad` with
//! `RegisterNatives` (no `Java_...` symbol names, so an exported game's package name never
//! matters). A player is a `jlong` handle to a boxed [`NativePlayer`]. Every player call
//! comes from `GLSurfaceView`'s GL thread; the editor functions `checkProject`, `sceneEdit`
//! and `sceneUses` are stateless and run on any thread. The scene editor's preview (M14) is
//! a `jlong` handle to a boxed [`ScenePreview`], used on its own `GLSurfaceView`'s GL thread.
//! Game export (M15, `docs/export.md` §13.1) is a `jlong` handle to a boxed
//! [`murka_export::Progress`]: `exportRun` blocks on one thread while another polls
//! `exportProgress` or calls `exportCancel`; passwords arrive as `char[]` and are wiped.
//!
//! Each entry point catches panics and turns them, like `Err` results, into a Java
//! `RuntimeException` (release builds keep `panic = "unwind"` for this).

use murka_i18n::t;
use std::ffi::{CString, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::time::Instant;

use jni_sys::{
    JNI_ERR, JNI_OK, JNI_VERSION_1_6, JNIEnv, JNINativeMethod, JavaVM, jboolean, jcharArray,
    jclass, jdouble, jfloat, jint, jlong, jobject, jobjectArray, jsize, jstring,
};
use murka_core::collision::json::TraceHandle;
use murka_core::manifest::Orientation;
use murka_core::{DefaultFont, DeviceInfo, DirVfs, Vfs};
use murka_export::{Progress, Zeroizing};
use murka_runtime::{EditorGrid, Override, ScenePreview};

use super::aaudio::AudioOutput;
use super::asset_manager::ApkAssets;
use super::ffi::AAssetManager_fromJava;
use crate::assets::{ApkAssetVfs, read_default_font};
use crate::error_report::ErrorReport;
use crate::host::{FrameStatus, Host, HostConfig};
use crate::logcat;
use crate::run_log::{GameOutput, RunLog, SharedRunLog};

/// The Kotlin class that declares the natives (JNI name).
const BRIDGE_CLASS: &std::ffi::CStr = c"com/kbs/murkaengine/player/core/NativeBridge";

/// One running game.
struct NativePlayer {
    /// Sound output; `None` without a usable device (the game then renders its mixer into
    /// nothing). Dropped before `host`, so no callback renders a mixer whose game is gone.
    audio: Option<AudioOutput>,
    host: Host,
    /// Global reference to the Java `AssetManager` behind the asset VFS and the default
    /// font (keeps it alive).
    assets: jobject,
    /// Editor runs: the log file the editor reads when the game closes.
    run_log: Option<SharedRunLog>,
    /// The stop error went into the run log already.
    error_logged: bool,
}

// ---- small JNI helpers ---------------------------------------------------------------------

/// Calls a JNI function through the `JNIEnv` table (JNI 1.6 table, which Android provides).
macro_rules! jni {
    ($env:expr, $name:ident $(, $arg:expr)* $(,)?) => {
        ((**$env).v1_6.$name)($env $(, $arg)*)
    };
}

/// Java's "modified UTF-8" (for `ThrowNew`) differs from UTF-8 in NUL and characters
/// outside the BMP; CheckJNI (on in debug apps) aborts on those, so they are replaced.
fn modified_utf8(text: &str) -> CString {
    let clean: String = text
        .chars()
        .map(|c| {
            if c == '\0' || u32::from(c) > 0xFFFF {
                '\u{FFFD}'
            } else {
                c
            }
        })
        .collect();
    CString::new(clean).unwrap_or_default()
}

/// Throws a `RuntimeException` unless an exception is already pending.
///
/// # Safety
/// `env` is the current thread's valid `JNIEnv`.
unsafe fn throw(env: *mut JNIEnv, message: &str) {
    logcat::write(logcat::Priority::Error, logcat::ENGINE_TAG, message);
    // SAFETY: `env` is valid (caller contract); the class name and message are
    // NUL-terminated modified UTF-8.
    unsafe {
        if jni!(env, ExceptionCheck) {
            return;
        }
        let class = jni!(env, FindClass, c"java/lang/RuntimeException".as_ptr());
        if class.is_null() {
            return; // FindClass threw NoClassDefFoundError itself
        }
        let text = modified_utf8(message);
        jni!(env, ThrowNew, class, text.as_ptr());
        jni!(env, DeleteLocalRef, class);
    }
}

/// A Java string as Rust text (`null` = empty).
///
/// # Safety
/// `env` is valid and `s` is null or a live `java.lang.String` reference.
unsafe fn string(env: *mut JNIEnv, s: jstring) -> String {
    if s.is_null() {
        return String::new();
    }
    // SAFETY: valid env and string (caller contract); the buffer holds `len` UTF-16 units.
    unsafe {
        let len = jni!(env, GetStringLength, s);
        let mut buf = vec![0u16; usize::try_from(len).unwrap_or(0)];
        jni!(env, GetStringRegion, s, 0, len, buf.as_mut_ptr());
        String::from_utf16_lossy(&buf)
    }
}

/// Element `i` of a `String[]` (missing or null elements are empty).
///
/// # Safety
/// `env` is valid and `array` is null or a live `String[]` reference.
unsafe fn string_at(env: *mut JNIEnv, array: jobjectArray, i: jint) -> String {
    if array.is_null() {
        return String::new();
    }
    // SAFETY: valid env and array (caller contract); `i` is checked against the length.
    unsafe {
        if i >= jni!(env, GetArrayLength, array) {
            return String::new();
        }
        let element = jni!(env, GetObjectArrayElement, array, i);
        let text = string(env, element);
        if !element.is_null() {
            jni!(env, DeleteLocalRef, element);
        }
        text
    }
}

/// The elements of a `String[]` (null elements are empty strings).
///
/// # Safety
/// `env` is valid and `array` is null or a live `String[]` reference.
unsafe fn strings(env: *mut JNIEnv, array: jobjectArray) -> Vec<String> {
    if array.is_null() {
        return Vec::new();
    }
    // SAFETY: valid env and array (caller contract).
    let len = unsafe { jni!(env, GetArrayLength, array) };
    // SAFETY: indices are below the length.
    (0..len)
        .map(|i| unsafe { string_at(env, array, i) })
        .collect()
}

/// A new Java string (UTF-16, so any text is fine, unlike `NewStringUTF`); null when the
/// JVM is out of memory (an exception is pending then).
///
/// # Safety
/// `env` is the current thread's valid `JNIEnv`.
unsafe fn new_string(env: *mut JNIEnv, text: &str) -> jstring {
    let units: Vec<u16> = text.encode_utf16().collect();
    let len = jsize::try_from(units.len()).unwrap_or(jsize::MAX);
    // SAFETY: `units` holds at least `len` UTF-16 units for the duration of the call.
    unsafe { jni!(env, NewString, units.as_ptr(), len) }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Runs an entry point's body: `Err` and panics become a Java exception and `T::default()`.
///
/// # Safety
/// `env` is the current thread's valid `JNIEnv`.
unsafe fn guard<T: Default>(
    env: *mut JNIEnv,
    name: &str,
    body: impl FnOnce() -> Result<T, String>,
) -> T {
    let message = match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(value)) => return value,
        Ok(Err(message)) => message,
        Err(payload) => format!("panic in NativeBridge.{name}: {}", panic_text(&*payload)),
    };
    // SAFETY: `env` is valid (caller contract).
    unsafe { throw(env, &message) };
    T::default()
}

/// The player behind a handle.
///
/// # Safety
/// `handle` is 0 or a value returned by `create` and not yet passed to `destroy`, and the
/// call comes from the GL thread (no other reference to the player exists meanwhile).
unsafe fn player<'a>(handle: jlong) -> Result<&'a mut NativePlayer, String> {
    let ptr = handle as usize as *mut NativePlayer;
    // SAFETY: see the function contract.
    unsafe { ptr.as_mut() }.ok_or_else(|| "the native player is not open".to_owned())
}

/// Writes the host's pending messages to logcat (and the run log of editor runs).
fn flush_log(host: &mut Host, run_log: Option<&SharedRunLog>) {
    for line in host.take_log() {
        logcat::write_engine_message(&line);
        if let Some(log) = run_log {
            log.borrow_mut().write("log", &line);
        }
    }
}

impl NativePlayer {
    fn flush_log(&mut self) {
        flush_log(&mut self.host, self.run_log.as_ref());
    }
}

/// Where a new player reads its game from.
enum GameSource {
    /// The game packed into the APK (`assets/game/`, exported games and the template).
    Packed,
    /// A project folder (editor runs): the project itself or its run mirror.
    Folder(PathBuf),
}

// ---- natives ---------------------------------------------------------------------------------

/// Opens a player (`create` and `createFromDir`).
///
/// # Safety
/// `env` is valid and every reference is null or live for the duration of the call.
#[allow(clippy::too_many_arguments)]
unsafe fn open_player(
    env: *mut JNIEnv,
    asset_manager: jobject,
    source: GameSource,
    save_dir: jstring,
    log_file: Option<String>,
    device: jobjectArray,
    ram_mb: jlong,
    dpi: jfloat,
    editor_run: jboolean,
    physics_debug: jboolean,
) -> Result<jlong, String> {
    if asset_manager.is_null() {
        return Err("create: no AssetManager".to_owned());
    }
    // SAFETY: valid env and live references (caller contract).
    unsafe {
        let manager = NonNull::new(AAssetManager_fromJava(env, asset_manager))
            .ok_or("create: AAssetManager_fromJava failed")?;
        // The local reference keeps the AssetManager alive during this call; the global
        // one is taken only once the player exists, so no error or panic on the way leaks it.
        let assets = ApkAssets::new(manager);
        let device = DeviceInfo {
            model: string_at(env, device, 0),
            manufacturer: string_at(env, device, 1),
            os: "Android".to_owned(),
            os_version: string_at(env, device, 2),
            cpu: string_at(env, device, 3),
            gpu: String::new(),
            ram_mb: u64::try_from(ram_mb).unwrap_or(0),
        };
        let save_dir = string(env, save_dir);
        // The editor reads this file when the game closes; without it the run still works.
        let run_log = log_file.filter(|f| !f.is_empty()).and_then(|f| {
            match RunLog::create(std::path::Path::new(&f)) {
                Ok(log) => Some(std::rc::Rc::new(std::cell::RefCell::new(log))),
                Err(e) => {
                    logcat::write_engine_message(&format!("warning: no run log {f}: {e}"));
                    None
                }
            }
        });
        if let Some(log) = &run_log {
            log.borrow_mut().write("start", crate::VERSION);
        }
        let warn = |text: String| {
            logcat::write_engine_message(&text);
            if let Some(log) = &run_log {
                log.borrow_mut().write("log", &text);
            }
        };
        let default_font = match read_default_font(&assets) {
            Ok(font) => DefaultFont::Data(font),
            Err(e) => {
                warn(format!("warning: {}", t!(CliPlayerNoText, error = e)));
                DefaultFont::None
            }
        };
        let config = HostConfig {
            editor_run,
            physics_debug,
            save_dir: (!save_dir.is_empty()).then(|| PathBuf::from(save_dir)),
            device,
            dpi: f64::from(dpi),
            default_font,
        };
        let vfs: Result<Box<dyn Vfs>, String> = match source {
            GameSource::Packed => ApkAssetVfs::open(assets).map(|vfs| {
                logcat::info(&format!(
                    "MurkaEngine {}: opening the packed game ({} files)",
                    crate::VERSION,
                    vfs.index().len()
                ));
                // An exported game shows the engine's messages in the editor's language at
                // export time (docs/m15.1.md §10.2, answer 99c), before any script compiles.
                if let Some(lang) = vfs.index().lang() {
                    murka_i18n::set_lang(lang);
                }
                Box::new(vfs) as Box<dyn Vfs>
            }),
            GameSource::Folder(dir) => DirVfs::new(&dir)
                .map(|vfs| {
                    logcat::info(&format!(
                        "MurkaEngine {}: opening the project {}",
                        crate::VERSION,
                        dir.display()
                    ));
                    Box::new(vfs) as Box<dyn Vfs>
                })
                .map_err(|e| {
                    t!(
                        CliPlayerCannotOpenProject,
                        path = dir.display().to_string(),
                        error = e.to_string()
                    )
                }),
        };
        let output = Box::new(GameOutput::new(run_log.clone()));
        let opened = vfs.and_then(|vfs| Host::open(vfs, config, output));
        match opened {
            Ok(mut host) => {
                let global = jni!(env, NewGlobalRef, asset_manager);
                if global.is_null() {
                    // Out of memory (an exception is pending): without the reference the
                    // Java AssetManager behind the VFS could be collected while it is read.
                    return Err("create: NewGlobalRef failed".to_owned());
                }
                flush_log(&mut host, run_log.as_ref());
                let audio = host
                    .take_mixer()
                    .and_then(|mixer| match AudioOutput::open(mixer) {
                        Ok(output) => Some(output),
                        Err(failed) => {
                            let (e, mixer) = *failed;
                            warn(format!("warning: {}", t!(CliAudioNoSound, reason = e)));
                            if let Some(mixer) = mixer {
                                host.return_mixer(mixer);
                            }
                            None
                        }
                    });
                let player = Box::new(NativePlayer {
                    audio,
                    host,
                    assets: global,
                    run_log,
                    error_logged: false,
                });
                Ok(Box::into_raw(player) as usize as jlong)
            }
            Err(e) => {
                if let Some(log) = &run_log {
                    let report = ErrorReport::parse(&e);
                    log.borrow_mut().write("log", &e);
                    log.borrow_mut().write("error", &report.to_json());
                }
                Err(e)
            }
        }
    }
}

/// `create(assets, saveDir, device: [model, manufacturer, osVersion, cpu], ramMb, dpi,
/// editorRun, physicsDebug): Long` for the game packed in the APK (`physicsDebug` draws the
/// collision outlines in editor runs only). Called on the GL thread; the player
/// must then be used on that thread only.
extern "system" fn create(
    env: *mut JNIEnv,
    _class: jclass,
    asset_manager: jobject,
    save_dir: jstring,
    device: jobjectArray,
    ram_mb: jlong,
    dpi: jfloat,
    editor_run: jboolean,
    physics_debug: jboolean,
) -> jlong {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        guard(env, "create", || {
            open_player(
                env,
                asset_manager,
                GameSource::Packed,
                save_dir,
                None,
                device,
                ram_mb,
                dpi,
                editor_run,
                physics_debug,
            )
        })
    }
}

/// `createFromDir(assets, projectDir, saveDir, logFile, device, ramMb, dpi, editorRun,
/// physicsDebug): Long`
/// for a project folder (editor runs, `docs/ARCHITECTURE.md` §13.1). `assets` still gives
/// the default font; `logFile` ("" = none) receives the run log ([`crate::run_log`]).
#[allow(clippy::too_many_arguments)]
extern "system" fn create_from_dir(
    env: *mut JNIEnv,
    _class: jclass,
    asset_manager: jobject,
    project_dir: jstring,
    save_dir: jstring,
    log_file: jstring,
    device: jobjectArray,
    ram_mb: jlong,
    dpi: jfloat,
    editor_run: jboolean,
    physics_debug: jboolean,
) -> jlong {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        guard(env, "createFromDir", || {
            let dir = string(env, project_dir);
            if dir.is_empty() {
                return Err("createFromDir: no project folder".to_owned());
            }
            let log = string(env, log_file);
            open_player(
                env,
                asset_manager,
                GameSource::Folder(PathBuf::from(dir)),
                save_dir,
                Some(log),
                device,
                ram_mb,
                dpi,
                editor_run,
                physics_debug,
            )
        })
    }
}

/// `errorReport(h): String`: the error that stopped the game as JSON
/// ([`ErrorReport::to_json`]), or "" while no error stopped it.
extern "system" fn error_report(env: *mut JNIEnv, _class: jclass, handle: jlong) -> jstring {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        let json = guard(env, "errorReport", || {
            Ok(player(handle)?
                .host
                .stop_error()
                .map(|text| ErrorReport::parse(text).to_json())
                .unwrap_or_default())
        });
        new_string(env, &json)
    }
}

/// `checkProject(projectDir, paths: String[], texts: String[]): String`: `murka check` of a
/// project folder with the editor's unsaved texts over its files, as JSON
/// (`CheckReport::to_json`). Stateless; any thread (the editor uses a background one).
extern "system" fn check_project(
    env: *mut JNIEnv,
    _class: jclass,
    project_dir: jstring,
    paths: jobjectArray,
    texts: jobjectArray,
) -> jstring {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        let json = guard(env, "checkProject", || {
            let dir = string(env, project_dir);
            let overlays: Vec<(String, String)> = strings(env, paths)
                .into_iter()
                .zip(strings(env, texts))
                .collect();
            Ok(crate::editor::check_project_json(
                std::path::Path::new(&dir),
                &overlays,
            ))
        });
        new_string(env, &json)
    }
}

// ---- scene editor (M14, docs/scene-editor.md §5.3) -------------------------------------------

/// `sceneEdit(projectDir, paths, texts, scene, op): String`: an edit operation of the scene
/// editor with the unsaved texts over the project's files; the new texts or an error as
/// JSON. Stateless; any thread.
extern "system" fn scene_edit(
    env: *mut JNIEnv,
    _class: jclass,
    project_dir: jstring,
    paths: jobjectArray,
    texts: jobjectArray,
    scene: jstring,
    op: jstring,
) -> jstring {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        let json = guard(env, "sceneEdit", || {
            let dir = string(env, project_dir);
            let overlays = crate::editor::pair_texts(strings(env, paths), strings(env, texts));
            Ok(crate::editor::scene_edit_json(
                std::path::Path::new(&dir),
                &overlays,
                &string(env, scene),
                &string(env, op),
            ))
        });
        new_string(env, &json)
    }
}

/// `sceneUses(projectDir, paths, texts, scene, name): String`: where the project uses an
/// object name. Stateless; any thread.
extern "system" fn scene_uses(
    env: *mut JNIEnv,
    _class: jclass,
    project_dir: jstring,
    paths: jobjectArray,
    texts: jobjectArray,
    scene: jstring,
    name: jstring,
) -> jstring {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        let json = guard(env, "sceneUses", || {
            let dir = string(env, project_dir);
            let overlays = crate::editor::pair_texts(strings(env, paths), strings(env, texts));
            Ok(crate::editor::scene_uses_json(
                std::path::Path::new(&dir),
                &overlays,
                &string(env, scene),
                &string(env, name),
            ))
        });
        new_string(env, &json)
    }
}

// ---- collision editor (M14.1, docs/collision-editor.md §7) ---------------------------------

/// `collisionRead(projectDir, text): String`: the collision document JSON of a `.mcol` text.
/// Stateless; any thread.
extern "system" fn collision_read(
    env: *mut JNIEnv,
    _class: jclass,
    project_dir: jstring,
    text: jstring,
) -> jstring {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        let json = guard(env, "collisionRead", || {
            let dir = string(env, project_dir);
            Ok(crate::editor::collision_read_json(
                std::path::Path::new(&dir),
                &string(env, text),
            ))
        });
        new_string(env, &json)
    }
}

/// `collisionWrite(projectDir, model): String`: the canonical `.mcol` text of the editor's
/// model (`.mcol` text) with its analysis, or an error, as JSON. Stateless; any thread.
extern "system" fn collision_write(
    env: *mut JNIEnv,
    _class: jclass,
    _project_dir: jstring,
    model: jstring,
) -> jstring {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        let json = guard(env, "collisionWrite", || {
            Ok(murka_core::collision::json::write_json(&string(env, model)))
        });
        new_string(env, &json)
    }
}

/// `collisionAnalyze(model): String`: the pieces and problems of the editor's model.
/// Stateless; any thread.
extern "system" fn collision_analyze(env: *mut JNIEnv, _class: jclass, model: jstring) -> jstring {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        let json = guard(env, "collisionAnalyze", || {
            Ok(murka_core::collision::json::analyze_json(&string(
                env, model,
            )))
        });
        new_string(env, &json)
    }
}

/// `collisionTraceOpen(projectDir, picture): Long`: a trace handle (the decoded outlines of
/// a picture), or 0 with a Java exception that says why. Any thread; the editor serializes
/// the calls of one handle.
extern "system" fn collision_trace_open(
    env: *mut JNIEnv,
    _class: jclass,
    project_dir: jstring,
    picture: jstring,
) -> jlong {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        guard(env, "collisionTraceOpen", || {
            let dir = string(env, project_dir);
            let handle = crate::editor::collision_trace_open(
                std::path::Path::new(&dir),
                &string(env, picture),
            )?;
            Ok(Box::into_raw(Box::new(handle)) as usize as jlong)
        })
    }
}

/// The trace handle behind `handle`.
///
/// # Safety
/// `handle` is 0 or a value returned by `collisionTraceOpen` and not yet passed to
/// `collisionTraceClose`, and no other call uses it at the same time.
unsafe fn trace_handle<'a>(handle: jlong) -> Result<&'a TraceHandle, String> {
    let ptr = handle as usize as *const TraceHandle;
    // SAFETY: by the caller's contract `ptr` is null or a live `Box<TraceHandle>`.
    unsafe { ptr.as_ref() }.ok_or_else(|| "the picture trace is closed".to_owned())
}

/// `collisionTrace(h, detail): String`: the outlines and pieces at `detail` (0..100) as JSON.
extern "system" fn collision_trace(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    detail: jint,
) -> jstring {
    // SAFETY: valid env; `handle` follows the contract of `trace_handle` (the editor holds
    // `collisionLock` around every call of a handle).
    unsafe {
        let json = guard(env, "collisionTrace", || {
            let detail = u8::try_from(detail.clamp(0, 100)).unwrap_or(50);
            Ok(trace_handle(handle)?.trace_json(detail))
        });
        new_string(env, &json)
    }
}

/// `collisionTraceClose(h)`: frees a trace handle; the handle is invalid afterwards.
extern "system" fn collision_trace_close(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; `handle` came from `collisionTraceOpen` and the Kotlin side zeroes
    // its copy, so it is freed once.
    unsafe {
        guard(env, "collisionTraceClose", || {
            let ptr = handle as usize as *mut TraceHandle;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            Ok(())
        })
    }
}

// ---- game export (M15, docs/export.md §13.1) --------------------------------------------------

/// A password from a Java `char[]` (null = none). The copy of the UTF-16 units is wiped; the
/// caller wipes the Java array.
///
/// # Safety
/// `env` is valid and `chars` is null or a live `char[]` reference.
unsafe fn password(env: *mut JNIEnv, chars: jcharArray) -> Option<Zeroizing<String>> {
    if chars.is_null() {
        return None;
    }
    // SAFETY: valid env and array (caller contract); the buffer holds `len` units.
    unsafe {
        let len = jni!(env, GetArrayLength, chars);
        let mut units = Zeroizing::new(vec![0u16; usize::try_from(len).unwrap_or(0)]);
        jni!(env, GetCharArrayRegion, chars, 0, len, units.as_mut_ptr());
        Some(crate::export::password_from_utf16(&units))
    }
}

/// The export progress behind a handle.
///
/// # Safety
/// `handle` is 0 or a value returned by `exportCreate` and not yet passed to `exportClose`.
/// Several threads may use it at once (it is atomics only).
unsafe fn export_progress<'a>(handle: jlong) -> Result<&'a Progress, String> {
    let ptr = handle as usize as *const Progress;
    // SAFETY: see the function contract.
    unsafe { ptr.as_ref() }.ok_or_else(|| "the export is closed".to_owned())
}

/// `exportCreate(): Long`: a handle for one export (progress and cancel flag).
extern "system" fn export_create(env: *mut JNIEnv, _class: jclass) -> jlong {
    // SAFETY: valid env.
    unsafe {
        guard(env, "exportCreate", || {
            Ok(Box::into_raw(Box::new(Progress::new())) as usize as jlong)
        })
    }
}

/// `exportRun(h, request, storePassword, keyPassword): String`: builds the APK (blocks); the
/// report or the error as JSON (`crate::export::run_export_json`).
extern "system" fn export_run(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    request: jstring,
    store_password: jcharArray,
    key_password: jcharArray,
) -> jstring {
    // SAFETY: the JVM passes a valid env and live references; handle contract of
    // `export_progress` (the editor closes it only after this call returned).
    unsafe {
        let json = guard(env, "exportRun", || {
            let progress = export_progress(handle)?;
            let request = string(env, request);
            let store = password(env, store_password).unwrap_or_default();
            let key = password(env, key_password);
            Ok(crate::export::run_export_json(
                progress, &request, store, key,
            ))
        });
        new_string(env, &json)
    }
}

/// `exportProgress(h): Int`: `stage * 10000 + permille`.
extern "system" fn export_progress_code(env: *mut JNIEnv, _class: jclass, handle: jlong) -> jint {
    // SAFETY: valid env; handle contract of `export_progress`.
    unsafe {
        guard(env, "exportProgress", || {
            Ok(crate::export::progress_code(export_progress(handle)?))
        })
    }
}

/// `exportCancel(h)`: asks the running export to stop.
extern "system" fn export_cancel(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; handle contract of `export_progress`.
    unsafe {
        guard(env, "exportCancel", || {
            export_progress(handle)?.cancel();
            Ok(())
        })
    }
}

/// `setLanguage(code)`: the language of the engine's messages in this process (`en`, `ru`,
/// `uk`; anything else is English), docs/m15.1.md §10.2. The editor calls it at start and
/// after a language change; the player before the game loads (editor runs pass the editor's
/// language). Any thread.
extern "system" fn set_language(env: *mut JNIEnv, _class: jclass, code: jstring) {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        guard(env, "setLanguage", || {
            let code = string(env, code);
            murka_i18n::set_lang(murka_i18n::Lang::from_code(&code).unwrap_or_default());
            Ok(())
        })
    }
}

/// `language(): String`: the code of the process language of the engine's messages (the one
/// an exported game took from its `game.index`, for the player's error screen). Any thread.
extern "system" fn language(env: *mut JNIEnv, _class: jclass) -> jstring {
    // SAFETY: the JVM passes a valid env for the duration of the call.
    unsafe {
        let code = guard(env, "language", || Ok(murka_i18n::lang().code().to_owned()));
        new_string(env, &code)
    }
}

/// `exportClose(h)`: frees the handle (after `exportRun` returned); invalid afterwards.
extern "system" fn export_close(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; `handle` came from `exportCreate`, no call uses it any more and the
    // Kotlin side forgets it, so it is freed once.
    unsafe {
        guard(env, "exportClose", || {
            let ptr = handle as usize as *mut Progress;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            Ok(())
        })
    }
}

/// `keystoreInspect(path, password): String`: the keys of a key file as JSON.
extern "system" fn keystore_inspect(
    env: *mut JNIEnv,
    _class: jclass,
    path: jstring,
    password_chars: jcharArray,
) -> jstring {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        let json = guard(env, "keystoreInspect", || {
            let path = string(env, path);
            let pw = password(env, password_chars).unwrap_or_default();
            Ok(crate::export::keystore_inspect_json(
                std::path::Path::new(&path),
                &pw,
            ))
        });
        new_string(env, &json)
    }
}

/// `keystoreCreate(path, password, alias, name, days): String`: makes a new key file (RSA
/// 2048, PKCS#12); its keys as JSON, or the error.
extern "system" fn keystore_create(
    env: *mut JNIEnv,
    _class: jclass,
    path: jstring,
    password_chars: jcharArray,
    alias: jstring,
    name: jstring,
    days: jint,
) -> jstring {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        let json = guard(env, "keystoreCreate", || {
            let path = string(env, path);
            let pw = password(env, password_chars).unwrap_or_default();
            Ok(crate::export::keystore_create_json(
                std::path::Path::new(&path),
                &pw,
                &string(env, alias),
                &string(env, name),
                days,
            ))
        });
        new_string(env, &json)
    }
}

/// The scene preview behind a handle.
///
/// # Safety
/// `handle` is 0 or a value returned by `previewCreate` and not yet passed to
/// `previewDestroy`, and the call comes from the preview's GL thread.
unsafe fn preview<'a>(handle: jlong) -> Result<&'a mut ScenePreview, String> {
    let ptr = handle as usize as *mut ScenePreview;
    // SAFETY: see the function contract.
    unsafe { ptr.as_mut() }.ok_or_else(|| "the scene preview is not open".to_owned())
}

/// Writes the preview's warnings to logcat.
fn flush_preview_log(p: &mut ScenePreview) {
    for line in p.take_log() {
        logcat::write_engine_message(&line);
    }
}

/// `previewCreate(assets, projectDir): Long` on the preview's GL thread; `assets` gives the
/// default font (read once, so the AssetManager is not kept).
extern "system" fn preview_create(
    env: *mut JNIEnv,
    _class: jclass,
    asset_manager: jobject,
    project_dir: jstring,
) -> jlong {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        guard(env, "previewCreate", || {
            if asset_manager.is_null() {
                return Err("previewCreate: no AssetManager".to_owned());
            }
            let manager = NonNull::new(AAssetManager_fromJava(env, asset_manager))
                .ok_or("previewCreate: AAssetManager_fromJava failed")?;
            let assets = ApkAssets::new(manager);
            let font = match read_default_font(&assets) {
                Ok(font) => DefaultFont::Data(font),
                Err(e) => {
                    logcat::write_engine_message(&format!(
                        "warning: {e}; the preview draws no texts"
                    ));
                    DefaultFont::None
                }
            };
            let dir = string(env, project_dir);
            let p = crate::editor::open_preview(std::path::Path::new(&dir), font)?;
            Ok(Box::into_raw(Box::new(p)) as usize as jlong)
        })
    }
}

/// `previewSurfaceCreated(h)`: a new EGL context is current (a second call means the old one
/// was lost).
extern "system" fn preview_surface_created(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; handle contract of `preview`.
    unsafe {
        guard(env, "previewSurfaceCreated", || {
            let p = preview(handle)?;
            let gl = super::gl::load()?;
            p.surface_created(gl).map_err(|e| e.to_string())?;
            flush_preview_log(p);
            Ok(())
        })
    }
}

/// `previewSurfaceChanged(h, width, height)` in pixels.
extern "system" fn preview_surface_changed(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    width: jint,
    height: jint,
) {
    // SAFETY: valid env; handle contract of `preview`.
    unsafe {
        guard(env, "previewSurfaceChanged", || {
            let size = |v: jint| u32::try_from(v).unwrap_or(1).max(1);
            preview(handle)?.surface_changed(size(width), size(height));
            Ok(())
        })
    }
}

/// `previewLoad(h, paths, texts, scene): String`: reads the scene with the unsaved texts,
/// rebuilds the preview and returns the scene document JSON.
extern "system" fn preview_load(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    paths: jobjectArray,
    texts: jobjectArray,
    scene: jstring,
) -> jstring {
    // SAFETY: valid env and live references; handle contract of `preview`.
    unsafe {
        let json = guard(env, "previewLoad", || {
            let p = preview(handle)?;
            let overlays = crate::editor::pair_texts(strings(env, paths), strings(env, texts));
            let json = p.load(&overlays, &string(env, scene));
            flush_preview_log(p);
            Ok(json)
        });
        new_string(env, &json)
    }
}

/// `previewOverride(h, index, x, y, w, h, rotation)`: draws one object at a temporary box.
#[allow(clippy::too_many_arguments)]
extern "system" fn preview_override(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    index: jint,
    x: jdouble,
    y: jdouble,
    w: jdouble,
    h: jdouble,
    rotation: jdouble,
) {
    // SAFETY: valid env; handle contract of `preview`.
    unsafe {
        guard(env, "previewOverride", || {
            let p = preview(handle)?;
            let Ok(index) = usize::try_from(index) else {
                p.clear_override();
                return Ok(());
            };
            p.set_override(Override {
                index,
                x,
                y,
                w,
                h,
                rotation,
            });
            Ok(())
        })
    }
}

extern "system" fn preview_clear_override(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; handle contract of `preview`.
    unsafe {
        guard(env, "previewClearOverride", || {
            preview(handle)?.clear_override();
            Ok(())
        })
    }
}

/// `previewReloadFiles(h)`: forgets decoded pictures and fonts; the renderer is made again
/// on the current context, and the next `previewLoad` decodes the files again.
extern "system" fn preview_reload_files(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; handle contract of `preview`.
    unsafe {
        guard(env, "previewReloadFiles", || {
            let p = preview(handle)?;
            p.reload_files();
            let gl = super::gl::load()?;
            p.surface_created(gl).map_err(|e| e.to_string())?;
            flush_preview_log(p);
            Ok(())
        })
    }
}

/// `previewDraw(h, cx, cy, s)`: draws with the editor view (center in game pixels, screen
/// pixels per game pixel).
extern "system" fn preview_draw(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    cx: jdouble,
    cy: jdouble,
    s: jdouble,
) {
    // SAFETY: valid env; handle contract of `preview`.
    unsafe {
        guard(env, "previewDraw", || {
            let p = preview(handle)?;
            p.draw(cx, cy, s);
            flush_preview_log(p);
            Ok(())
        })
    }
}

/// `previewSetGrid(h, step, base, weak, strong, axis, linePx, axisPx)`: the grid drawn under
/// the scene from the next draw; `step` 0 turns it off. Colors are ARGB ints.
#[allow(clippy::too_many_arguments)]
extern "system" fn preview_set_grid(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    step: jdouble,
    base: jdouble,
    weak: jint,
    strong: jint,
    axis: jint,
    line_px: jdouble,
    axis_px: jdouble,
) {
    // SAFETY: valid env; handle contract of `preview`.
    unsafe {
        guard(env, "previewSetGrid", || {
            let p = preview(handle)?;
            // ARGB ints from Kotlin: the bits are the color, the sign means nothing.
            let grid = (step > 0.0).then_some(EditorGrid {
                step,
                base,
                weak: weak as u32,
                strong: strong as u32,
                axis: axis as u32,
                line_px,
                axis_px,
            });
            p.set_grid(grid);
            Ok(())
        })
    }
}

/// `previewDestroy(h)`: frees the preview (its GL objects too, while the context is
/// current); the handle is invalid afterwards.
extern "system" fn preview_destroy(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; `handle` came from `previewCreate` and the Kotlin side zeroes its
    // copy, so it is freed once.
    unsafe {
        guard(env, "previewDestroy", || {
            let ptr = handle as usize as *mut ScenePreview;
            if ptr.is_null() {
                return Ok(());
            }
            let mut p = Box::from_raw(ptr);
            p.destroy();
            flush_preview_log(&mut p);
            Ok(())
        })
    }
}

/// `orientation(h): Int`: the project's orientation the activity applies: 0 portrait,
/// 1 landscape, 2 auto (follows the phone, `fullUser`).
extern "system" fn orientation(env: *mut JNIEnv, _class: jclass, handle: jlong) -> jint {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "orientation", || {
            Ok(match player(handle)?.host.orientation() {
                Orientation::Portrait => 0,
                Orientation::Landscape => 1,
                Orientation::Auto => 2,
            })
        })
    }
}

/// `fpsLimit(h): Int` (0 = no limit).
extern "system" fn fps_limit(env: *mut JNIEnv, _class: jclass, handle: jlong) -> jint {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "fpsLimit", || {
            Ok(jint::try_from(player(handle)?.host.fps_limit()).unwrap_or(jint::MAX))
        })
    }
}

/// `surfaceCreated(h)`: a new EGL context is current on the GL thread.
extern "system" fn surface_created(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "surfaceCreated", || {
            let p = player(handle)?;
            let gl = super::gl::load()?;
            p.host.surface_created(gl);
            p.flush_log();
            Ok(())
        })
    }
}

/// `surfaceChanged(h, width, height)` in pixels.
extern "system" fn surface_changed(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    width: jint,
    height: jint,
) {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "surfaceChanged", || {
            let p = player(handle)?;
            let size = |v: jint| u32::try_from(v).unwrap_or(1).max(1);
            p.host.surface_changed(size(width), size(height));
            p.flush_log();
            Ok(())
        })
    }
}

/// `surfaceDestroyed(h)`: the window surface is going away (the context may stay).
extern "system" fn surface_destroyed(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "surfaceDestroyed", || {
            player(handle)?.host.surface_destroyed();
            Ok(())
        })
    }
}

/// `drawFrame(h): Int`: 0 running, 1 the game asked to exit, 2 stopped by an error.
/// Waits first when `game.fpsLimit` says the next frame is not due yet.
extern "system" fn draw_frame(env: *mut JNIEnv, _class: jclass, handle: jlong) -> jint {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "drawFrame", || {
            let p = player(handle)?;
            if let Some(wait) = p.host.pacing_delay(Instant::now()) {
                std::thread::sleep(wait);
            }
            let status = p.host.draw_frame(Instant::now());
            p.flush_log();
            if status == FrameStatus::Stopped && !p.error_logged {
                p.error_logged = true;
                if let (Some(log), Some(text)) = (&p.run_log, p.host.stop_error()) {
                    log.borrow_mut()
                        .write("error", &ErrorReport::parse(text).to_json());
                }
            }
            Ok(status as jint)
        })
    }
}

extern "system" fn pause(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "pause", || {
            let p = player(handle)?;
            p.host.pause();
            if let Some(audio) = &p.audio {
                audio.pause();
            }
            p.flush_log();
            Ok(())
        })
    }
}

extern "system" fn resume(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "resume", || {
            let p = player(handle)?;
            if let Some(audio) = &p.audio {
                audio.resume();
            }
            p.host.resume();
            p.flush_log();
            Ok(())
        })
    }
}

/// `touch(h, phase, id, x, y)`: one pointer of a `MotionEvent` (phase `TOUCH_*`, pointer
/// id, view pixels).
extern "system" fn touch(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    phase: jint,
    id: jint,
    x: jfloat,
    y: jfloat,
) {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "touch", || {
            player(handle)?.host.touch(phase, id, x, y);
            Ok(())
        })
    }
}

/// `key(h, keyCode)`: a key went down (`KeyEvent.getKeyCode()`).
extern "system" fn key(env: *mut JNIEnv, _class: jclass, handle: jlong, key_code: jint) {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "key", || {
            player(handle)?.host.key(key_code);
            Ok(())
        })
    }
}

/// `back(h): Boolean`: `true` while a game runs (it gets Back as a key event and
/// `func back()`; it quits only through `game.exit`); `false` when no game runs, and the
/// activity should close now (editor runs: also when the game has no `func back()`).
extern "system" fn back(env: *mut JNIEnv, _class: jclass, handle: jlong) -> jboolean {
    // SAFETY: valid env; handle contract of `player`.
    unsafe { guard(env, "back", || Ok(player(handle)?.host.back())) }
}

/// `destroy(h)`: flushes saves and frees the player; the handle is invalid afterwards.
extern "system" fn destroy(env: *mut JNIEnv, _class: jclass, handle: jlong) {
    // SAFETY: valid env; `handle` came from `create` and the Kotlin side zeroes its copy, so
    // it is freed once.
    unsafe {
        guard(env, "destroy", || {
            let ptr = handle as usize as *mut NativePlayer;
            if ptr.is_null() {
                return Ok(());
            }
            let p = Box::from_raw(ptr);
            let NativePlayer {
                audio,
                host,
                assets,
                run_log,
                ..
            } = *p;
            // The stream closes first: its callback renders the game's mixer.
            drop(audio);
            for line in host.destroy() {
                logcat::write_engine_message(&line);
                if let Some(log) = &run_log {
                    log.borrow_mut().write("log", &line);
                }
            }
            if let Some(log) = &run_log {
                log.borrow_mut().write("end", "");
            }
            // The VFS (and its AAssetManager pointer) is gone; the Java object may go too.
            jni!(env, DeleteGlobalRef, assets);
            Ok(())
        })
    }
}

// ---- registration ----------------------------------------------------------------------------

fn method(
    name: &'static std::ffi::CStr,
    sig: &'static std::ffi::CStr,
    f: *mut c_void,
) -> JNINativeMethod {
    JNINativeMethod {
        name: name.as_ptr().cast_mut(),
        signature: sig.as_ptr().cast_mut(),
        fnPtr: f,
    }
}

fn natives() -> Vec<JNINativeMethod> {
    vec![
        method(
            c"create",
            c"(Landroid/content/res/AssetManager;Ljava/lang/String;[Ljava/lang/String;JFZZ)J",
            create as *mut c_void,
        ),
        method(c"orientation", c"(J)I", orientation as *mut c_void),
        method(c"fpsLimit", c"(J)I", fps_limit as *mut c_void),
        method(c"surfaceCreated", c"(J)V", surface_created as *mut c_void),
        method(c"surfaceChanged", c"(JII)V", surface_changed as *mut c_void),
        method(
            c"surfaceDestroyed",
            c"(J)V",
            surface_destroyed as *mut c_void,
        ),
        method(c"drawFrame", c"(J)I", draw_frame as *mut c_void),
        method(c"pause", c"(J)V", pause as *mut c_void),
        method(c"resume", c"(J)V", resume as *mut c_void),
        method(c"touch", c"(JIIFF)V", touch as *mut c_void),
        method(c"key", c"(JI)V", key as *mut c_void),
        method(c"back", c"(J)Z", back as *mut c_void),
        method(c"destroy", c"(J)V", destroy as *mut c_void),
        method(
            c"createFromDir",
            c"(Landroid/content/res/AssetManager;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;JFZZ)J",
            create_from_dir as *mut c_void,
        ),
        method(
            c"errorReport",
            c"(J)Ljava/lang/String;",
            error_report as *mut c_void,
        ),
        method(
            c"checkProject",
            c"(Ljava/lang/String;[Ljava/lang/String;[Ljava/lang/String;)Ljava/lang/String;",
            check_project as *mut c_void,
        ),
        method(
            c"sceneEdit",
            c"(Ljava/lang/String;[Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            scene_edit as *mut c_void,
        ),
        method(
            c"sceneUses",
            c"(Ljava/lang/String;[Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            scene_uses as *mut c_void,
        ),
        method(
            c"previewCreate",
            c"(Landroid/content/res/AssetManager;Ljava/lang/String;)J",
            preview_create as *mut c_void,
        ),
        method(
            c"previewSurfaceCreated",
            c"(J)V",
            preview_surface_created as *mut c_void,
        ),
        method(
            c"previewSurfaceChanged",
            c"(JII)V",
            preview_surface_changed as *mut c_void,
        ),
        method(
            c"previewLoad",
            c"(J[Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            preview_load as *mut c_void,
        ),
        method(
            c"previewOverride",
            c"(JIDDDDD)V",
            preview_override as *mut c_void,
        ),
        method(
            c"previewClearOverride",
            c"(J)V",
            preview_clear_override as *mut c_void,
        ),
        method(
            c"previewReloadFiles",
            c"(J)V",
            preview_reload_files as *mut c_void,
        ),
        method(c"previewDraw", c"(JDDD)V", preview_draw as *mut c_void),
        method(c"previewSetGrid", c"(JDDIIIDD)V", preview_set_grid as *mut c_void),
        method(c"previewDestroy", c"(J)V", preview_destroy as *mut c_void),
        method(
            c"collisionRead",
            c"(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            collision_read as *mut c_void,
        ),
        method(
            c"collisionWrite",
            c"(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            collision_write as *mut c_void,
        ),
        method(
            c"collisionAnalyze",
            c"(Ljava/lang/String;)Ljava/lang/String;",
            collision_analyze as *mut c_void,
        ),
        method(
            c"collisionTraceOpen",
            c"(Ljava/lang/String;Ljava/lang/String;)J",
            collision_trace_open as *mut c_void,
        ),
        method(
            c"collisionTrace",
            c"(JI)Ljava/lang/String;",
            collision_trace as *mut c_void,
        ),
        method(
            c"collisionTraceClose",
            c"(J)V",
            collision_trace_close as *mut c_void,
        ),
        method(c"exportCreate", c"()J", export_create as *mut c_void),
        method(
            c"exportRun",
            c"(JLjava/lang/String;[C[C)Ljava/lang/String;",
            export_run as *mut c_void,
        ),
        method(c"exportProgress", c"(J)I", export_progress_code as *mut c_void),
        method(c"exportCancel", c"(J)V", export_cancel as *mut c_void),
        method(c"exportClose", c"(J)V", export_close as *mut c_void),
        method(
            c"keystoreInspect",
            c"(Ljava/lang/String;[C)Ljava/lang/String;",
            keystore_inspect as *mut c_void,
        ),
        method(
            c"setLanguage",
            c"(Ljava/lang/String;)V",
            set_language as *mut c_void,
        ),
        method(c"language", c"()Ljava/lang/String;", language as *mut c_void),
        method(
            c"keystoreCreate",
            c"(Ljava/lang/String;[CLjava/lang/String;Ljava/lang/String;I)Ljava/lang/String;",
            keystore_create as *mut c_void,
        ),
    ]
}

/// Logs panics to logcat (stderr goes nowhere on Android); unwinding continues to the
/// entry point's `catch_unwind`.
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        logcat::write(
            logcat::Priority::Error,
            logcat::ENGINE_TAG,
            &format!("panic: {info}"),
        );
    }));
}

/// Called by `System.loadLibrary("murka")`.
///
/// # Safety
/// Called by the JVM with its valid `JavaVM`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn JNI_OnLoad(vm: *mut JavaVM, _reserved: *mut c_void) -> jint {
    install_panic_hook();
    let result = catch_unwind(|| {
        let mut env: *mut JNIEnv = std::ptr::null_mut();
        // SAFETY: `vm` is the JVM's valid invocation interface; GetEnv writes a JNIEnv
        // pointer for this (attached) thread.
        unsafe {
            if ((**vm).v1_2.GetEnv)(vm, (&raw mut env).cast(), JNI_VERSION_1_6) != JNI_OK {
                return Err("JNI 1.6 is not available".to_owned());
            }
            // FindClass here uses the class loader of the class that called loadLibrary.
            let class = jni!(env, FindClass, BRIDGE_CLASS.as_ptr());
            if class.is_null() {
                jni!(env, ExceptionClear);
                return Err(format!(
                    "class {} not found",
                    BRIDGE_CLASS.to_string_lossy()
                ));
            }
            let methods = natives();
            let n = jint::try_from(methods.len()).unwrap_or(0);
            let status = jni!(env, RegisterNatives, class, methods.as_ptr(), n);
            jni!(env, DeleteLocalRef, class);
            if status != JNI_OK {
                jni!(env, ExceptionClear);
                return Err(
                    "RegisterNatives failed (a native's signature does not match)".to_owned(),
                );
            }
        }
        Ok(())
    });
    match result {
        Ok(Ok(())) => JNI_VERSION_1_6,
        Ok(Err(message)) => {
            logcat::write(logcat::Priority::Error, logcat::ENGINE_TAG, &message);
            JNI_ERR
        }
        Err(_) => JNI_ERR,
    }
}
