//! The Android host of one game (`docs/ARCHITECTURE.md` §13.3): turns the calls of
//! `GLSurfaceView` and the activity (surface created / changed, frame, pause, resume, back,
//! destroy) into [`Player`] calls, paces frames for `game.fpsLimit` and collects log lines.
//!
//! No JNI or NDK code lives here, so the logic is unit-tested on the desktop; `android::jni`
//! is a thin layer over it. Every method runs on the GL thread (debug builds check it).

use std::path::PathBuf;
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use murka_core::manifest::Orientation;
use murka_core::{DeviceInfo, GameConfig, GameError, OutputSink, Vfs};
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
    /// Where `save.data` keeps its file (app-private storage).
    pub save_dir: Option<PathBuf>,
    pub device: DeviceInfo,
    /// Physical density (`screen.dpi`); 0 or less keeps the default.
    pub dpi: f64,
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

pub struct Host {
    player: Player,
    started: bool,
    stopped: bool,
    paused: bool,
    has_surface: bool,
    clock: FrameClock,
    pacer: FramePacer,
    /// Engine messages for logcat (errors, warnings, lifecycle notes).
    log: Vec<String>,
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
            save_dir: config.save_dir,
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
            paused: false,
            has_surface: false,
            clock: FrameClock::default(),
            pacer: FramePacer::new(),
            log: Vec::new(),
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

    /// `screen.orientation` of the project (the activity locks the screen to it).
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
                self.log
                    .push(format!("error: cannot set up the renderer: {e}"));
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
        let dt = self.clock.tick(now);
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

    /// The activity is paused: game time stops, saves are written.
    pub fn pause(&mut self) {
        self.check_thread();
        self.paused = true;
        self.flush_saves();
    }

    /// The activity is back: no huge `dt` for the first frame.
    pub fn resume(&mut self) {
        self.check_thread();
        self.paused = false;
        self.reset_timing();
    }

    /// Back gesture or key. Placeholder until input (M8): games do not handle it yet, so the
    /// activity closes (`false` = not handled).
    pub fn back(&mut self) -> bool {
        self.check_thread();
        false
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
        // Script errors are already in the game's log (with their trace).
        if !matches!(e, GameError::Script(_)) {
            self.log.push(e.render());
        }
        self.log
            .push("error: the game stopped because of the error above".to_owned());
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
        assert!(!h.back());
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
        // Exported games log the error and go on.
        let (mut h, _) = host(
            "func update(dt)\n    var a = [1]\n    print(a[5])\nend\n",
            false,
        );
        h.surface_changed(720, 1280);
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Running);
        assert!(h.take_log().join("").contains("main.murka:3"));
        // Compile errors stop every game.
        let (mut h, _) = host("func (\n", false);
        h.surface_changed(720, 1280);
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Stopped);
        let (mut h, _) = host("game.exit\n", false);
        h.surface_changed(720, 1280);
        assert_eq!(h.draw_frame(Instant::now()), FrameStatus::Exit);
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
