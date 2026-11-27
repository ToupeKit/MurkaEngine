//! GL ES function loading for glow (`docs/ARCHITECTURE.md` §7.2): `dlsym` on
//! `libGLESv3.so` first, then `eglGetProcAddress` from `libEGL.so` (older drivers return
//! null from `eglGetProcAddress` for core functions; it is needed for extensions).

use std::ffi::{CStr, c_void};
use std::sync::OnceLock;

/// `dlopen` handles of the system GL libraries (kept for the whole process).
struct Libraries {
    gles: usize,
    egl_get_proc_address: Option<unsafe extern "C" fn(*const libc::c_char) -> *mut c_void>,
}

fn libraries() -> &'static Libraries {
    static LIBS: OnceLock<Libraries> = OnceLock::new();
    LIBS.get_or_init(|| {
        // SAFETY: plain dlopen/dlsym calls with NUL-terminated names; the handles are never
        // closed, so symbols stay valid for the life of the process.
        unsafe {
            let gles = libc::dlopen(c"libGLESv3.so".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            let egl = libc::dlopen(c"libEGL.so".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            let get = if egl.is_null() {
                std::ptr::null_mut()
            } else {
                libc::dlsym(egl, c"eglGetProcAddress".as_ptr())
            };
            Libraries {
                gles: gles as usize,
                egl_get_proc_address: (!get.is_null()).then(|| {
                    std::mem::transmute::<
                        *mut c_void,
                        unsafe extern "C" fn(*const libc::c_char) -> *mut c_void,
                    >(get)
                }),
            }
        }
    })
}

/// The address of a GL ES function, or null.
fn proc_address(name: &CStr) -> *const c_void {
    let libs = libraries();
    if libs.gles != 0 {
        // SAFETY: `gles` is a live dlopen handle; `name` is NUL-terminated.
        let f = unsafe { libc::dlsym(libs.gles as *mut c_void, name.as_ptr()) };
        if !f.is_null() {
            return f;
        }
    }
    match libs.egl_get_proc_address {
        // SAFETY: eglGetProcAddress takes a NUL-terminated name and may be called without a
        // current context.
        Some(get) => unsafe { get(name.as_ptr()) },
        None => std::ptr::null(),
    }
}

/// Loads glow on the GL thread, whose context `GLSurfaceView` has just made current.
pub fn load() -> Result<glow::Context, String> {
    if libraries().gles == 0 && libraries().egl_get_proc_address.is_none() {
        return Err("cannot load libGLESv3.so or libEGL.so".to_owned());
    }
    // SAFETY: called on the GL thread with the context current (onSurfaceCreated), so the
    // function pointers belong to that context's driver.
    Ok(unsafe { glow::Context::from_loader_function_cstr(proc_address) })
}
