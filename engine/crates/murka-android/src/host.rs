//! The Android host of one game (`docs/ARCHITECTURE.md` §13.3): turns the calls of
//! `GLSurfaceView` and the activity (surface created / changed, frame, pause, resume,
//! touches, keys, back, destroy) into [`Player`] calls, paces frames for `game.fpsLimit` and collects log lines.
//!
//! No JNI or NDK code lives here, so the logic is unit-tested on the desktop; `android::jni`
//! is a thin layer over it. Every method runs on the GL thread (debug builds check it).

use murka_i18n::t;
use std::path::PathBuf;
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use murka_core::input::KEY_BACK;
use murka_core::manifest::Orientation;
use murka_core::{DefaultFont, DeviceInfo, GameConfig, GameError, OutputSink, TouchPhase, Vfs};
use murka_runtime::{FrameClock, FramePacer, Player};

/// Script timeout of editor runs (exported games have none, `ARCHITECTURE.md` §20 D10).
const EDITOR_SCRIPT_TIMEOUT: Duration = Duration::from_secs(5);

/// A frame due less than this ahead starts right away (the swap waits for vsync anyway).
const PACING_SLACK: Duration = Duration::from_millis(2);

/// How a game is started.
#[derive(Clone, Debug, Default)]
pub struct HostConfig {
    /// Editor runs stop at the first script error and limit script calls to 5 s; exported
    /// games log errors and go on (D9, D10).
    pub editor_run: bool,
    /// "Run with collision outlines" (`docs/collision-editor.md` §9): the outline of every
    /// physics body is drawn over the game. Editor runs only.
    pub physics_debug: bool,
    /// Where `save.data` keeps its file (app-private storage).
    pub save_dir: Option<PathBuf>,
    pub device: DeviceInfo,
    /// Physical density (`screen.dpi`); 0 or less keeps the default.
    pub dpi: f64,
    /// The default font: from the APK's assets on Android (`assets::read_default_font`);
    /// desktop tests search the engine's source tree.
    pub default_font: DefaultFont,
}

/// What the activity should do after a frame (the `drawFrame` result).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum FrameStatus {
    Running = 0,
    /// `game.exit`: saves are flushed; the activity finishes.
    Exit = 1,
    /// A script error stopped the game (editor runs, or a compile error); the last frame
    /// stays on the screen and the error is in the log.
    Stopped = 2,
}

/// `NativeBridge.TOUCH_*` (Kotlin), the phases of `touch(...)`.
pub const TOUCH_DOWN: i32 = 0;
pub const TOUCH_MOVE: i32 = 1;
pub const TOUCH_UP: i32 = 2;
pub const TOUCH_CANCEL: i32 = 3;

fn touch_phase(code: i32) -> Option<TouchPhase> {
    match code {
        TOUCH_DOWN => Some(TouchPhase::Down),
        TOUCH_MOVE => Some(TouchPhase::Move),
        TOUCH_UP => Some(TouchPhase::Up),
        TOUCH_CANCEL => Some(TouchPhase::Cancel),
        _ => None,
    }
}

/// The `input(event)` key name of an Android key code (`android.view.KeyEvent`), for
/// keyboards and gamepads; Back comes through [`Host::back`] instead.
pub fn key_name(code: i32) -> Option<&'static str> {
    const LETTERS: [&str; 26] = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t", "u", "v", "w", "x", "y", "z",
    ];
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    Some(match code {
        // KEYCODE_0..KEYCODE_9
        7..=16 => DIGITS[usize::try_from(code - 7).ok()?],
        19 => "up",    // DPAD_UP
        20 => "down",  // DPAD_DOWN
        21 => "left",  // DPAD_LEFT
        22 => "right", // DPAD_RIGHT
        23 => "enter", // DPAD_CENTER
        // KEYCODE_A..KEYCODE_Z
        29..=54 => LETTERS[usize::try_from(code - 29).ok()?],
        62 => "space",
        66 => "enter",
        _ => return None,
    })
}

