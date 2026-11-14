//! A surface in memory for a core on a computer (`StykCore.Testing.attach`): the stage gets a size and a density as on a
//! phone, so the view, picking and drags work, with no window of the system. The pictures posted to it are kept.

use std::sync::{Arc, Mutex};

use wgpu::rwh::{RawDisplayHandle, RawWindowHandle};

use crate::stage::Window;
use styk_render::wgpu;

/// The last picture a stage posted: RGBA and its size.
pub type Posted = Arc<Mutex<Option<(Vec<u8>, [u32; 2])>>>;

pub struct MemoryWindow {
    pub posted: Posted,
}

impl Window for MemoryWindow {
    fn handles(&self) -> Option<(RawWindowHandle, RawDisplayHandle)> {
        None
    }

    fn post(&mut self, rgba: &[u8], size: [u32; 2]) -> Result<(), String> {
        *self.posted.lock().unwrap_or_else(|e| e.into_inner()) = Some((rgba.to_vec(), size));
        Ok(())
    }
}
