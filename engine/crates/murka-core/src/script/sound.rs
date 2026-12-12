//! Sounds for scripts (`docs/engine-api.md` §2.4, §13): `load.audio`, the `audio` module
//! (`audio.play`, `audio.volume`, `audio.Name`) and the `Sound` value with `play`, `pause`,
//! `resume`, `stop` and `volume` (also `.volume.smooth`). The sounds themselves live in
//! [`crate::audio::AudioState`].

use murka_i18n::t;
use murka_lang::{
    LockType, NativeClassDesc, NativeHandle, NativeHooks, NativeRef, RuntimeError, Value, Vm,
};

use super::modules::project_file;
use super::objects::ids;
use super::values::{arg_text, check_range, err, number};
use crate::audio::{FadeTarget, VOLUME_MAX};
use crate::classdb::{Range, ResKind};
use crate::engine::World;
use crate::value::DataValue;

const VOLUME_RANGE: Range = Range::PERCENT;

/// Under a wrong volume: volumes are percent.
fn percent_note() -> String {
    t!(CoreSoundNotePercent)
}

/// The `Sound` value of sound `index`.
fn sound_value(vm: &mut Vm<World>, w: &World, index: usize) -> Result<Value, RuntimeError> {
    let class = ids(w)?.sound;
    vm.new_native_object(class, NativeHandle(index as u64))
}

/// The sound index behind a `Sound` value.
fn sound_index(w: &World, r: NativeRef) -> Result<usize, RuntimeError> {
    let i = usize::try_from(r.handle.0).map_err(|_| err(t!(CoreInternalBadSound)))?;
    w.audio
        .sound(i)
        .map(|_| i)
        .ok_or_else(|| err(t!(CoreInternalUnknownSound)))
}

/// The receiver of a `Sound` method (`args[0]`).
fn receiver(vm: &Vm<World>, w: &World, args: &[Value]) -> Result<usize, RuntimeError> {
    let r = args
        .first()
        .and_then(|&v| vm.native_ref(v))
        .ok_or_else(|| err(t!(CoreInternalNoSound)))?;
    sound_index(w, r)
}

/// The optional "repeat forever" argument `i` (`audio.play("Music", true)`).
fn loop_arg(vm: &Vm<World>, args: &[Value], i: usize) -> Result<bool, RuntimeError> {
    match args.get(i).copied() {
        None | Some(Value::Nil) => Ok(false),
        Some(Value::Bool(b)) => Ok(b),
        Some(other) => Err(RuntimeError::bad_argument(
            i,
            &t!(CoreArgLoopForever),
            vm.type_name(other),
        )),
    }
}

/// `load.audio(name, path)`.
pub(crate) fn load_audio(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let name = arg_text(vm, args, 1)?;
    if name.is_empty() {
        return Err(err(t!(CoreSoundNeedsName)).with_usage());
    }
    let path_value = args.get(2).copied().unwrap_or(Value::Nil);
    let text = vm.as_str(path_value).map(str::to_owned).ok_or_else(|| {
        RuntimeError::bad_argument(2, &t!(CoreArgFilePath), vm.type_name(path_value))
    })?;
    let path = project_file(w.vfs(), &text, ResKind::Audio, "load.audio")
        .map_err(|(message, hints)| err(message).with_usage().with_hints(hints))?;
    let vfs = w.vfs_rc();
    // Read and decoded now, so a broken file is an error of this line.
    let index = w
        .audio
        .load_named(vfs.as_ref(), &name, &path)
        .map_err(|m| err(m).with_usage().with_hints([format_note()]))?;
    sound_value(vm, w, index)
}

fn format_note() -> String {
    t!(CoreSoundNoteFormats)
}

/// A text that names a file rather than a sound: it has a sound file's extension.
fn looks_like_path(text: &str) -> bool {
    text.rsplit_once('.').is_some_and(|(_, ext)| {
        ResKind::Audio
            .extensions()
            .contains(&ext.to_ascii_lowercase().as_str())
    })
}

/// `audio.play(nameOrPath, repeat = false)`.
fn audio_play(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    let what = arg_text(vm, args, 1)?;
    let looped = loop_arg(vm, args, 2)?;
    let index = match w.audio.find(&what) {
        Some(i) => i,
        None if looks_like_path(&what) => {
            let path = project_file(w.vfs(), &what, ResKind::Audio, "audio.play")
                .map_err(|(message, hints)| err(message).with_usage().with_hints(hints))?;
            let vfs = w.vfs_rc();
            w.audio
                .load_path(vfs.as_ref(), &path)
                .map_err(|m| err(m).with_usage().with_hints([format_note()]))?
        }
        None => return Err(no_sound(vm, w, &what, true)),
    };
    w.audio.play(index, looped);
    Ok(Value::Nil)
}