pub struct Host {
    player: Player,
    started: bool,
    stopped: bool,
    /// Editor run (set by the editor through the activity's intent only): Back leaves the
    /// game when it has no `func back()`.
    editor_run: bool,
    paused: bool,
    has_surface: bool,
    clock: FrameClock,
    pacer: FramePacer,
    /// Engine messages for logcat (errors, warnings, lifecycle notes).
    log: Vec<String>,
    /// The rendered error that stopped the game (the editor run's error screen).
    stop_error: Option<String>,
    thread: ThreadId,
}

impl Host {
    /// Opens the project; nothing runs before the first `surface_changed` (the scene script
    /// must see the real screen size).
    pub fn open(
        vfs: Box<dyn Vfs>,
        config: HostConfig,
        output: Box<dyn OutputSink>,
    ) -> Result<Host, String> {
        let game_config = GameConfig {
            stop_on_error: config.editor_run,
            script_timeout: config.editor_run.then_some(EDITOR_SCRIPT_TIMEOUT),
            physics_debug: config.editor_run && config.physics_debug,
            save_dir: config.save_dir,
            default_font: config.default_font,
            ..GameConfig::default()
        };
        let mut player = Player::open(vfs, game_config).map_err(|e| e.render())?;
        player.game_mut().set_output(output);
        player.set_device(config.device);
        if config.dpi > 0.0 {
            player.set_dpi(config.dpi);
        }
        Ok(Host {
            player,
            started: false,
            stopped: false,
            editor_run: config.editor_run,
            paused: false,
            has_surface: false,
            clock: FrameClock::default(),
            pacer: FramePacer::new(),
            log: Vec::new(),
            stop_error: None,
            thread: std::thread::current().id(),
        })
    }

    fn check_thread(&self) {
        debug_assert_eq!(
            self.thread,
            std::thread::current().id(),
            "player calls must come from the GL thread"
        );
    }

    pub fn player(&self) -> &Player {
        &self.player
    }

    /// `display.orientation` of the project: the activity locks the screen to portrait or
    /// landscape, or lets it follow the phone for `Auto` (`screen.orientation` then reports
    /// the current one, from the surface size).
    pub fn orientation(&self) -> Orientation {
        self.player.game().world().manifest().display.orientation
    }

    /// `game.fpsLimit` (0 = no limit); the activity hints the display's frame rate with it.
    pub fn fps_limit(&self) -> u32 {
        self.player.fps_limit()
    }

    /// A new GL context is current (the first one, or one after the old was lost).
    pub fn surface_created(&mut self, gl: glow::Context) {
        self.check_thread();
        let again = self.player.renderer().is_some();
        match self.player.surface_created(gl) {
            Ok(()) => {
                if let Some(r) = self.player.renderer() {
                    let what = if again {
                        "GL context recreated, textures reloaded"
                    } else {
                        "GL context"
                    };
                    self.log.push(format!("{what}: {}", r.describe()));
                }
                self.has_surface = true;
            }
            Err(e) => {
                self.log.push(format!(
                    "error: {}",
                    t!(CliRunRendererSetup, error = e.to_string())
                ));
                self.stopped = true;
            }
        }
        self.reset_timing();
    }

    /// The surface has a (new) size in pixels. The first call starts the game.
    pub fn surface_changed(&mut self, width: u32, height: u32) {
        self.check_thread();
        self.player.surface_changed(width.max(1), height.max(1));
        if !self.started {
            self.started = true;
            let started = self.player.start();
            self.collect_log();
            if let Err(e) = started {
                self.fail(e);
            }
            self.reset_timing();
        }
    }

    /// The surface is gone (the context may survive: `setPreserveEGLContextOnPause`).
    pub fn surface_destroyed(&mut self) {
        self.check_thread();
        self.has_surface = false;
    }

    /// How long to wait before the next frame for `game.fpsLimit` (`None`: run now).
    pub fn pacing_delay(&self, now: Instant) -> Option<Duration> {
        let due = self.pacer.next_frame()?;
        let wait = due.checked_duration_since(now)?;
        (wait > PACING_SLACK).then_some(wait)
    }

