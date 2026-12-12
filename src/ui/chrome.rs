//! Custom window chrome: drag region, minimize / maximize / close buttons and edge resizing,
//! replacing the native Windows title bar so it matches the app's own design.

use egui::{
    Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, ViewportCommand,
    viewport::ResizeDirection,
};

use super::theme::*;

fn is_maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

fn toggle_maximize(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized(ctx)));
}

#[derive(Clone, Copy)]
enum ModalPointerAction {
    Move,
    Resize,
}

const TOP_RESIZE_STRIP_PX: f32 = 3.0;

pub(crate) fn primary_button_down(ctx: &egui::Context) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        // SAFETY: Win32 GetAsyncKeyState / DwmSetWindowAttribute called with valid HWND and 4-byte i32 attribute buffer.
        let mouse_down = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) < 0 };
        mouse_down || (super::motion::touch(ctx) && ctx.input(|i| i.pointer.primary_down()))
    }
    #[cfg(not(windows))]
    ctx.input(|i| i.pointer.primary_down())
}

pub(crate) fn restore_arrow_cursor(ctx: &egui::Context) {
    ctx.set_cursor_icon(CursorIcon::Default);
    #[cfg(windows)]
    // SAFETY: Win32 GetAsyncKeyState / DwmSetWindowAttribute called with valid HWND and 4-byte i32 attribute buffer.
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IDC_ARROW, LoadCursorW, SetCursor};
        let arrow = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        if !arrow.is_null() {
            SetCursor(arrow);
        }
    }
}

fn begin_modal_pointer_action(ctx: &egui::Context, action: ModalPointerAction, command: ViewportCommand) {
    ctx.data_mut(|d| d.insert_temp(modal_pointer_id(), action));
    ctx.request_repaint_after(std::time::Duration::from_millis(16));
    ctx.send_viewport_cmd(command);
}

fn modal_pointer_id() -> Id {
    Id::new("notesys_modal_pointer")
}

#[cfg(windows)]
pub fn apply_window_style(frame: &eframe::Frame, dark: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;

    let Ok(handle) = frame.window_handle() else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    let hwnd = handle.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    let set = |attribute, value: i32| {
        // These DWM attributes accept a pointer to a 32-bit integer.
        // SAFETY: Win32 GetAsyncKeyState / DwmSetWindowAttribute called with valid HWND and 4-byte i32 attribute buffer.
        unsafe { DwmSetWindowAttribute(hwnd, attribute, (&value as *const i32).cast(), 4) };
    };
    set(20, dark as i32); // DWMWA_USE_IMMERSIVE_DARK_MODE
    set(33, 2); // DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND
    set(38, 1); // DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE
}

#[cfg(not(windows))]
pub fn apply_window_style(_frame: &eframe::Frame, _dark: bool) {}

/// Make the whole of `rect` a window drag handle. Call *before* adding widgets inside it so
/// buttons and tabs placed afterwards keep priority over the drag area.
pub fn drag_region(ui: &mut Ui, rect: Rect) {
    let r = ui.interact(rect, Id::new("window_drag_region").with(rect.min.x as i32), Sense::click_and_drag());
    if r.double_clicked() {
        toggle_maximize(ui.ctx());
    } else if r.drag_started_by(egui::PointerButton::Primary) {
        begin_modal_pointer_action(ui.ctx(), ModalPointerAction::Move, ViewportCommand::StartDrag);
    }
}

enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn caption_button(ui: &mut Ui, glyph: Glyph, danger: bool, tip: &str, fg_override: Option<Color32>) -> egui::Response {
    // Native Windows 11 Fluent caption button proportions (46x32, sharp hover fill, 1px strokes)
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(46.0, 32.0), Sense::click());
    let resp = resp.on_hover_text(tip);
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = super::motion::hover_fade(ui.ctx(), resp.id.with("cap_hov"), hovered);
    if hov > 0.01 {
        let fill = if danger {
            Color32::from_rgb(196, 43, 28) // Windows 11 Fluent close red (#C42B1C)
        } else if fg_override.is_some() || is_dark() {
            Color32::from_white_alpha(24)
        } else {
            Color32::from_black_alpha(14)
        };
        ui.painter().rect_filled(rect, 0.0, fill.gamma_multiply(hov));
    }
    let base_col = fg_override.unwrap_or_else(text_primary);
    let col = if danger {
        base_col.lerp_to_gamma(Color32::WHITE, hov)
    } else {
        base_col
    };
    let st = Stroke::new(1.0_f32, col);
    let c = rect.center();
    let p = ui.painter();
    match glyph {
        Glyph::Minimize => {
            p.line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x + 5.0, c.y)], st);
        }
        Glyph::Maximize => {
            p.rect_stroke(Rect::from_center_size(c, Vec2::splat(10.0)), 0.0, st, egui::StrokeKind::Middle);
        }
        Glyph::Restore => {
            p.rect_stroke(Rect::from_center_size(c + Vec2::new(-1.0, 1.5), Vec2::splat(8.0)), 0.0, st, egui::StrokeKind::Middle);
            p.line_segment([Pos2::new(c.x - 1.0, c.y - 4.5), Pos2::new(c.x + 5.0, c.y - 4.5)], st);
            p.line_segment([Pos2::new(c.x + 5.0, c.y - 4.5), Pos2::new(c.x + 5.0, c.y + 1.5)], st);
        }
        Glyph::Close => {
            p.line_segment([Pos2::new(c.x - 4.5, c.y - 4.5), Pos2::new(c.x + 4.5, c.y + 4.5)], st);
            p.line_segment([Pos2::new(c.x + 4.5, c.y - 4.5), Pos2::new(c.x - 4.5, c.y + 4.5)], st);
        }
    }
    resp
}