/// "there is no sound named 'X'" with the close names and how to load one. `call` is true
/// for `audio.play("X")` (the VM adds its usage).
fn no_sound(vm: &Vm<World>, w: &World, name: &str, call: bool) -> RuntimeError {
    let names: Vec<&str> = w.audio.names().collect();
    let close = murka_lang::docs::close_matches(name, names.iter().copied(), |_| false);
    let message = match close.first() {
        Some(c) => t!(CoreSoundNoSoundDidYouMean, name = name, suggestion = c),
        None => t!(CoreSoundNoSound, name = name),
    };
    let mut hints = Vec::new();
    if close.is_empty() {
        hints.push(t!(
            CoreSoundNoteLoadFirst,
            name = name,
            file = name.to_ascii_lowercase()
        ));
    }
    if call {
        hints.push(t!(CoreSoundNotePlayFile));
    }
    let _ = vm;
    let e = err(message).with_hints(hints);
    if call { e.with_usage() } else { e }
}

/// `audio.Name`: the sound named `Name` (`engine-api.md` §2.4).
fn audio_member(
    vm: &mut Vm<World>,
    w: &mut World,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let Some(name) = vm.as_str(name).map(str::to_owned) else {
        return Ok(None);
    };
    if let Some(i) = w.audio.find(&name) {
        return sound_value(vm, w, i).map(Some);
    }
    if let Some(doc) = vm.docs().mistake("audio", &name) {
        // `audio.playSound("Jump")` → `audio.play("Jump")`.
        return Err(err(t!(
            CoreSoundAudioNoMember,
            name = name,
            summary = doc.summary
        ))
        .with_hints(murka_lang::docs::mistake_hints(doc)));
    }
    Err(no_sound(vm, w, &name, false).with_hints([t!(CoreSoundNoteAudioMembers)]))
}

/// `audio.Name = ...`.
fn audio_set_member(
    vm: &mut Vm<World>,
    _: &mut World,
    _: NativeRef,
    name: Value,
    _: Value,
) -> Result<bool, RuntimeError> {
    let name = vm.as_str(name).unwrap_or("?").to_owned();
    Err(err(t!(CoreSoundCannotSet, name = name)).with_hints([
        t!(CoreSoundUsageLoad, name = name),
        t!(
            CoreSoundExampleLoad,
            name = name,
            file = name.to_ascii_lowercase()
        ),
    ]))
}

/// A new volume set by a script: a number, 0–100 when the run stops on errors (else
/// clamped by [`crate::audio::AudioState`]). `0.5` gets a warning: it is almost silent.
fn volume_arg(
    vm: &Vm<World>,
    w: &mut World,
    v: Value,
    key: &str,
    label: &str,
) -> Result<f64, RuntimeError> {
    let hints = || {
        let mut h = super::docs::doc_hints(key);
        h.push(percent_note());
        h
    };
    let volume = number(vm, v, label).map_err(|e| e.with_hints(hints()))?;
    check_range(
        w,
        label,
        Some(VOLUME_RANGE),
        &DataValue::Float(volume),
        hints,
    )?;
    warn_fraction(w, label, volume);
    Ok(volume)
}

/// `volume = 0.5` (a habit from engines where 1 is full) is half a percent: say so once.
fn warn_fraction(w: &mut World, key: &str, volume: f64) {
    if volume > 0.0 && volume <= 1.0 && !w.audio.warned_fraction {
        w.audio.warned_fraction = true;
        w.audio.warnings.push(t!(
            CoreSoundFractionWarning,
            key = key,
            volume = volume,
            suggested = volume * VOLUME_MAX
        ));
    }
}

