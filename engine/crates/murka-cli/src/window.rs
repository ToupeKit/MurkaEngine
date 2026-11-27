//! `murka run <dir>` in a window (`docs/ARCHITECTURE.md` §14): winit + glutin, GL 3.3 core
//! or GL ES 3.0 (`--gles`), driving `murka_runtime::Player` like Android does.
//!
//! - The window starts at the design size, scaled down to fit the monitor (or `--size`),
//!   and can be resized; the stretch mode decides what is shown.
//! - Frames follow vsync, and `game.fpsLimit` when it is lower.
//! - Esc or closing the window quits; so does `game.exit`.
//! - A script error stops the game: the message goes to stderr, the last frame stays on
//!   the screen and the title says so (an error screen comes with the editor).

use std::num::NonZeroU32;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use glutin::config::{Config, ConfigTemplateBuilder, GlConfig};
use glutin::context::PossiblyCurrentContext;
use glutin::display::{GetGlDisplay, GlDisplay};
use glutin::prelude::{GlSurface, NotCurrentGlContext};
use glutin::surface::{Surface, SwapInterval, WindowSurface};
use glutin_winit::{ApiPreference, DisplayBuilder, GlWindow};
use murka_runtime::{FrameClock, FramePacer, Player};
use raw_window_handle::HasWindowHandle;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::gpu::{GlApi, load_gl};

/// How the window is set up.
pub struct WindowOptions {
    pub api: GlApi,
    /// Inner size in real pixels; `None` = the design size, fitted to the monitor.
    pub size: Option<(u32, u32)>,
    pub vsync: bool,
    /// Quit after this many frames (smoke tests).
    pub frames: Option<u64>,
}

struct Gl {
    // Field order matters on drop: the surface goes before the context, the window last.
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
    window: Window,
}

struct App {
    player: Player,
    options: WindowOptions,
    gl: Option<Gl>,
    clock: FrameClock,
    pacer: FramePacer,
    frames: u64,
    /// The game stopped with an error (the last frame stays visible).
    stopped: bool,
    exit_code: ExitCode,
}

/// Runs the game in a window until it is closed. `player` must not be started yet: it is
/// started once the window's surface exists, so the scene script sees the real screen size.
pub fn run(player: Player, options: WindowOptions) -> ExitCode {
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(e) => {
            eprintln!("murka: cannot open a window: {e} (is a display available?)");
            return ExitCode::FAILURE;
        }
    };
    let mut app = App {
        player,
        options,
        gl: None,
        clock: FrameClock::default(),
        pacer: FramePacer::new(),
        frames: 0,
        stopped: false,
        exit_code: ExitCode::SUCCESS,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("murka: the window failed: {e}");
        return ExitCode::FAILURE;
    }
    app.exit_code
}

/// The design size scaled down (never up) so it takes at most 90% of the monitor.
fn fit_to_monitor(design: [u32; 2], monitor: Option<PhysicalSize<u32>>) -> (u32, u32) {
    let (dw, dh) = (f64::from(design[0].max(1)), f64::from(design[1].max(1)));
    let k = monitor.map_or(1.0, |m| {
        (0.9 * f64::from(m.width) / dw)
            .min(0.9 * f64::from(m.height) / dh)
            .min(1.0)
    });
    let k = if k > 0.0 { k } else { 1.0 };
    (
        ((dw * k).round() as u32).max(1),
        ((dh * k).round() as u32).max(1),
    )
}

/// Prefers configs without multisampling (shapes smooth their own edges).
fn pick_config(configs: Box<dyn Iterator<Item = Config> + '_>) -> Option<Config> {
    configs.min_by_key(|c| c.num_samples())
}

impl App {
    fn print_log(&mut self) {
        for line in self.player.take_log() {
            eprint!("{line}");
        }
    }

