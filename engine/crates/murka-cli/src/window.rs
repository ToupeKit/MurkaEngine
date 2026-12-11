//! `murka run <dir>` in a window (`docs/ARCHITECTURE.md` §14): winit + glutin, GL 3.3 core
//! or GL ES 3.0 (`--gles`), driving `murka_runtime::Player` like Android does.
//!
//! - The window starts at the design size, scaled down to fit the monitor (or `--size`),
//!   and can be resized; the stretch mode decides what is shown.
//! - Frames follow vsync, and `game.fpsLimit` when it is lower.
//! - Esc or closing the window quits; so does `game.exit`.
//! - Input (`ARCHITECTURE.md` §10): the left mouse button is finger 0 (moves only count
//!   while it is down); holding Ctrl when it goes down adds finger 1 mirrored around the
//!   window center, to try two fingers (pinches, two buttons at once). Touch screens send
//!   their fingers as they are. Backspace is Android's Back (`"back"`); arrows, space,
//!   enter, letters and digits are key events for `input(event)`.
//! - F2 shows or hides the outlines of the physics bodies (`--debug-physics` starts with
//!   them shown).
//! - F9 (or `--simulate-context-loss FRAME`, after that frame) acts as if the GL context
//!   was lost: the renderer is rebuilt and every texture uploaded again, as on Android
//!   (`ARCHITECTURE.md` §7.5).
//! - A script error stops the game: the message goes to stderr, the last frame stays on
//!   the screen and the title says so (an error screen comes with the editor).

use murka_i18n::t;
use std::num::NonZeroU32;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use glutin::config::{Config, ConfigTemplateBuilder, GlConfig};
use glutin::context::PossiblyCurrentContext;
use glutin::display::{GetGlDisplay, GlDisplay};
use glutin::prelude::{GlSurface, NotCurrentGlContext};
use glutin::surface::{Surface, SwapInterval, WindowSurface};
use glutin_winit::{ApiPreference, DisplayBuilder, GlWindow};
use murka_core::TouchPhase;
use murka_runtime::{FrameClock, FramePacer, Player};
use raw_window_handle::HasWindowHandle;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{
    ElementState, KeyEvent, MouseButton, Touch, TouchPhase as WinitPhase, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

use crate::gpu::{GlApi, load_gl};
use crate::input_file::InputScript;

/// How the window is set up.
pub struct WindowOptions {
    pub api: GlApi,
    /// Inner size in real pixels; `None` = the design size, fitted to the monitor.
    pub size: Option<(u32, u32)>,
    pub vsync: bool,
    /// Quit after this many frames (smoke tests).
    pub frames: Option<u64>,
    /// `--input FILE`: scripted touches and keys by frame.
    pub input: InputScript,
    /// `--simulate-context-loss FRAME`: lose the GL context after that frame is drawn.
    pub context_loss: Option<u64>,
}

/// The pointer id of the mouse finger, and of the mirrored second finger (Ctrl).
const MOUSE_FINGER: i64 = 0;
const MIRROR_FINGER: i64 = 1;
/// Touch-screen fingers get ids above the mouse's, so both can be used at once.
const TOUCH_SCREEN_BASE: i64 = 16;

/// The mouse as a finger.
#[derive(Default)]
struct Mouse {
    cursor: Option<(f64, f64)>,
    down: bool,
    /// Ctrl was held when the button went down: a second, mirrored finger is down too.
    mirrored: bool,
    modifiers: ModifiersState,
}

/// A position mirrored around the center of a `size` surface.
fn mirror((x, y): (f64, f64), size: [u32; 2]) -> (f64, f64) {
    (f64::from(size[0]) - x, f64::from(size[1]) - y)
}

/// The key names of `input(event)` for keyboard keys (`None`: not passed on).
fn key_name(key: &Key) -> Option<String> {
    let name = match key {
        Key::Named(NamedKey::Backspace) => murka_core::input::KEY_BACK,
        Key::Named(NamedKey::ArrowLeft) => "left",
        Key::Named(NamedKey::ArrowRight) => "right",
        Key::Named(NamedKey::ArrowUp) => "up",
        Key::Named(NamedKey::ArrowDown) => "down",
        Key::Named(NamedKey::Space) => "space",
        Key::Named(NamedKey::Enter) => "enter",
        Key::Character(c) => {
            let mut chars = c.chars();
            let ch = chars.next()?.to_ascii_lowercase();
            if chars.next().is_some() || !ch.is_ascii_alphanumeric() {
                return None;
            }
            return Some(ch.to_string());
        }
        _ => return None,
    };
    Some(name.to_owned())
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
    mouse: Mouse,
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
            eprintln!("murka: {}", t!(CliWindowCannotOpen, error = e.to_string()));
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
        mouse: Mouse::default(),
        stopped: false,
        exit_code: ExitCode::SUCCESS,
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("murka: {}", t!(CliWindowFailed, error = e.to_string()));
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
            .map_err(|e| t!(CliWindowNoConfig, api = api.name(), error = e.to_string()))?;
        let window = window.ok_or_else(|| t!(CliWindowNotCreated))?;
        let handle = window.window_handle().map_err(|e| e.to_string())?.as_raw();
        let display = config.display();
        // SAFETY: the config comes from this display and the window handle is alive (the
        // window is kept in `Gl` next to the context).
        let context =
            unsafe { display.create_context(&config, &api.context_attributes(Some(handle))) }
                .map_err(|e| t!(CliWindowNoContext, api = api.name(), error = e.to_string()))?;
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
            eprintln!(
                "murka: warning: {}",
                t!(CliWindowVsync, error = e.to_string())
            );
        }
        let gl = load_gl(&display);
        self.player
            .surface_created(gl)
            .map_err(|e| t!(CliRunRendererSetup, error = e.to_string()))?;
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

    /// F9 / `--simulate-context-loss`: the renderer is rebuilt on the same context, as if
    /// it was new (`Player::simulate_context_loss`).
    fn lose_context(&mut self) {
        let Some(gl) = &self.gl else { return };
        let loader = load_gl(&gl.context.display());
        match self.player.simulate_context_loss(loader) {
            Ok(()) => eprintln!("murka: {}", t!(CliRunContextLoss, frame = self.frames)),
            Err(e) => eprintln!(
                "murka: {}",
                t!(CliRunRendererSetupAgain, error = e.to_string())
            ),
        }
        gl.window.request_redraw();
        self.print_log();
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
            let dt = self.clock.tick_paced(now, self.player.fps_limit());
            self.pacer.frame_started(now, self.player.fps_limit());
            self.options
                .input
                .apply(self.frames + 1, self.player.game_mut());
            let result = self.player.update(dt);
            self.print_log();
            self.frames += 1;
            if let Err(e) = result {
                if !matches!(e, murka_core::GameError::Script(_)) {
                    eprint!("{}", e.render());
                }
                eprintln!("murka: {}", t!(CliWindowGameStopped));
                self.stopped = true;
                self.exit_code = ExitCode::FAILURE;
                if let Some(gl) = &self.gl {
                    gl.window
                        .set_title(&t!(CliWindowTitleStopped, name = self.player.name()));
                }
            }
        }
        self.player.render();
        if let Some(gl) = &self.gl {
            if let Err(e) = gl.surface.swap_buffers(&gl.context) {
                eprintln!("murka: {}", t!(CliWindowCannotShow, error = e.to_string()));
            }
        }
        if self.options.context_loss == Some(self.frames) {
            self.options.context_loss = None;
            self.lose_context();
        }
        let done = self.options.frames.is_some_and(|n| self.frames >= n);
        if self.player.exit_requested() || done {
            self.quit(event_loop);
        }
    }
}