    /// One frame: game update (unless paused or stopped) and drawing into the current
    /// framebuffer. Always draws, because `GLSurfaceView` swaps after every call.
    pub fn draw_frame(&mut self, now: Instant) -> FrameStatus {
        self.check_thread();
        let dt = self.clock.tick_paced(now, self.player.fps_limit());
        self.pacer.frame_started(now, self.player.fps_limit());
        if self.started && !self.stopped && !self.paused {
            let result = self.player.update(dt);
            self.collect_log();
            if let Err(e) = result {
                self.fail(e);
            }
        }
        self.player.render();
        self.collect_log();
        if self.player.exit_requested() {
            self.flush_saves();
            return FrameStatus::Exit;
        }
        if self.stopped {
            FrameStatus::Stopped
        } else {
            FrameStatus::Running
        }
    }

    /// The game's mixer, for the AAudio output (see [`murka_core::Game::take_mixer`]).
    pub fn take_mixer(&mut self) -> Option<murka_audio::Mixer> {
        self.player.game_mut().take_mixer()
    }

    /// Gives the mixer back when no audio device could be opened.
    pub fn return_mixer(&mut self, mixer: murka_audio::Mixer) {
        self.player.game_mut().return_mixer(mixer);
    }

    /// The activity is paused: game time and sounds stop, saves are written.
    pub fn pause(&mut self) {
        self.check_thread();
        self.paused = true;
        self.player.game_mut().set_audio_paused(true);
        // A finger that is down now may lift while paused with nobody to tell us: cancel
        // every finger (processed in the first frame after resume).
        if self.started && !self.stopped {
            self.player.touch(TouchPhase::Cancel, 0, 0.0, 0.0);
        }
        self.flush_saves();
    }

    /// The activity is back: no huge `dt` for the first frame.
    pub fn resume(&mut self) {
        self.check_thread();
        self.paused = false;
        self.player.game_mut().set_audio_paused(false);
        self.reset_timing();
    }

    /// A touch from `GameView.onTouchEvent`: `phase` is one of the `TOUCH_*` codes,
    /// `x`/`y` are view pixels (the view covers the surface). Ignored while no game runs.
    pub fn touch(&mut self, phase: i32, id: i32, x: f32, y: f32) {
        self.check_thread();
        let Some(phase) = touch_phase(phase) else {
            return;
        };
        if self.started && !self.stopped {
            self.player
                .touch(phase, i64::from(id), f64::from(x), f64::from(y));
        }
    }

    /// A key went down (`KeyEvent.getKeyCode()`); keys without a name are ignored.
    pub fn key(&mut self, key_code: i32) {
        self.check_thread();
        if let (Some(name), true) = (key_name(key_code), self.started && !self.stopped) {
            self.player.key(name);
        }
    }

    /// Back gesture or key. While the game runs it gets a `"back"` key event in the next
    /// frame (`input(event)` and `func back()`); the game never ends by itself (it calls
    /// `game.exit`), and this returns `true` so the system does not finish the activity.
    /// Without a running game (not started yet, or stopped by an error) it returns `false`
    /// and the activity closes at once. Editor runs (`editor_run`) also return `false` when
    /// the game defines no `func back()` (decided per press: a scene change may change it),
    /// so Back returns to the editor; exported games never do this.
    pub fn back(&mut self) -> bool {
        self.check_thread();
        if !self.started || self.stopped {
            return false;
        }
        if self.editor_run && !self.player.game().has_back_handler() {
            return false;
        }
        self.player.key(KEY_BACK);
        true
    }

    /// The activity is destroyed. GL objects are not deleted: the context may not be
    /// current any more, and it dies with `GLSurfaceView`'s thread anyway.
    pub fn destroy(mut self) -> Vec<String> {
        self.check_thread();
        self.flush_saves();
        self.player.surface_lost();
        self.take_log()
    }

    /// Engine messages since the last call.
    pub fn take_log(&mut self) -> Vec<String> {
        self.collect_log();
        std::mem::take(&mut self.log)
    }

    fn collect_log(&mut self) {
        self.log.extend(self.player.take_log());
    }

