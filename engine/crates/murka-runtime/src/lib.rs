//! Platform-agnostic game player (`docs/ARCHITECTURE.md` §4.1): [`Player`] owns the game
//! ([`murka_core::Game`]: engine + MurkaPL bindings) and the [`Renderer`], and turns the
//! host's calls (surface created / changed / lost, frame) into engine frames and GL draws.
//! [`FramePacer`] implements `game.fpsLimit`.
//!
//! Uses no platform APIs (no JNI, no winit): the desktop runner (`murka-cli`) and the
//! Android library (`murka-android`) drive it the same way. Hosts read the log with
//! [`Player::take_log`], set the device facts with [`Player::set_device`] and
//! [`Player::set_dpi`], and set the script output with `game_mut().set_output`; they pass
//! touches and keys on with [`Player::touch`] and [`Player::key`].

mod preview;

use std::time::{Duration, Instant};

use murka_core::{DeviceInfo, Game, GameConfig, GameError, PointerId, TouchPhase, Vfs};
use murka_render::{RenderError, Renderer};

pub use murka_render;
pub use preview::{EditorGrid, Override, ScenePreview};

/// The player of one game.
pub struct Player {
    game: Game,
    renderer: Option<Renderer>,
    surface: [u32; 2],
    /// Messages of the renderer (texture problems) for the log.
    log: Vec<String>,
}

impl Player {
    /// Opens a project. Nothing runs until [`Player::start`].
    pub fn open(vfs: Box<dyn Vfs>, config: GameConfig) -> Result<Player, GameError> {
        let game = Game::open(vfs, config)?;
        let d = &game.world().manifest().display;
        let surface = [d.width, d.height];
        Ok(Player {
            game,
            renderer: None,
            surface,
            log: Vec::new(),
        })
    }

    /// Compiles the scripts and starts the main scene. Hosts report the surface size first
    /// ([`Player::surface_changed`]) so the scene script and `ready()` see the real
    /// `screen.width`/`height`; before that they see the design size.
    pub fn start(&mut self) -> Result<(), GameError> {
        self.game.start()
    }

    pub fn game(&self) -> &Game {
        &self.game
    }

    pub fn game_mut(&mut self) -> &mut Game {
        &mut self.game
    }

    /// The project's name (the window title on desktop).
    pub fn name(&self) -> &str {
        &self.game.world().manifest().name
    }

    /// The design size from the manifest, in game pixels (for auto-orientation games the
    /// portrait or landscape form the manifest stores; the size in effect turns with the
    /// surface, `World::design_size`).
    pub fn design_size(&self) -> [u32; 2] {
        let d = &self.game.world().manifest().display;
        [d.width, d.height]
    }

    /// A GL context was made current on this thread (also after a lost context: the old
    /// renderer is dropped without touching GL and every texture is decoded again).
    pub fn surface_created(&mut self, gl: glow::Context) -> Result<(), RenderError> {
        // The old renderer's GL names died with its context: it goes even when the new
        // one cannot be made, or `render` would keep using names of the lost context.
        if self.renderer.take().is_some() {
            let problems = self.game.engine.world.requeue_textures();
            self.log
                .extend(problems.into_iter().map(|p| format!("warning: {p}\n")));
        }
        let renderer = Renderer::new(gl)?;
        self.game.engine.world.device.gpu = renderer.gl_renderer();
        self.renderer = Some(renderer);
        Ok(())
    }

    /// Desktop debugging of a lost GL context (`murka run --simulate-context-loss`, F9 in
    /// the window; `docs/ARCHITECTURE.md` §7.5): the same path as Android's
    /// `onSurfaceCreated` after a loss. The renderer forgets its GL objects without deleting
    /// them, a new one is built on `gl` (a loader of the context that is still current) and
    /// every texture goes up again: pictures decoded from their files, glyph atlas pages
    /// from their CPU copy. Game state is untouched. Without a renderer it does nothing.
    pub fn simulate_context_loss(&mut self, gl: glow::Context) -> Result<(), RenderError> {
        if self.renderer.is_none() {
            return Ok(());
        }
        self.surface_created(gl)
    }

