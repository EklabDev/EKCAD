//! Draws behind the transparent web page of the Windows app. The page is a window
//! inside of the main one, so the 3D view goes straight onto the main one.

use ekcad_view::engine::{Command, State, start};
use ekcad_view::gpu::Gpu;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
use std::num::NonZeroIsize;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

pub fn attach(window: &tauri::WebviewWindow, folder: PathBuf, publish: impl Fn(&State) + Send + 'static) -> Result<Sender<Command>, String> {
    let failed = |e: tauri::Error| format!("No 3D view: {e}");
    let handle = NonZeroIsize::new(window.hwnd().map_err(failed)?.0 as isize).ok_or("The window has no handle.")?;
    let instance = Gpu::instance();
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::Win32(Win32WindowHandle::new(handle)),
    };
    // SAFETY: the handle is the one of the main window, and the app quits when
    // that closes.
    let surface = unsafe { instance.create_surface_unsafe(target) }.map_err(|e| format!("No 3D view: {e}"))?;
    let size = window.inner_size().map_err(failed)?;
    start(instance, Some(surface), glam::UVec2::new(size.width, size.height).max(glam::UVec2::ONE), folder, publish)
}