/// Minimize / maximize-restore / close, laid out for a right-to-left row (close is rightmost).
pub fn window_controls(ui: &mut Ui) {
    window_controls_inner(ui, None);
}

/// Same window controls for dark/navy chrome such as the GoodNotes editor tab bar.
pub fn window_controls_on_dark(ui: &mut Ui) {
    window_controls_inner(ui, Some(tab_bar_icon_fg()));
}

fn window_controls_inner(ui: &mut Ui, fg: Option<Color32>) {
    let ctx = ui.ctx().clone();
    if caption_button(ui, Glyph::Close, true, "Close", fg).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    let max = is_maximized(&ctx);
    let (g, tip) = if max { (Glyph::Restore, "Restore") } else { (Glyph::Maximize, "Maximize") };
    if caption_button(ui, g, false, tip, fg).clicked() {
        toggle_maximize(&ctx);
    }
    if caption_button(ui, Glyph::Minimize, false, "Minimize", fg).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

/// Exact screen-space rectangle of the titlebar brand emblem on the library screen.
/// Shared with `ui::splash` so the splash emblem lands on the exact pixel with zero jump.
pub fn library_emblem_rect(screen: Rect) -> Rect {
    // `library_titlebar` is 32 pt tall with `inner_margin(Margin::symmetric(8, 0))`, so
    // `bar.left() == screen.left() + 8.0`, placing the emblem center at `screen.left() + 28.0`.
    let center = Pos2::new(screen.left() + 28.0, screen.top() + 16.0);
    Rect::from_center_size(center, Vec2::splat(18.0))
}

/// Slim title strip for the library screen (the workspace puts the controls in its tab bar).
pub fn show_library_titlebar(ctx: &egui::Context) {
    let screen = ctx.screen_rect();
    egui::TopBottomPanel::top("library_titlebar")
        .exact_height(32.0)
        .frame(egui::Frame::new().fill(bg_library_sidebar()).inner_margin(egui::Margin::symmetric(8, 0)))
        .show(ctx, |ui| {
            let bar = ui.max_rect();
            drag_region(ui, bar);
            ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    window_controls(ui);
                });
            });
            // Brand mark on the left (exact shared rect with splash landing)
            let p = ui.painter();
            let emblem_rect = library_emblem_rect(screen);
            ctx.data_mut(|d| d.insert_temp(Id::new("titlebar_emblem_rect"), emblem_rect));
            let c = emblem_rect.center();
            crate::brand::paint_emblem(p, emblem_rect);
            p.text(
                Pos2::new(c.x + 16.0, c.y),
                egui::Align2::LEFT_CENTER,
                "NoteSys",
                egui::FontId::proportional(12.5),
                text_secondary(),
            );
            p.hline(
                bar.left()..=bar.right(),
                bar.bottom() - 0.5,
                Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.65)),
            );
        });
}

/// Edge / corner resizing for the undecorated window.
pub fn handle_window_resize(ctx: &egui::Context, interactive_hot: bool) {
    let active = ctx.data(|d| d.get_temp::<ModalPointerAction>(modal_pointer_id())).is_some();
    if active {
        if primary_button_down(ctx) && ctx.input(|i| i.focused) {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return;
        }
        ctx.data_mut(|d| d.remove::<ModalPointerAction>(modal_pointer_id()));
        restore_arrow_cursor(ctx);
        // Windows can consume the button-up event in its modal move/resize loop.
        return;
    }
    if interactive_hot || is_maximized(ctx) {
        return;
    }
    let screen = ctx.screen_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let m = 6.0;
    let l = pos.x < screen.left() + m;
    let r = pos.x > screen.right() - m;
    let t = pos.y < screen.top() + TOP_RESIZE_STRIP_PX;
    let b = pos.y > screen.bottom() - m;
    let dir = match (l, r, t, b) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (_, true, true, _) => Some(ResizeDirection::NorthEast),
        (true, _, _, true) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, ..) => Some(ResizeDirection::West),
        (_, true, ..) => Some(ResizeDirection::East),
        (_, _, true, _) => Some(ResizeDirection::North),
        (_, _, _, true) => Some(ResizeDirection::South),
        _ => None,
    };
    if let Some(d) = dir {
        ctx.set_cursor_icon(match d {
            ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
            ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
            ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
            _ => CursorIcon::ResizeNeSw,
        });
        if ctx.input(|i| i.pointer.primary_pressed()) {
            begin_modal_pointer_action(ctx, ModalPointerAction::Resize, ViewportCommand::BeginResize(d));
        }
    }
}
