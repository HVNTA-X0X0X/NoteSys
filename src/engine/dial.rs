//! Surface Dial / Radial Controller state machine + Windows HID presence probe.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DialMode {
    #[default]
    Thickness,
    Opacity,
    GridSpacing,
    Zoom,
    UndoRedo,
}

impl DialMode {
    pub const ALL: [DialMode; 5] = [
        DialMode::Thickness,
        DialMode::Opacity,
        DialMode::GridSpacing,
        DialMode::Zoom,
        DialMode::UndoRedo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DialMode::Thickness => "Thickness",
            DialMode::Opacity => "Opacity",
            DialMode::GridSpacing => "Grid",
            DialMode::Zoom => "Zoom",
            DialMode::UndoRedo => "History",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DialAction {
    ModeChanged(DialMode),
    AdjustThickness(f32),
    AdjustOpacity(f32),
    AdjustGridSpacing(f32),
    AdjustZoom(f32),
    Undo,
    Redo,
}

#[derive(Debug, Clone)]
pub struct DialController {
    pub available: bool,
    pub active_mode: DialMode,
    pub angle_deg: f32,
    pub step_accum_deg: f32,
    pub sensitivity_deg: f32,
}

impl Default for DialController {
    fn default() -> Self {
        Self::new()
    }
}

impl DialController {
    pub fn new() -> Self {
        Self {
            available: probe_surface_dial(),
            active_mode: DialMode::Thickness,
            angle_deg: 0.0,
            step_accum_deg: 0.0,
            sensitivity_deg: 10.0,
        }
    }

    pub fn set_mode(&mut self, mode: DialMode) -> DialAction {
        self.active_mode = mode;
        self.step_accum_deg = 0.0;
        DialAction::ModeChanged(mode)
    }

    pub fn cycle_mode(&mut self) -> DialAction {
        let idx = DialMode::ALL.iter().position(|&m| m == self.active_mode).unwrap_or(0);
        let next = DialMode::ALL[(idx + 1) % DialMode::ALL.len()];
        self.set_mode(next)
    }

    /// Process a dial rotation delta in degrees (`+` clockwise, `-` counter-clockwise).
    pub fn on_rotate_deg(&mut self, delta_deg: f32) -> Vec<DialAction> {
        self.angle_deg = (self.angle_deg + delta_deg).rem_euclid(360.0);
        self.step_accum_deg += delta_deg;
        let detent = self.sensitivity_deg.max(2.0);
        let mut actions = Vec::new();
        while self.step_accum_deg >= detent {
            self.step_accum_deg -= detent;
            actions.push(self.step_action(1));
        }
        while self.step_accum_deg <= -detent {
            self.step_accum_deg += detent;
            actions.push(self.step_action(-1));
        }
        actions
    }

    fn step_action(&self, dir: i32) -> DialAction {
        let s = dir as f32;
        match self.active_mode {
            DialMode::Thickness => DialAction::AdjustThickness(0.25 * s),
            DialMode::Opacity => DialAction::AdjustOpacity(0.05 * s),
            DialMode::GridSpacing => DialAction::AdjustGridSpacing(1.0 * s),
            DialMode::Zoom => DialAction::AdjustZoom(0.05 * s),
            DialMode::UndoRedo => {
                if dir > 0 { DialAction::Redo } else { DialAction::Undo }
            }
        }
    }
}

/// Probe Windows Raw Input HID devices for a Surface Dial / Radial Controller (`UsagePage=0x01, Usage=0x0E`).
#[cfg(windows)]
pub fn probe_surface_dial() -> bool {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RawInputDeviceList {
        hdevice: isize,
        dw_type: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RidDeviceInfoHid {
        dw_vendor_id: u32,
        dw_product_id: u32,
        dw_version_number: u32,
        us_usage_page: u16,
        us_usage: u16,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RidDeviceInfo {
        cb_size: u32,
        dw_type: u32,
        hid: RidDeviceInfoHid,
        _pad: [u32; 4],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetRawInputDeviceList(
            pRawInputDeviceList: *mut RawInputDeviceList,
            puiNumDevices: *mut u32,
            cbSize: u32,
        ) -> u32;
        fn GetRawInputDeviceInfoW(
            hDevice: isize,
            uiCommand: u32,
            pData: *mut std::ffi::c_void,
            pcbSize: *mut u32,
        ) -> u32;
    }

    const RIM_TYPEHID: u32 = 2;
    const RIDI_DEVICEINFO: u32 = 0x2000_000B;

    let mut count = 0u32;
    let sz = std::mem::size_of::<RawInputDeviceList>() as u32;
    // SAFETY: Win32 GetRawInputDeviceList / GetRawInputDeviceInfoW called with exact struct sizes and owned Vec/struct storage.
    if unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, sz) } == u32::MAX || count == 0 {
        return false;
    }
    let mut list = vec![RawInputDeviceList { hdevice: 0, dw_type: 0 }; count as usize];
    // SAFETY: Win32 GetRawInputDeviceList / GetRawInputDeviceInfoW called with exact struct sizes and owned Vec/struct storage.
    let got = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut count, sz) };
    if got == u32::MAX {
        return false;
    }
    for dev in list.into_iter().take(got as usize) {
        if dev.dw_type != RIM_TYPEHID {
            continue;
        }
        let mut info = RidDeviceInfo {
            cb_size: std::mem::size_of::<RidDeviceInfo>() as u32,
            dw_type: 0,
            hid: RidDeviceInfoHid {
                dw_vendor_id: 0,
                dw_product_id: 0,
                dw_version_number: 0,
                us_usage_page: 0,
                us_usage: 0,
            },
            _pad: [0; 4],
        };
        let mut info_sz = info.cb_size;
        // SAFETY: Win32 GetRawInputDeviceList / GetRawInputDeviceInfoW called with exact struct sizes and owned Vec/struct storage.
        let rc = unsafe {
            GetRawInputDeviceInfoW(
                dev.hdevice,
                RIDI_DEVICEINFO,
                (&mut info as *mut RidDeviceInfo).cast(),
                &mut info_sz,
            )
        };
        if rc != u32::MAX && info.dw_type == RIM_TYPEHID
            && ((info.hid.us_usage_page == 0x01 && info.hid.us_usage == 0x0E)
                || (info.hid.dw_vendor_id == 0x045E && info.hid.dw_product_id == 0x091B))
            {
                return true;
            }
    }
    false
}

#[cfg(not(windows))]
pub fn probe_surface_dial() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dial_rotation_emits_detent_actions_and_cycles_modes() {
        let mut dial = DialController::new();
        assert_eq!(dial.active_mode, DialMode::Thickness);
        assert_eq!(dial.on_rotate_deg(25.0), vec![DialAction::AdjustThickness(0.25), DialAction::AdjustThickness(0.25)]);

        assert_eq!(dial.cycle_mode(), DialAction::ModeChanged(DialMode::Opacity));
        assert_eq!(dial.on_rotate_deg(-12.0), vec![DialAction::AdjustOpacity(-0.05)]);

        dial.set_mode(DialMode::UndoRedo);
        assert_eq!(dial.on_rotate_deg(-10.0), vec![DialAction::Undo]);
        assert_eq!(dial.on_rotate_deg(10.0), vec![DialAction::Redo]);
    }
}
