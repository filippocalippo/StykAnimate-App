//! The window a stage draws on: an `ANativeWindow` made from the `Surface` Kotlin hands over, holding a reference to it until
//! the stage lets go (so the window outlives every surface wgpu makes on it).

use std::ptr::NonNull;

use jni::JNIEnv;
use jni::objects::JObject;
use ndk_sys::{ANativeWindow, ANativeWindow_Buffer};
use styk_render::wgpu::rwh::{AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle};

use crate::stage::Window;

/// `AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM` (`WINDOW_FORMAT_RGBA_8888`): four bytes a pixel, R first.
const RGBA_8888: i32 = 1;

pub struct NativeWindow(NonNull<ANativeWindow>);

// SAFETY: an ANativeWindow is reference counted and may be used from any thread; the stage uses it from its render thread.
unsafe impl Send for NativeWindow {}

impl NativeWindow {
    /// The window behind `surface` (an `android.view.Surface`), with a reference of its own; `None` for a surface that has
    /// none (released).
    pub fn from_surface(env: &JNIEnv, surface: &JObject) -> Option<NativeWindow> {
        // SAFETY: `env` is the calling thread's, `surface` a live local reference to a Surface; the call takes a reference.
        let window = unsafe { ndk_sys::ANativeWindow_fromSurface(env.get_raw().cast(), surface.as_raw().cast()) };
        NonNull::new(window).map(NativeWindow)
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        // SAFETY: the reference `from_surface` took.
        unsafe { ndk_sys::ANativeWindow_release(self.0.as_ptr()) }
    }
}

impl Window for NativeWindow {
    fn handles(&self) -> Option<(RawWindowHandle, RawDisplayHandle)> {
        let window = AndroidNdkWindowHandle::new(self.0.cast());
        Some((RawWindowHandle::AndroidNdk(window), RawDisplayHandle::Android(AndroidDisplayHandle::new())))
    }

    /// The CPU's frames: the window's buffers are set to the frame's size in RGBA, one is locked, the rows copied (its stride
    /// may be wider than the frame) and it is posted.
    fn post(&mut self, rgba: &[u8], size: [u32; 2]) -> Result<(), String> {
        let (width, height) = (size[0] as usize, size[1] as usize);
        if rgba.len() != width * height * 4 {
            return Err(format!("a frame of {} bytes is not {width} × {height}", rgba.len()));
        }
        let window = self.0.as_ptr();
        // SAFETY: the window is held; the buffer is written within its stride and height and then posted.
        unsafe {
            if ndk_sys::ANativeWindow_setBuffersGeometry(window, size[0] as i32, size[1] as i32, RGBA_8888) != 0 {
                return Err("the window refused the frame's size".into());
            }
            let mut buffer: ANativeWindow_Buffer = std::mem::zeroed();
            if ndk_sys::ANativeWindow_lock(window, &mut buffer, std::ptr::null_mut()) != 0 {
                return Err("the window's buffer could not be locked".into());
            }
            let (rows, stride) = ((buffer.height.max(0) as usize).min(height), buffer.stride.max(0) as usize);
            let columns = (buffer.width.max(0) as usize).min(width).min(stride);
            let bits = buffer.bits.cast::<u8>();
            if !bits.is_null() && buffer.format == RGBA_8888 {
                for y in 0..rows {
                    std::ptr::copy_nonoverlapping(rgba.as_ptr().add(y * width * 4), bits.add(y * stride * 4), columns * 4);
                }
            }
            let format = buffer.format;
            if ndk_sys::ANativeWindow_unlockAndPost(window) != 0 {
                return Err("the window's buffer could not be posted".into());
            }
            if format != RGBA_8888 {
                return Err(format!("the window's buffers are in format {format}, not RGBA"));
            }
        }
        Ok(())
    }
}