/// `obj.volume.smooth = to, seconds` of a sound or of `audio`: `true` if `object` is one of
/// them (the tween hook goes on with object properties otherwise).
pub(crate) fn smooth_volume(
    vm: &mut Vm<World>,
    w: &mut World,
    object: Value,
    property: &str,
    targets: &[Value],
    seconds: f64,
) -> Result<bool, RuntimeError> {
    let Some(r) = vm.native_ref(object) else {
        return Ok(false);
    };
    let sound = ids(w)?.sound;
    let (target, key) = if r.class == sound && r.part.is_none() {
        (FadeTarget::Sound(sound_index(w, r)?), "Sound.volume")
    } else if r.part.is_none() && vm.native_class_name(r.class) == Some("audio") {
        (FadeTarget::Master, "audio.volume")
    } else {
        return Ok(false);
    };
    if property != "volume" {
        let message = if key == "audio.volume" {
            t!(CoreSoundCannotSmoothAudio, property = property)
        } else {
            t!(CoreSoundCannotSmoothSound, property = property)
        };
        return Err(err(message).with_hints([t!(CoreSoundNoteOnlyVolume)]));
    }
    let usage = || vec![t!(CoreSoundUsageSmooth), t!(CoreSoundExampleSmooth)];
    let [to] = targets else {
        return Err(err(t!(CoreSoundSmoothNeedsOne)).with_hints(usage()));
    };
    let to = number(vm, *to, &t!(CoreValueWhatSmoothVolume)).map_err(|e| e.with_hints(usage()))?;
    let name = if key == "audio.volume" {
        "audio.volume.smooth"
    } else {
        "volume.smooth"
    };
    check_range(w, name, Some(VOLUME_RANGE), &DataValue::Float(to), || {
        let mut h = usage();
        h.push(percent_note());
        h
    })?;
    warn_fraction(w, name, to);
    w.audio.fade(target, to, seconds);
    Ok(true)
}

fn sound_to_string(
    _: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
) -> Result<Option<String>, RuntimeError> {
    let i = sound_index(w, r)?;
    Ok(w.audio.sound(i).map(|s| match &s.name {
        Some(name) => format!("<Sound \"{name}\">"),
        None => format!("<Sound \"{}\">", s.path),
    }))
}

/// The `Sound` value type (`load.audio` gives one; `audio.Jump` is one).
pub(crate) fn sound_class() -> NativeClassDesc<World> {
    NativeClassDesc::<World>::new("Sound")
        .property(
            "volume",
            LockType::Any,
            |_, w, r| {
                let i = sound_index(w, r)?;
                Ok(Value::Float(w.audio.volume(FadeTarget::Sound(i))))
            },
            Some(|vm, w, r, v| {
                let i = sound_index(w, r)?;
                let volume = volume_arg(vm, w, v, "Sound.volume", "volume")?;
                w.audio.set_volume(FadeTarget::Sound(i), volume);
                Ok(())
            }),
        )
        .method("play", 0, Some(1), |vm, w, args| {
            let i = receiver(vm, w, args)?;
            let looped = loop_arg(vm, args, 1)?;
            w.audio.play(i, looped);
            Ok(Value::Nil)
        })
        .method("pause", 0, Some(0), |vm, w, args| {
            let i = receiver(vm, w, args)?;
            w.audio.pause(i);
            Ok(Value::Nil)
        })
        .method("resume", 0, Some(0), |vm, w, args| {
            let i = receiver(vm, w, args)?;
            w.audio.resume(i);
            Ok(Value::Nil)
        })
        .method("stop", 0, Some(0), |vm, w, args| {
            let i = receiver(vm, w, args)?;
            w.audio.stop(i);
            Ok(Value::Nil)
        })
        .hooks(NativeHooks {
            to_string: Some(sound_to_string),
            ..NativeHooks::default()
        })
}

/// The `audio` module.
pub(crate) fn audio_module() -> NativeClassDesc<World> {
    NativeClassDesc::<World>::new("audio")
        .property(
            "volume",
            LockType::Any,
            |_, w, _| Ok(Value::Float(w.audio.volume(FadeTarget::Master))),
            Some(|vm, w, _, v| {
                let volume = volume_arg(vm, w, v, "audio.volume", "audio.volume")?;
                w.audio.set_volume(FadeTarget::Master, volume);
                Ok(())
            }),
        )
        .method("play", 1, Some(2), audio_play)
        .hooks(NativeHooks {
            get_member: Some(audio_member),
            set_member: Some(audio_set_member),
            ..NativeHooks::default()
        })
}

/// The literal-argument check of `audio.play("sounds/hit.ogg")` for `murka check`: a text
/// with a sound file's extension must be a project file (a name is checked when it runs).
pub(crate) fn play_path_problem(
    vfs: &dyn crate::vfs::Vfs,
    text: &str,
) -> Option<(String, Vec<String>)> {
    if !looks_like_path(text) {
        return None;
    }
    project_file(vfs, text, ResKind::Audio, "audio.play").err()
}
