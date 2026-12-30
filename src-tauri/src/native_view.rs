//! Puts a Metal-backed view behind the transparent web page of the Mac app.

use ekcad_view::engine::{Command, State, start};
use ekcad_view::gpu::Gpu;
use glam::Vec2;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSView, NSWindowOrderingMode};
use raw_window_handle::{AppKitDisplayHandle, AppKitWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::mpsc::Sender;

/// `webview` is the page's WKWebView. Must be called on the main thread.
pub fn attach(webview: *mut c_void, folder: PathBuf, publish: impl Fn(&State) + Send + 'static) -> Result<Sender<Command>, String> {
    let main = MainThreadMarker::new().ok_or("The 3D view must be created on the main thread.")?;
    // SAFETY: Tauri hands us its live WKWebView, which is an NSView.
    let webview = unsafe { webview.cast::<NSView>().as_ref() }.ok_or("The window has no web page.")?;
    // SAFETY: we are on the main thread, where views may be inspected.
    let parent = unsafe { webview.superview() }.ok_or("The web page is not in a window.")?;

    // The page starts below the title bar, so the 3D view must do the same.
    let bounds = parent.safeAreaRect();
    let view = NSView::initWithFrame(NSView::alloc(main), bounds);
    view.setTranslatesAutoresizingMaskIntoConstraints(false);
    view.setWantsLayer(true);
    parent.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(webview));
    let page = parent.safeAreaLayoutGuide();
    for pin in [
        view.leadingAnchor().constraintEqualToAnchor(&page.leadingAnchor()),
        view.trailingAnchor().constraintEqualToAnchor(&page.trailingAnchor()),
    ] {
        pin.setActive(true);
    }
    for pin in [
        view.topAnchor().constraintEqualToAnchor(&page.topAnchor()),
        view.bottomAnchor().constraintEqualToAnchor(&page.bottomAnchor()),
    ] {
        pin.setActive(true);
    }

    let instance = Gpu::instance();
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::AppKit(AppKitDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::AppKit(AppKitWindowHandle::new(NonNull::from(&*view).cast())),
    };
    // SAFETY: the parent view keeps `view` alive for as long as the window
    // exists, and the app quits when its only window closes.
    let surface = unsafe { instance.create_surface_unsafe(target) }.map_err(|e| format!("No 3D view: {e}"))?;
    let scale = parent.window().map_or(2.0, |w| w.backingScaleFactor());
    let size = (Vec2::new(bounds.size.width as f32, bounds.size.height as f32) * scale as f32).as_uvec2();
    start(instance, Some(surface), size.max(glam::UVec2::ONE), folder, publish)
}