    /// What the game runs on (`device.*`, `hardware.*`). `hardware.gpu` is filled in from
    /// `GL_RENDERER` by [`Player::surface_created`] and kept if `device.gpu` is empty.
    pub fn set_device(&mut self, mut device: DeviceInfo) {
        let world = &mut self.game.engine.world;
        if device.gpu.is_empty() {
            device.gpu = std::mem::take(&mut world.device.gpu);
        }
        world.device = device;
    }

    /// The screen's physical density (`screen.dpi`).
    pub fn set_dpi(&mut self, dpi: f64) {
        self.game.engine.world.set_dpi(dpi);
    }

    /// The surface has a new size in real pixels (also right after it was created).
    pub fn surface_changed(&mut self, width: u32, height: u32) {
        self.surface = [width, height];
        self.game.engine.set_surface_size(width, height);
    }

    /// A touch in surface pixels (origin top-left, y down); handled in the next frame.
    pub fn touch(&mut self, phase: TouchPhase, id: PointerId, x: f64, y: f64) {
        self.game.touch(phase, id, x, y);
    }

    /// A key went down (`"back"`, `"left"`, ...); handled in the next frame. `"back"`
    /// runs the game's `func back()`; it never ends the game by itself.
    pub fn key(&mut self, name: &str) {
        self.game.key(name);
    }

    /// The surface and its context are gone; GL objects died with the context.
    pub fn surface_lost(&mut self) {
        self.renderer = None;
    }

    pub fn surface_size(&self) -> [u32; 2] {
        self.surface
    }

    pub fn renderer(&self) -> Option<&Renderer> {
        self.renderer.as_ref()
    }

    /// Runs one game frame of `dt` seconds (input, physics, scripts, building the
    /// `DrawList`). Does not draw; see [`Player::render`].
    pub fn update(&mut self, dt: f64) -> Result<(), GameError> {
        self.game.frame(dt).map(|_| ())
    }

    /// Draws the last frame's `DrawList` into the current framebuffer. Without a surface it
    /// does nothing.
    pub fn render(&mut self) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let world = &mut self.game.engine.world;
        if let Err(e) = renderer.upload_pending(&mut world.textures) {
            self.log.push(format!("warning: {e}\n"));
        }
        if let Err(e) = renderer.upload_glyphs(&mut world.text) {
            self.log.push(format!("warning: {e}\n"));
        }
        renderer.render(self.game.engine.draw_list(), self.surface);
    }

    /// The framebuffer as RGBA8 rows from the top, or `None` without a surface.
    pub fn read_pixels(&self) -> Option<Vec<u8>> {
        let [w, h] = self.surface;
        self.renderer.as_ref().map(|r| r.read_pixels(w, h))
    }

    /// Errors and warnings since the last call, rendered.
    pub fn take_log(&mut self) -> Vec<String> {
        let mut log = std::mem::take(&mut self.log);
        log.extend(self.game.take_log());
        log
    }

    pub fn exit_requested(&self) -> bool {
        self.game.exit_requested()
    }

    /// `game.fpsLimit` (0 = no limit).
    pub fn fps_limit(&self) -> u32 {
        self.game.world().game.fps_limit
    }

    /// Drops the renderer while its context is still current (deleting its GL objects).
    pub fn shutdown(&mut self) {
        if let Some(r) = self.renderer.take() {
            r.destroy();
        }
    }
}

/// Paces frames for `game.fpsLimit`: the next frame is due one frame time after the last,
/// on a fixed grid, so a late frame does not shift every later one.
#[derive(Clone, Debug)]
pub struct FramePacer {
    next: Option<Instant>,
}

impl Default for FramePacer {
    fn default() -> Self {
        Self::new()
    }
}

impl FramePacer {
    pub fn new() -> Self {
        FramePacer { next: None }
    }

    /// When the next frame should start (`None` = right away: no limit or the first frame).
    pub fn next_frame(&self) -> Option<Instant> {
        self.next
    }