    fn fail(&mut self, e: GameError) {
        let text = e.render();
        // Script errors are already in the game's log (with their trace).
        if !matches!(e, GameError::Script(_)) {
            // An engine error such as "cannot read project.mproj" has a translated text and
            // no label; the console tells errors by the English `error:` (`logcat::priority_of`).
            if crate::logcat::priority_of(&text) == crate::logcat::Priority::Info {
                self.log.push(format!("error: {text}"));
            } else {
                self.log.push(text.clone());
            }
        }
        if self.stop_error.is_none() {
            self.stop_error = Some(text);
        }
        self.log
            .push(format!("error: {}", t!(CliPlayerGameStopped)));
        self.stopped = true;
    }

    fn flush_saves(&mut self) {
        if let Err(e) = self.player.game_mut().flush_saves() {
            self.log.push(format!("error: {e}"));
        }
    }

    fn reset_timing(&mut self) {
        self.clock = FrameClock::default();
        self.pacer = FramePacer::new();
    }

    /// The rendered error that stopped the game (`None` while it runs or after `game.exit`).
    pub fn stop_error(&self) -> Option<&str> {
        self.stop_error.as_deref()
    }

    pub fn has_surface(&self) -> bool {
        self.has_surface
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use murka_core::MemoryVfs;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Capture(Rc<RefCell<String>>);

    impl OutputSink for Capture {
        fn write(&mut self, text: &str) {
            self.0.borrow_mut().push_str(text);
        }
    }

    fn project(main: &str, orientation: &str) -> MemoryVfs {
        MemoryVfs::new()
            .with_file(
                "project.mproj",
                format!(
                    "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\nmainScene = \"Main\"\n\
                     scenes = {{Main: {{script: res(\"main.murka\")}}}}\n\
                     display = {{width: 720, height: 1280, stretch: \"expand\", orientation: \"{orientation}\"}}\n"
                ),
            )
            .unwrap()
            .with_file("main.murka", main)
            .unwrap()
    }

    fn host(main: &str, editor_run: bool) -> (Host, Capture) {
        let out = Capture::default();
        let config = HostConfig {
            editor_run,
            device: DeviceInfo {
                model: "Pixel 7".into(),
                os: "Android".into(),
                ram_mb: 8000,
                ..DeviceInfo::default()
            },
            dpi: 420.0,
            ..HostConfig::default()
        };
        let h = Host::open(
            Box::new(project(main, "landscape")),
            config,
            Box::new(out.clone()),
        )
        .unwrap();
        (h, out)
    }

    #[test]
    fn collision_outlines_only_in_editor_runs() {
        for (editor_run, wanted) in [(true, true), (false, false)] {
            let config = HostConfig {
                editor_run,
                physics_debug: true,
                ..HostConfig::default()
            };
            let h = Host::open(
                Box::new(project("", "landscape")),
                config,
                Box::new(Capture::default()),
            )
            .unwrap();
            assert_eq!(h.player().game().physics_debug(), wanted);
        }
    }

    #[test]
    fn starts_on_the_first_surface_size_and_runs_frames() {
        let (mut h, out) = host(
            "print(screen.width, screen.dpi, device.model, hardware.ram)\nfunc update(dt)\n    print(dt)\nend\n",
            false,
        );
        assert_eq!(h.orientation(), Orientation::Landscape);
        assert_eq!(h.fps_limit(), 60);
        let t0 = Instant::now();
        // Frames before the surface size only draw (no game yet).
        assert_eq!(h.draw_frame(t0), FrameStatus::Running);
        assert!(out.0.borrow().is_empty());
        h.surface_changed(1280, 720);
        h.surface_changed(1280, 720); // a second call does not start again
        assert_eq!(h.draw_frame(t0), FrameStatus::Running);
        assert_eq!(
            h.draw_frame(t0 + Duration::from_millis(20)),
            FrameStatus::Running
        );
        h.player.game_mut().vm().flush_output();
        assert_eq!(
            *out.0.borrow(),
            "2275.5555555555557 420.0 Pixel 7 8000\n0.0\n0.02\n"
        );
        assert!(!h.has_surface());
    }

    #[test]
    fn auto_orientation_follows_the_surface() {
        let out = Capture::default();
        let main =
            "func update(dt)\n    print(screen.orientation, screen.width, screen.height)\nend\n";
        let mut h = Host::open(
            Box::new(project(main, "auto")),
            HostConfig::default(),
            Box::new(out.clone()),
        )
        .unwrap();
        assert_eq!(h.orientation(), Orientation::Auto);
        let t0 = Instant::now();
        h.surface_changed(1080, 1920);
        h.draw_frame(t0);
        // The phone turns: the activity is not recreated, the surface just changes size.
        h.surface_changed(1920, 1080);
        h.draw_frame(t0 + Duration::from_millis(16));
        h.player.game_mut().vm().flush_output();
        assert_eq!(
            *out.0.borrow(),
            "portrait 720.0 1280.0\nlandscape 1280.0 720.0\n"
        );
    }

    #[test]
    fn pause_cancels_every_finger() {
        let (mut h, out) = host("func update(dt)\n    print(touch.pressed)\nend\n", false);
        let t0 = Instant::now();
        h.surface_changed(720, 1280);
        h.touch(0, 0, 100.0, 100.0);
        h.draw_frame(t0);
        h.pause();
        h.resume();
        h.draw_frame(t0 + Duration::from_secs(1));
        h.player.game_mut().vm().flush_output();
        assert_eq!(*out.0.borrow(), "true\nfalse\n");
        assert!(h.destroy().is_empty());
    }

    #[test]
    fn pause_stops_game_time_and_resume_resets_dt() {
        let (mut h, out) = host("func update(dt)\n    print(dt)\nend\n", false);
        let t0 = Instant::now();
        h.surface_changed(720, 1280);
        h.draw_frame(t0);
        h.pause();
        h.draw_frame(t0 + Duration::from_secs(5));
        h.resume();
        h.draw_frame(t0 + Duration::from_secs(10));
        h.player.game_mut().vm().flush_output();
        // The frame while paused did not run; the first frame after resume has dt 0.
        assert_eq!(*out.0.borrow(), "0.0\n0.0\n");
        assert!(h.destroy().is_empty());
    }

    #[test]
    fn errors_stop_editor_runs_and_exit_finishes() {
        let (mut h, _) = host(
            "func update(dt)\n    var a = [1]\n    print(a[5])\nend\n",
            true,
        );
        h.surface_changed(720, 1280);
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Stopped);
        let log = h.take_log().join("");
        assert!(
            log.contains("main.murka:3") && log.contains("stopped"),
            "{log}"
        );
        let report = crate::error_report::ErrorReport::parse(h.stop_error().unwrap());
        assert_eq!((report.file.as_str(), report.line), ("main.murka", 3));
        // Exported games log the error and go on.
        let (mut h, _) = host(
            "func update(dt)\n    var a = [1]\n    print(a[5])\nend\n",
            false,
        );
        h.surface_changed(720, 1280);
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Running);
        assert!(h.take_log().join("").contains("main.murka:3"));
        assert_eq!(h.stop_error(), None);
        // Compile errors stop every game.
        let (mut h, _) = host("func (\n", false);
        h.surface_changed(720, 1280);
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Stopped);
        let report = crate::error_report::ErrorReport::parse(h.stop_error().unwrap());
        assert_eq!(report.file, "main.murka");
        let (mut h, _) = host("game.exit\n", false);
        h.surface_changed(720, 1280);
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Exit);
    }

    #[test]
    fn touches_keys_and_back() {
        let (mut h, out) = host(
            "create.Square(\"B\", 0, 0, 100, 100)\nfunc pressed(\"B\")\n    print(\"pressed\", event.id)\nend\n\
             func input(event)\n    if event.type == \"key\" then\n        print(event.key)\n    end\nend\n\
             func back()\n    print(\"back()\")\nend\n",
            false,
        );
        // Before the game starts, touches and Back do nothing (Back closes at once).
        h.touch(TOUCH_DOWN, 0, 640.0, 360.0);
        assert!(!h.back());
        h.surface_changed(1280, 720);
        let t0 = Instant::now();
        // Landscape 1280×720 showing a portrait design with `expand`: the center pixel is
        // the game's center.
        h.touch(TOUCH_DOWN, 5, 640.0, 360.0);
        h.touch(99, 5, 0.0, 0.0); // unknown phase: ignored
        h.key(21); // DPAD_LEFT
        h.key(3); // HOME: no name, ignored
        assert_eq!(h.draw_frame(t0), FrameStatus::Running);
        h.touch(TOUCH_UP, 5, 640.0, 360.0);
        // The game runs, so the system must not finish the activity.
        assert!(h.back());
        assert_eq!(h.draw_frame(t0), FrameStatus::Running);
        h.player.game_mut().vm().flush_output();
        assert_eq!(*out.0.borrow(), "pressed 5\nleft\nback\nback()\n");

        // A game without func back() ignores Back, but still owns it.
        let (mut h, _) = host("print(1)\n", false);
        h.surface_changed(720, 1280);
        assert!(h.back());
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Running);
        // func back() with game.exit ends the game.
        let (mut h, _) = host("func back()\n    game.exit\nend\n", false);
        h.surface_changed(720, 1280);
        assert!(h.back());
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Exit);
        // A stopped game cannot answer: the activity closes at once.
        let (mut h, _) = host("func (\n", true);
        h.surface_changed(720, 1280);
        assert!(!h.back());
    }

    #[test]
    fn editor_run_back_leaves_without_back_handler() {
        // Editor run, no func back(): Back returns to the editor.
        let (mut h, _) = host("print(1)\n", true);
        h.surface_changed(720, 1280);
        assert!(!h.back());
        // A function that is not the `back` handler does not count (nor a key read).
        let (mut h, _) = host(
            "func input(event)\n    if event.key == \"back\" then\n        print(1)\n    end\nend\nfunc goBack()\nend\n",
            true,
        );
        h.surface_changed(720, 1280);
        assert!(!h.back());
        // Editor run with func back(): the game owns Back.
        let (mut h, _) = host("func back()\n    print(1)\nend\n", true);
        h.surface_changed(720, 1280);
        assert!(h.back());
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Running);
        // Exported game (no editor_run) never leaves by itself.
        let (mut h, _) = host("print(1)\n", false);
        h.surface_changed(720, 1280);
        assert!(h.back());
    }

    #[test]
    fn android_key_names() {
        assert_eq!(key_name(7), Some("0"));
        assert_eq!(key_name(16), Some("9"));
        assert_eq!(key_name(29), Some("a"));
        assert_eq!(key_name(54), Some("z"));
        assert_eq!(key_name(62), Some("space"));
        assert_eq!(key_name(22), Some("right"));
        assert_eq!(key_name(4), None); // BACK goes through back()
        assert_eq!(key_name(-1), None);
        assert_eq!(touch_phase(TOUCH_CANCEL), Some(TouchPhase::Cancel));
        assert_eq!(touch_phase(4), None);
    }

    #[test]
    fn fps_limit_paces_frames() {
        let (mut h, _) = host("game.fpsLimit = 30\n", false);
        h.surface_changed(720, 1280);
        let t0 = Instant::now();
        assert_eq!(h.pacing_delay(t0), None);
        h.draw_frame(t0);
        let wait = h.pacing_delay(t0 + Duration::from_millis(16)).unwrap();
        assert!(
            wait > Duration::from_millis(16) && wait < Duration::from_millis(18),
            "{wait:?}"
        );
        // Due within the slack: no wait.
        assert_eq!(h.pacing_delay(t0 + Duration::from_millis(32)), None);
        assert_eq!(h.fps_limit(), 30);
    }

    #[test]
    fn bad_projects_do_not_open() {
        let vfs = MemoryVfs::new();
        let e = Host::open(
            Box::new(vfs),
            HostConfig::default(),
            Box::new(Capture::default()),
        );
        assert!(e.is_err());
    }
}
