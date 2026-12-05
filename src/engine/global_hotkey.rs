//! System-Wide OS Global Hotkey listener for Instant Quick Capture (C019 / G041).
//!
//! On Windows, registers `Ctrl+Alt+N` via `RegisterHotKey` on a dedicated blocking message thread
//! (zero polling, 0% idle CPU) so pressing the shortcut from any other app immediately wakes
//! NoteSys and opens Drafts Quick Capture. Gracefully no-ops if another app holds the shortcut.

use std::sync::atomic::{AtomicBool, Ordering};

static TRIGGERED: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);

/// Start the OS-level global hotkey listener once (Windows: `Ctrl+Alt+N`).
pub fn start(ctx: egui::Context) {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    #[cfg(windows)]
    {
        let _ = std::thread::Builder::new()
            .name("notesys-global-hotkey".into())
            .spawn(move || {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, RegisterHotKey, UnregisterHotKey};
                use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};
                const HOTKEY_ID: i32 = 0x4E53; // "NS"
                const VK_N: u32 = 0x4E;
                // SAFETY: registers thread-local hotkey for Ctrl+Alt+N; unregistered on exit.
                let ok = unsafe { RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, MOD_CONTROL | MOD_ALT, VK_N) };
                if ok == 0 {
                    return; // conflict with another app: fail gracefully
                }
                let mut msg: MSG = unsafe { std::mem::zeroed() };
                while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                    if msg.message == WM_HOTKEY && msg.wParam == HOTKEY_ID as usize {
                        TRIGGERED.store(true, Ordering::Release);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        ctx.request_repaint();
                    }
                }
                unsafe { UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID) };
            });
    }
    #[cfg(not(windows))]
    {
        let _ = ctx;
    }
}

/// Poll once per UI frame: returns `true` if the system-wide hotkey fired.
pub fn take_triggered() -> bool {
    TRIGGERED.swap(false, Ordering::AcqRel)
}
