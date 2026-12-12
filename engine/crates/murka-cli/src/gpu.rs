//! GL contexts of the desktop runner: which API to ask for, and an offscreen context for
//! `murka run --screenshot` that needs no display server (EGL device platform, surfaceless
//! context, drawing into a framebuffer object). Mesa provides EGL devices for real GPUs and
//! for its software renderer (llvmpipe), so this also works on a machine without a GPU.

use std::ffi::CStr;
use std::num::NonZeroU32;

use glow::HasContext;
use glutin::api::egl::context::PossiblyCurrentContext;
use glutin::api::egl::device::Device;
use glutin::api::egl::display::Display;
use glutin::config::{Api, ConfigSurfaceTypes, ConfigTemplateBuilder};
use glutin::context::{
    ContextApi, ContextAttributes, ContextAttributesBuilder, GlProfile, Version,
};
use glutin::display::GlDisplay;
use raw_window_handle::RawWindowHandle;

/// GL 3.3 core (desktop default) or GL ES 3.0 (`--gles`, the Android path).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlApi {
    Gl33,
    Gles30,
}

impl GlApi {
    pub fn config_api(self) -> Api {
        match self {
            GlApi::Gl33 => Api::OPENGL,
            GlApi::Gles30 => Api::GLES3,
        }
    }

    pub fn context_attributes(self, window: Option<RawWindowHandle>) -> ContextAttributes {
        match self {
            GlApi::Gl33 => ContextAttributesBuilder::new()
                .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
                .with_profile(GlProfile::Core)
                .build(window),
            GlApi::Gles30 => ContextAttributesBuilder::new()
                .with_context_api(ContextApi::Gles(Some(Version::new(3, 0))))
                .build(window),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            GlApi::Gl33 => "OpenGL 3.3 core",
            GlApi::Gles30 => "OpenGL ES 3.0",
        }
    }
}

/// Loads GL functions through a glutin display.
pub fn load_gl(display: &impl GlDisplay) -> glow::Context {
    // SAFETY: the display's context is current on this thread (callers make it current
    // first), so the returned function pointers belong to it.
    unsafe {
        glow::Context::from_loader_function_cstr(|name: &CStr| {
            display.get_proc_address(name).cast()
        })
    }
}

/// An offscreen GL context with a `width` × `height` RGBA8 framebuffer bound for drawing.
pub struct Offscreen {
    // Kept alive while the player draws; dropped after it (fields drop in order).
    _context: PossiblyCurrentContext,
    display: Display,
    pub width: u32,
    pub height: u32,
}

impl Offscreen {
    /// Tries every EGL device until one gives a context of `api`. The error explains why
    /// none did.
    pub fn new(api: GlApi, width: u32, height: u32) -> Result<Offscreen, String> {
        let (w, h) = match (NonZeroU32::new(width), NonZeroU32::new(height)) {
            (Some(w), Some(h)) => (w.get(), h.get()),
            _ => return Err("the picture size must not be 0".to_owned()),
        };
        let devices: Vec<Device> = Device::query_devices()
            .map_err(|e| format!("no EGL devices: {e}"))?
            .collect();
        if devices.is_empty() {
            return Err("no EGL devices".to_owned());
        }
        let mut problems = Vec::new();
        for device in &devices {
            match Self::on_device(device, api, w, h) {
                Ok(offscreen) => return Ok(offscreen),
                Err(e) => problems.push(e),
            }
        }
        Err(problems.join("; "))
    }

    fn on_device(
        device: &Device,
        api: GlApi,
        width: u32,
        height: u32,
    ) -> Result<Offscreen, String> {
        // SAFETY: no native display is passed (`None`), so nothing must outlive us.
        let display = unsafe { Display::with_device(device, None) }.map_err(|e| e.to_string())?;
        let template = ConfigTemplateBuilder::new()
            .with_surface_type(ConfigSurfaceTypes::empty())
            .with_api(api.config_api())
            .build();
        // SAFETY: the display is valid (made above).
        let config = unsafe { display.find_configs(template) }
            .map_err(|e| e.to_string())?
            .next()
            .ok_or_else(|| format!("no {} config", api.name()))?;
        // SAFETY: the config belongs to this display.
        let context = unsafe { display.create_context(&config, &api.context_attributes(None)) }
            .map_err(|e| e.to_string())?
            .make_current_surfaceless()
            .map_err(|e| e.to_string())?;
        let gl = load_gl(&display);
        let (w, h) = (
            i32::try_from(width).map_err(|_| "too wide")?,
            i32::try_from(height).map_err(|_| "too high")?,
        );
        // SAFETY: the context is current on this thread (made current above). The
        // framebuffer and renderbuffer stay bound and alive as long as the context.
        unsafe {
            let fbo = gl.create_framebuffer()?;
            let rbo = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(rbo));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, w, h);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::RENDERBUFFER,
                Some(rbo),
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(format!("framebuffer incomplete (0x{status:x})"));
            }
        }
        Ok(Offscreen {
            _context: context,
            display,
            width,
            height,
        })
    }

    /// A GL function table for the current context (the player owns one).
    pub fn gl(&self) -> glow::Context {
        load_gl(&self.display)
    }
}
