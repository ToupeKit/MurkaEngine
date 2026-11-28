//! Everything that only exists on Android: NDK declarations, the APK asset reader, the GL
//! function loader, the AAudio output and the JNI entry points.

pub mod aaudio;
pub mod asset_manager;
pub mod ffi;
pub mod gl;
pub mod jni;
