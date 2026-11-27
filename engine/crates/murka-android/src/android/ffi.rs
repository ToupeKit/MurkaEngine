//! The few NDK C functions the player needs, declared by hand instead of pulling in the
//! `ndk`/`ndk-sys` crates: asset manager (`android/asset_manager*.h`, libandroid, API 9)
//! and logcat (`android/log.h`, liblog). Signatures follow the NDK headers.

#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_void};

use jni_sys::{JNIEnv, jobject};

/// Opaque `AAssetManager`.
#[repr(C)]
pub struct AAssetManager {
    _private: [u8; 0],
}

/// Opaque `AAsset`.
#[repr(C)]
pub struct AAsset {
    _private: [u8; 0],
}

/// `AASSET_MODE_STREAMING`: read sequentially from the start.
pub const AASSET_MODE_STREAMING: c_int = 2;

#[link(name = "android")]
unsafe extern "C" {
    pub fn AAssetManager_fromJava(env: *mut JNIEnv, asset_manager: jobject) -> *mut AAssetManager;
    pub fn AAssetManager_open(
        mgr: *mut AAssetManager,
        filename: *const c_char,
        mode: c_int,
    ) -> *mut AAsset;
    pub fn AAsset_read(asset: *mut AAsset, buf: *mut c_void, count: usize) -> c_int;
    pub fn AAsset_getLength64(asset: *mut AAsset) -> i64;
    pub fn AAsset_close(asset: *mut AAsset);
}

#[link(name = "log")]
unsafe extern "C" {
    pub fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}
