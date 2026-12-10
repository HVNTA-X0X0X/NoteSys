//! Native pen input for the egui app. The Win32 subclass and the packet queue live in
//! `pen_native_core` (shared with the GPUI app); this adds the egui window hookup.

pub use super::pen_native_core::{drain, inject, touch_contact_mm};

/// Install the native hook on the app window. Returns false where unsupported.
pub fn install(frame: &eframe::Frame, ctx: &egui::Context) -> bool {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = frame.window_handle() else { return false };
        let RawWindowHandle::Win32(h) = handle.as_raw() else { return false };
        let ctx = ctx.clone();
        super::pen_native_core::install_hwnd(h.hwnd.get(), Box::new(move || ctx.request_repaint()))
    }
    #[cfg(not(windows))]
    {
        let _ = (frame, ctx);
        false
    }
}