    /// A frame starts at `now`; schedules the one after it.
    pub fn frame_started(&mut self, now: Instant, fps_limit: u32) {
        if fps_limit == 0 {
            self.next = None;
            return;
        }
        let period = Duration::from_secs_f64(1.0 / f64::from(fps_limit));
        let next = match self.next {
            Some(due) if due + period > now => due + period,
            // Far behind (or the first frame): restart the grid from now.
            _ => now + period,
        };
        self.next = Some(next);
    }
}

/// A measured frame time this close to the `fpsLimit` period counts as one period.
const SNAP_TOLERANCE: f64 = 0.2;

/// Real time between two frames, as the engine wants it (it clamps long frames itself).
#[derive(Clone, Debug, Default)]
pub struct FrameClock {
    last: Option<Instant>,
    /// Measured time not handed out yet by [`FrameClock::tick_paced`] (seconds, ±).
    debt: f64,
}

impl FrameClock {
    /// Seconds since the previous call (0 on the first).
    pub fn tick(&mut self, now: Instant) -> f64 {
        let dt = self.last.map_or(0.0, |last| {
            now.saturating_duration_since(last).as_secs_f64()
        });
        self.last = Some(now);
        dt
    }

    /// [`FrameClock::tick`] for frames paced by `game.fpsLimit` ([`FramePacer`]): a frame
    /// time within 20% of the period is one period exactly. The frames are shown at an
    /// even rate then, while the thread wakes up a little early or late; handing out that
    /// wake-up noise as `dt` would move objects unevenly on an evenly shown screen. The
    /// difference is kept and handed out once it reaches half a period (a frame that
    /// really took longer), so the game time never drifts from real time. Without a limit
    /// (or for frames far off the period) the measured time is used.
    pub fn tick_paced(&mut self, now: Instant, fps_limit: u32) -> f64 {
        let measured = self.tick(now);
        if fps_limit == 0 || measured == 0.0 {
            self.debt = 0.0;
            return measured;
        }
        let period = 1.0 / f64::from(fps_limit);
        if (measured - period).abs() > SNAP_TOLERANCE * period {
            let dt = (measured + self.debt).max(0.0);
            self.debt = 0.0;
            return dt;
        }
        self.debt += measured - period;
        if self.debt.abs() >= period / 2.0 {
            let dt = (period + self.debt).max(0.0);
            self.debt = 0.0;
            return dt;
        }
        period
    }
}

