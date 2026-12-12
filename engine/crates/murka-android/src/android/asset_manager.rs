//! [`AssetSource`] over the NDK's `AAssetManager`.

use std::ffi::CString;
use std::io;
use std::ptr::NonNull;

use super::ffi::{
    AASSET_MODE_STREAMING, AAsset_close, AAsset_getLength64, AAsset_read, AAssetManager,
    AAssetManager_open,
};
use crate::assets::AssetSource;

/// The APK's assets. The Java `AssetManager` it came from must stay alive (the JNI layer
/// holds a global reference to it for as long as the player exists).
pub struct ApkAssets {
    manager: NonNull<AAssetManager>,
}

impl ApkAssets {
    /// # Safety
    ///
    /// `manager` comes from `AAssetManager_fromJava` and its Java object outlives `self`.
    pub unsafe fn new(manager: NonNull<AAssetManager>) -> Self {
        ApkAssets { manager }
    }
}

impl AssetSource for ApkAssets {
    fn read(&self, asset_path: &str) -> io::Result<Vec<u8>> {
        let name = CString::new(asset_path)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in an asset path"))?;
        // SAFETY: the manager is valid (constructor contract) and `AAssetManager` may be used
        // from any thread; `name` is NUL-terminated.
        let asset = unsafe {
            AAssetManager_open(self.manager.as_ptr(), name.as_ptr(), AASSET_MODE_STREAMING)
        };
        let Some(asset) = NonNull::new(asset) else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("asset '{asset_path}' not found"),
            ));
        };
        // Closes the asset on every path out of this function.
        struct Close(NonNull<super::ffi::AAsset>);
        impl Drop for Close {
            fn drop(&mut self) {
                // SAFETY: the asset was opened above and is closed exactly once.
                unsafe { AAsset_close(self.0.as_ptr()) }
            }
        }
        let asset = Close(asset);
        // SAFETY: the asset is open.
        let len = unsafe { AAsset_getLength64(asset.0.as_ptr()) };
        let mut data = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            // SAFETY: `chunk` is a writable buffer of `chunk.len()` bytes.
            let n =
                unsafe { AAsset_read(asset.0.as_ptr(), chunk.as_mut_ptr().cast(), chunk.len()) };
            match n {
                0 => break,
                n if n < 0 => {
                    return Err(io::Error::other(format!(
                        "cannot read asset '{asset_path}'"
                    )));
                }
                n => data.extend_from_slice(&chunk[..n as usize]),
            }
        }
        Ok(data)
    }
}