impl App {
    fn surface(&self) -> [u32; 2] {
        self.player.surface_size()
    }

    /// The mouse finger (and its mirror) changes.
    fn mouse_touch(&mut self, phase: TouchPhase) {
        let Some(p) = self.mouse.cursor else { return };
        self.player.touch(phase, MOUSE_FINGER, p.0, p.1);
        if self.mouse.mirrored {
            let m = mirror(p, self.surface());
            self.player.touch(phase, MIRROR_FINGER, m.0, m.1);
        }
    }

    fn mouse_button(&mut self, state: ElementState) {
        match state {
            ElementState::Pressed if !self.mouse.down => {
                self.mouse.down = true;
                self.mouse.mirrored = self.mouse.modifiers.control_key();
                self.mouse_touch(TouchPhase::Down);
            }
            ElementState::Released if self.mouse.down => {
                self.mouse_touch(TouchPhase::Up);
                self.mouse.down = false;
                self.mouse.mirrored = false;
            }
            _ => {}
        }
    }

    /// Focus lost (another window took the mouse): the fingers lift.
    fn mouse_cancel(&mut self) {
        if self.mouse.down {
            self.mouse_touch(TouchPhase::Up);
            self.mouse.down = false;
            self.mouse.mirrored = false;
        }
    }

    fn screen_touch(&mut self, t: Touch) {
        let phase = match t.phase {
            WinitPhase::Started => TouchPhase::Down,
            WinitPhase::Moved => TouchPhase::Move,
            WinitPhase::Ended => TouchPhase::Up,
            WinitPhase::Cancelled => TouchPhase::Cancel,
        };
        let id = i64::try_from(t.id).map_or(i64::MAX, |id| id.saturating_add(TOUCH_SCREEN_BASE));
        self.player.touch(phase, id, t.location.x, t.location.y);
    }
}

/// The driver offers no configuration at all. glutin's picker must return one, so the
/// runner cannot go on: report it and exit.
fn no_config(api: GlApi) -> Config {
    eprintln!("murka: {}", t!(CliWindowDriverNoConfig, api = api.name()));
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
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::F9),
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => self.lose_context(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::F2),
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => {
                let game = self.player.game_mut();
                let on = !game.physics_debug();
                game.set_physics_debug(on);
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => {
                if let Some(name) = key_name(&logical_key) {
                    self.player.key(&name);
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mouse.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse.cursor = Some((position.x, position.y));
                if self.mouse.down {
                    self.mouse_touch(TouchPhase::Move);
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => self.mouse_button(state),
            WindowEvent::Focused(false) => self.mouse_cancel(),
            WindowEvent::Touch(t) => self.screen_touch(t),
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
    fn keys_and_mirrored_fingers() {
        assert_eq!(
            key_name(&Key::Named(NamedKey::Backspace)).as_deref(),
            Some("back")
        );
        assert_eq!(
            key_name(&Key::Named(NamedKey::ArrowLeft)).as_deref(),
            Some("left")
        );
        assert_eq!(key_name(&Key::Character("A".into())).as_deref(), Some("a"));
        assert_eq!(key_name(&Key::Character("7".into())).as_deref(), Some("7"));
        assert_eq!(key_name(&Key::Character("ä".into())), None);
        assert_eq!(key_name(&Key::Character(";".into())), None);
        assert_eq!(key_name(&Key::Named(NamedKey::F1)), None);
        assert_eq!(mirror((10.0, 20.0), [100, 50]), (90.0, 30.0));
    }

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