    fn create_gl(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let (w, h) = self.options.size.unwrap_or_else(|| {
            let monitor = event_loop
                .primary_monitor()
                .or_else(|| event_loop.available_monitors().next())
                .map(|m| m.size());
            fit_to_monitor(self.player.design_size(), monitor)
        });
        let attributes = Window::default_attributes()
            .with_title(self.player.name().to_owned())
            .with_inner_size(PhysicalSize::new(w, h));
        let api = self.options.api;
        // Android uses EGL, so `--gles` goes through EGL too; desktop GL takes the
        // platform's default (GLX on X11, EGL on Wayland).
        let preference = match api {
            GlApi::Gles30 => ApiPreference::PreferEgl,
            GlApi::Gl33 => ApiPreference::FallbackEgl,
        };
        let template = ConfigTemplateBuilder::new().with_api(api.config_api());
        let (window, config) = DisplayBuilder::new()
            .with_preference(preference)
            .with_window_attributes(Some(attributes))
            .build(event_loop, template, |configs| match pick_config(configs) {
                Some(c) => c,
                None => no_config(api),
            })
            .map_err(|e| format!("no {} configuration: {e}", api.name()))?;
        let window = window.ok_or("the window could not be created")?;
        let handle = window.window_handle().map_err(|e| e.to_string())?.as_raw();
        let display = config.display();
        // SAFETY: the config comes from this display and the window handle is alive (the
        // window is kept in `Gl` next to the context).
        let context =
            unsafe { display.create_context(&config, &api.context_attributes(Some(handle))) }
                .map_err(|e| format!("cannot create an {} context: {e}", api.name()))?;
        let surface_attributes = window
            .build_surface_attributes(Default::default())
            .map_err(|e| e.to_string())?;
        // SAFETY: as above; the surface is dropped before the window (field order of `Gl`).
        let surface = unsafe { display.create_window_surface(&config, &surface_attributes) }
            .map_err(|e| e.to_string())?;
        let context = context.make_current(&surface).map_err(|e| e.to_string())?;
        let interval = if self.options.vsync {
            SwapInterval::Wait(NonZeroU32::MIN)
        } else {
            SwapInterval::DontWait
        };
        if let Err(e) = surface.set_swap_interval(&context, interval) {
            eprintln!("murka: warning: cannot set vsync: {e}");
        }
        let gl = load_gl(&display);
        self.player
            .surface_created(gl)
            .map_err(|e| format!("cannot set up the renderer: {e}"))?;
        if let Some(r) = self.player.renderer() {
            eprintln!("murka: {} on {}", api.name(), r.describe());
        }
        let size = window.inner_size();
        self.player.surface_changed(size.width, size.height);
        self.gl = Some(Gl {
            surface,
            context,
            window,
        });
        Ok(())
    }

    fn quit(&mut self, event_loop: &ActiveEventLoop) {
        self.print_log();
        if let Err(message) = self.player.game_mut().flush_saves() {
            eprintln!("murka: {message}");
        }
        self.player.shutdown();
        self.gl = None;
        event_loop.exit();
    }

    /// Runs and draws one frame (or only draws, after an error).
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        if !self.stopped {
            let now = Instant::now();
            let dt = self.clock.tick(now);
            self.pacer.frame_started(now, self.player.fps_limit());
            let result = self.player.update(dt);
            self.print_log();
            self.frames += 1;
            if let Err(e) = result {
                if !matches!(e, murka_core::GameError::Script(_)) {
                    eprint!("{}", e.render());
                }
                eprintln!("murka: the game stopped because of the error above; press Esc to close");
                self.stopped = true;
                self.exit_code = ExitCode::FAILURE;
                if let Some(gl) = &self.gl {
                    gl.window.set_title(&format!(
                        "{} — stopped by an error (see the terminal)",
                        self.player.name()
                    ));
                }
            }
        }
        self.player.render();
        if let Some(gl) = &self.gl {
            if let Err(e) = gl.surface.swap_buffers(&gl.context) {
                eprintln!("murka: cannot show the frame: {e}");
            }
        }
        let done = self.options.frames.is_some_and(|n| self.frames >= n);
        if self.player.exit_requested() || done {
            self.quit(event_loop);
        }
    }
}

/// The driver offers no configuration at all. glutin's picker must return one, so the
/// runner cannot go on: report it and exit.
fn no_config(api: GlApi) -> Config {
    eprintln!(
        "murka: the graphics driver offers no {} configuration for a window",
        api.name()
    );
    std::process::exit(1)
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gl.is_some() {
            return;
        }
        if let Err(e) = self.create_gl(event_loop) {
            eprintln!("murka: {e}");
            self.exit_code = ExitCode::FAILURE;
            event_loop.exit();
            return;
        }
        if !crate::start_player(&mut self.player) {
            self.exit_code = ExitCode::FAILURE;
            self.player.shutdown();
            self.gl = None;
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.quit(event_loop),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => self.quit(event_loop),
            WindowEvent::Resized(size) => {
                if let (Some(gl), Some(w), Some(h)) = (
                    &self.gl,
                    NonZeroU32::new(size.width),
                    NonZeroU32::new(size.height),
                ) {
                    gl.surface.resize(&gl.context, w, h);
                    self.player.surface_changed(size.width, size.height);
                    gl.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested if self.gl.is_some() => self.frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(gl) = &self.gl else { return };
        if self.stopped {
            // Nothing changes any more; redraw only when the system asks.
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        match self.pacer.next_frame() {
            // A frame due within 2 ms starts now: with vsync the swap waits anyway, and
            // sleeping for a sliver could miss the next vblank.
            Some(due) if due > Instant::now() + Duration::from_millis(2) => {
                event_loop.set_control_flow(ControlFlow::WaitUntil(due));
            }
            _ => {
                event_loop.set_control_flow(ControlFlow::Poll);
                gl.window.request_redraw();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_fit_the_monitor() {
        let monitor = Some(PhysicalSize::new(1920, 1080));
        assert_eq!(fit_to_monitor([720, 1280], monitor), (547, 972));
        assert_eq!(fit_to_monitor([640, 360], monitor), (640, 360));
        assert_eq!(fit_to_monitor([720, 1280], None), (720, 1280));
        assert_eq!(
            fit_to_monitor([720, 1280], Some(PhysicalSize::new(0, 0))),
            (720, 1280)
        );
    }
}
