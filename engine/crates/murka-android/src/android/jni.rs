//! JNI entry points of the player (`docs/ARCHITECTURE.md` §13.2).
//!
//! The natives are static methods of the Kotlin object
//! `com.kbs.murkaengine.player.core.NativeBridge`, registered in `JNI_OnLoad` with
//! `RegisterNatives` (no `Java_...` symbol names, so an exported game's package name never
//! matters). A player is a `jlong` handle to a boxed [`NativePlayer`]. Every call except
//! `create` comes from `GLSurfaceView`'s GL thread.
//!
//! Each entry point catches panics and turns them, like `Err` results, into a Java
//! `RuntimeException` (release builds keep `panic = "unwind"` for this).

use std::ffi::{CString, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::time::Instant;

use jni_sys::{
    JNI_ERR, JNI_OK, JNI_VERSION_1_6, JNIEnv, JNINativeMethod, JavaVM, jboolean, jclass, jfloat,
    jint, jlong, jobject, jobjectArray, jstring,
};
use murka_core::manifest::Orientation;
use murka_core::{DefaultFont, DeviceInfo};

use super::aaudio::AudioOutput;
use super::asset_manager::ApkAssets;
use super::ffi::AAssetManager_fromJava;
use crate::assets::{ApkAssetVfs, read_default_font};
use crate::host::{Host, HostConfig};
use crate::logcat::{self, LogcatSink};

/// The Kotlin class that declares the natives (JNI name).
const BRIDGE_CLASS: &std::ffi::CStr = c"com/kbs/murkaengine/player/core/NativeBridge";

/// One running game.
struct NativePlayer {
    /// Sound output; `None` without a usable device (the game then renders its mixer into
    /// nothing). Dropped before `host`, so no callback renders a mixer whose game is gone.
    audio: Option<AudioOutput>,
    host: Host,
    /// Global reference to the Java `AssetManager` behind the asset VFS (keeps it alive).
    assets: jobject,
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

/// Writes the host's pending messages to logcat.
fn flush_log(host: &mut Host) {
    for line in host.take_log() {
        logcat::write_engine_message(&line);
    }
}

// ---- natives ---------------------------------------------------------------------------------

/// `create(assets, saveDir, device: [model, manufacturer, osVersion, cpu], ramMb, dpi,
/// editorRun): Long`. Called on the UI thread or the GL thread; the player must then be used
/// on the GL thread only (the activity queues `create` there).
extern "system" fn create(
    env: *mut JNIEnv,
    _class: jclass,
    asset_manager: jobject,
    save_dir: jstring,
    device: jobjectArray,
    ram_mb: jlong,
    dpi: jfloat,
    editor_run: jboolean,
) -> jlong {
    // SAFETY: the JVM passes a valid env and live references for the duration of the call.
    unsafe {
        guard(env, "create", || {
            if asset_manager.is_null() {
                return Err("create: no AssetManager".to_owned());
            }
            let manager = NonNull::new(AAssetManager_fromJava(env, asset_manager))
                .ok_or("create: AAssetManager_fromJava failed")?;
            let global = jni!(env, NewGlobalRef, asset_manager);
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
            let default_font = match read_default_font(&assets) {
                Ok(font) => DefaultFont::Data(font),
                Err(e) => {
                    logcat::write_engine_message(&format!("warning: {e}; texts are not drawn"));
                    DefaultFont::None
                }
            };
            let config = HostConfig {
                editor_run,
                save_dir: (!save_dir.is_empty()).then(|| PathBuf::from(save_dir)),
                device,
                dpi: f64::from(dpi),
                default_font,
            };
            let opened = ApkAssetVfs::open(assets).and_then(|vfs| {
                logcat::info(&format!(
                    "MurkaEngine {}: opening the packed game ({} files)",
                    crate::VERSION,
                    vfs.index().len()
                ));
                Host::open(Box::new(vfs), config, Box::new(LogcatSink::new()))
            });
            match opened {
                Ok(mut host) => {
                    flush_log(&mut host);
                    let audio =
                        host.take_mixer()
                            .and_then(|mixer| match AudioOutput::open(mixer) {
                                Ok(output) => Some(output),
                                Err(failed) => {
                                    let (e, mixer) = *failed;
                                    logcat::write_engine_message(&format!(
                                        "warning: no sound: {e}; the game runs without it"
                                    ));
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
                    });
                    Ok(Box::into_raw(player) as usize as jlong)
                }
                Err(e) => {
                    jni!(env, DeleteGlobalRef, global);
                    Err(e)
                }
            }
        })
    }
}

/// `orientation(h): Int`: 0 portrait, 1 landscape.
extern "system" fn orientation(env: *mut JNIEnv, _class: jclass, handle: jlong) -> jint {
    // SAFETY: valid env; handle contract of `player`.
    unsafe {
        guard(env, "orientation", || {
            Ok(match player(handle)?.host.orientation() {
                Orientation::Portrait => 0,
                Orientation::Landscape => 1,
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
            flush_log(&mut p.host);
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
            flush_log(&mut p.host);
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
            flush_log(&mut p.host);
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
            flush_log(&mut p.host);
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
            flush_log(&mut p.host);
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
/// activity should close now.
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
            } = *p;
            // The stream closes first: its callback renders the game's mixer.
            drop(audio);
            for line in host.destroy() {
                logcat::write_engine_message(&line);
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
            c"(Landroid/content/res/AssetManager;Ljava/lang/String;[Ljava/lang/String;JFZ)J",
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
