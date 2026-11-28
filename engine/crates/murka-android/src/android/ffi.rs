//! The few NDK C functions the player needs, declared by hand instead of pulling in the
//! `ndk`/`ndk-sys` crates: asset manager (`android/asset_manager*.h`, libandroid, API 9),
//! logcat (`android/log.h`, liblog) and AAudio (`aaudio/AAudio.h`, libaaudio, API 26).
//! Signatures follow the NDK headers.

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

// ---- AAudio (API 26) --------------------------------------------------------------------------

/// Opaque `AAudioStreamBuilder`.
#[repr(C)]
pub struct AAudioStreamBuilder {
    _private: [u8; 0],
}

/// Opaque `AAudioStream`.
#[repr(C)]
pub struct AAudioStream {
    _private: [u8; 0],
}

pub type aaudio_result_t = i32;

pub const AAUDIO_OK: aaudio_result_t = 0;
/// `AAUDIO_ERROR_BASE + 1`: the device went away (headphones unplugged, device change).
pub const AAUDIO_ERROR_DISCONNECTED: aaudio_result_t = -899;
pub const AAUDIO_FORMAT_PCM_FLOAT: i32 = 2;
pub const AAUDIO_SHARING_MODE_SHARED: i32 = 1;
pub const AAUDIO_PERFORMANCE_MODE_LOW_LATENCY: i32 = 12;
pub const AAUDIO_DIRECTION_OUTPUT: i32 = 0;
pub const AAUDIO_CALLBACK_RESULT_CONTINUE: i32 = 0;
pub const AAUDIO_CALLBACK_RESULT_STOP: i32 = 1;

/// `AAudioStream_dataCallback`: fill `num_frames` frames at `audio_data`.
pub type AAudioStream_dataCallback = unsafe extern "C" fn(
    stream: *mut AAudioStream,
    user_data: *mut c_void,
    audio_data: *mut c_void,
    num_frames: i32,
) -> i32;

/// `AAudioStream_errorCallback`: runs on its own thread; it must not close the stream.
pub type AAudioStream_errorCallback =
    unsafe extern "C" fn(stream: *mut AAudioStream, user_data: *mut c_void, error: aaudio_result_t);

#[link(name = "aaudio")]
unsafe extern "C" {
    pub fn AAudio_createStreamBuilder(builder: *mut *mut AAudioStreamBuilder) -> aaudio_result_t;
    pub fn AAudio_convertResultToText(result: aaudio_result_t) -> *const c_char;
    pub fn AAudioStreamBuilder_setDirection(builder: *mut AAudioStreamBuilder, direction: i32);
    pub fn AAudioStreamBuilder_setFormat(builder: *mut AAudioStreamBuilder, format: i32);
    pub fn AAudioStreamBuilder_setChannelCount(builder: *mut AAudioStreamBuilder, count: i32);
    pub fn AAudioStreamBuilder_setSharingMode(builder: *mut AAudioStreamBuilder, mode: i32);
    pub fn AAudioStreamBuilder_setPerformanceMode(builder: *mut AAudioStreamBuilder, mode: i32);
    pub fn AAudioStreamBuilder_setDataCallback(
        builder: *mut AAudioStreamBuilder,
        callback: AAudioStream_dataCallback,
        user_data: *mut c_void,
    );
    pub fn AAudioStreamBuilder_setErrorCallback(
        builder: *mut AAudioStreamBuilder,
        callback: AAudioStream_errorCallback,
        user_data: *mut c_void,
    );
    pub fn AAudioStreamBuilder_openStream(
        builder: *mut AAudioStreamBuilder,
        stream: *mut *mut AAudioStream,
    ) -> aaudio_result_t;
    pub fn AAudioStreamBuilder_delete(builder: *mut AAudioStreamBuilder) -> aaudio_result_t;
    pub fn AAudioStream_requestStart(stream: *mut AAudioStream) -> aaudio_result_t;
    pub fn AAudioStream_requestStop(stream: *mut AAudioStream) -> aaudio_result_t;
    pub fn AAudioStream_close(stream: *mut AAudioStream) -> aaudio_result_t;
    pub fn AAudioStream_getSampleRate(stream: *mut AAudioStream) -> i32;
    pub fn AAudioStream_getChannelCount(stream: *mut AAudioStream) -> i32;
    pub fn AAudioStream_getFormat(stream: *mut AAudioStream) -> i32;
}