/// Version of this crate (shared by the whole workspace).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;
    use murka_core::MemoryVfs;

    #[test]
    fn version_is_semver_triple() {
        let parts: Vec<&str> = VERSION.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()));
    }

    // All workspace crates share one version; a mismatch means a stale or foreign dependency.
    #[test]
    fn dependencies_share_workspace_version() {
        assert_eq!(murka_core::VERSION, VERSION);
        assert_eq!(murka_render::VERSION, VERSION);
    }

    #[test]
    fn pacer_keeps_a_grid() {
        let t0 = Instant::now();
        let mut p = FramePacer::new();
        assert_eq!(p.next_frame(), None);
        p.frame_started(t0, 50);
        let period = Duration::from_millis(20);
        assert_eq!(p.next_frame(), Some(t0 + period));
        // A frame 5 ms late does not shift the grid.
        p.frame_started(t0 + period + Duration::from_millis(5), 50);
        assert_eq!(p.next_frame(), Some(t0 + period * 2));
        // Far behind: the grid restarts.
        let late = t0 + Duration::from_secs(1);
        p.frame_started(late, 50);
        assert_eq!(p.next_frame(), Some(late + period));
        p.frame_started(late, 0);
        assert_eq!(p.next_frame(), None);
    }

    #[test]
    fn clock_measures_frames() {
        let t0 = Instant::now();
        let mut c = FrameClock::default();
        assert_eq!(c.tick(t0), 0.0);
        assert!((c.tick(t0 + Duration::from_millis(16)) - 0.016).abs() < 1e-9);
    }

    #[test]
    fn paced_clock_snaps_wake_up_noise_to_the_period() {
        let t0 = Instant::now();
        let mut c = FrameClock::default();
        assert_eq!(c.tick_paced(t0, 60), 0.0);
        let period = 1.0 / 60.0;
        // Wake-ups alternating 15 / 18.4 ms around an even 60 Hz: every frame is one period.
        let mut t = t0;
        let mut total = 0.0;
        for i in 0..120 {
            let ms = if i % 2 == 0 { 15.0 } else { 18.4 };
            t += Duration::from_secs_f64(ms / 1000.0);
            let dt = c.tick_paced(t, 60);
            total += dt;
            assert!((dt - period).abs() < 1e-9, "frame {i}: {dt}");
        }
        // No drift: the game time is the real time up to the kept difference.
        let real = t.duration_since(t0).as_secs_f64();
        assert!((total - real).abs() < period / 2.0);
        // A frame that really took two periods is measured.
        t += Duration::from_secs_f64(2.0 * period);
        assert!((c.tick_paced(t, 60) - 2.0 * period).abs() < period / 2.0);
        // Slightly slow frames: the kept time comes out once it is half a period.
        let mut c = FrameClock::default();
        let mut t = t0;
        c.tick_paced(t, 60);
        let mut total = 0.0;
        let mut long = 0;
        for _ in 0..100 {
            t += Duration::from_secs_f64(period * 1.05);
            let dt = c.tick_paced(t, 60);
            total += dt;
            if dt > period * 1.2 {
                long += 1;
            }
        }
        assert!(long > 0);
        let real = t.duration_since(t0).as_secs_f64();
        assert!((total - real).abs() < period / 2.0);
        // No limit: measured as is.
        t += Duration::from_millis(7);
        assert!((c.tick_paced(t, 0) - 0.007).abs() < 1e-9);
    }

    #[test]
    fn player_runs_headless_and_tracks_the_surface() {
        let vfs = MemoryVfs::new()
            .with_file(
                "project.mproj",
                "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\nmainScene = \"Main\"\n\
                 scenes = {Main: {script: res(\"main.murka\")}}\n\
                 display = {width: 720, height: 1280, stretch: \"expand\", orientation: \"portrait\"}\n",
            )
            .unwrap()
            .with_file("main.murka", "func update(dt)\n    print(screen.width)\nend\n")
            .unwrap();
        let mut p = Player::open(Box::new(vfs), GameConfig::default()).unwrap();
        let out = murka_lang::BufferSink::new();
        p.game_mut().set_output(Box::new(out.clone()));
        assert_eq!(p.name(), "Demo");
        assert_eq!(p.design_size(), [720, 1280]);
        p.start().unwrap();
        // A landscape window: `expand` shows more world sideways.
        p.surface_changed(1280, 720);
        p.update(1.0 / 60.0).unwrap();
        p.render(); // no surface: nothing happens
        assert!(p.read_pixels().is_none());
        p.game_mut().vm().flush_output();
        assert_eq!(out.contents(), "2275.5555555555557\n");
        assert_eq!(p.fps_limit(), 60);
        assert!(!p.exit_requested());
    }

    #[test]
    fn player_passes_touches_and_keys_on() {
        let vfs = MemoryVfs::new()
            .with_file(
                "project.mproj",
                "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\nmainScene = \"Main\"\n\
                 scenes = {Main: {script: res(\"main.murka\")}}\n",
            )
            .unwrap()
            .with_file(
                "main.murka",
                "create.Square(\"B\", 0, 0, 100, 100)\nfunc pressed(\"B\")\n    print(touch.x, touch.y)\nend\n",
            )
            .unwrap();
        let mut p = Player::open(Box::new(vfs), GameConfig::default()).unwrap();
        let out = murka_lang::BufferSink::new();
        p.game_mut().set_output(Box::new(out.clone()));
        p.surface_changed(720, 1280);
        p.start().unwrap();
        // Pixel (370, 630) is game (10, 10): just right of and above the center.
        p.touch(TouchPhase::Down, 0, 370.0, 630.0);
        p.update(1.0 / 60.0).unwrap();
        p.game_mut().vm().flush_output();
        assert_eq!(out.contents(), "10.0 10.0\n");
        p.key("back");
        p.update(1.0 / 60.0).unwrap();
        assert!(!p.exit_requested());
    }
}
