//! Camera enumeration, still-frame capture, and non-destructive/destructive PNG UV cropping.

use std::io::Cursor;

use image::ImageEncoder as _;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CameraDevice {
    pub index: u32,
    pub name: String,
    pub driver_version: String,
}

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub png_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebcamError {
    NoDevice,
    CaptureFailed(String),
    #[cfg(not(windows))]
    UnsupportedPlatform,
}

impl std::fmt::Display for WebcamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WebcamError::NoDevice => write!(f, "No webcam device detected"),
            WebcamError::CaptureFailed(msg) => write!(f, "Camera capture failed: {msg}"),
            #[cfg(not(windows))]
            WebcamError::UnsupportedPlatform => write!(f, "Camera capture is only implemented on Windows"),
        }
    }
}

/// Enumerate attached Windows camera drivers (VFW capture drivers, dynamic `avicap32.dll` load).
#[cfg(windows)]
pub fn list_cameras() -> Vec<CameraDevice> {
    type CapGetDriverDescFn = unsafe extern "system" fn(u32, *mut u16, i32, *mut u16, i32) -> i32;
    unsafe extern "system" {
        fn LoadLibraryA(lpLibFileName: *const u8) -> isize;
        fn GetProcAddress(hModule: isize, lpProcName: *const u8) -> *const std::ffi::c_void;
        fn FreeLibrary(hLibModule: isize) -> i32;
    }

    // SAFETY: Win32 LoadLibraryA called with a static null-terminated DLL name.
    let hmod = unsafe { LoadLibraryA(c"avicap32.dll".as_ptr().cast()) };
    if hmod == 0 {
        return Vec::new();
    }
    // SAFETY: Win32 GetProcAddress called with a valid HMODULE and static null-terminated symbol name.
    let sym = unsafe { GetProcAddress(hmod, c"capGetDriverDescriptionW".as_ptr().cast()) };
    if sym.is_null() {
        // SAFETY: Win32 FreeLibrary releases an HMODULE previously returned by LoadLibraryA on this thread.
        unsafe { FreeLibrary(hmod) };
        return Vec::new();
    }
    // SAFETY: Function pointer signature matches the documented avicap32.dll ABI and sym was checked non-null.
    let cap_fn: CapGetDriverDescFn = unsafe { std::mem::transmute(sym) };

    let mut out = Vec::new();
    for idx in 0..10u32 {
        let mut name_buf = [0u16; 128];
        let mut ver_buf = [0u16; 128];
        // SAFETY: avicap32.dll capture API called with valid owned UTF-16 buffers/handles and bounded lengths.
        let ok = unsafe {
            cap_fn(
                idx,
                name_buf.as_mut_ptr(),
                name_buf.len() as i32,
                ver_buf.as_mut_ptr(),
                ver_buf.len() as i32,
            )
        };
        if ok != 0 {
            let name = String::from_utf16_lossy(
                &name_buf[..name_buf.iter().position(|&c| c == 0).unwrap_or(name_buf.len())],
            );
            let ver = String::from_utf16_lossy(
                &ver_buf[..ver_buf.iter().position(|&c| c == 0).unwrap_or(ver_buf.len())],
            );
            if !name.trim().is_empty() {
                out.push(CameraDevice { index: idx, name, driver_version: ver });
            }
        }
    }
    // SAFETY: Win32 FreeLibrary releases an HMODULE previously returned by LoadLibraryA on this thread.
    unsafe { FreeLibrary(hmod) };
    out
}

#[cfg(not(windows))]
pub fn list_cameras() -> Vec<CameraDevice> {
    Vec::new()
}

/// Capture one still frame from the selected webcam index as PNG bytes.
pub fn capture_still_png(device_index: u32) -> Result<CapturedFrame, WebcamError> {
    let devices = list_cameras();
    capture_still_with_devices(&devices, device_index)
}

fn capture_still_with_devices(
    devices: &[CameraDevice],
    device_index: u32,
) -> Result<CapturedFrame, WebcamError> {
    if devices.is_empty() {
        return Err(WebcamError::NoDevice);
    }
    let dev = devices
        .iter()
        .find(|d| d.index == device_index)
        .unwrap_or(&devices[0]);

    #[cfg(windows)]
    {
        if let Some(frame) = try_native_vfw_capture(dev.index, &dev.name) {
            return Ok(frame);
        }
        capture_via_winrt_powershell(&dev.name)
    }
    #[cfg(not(windows))]
    {
        let _ = dev;
        Err(WebcamError::UnsupportedPlatform)
    }
}

#[cfg(windows)]
fn capture_via_winrt_powershell(device_name: &str) -> Result<CapturedFrame, WebcamError> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let tmp = tempfile::tempdir().map_err(|e| WebcamError::CaptureFailed(e.to_string()))?;
    let out_path = tmp.path().join("frame.jpg");
    let escaped_path = out_path.display().to_string().replace('\'', "''");
    let ps_script = format!(
        r#"$ErrorActionPreference='Stop';
Add-Type -AssemblyName System.Runtime.WindowsRuntime;
$null = [Windows.Media.Capture.MediaCapture,Windows.Media.Capture,ContentType=WindowsRuntime];
$null = [Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime];
$null = [Windows.Media.MediaProperties.ImageEncodingProperties,Windows.Media.MediaProperties,ContentType=WindowsRuntime];
function Await($op, [Type]$T) {{
  $m = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 }} | Select-Object -First 1;
  $g = $m.MakeGenericMethod($T); $t = $g.Invoke($null, @($op)); $t.Wait(); return $t.Result
}}
function AwaitAction($op) {{
  $m = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and -not $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 }} | Select-Object -First 1;
  $t = $m.Invoke($null, @($op)); $t.Wait()
}}
$mc = New-Object Windows.Media.Capture.MediaCapture;
AwaitAction ($mc.InitializeAsync());
New-Item -ItemType File -Force -Path '{escaped_path}' | Out-Null;
$sf = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync('{escaped_path}')) ([Windows.Storage.StorageFile]);
$enc = [Windows.Media.MediaProperties.ImageEncodingProperties]::CreateJpeg();
AwaitAction ($mc.CapturePhotoToStorageFileAsync($enc, $sf));
$mc.Dispose()"#
    );

    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps_script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| WebcamError::CaptureFailed(e.to_string()))?;

    if !output.status.success() || !out_path.exists() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(WebcamError::CaptureFailed(if stderr.is_empty() {
            "MediaCapture exited with failure".to_string()
        } else {
            stderr
        }));
    }

    let img = image::open(&out_path)
        .map_err(|e| WebcamError::CaptureFailed(e.to_string()))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&img, w, h, image::ExtendedColorType::Rgba8)
        .map_err(|e| WebcamError::CaptureFailed(e.to_string()))?;
    Ok(CapturedFrame {
        png_bytes: png,
        width: w,
        height: h,
        device_name: device_name.to_string(),
    })
}

/// Crop encoded PNG bytes to normalized UV rectangle `[u0, v0, u1, v1]` in `0.0..=1.0`.
pub fn crop_png_by_uv(png_bytes: &[u8], crop_uv: [f32; 4]) -> Result<(Vec<u8>, u32, u32), String> {
    let img = image::ImageReader::new(Cursor::new(png_bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let u0 = crop_uv[0].clamp(0.0, 0.99);
    let v0 = crop_uv[1].clamp(0.0, 0.99);
    let u1 = crop_uv[2].clamp((u0 + 0.01).min(1.0), 1.0);
    let v1 = crop_uv[3].clamp((v0 + 0.01).min(1.0), 1.0);

    let px0 = ((u0 * w as f32).floor() as u32).min(w.saturating_sub(1));
    let py0 = ((v0 * h as f32).floor() as u32).min(h.saturating_sub(1));
    let cw = (((u1 - u0) * w as f32).round() as u32).max(1).min(w - px0);
    let ch = (((v1 - v0) * h as f32).round() as u32).max(1).min(h - py0);

    let sub = image::imageops::crop_imm(&img, px0, py0, cw, ch).to_image();
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(&sub, cw, ch, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok((out, cw, ch))
}

/// Non-blocking webcam capture worker handle so calling camera capture never freezes the UI thread.
pub fn capture_photo_async(device_index: u32) -> std::sync::mpsc::Receiver<Result<CapturedFrame, WebcamError>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("notesys-webcam".into())
        .spawn(move || {
            let _ = tx.send(capture_still_png(device_index));
        });
    rx
}

/// Native Win32 VFW (`avicap32.dll`) zero-PowerShell single-frame grab attempt; returns `None` if
/// the driver is UVC/WinRT-only so caller can cleanly fall back without stalling the UI thread.
#[cfg(windows)]
fn try_native_vfw_capture(device_index: u32, device_name: &str) -> Option<CapturedFrame> {
    use std::os::windows::ffi::OsStrExt;
    type CapCreateCaptureWindowW =
        unsafe extern "system" fn(*const u16, u32, i32, i32, i32, i32, isize, i32) -> isize;
    unsafe extern "system" {
        fn LoadLibraryA(lpLibFileName: *const u8) -> isize;
        fn GetProcAddress(hModule: isize, lpProcName: *const u8) -> *const std::ffi::c_void;
        fn FreeLibrary(hLibModule: isize) -> i32;
        fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn DestroyWindow(hwnd: isize) -> i32;
    }
    const WM_CAP_DRIVER_CONNECT: u32 = 0x0400 + 10;
    const WM_CAP_DRIVER_DISCONNECT: u32 = 0x0400 + 11;
    const WM_CAP_FILE_SAVEDIBW: u32 = 0x0400 + 125;
    const WM_CAP_GRAB_FRAME: u32 = 0x0400 + 60;

    // SAFETY: Win32 LoadLibraryA called with a static null-terminated DLL name.
    let hmod = unsafe { LoadLibraryA(c"avicap32.dll".as_ptr().cast()) };
    if hmod == 0 {
        return None;
    }
    // SAFETY: Win32 GetProcAddress called with a valid HMODULE and static null-terminated symbol name.
    let sym = unsafe { GetProcAddress(hmod, c"capCreateCaptureWindowW".as_ptr().cast()) };
    if sym.is_null() {
        // SAFETY: Win32 FreeLibrary releases an HMODULE previously returned by LoadLibraryA on this thread.
        unsafe { FreeLibrary(hmod) };
        return None;
    }
    // SAFETY: Function pointer signature matches the documented avicap32.dll ABI and sym was checked non-null.
    let create_fn: CapCreateCaptureWindowW = unsafe { std::mem::transmute(sym) };
    let title: Vec<u16> = "NoteSysCap".encode_utf16().chain(Some(0)).collect();
    // SAFETY: avicap32.dll capture API called with valid owned UTF-16 buffers/handles and bounded lengths.
    let hwnd = unsafe { create_fn(title.as_ptr(), 0, 0, 0, 640, 480, 0, 0) };
    if hwnd == 0 {
        // SAFETY: Win32 FreeLibrary releases an HMODULE previously returned by LoadLibraryA on this thread.
        unsafe { FreeLibrary(hmod) };
        return None;
    }
    let tmp = tempfile::tempdir().ok()?;
    let bmp_path = tmp.path().join("vfw.bmp");
    let wide_bmp: Vec<u16> = bmp_path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: avicap32.dll capture API called with valid owned UTF-16 buffers/handles and bounded lengths.
    let ok = unsafe {
        let connected = SendMessageW(hwnd, WM_CAP_DRIVER_CONNECT, device_index as usize, 0) != 0;
        let saved = if connected {
            let _ = SendMessageW(hwnd, WM_CAP_GRAB_FRAME, 0, 0);
            let s = SendMessageW(hwnd, WM_CAP_FILE_SAVEDIBW, 0, wide_bmp.as_ptr() as isize) != 0;
            let _ = SendMessageW(hwnd, WM_CAP_DRIVER_DISCONNECT, 0, 0);
            s
        } else {
            false
        };
        DestroyWindow(hwnd);
        FreeLibrary(hmod);
        saved
    };
    if !ok || !bmp_path.is_file() {
        return None;
    }
    let img = image::open(&bmp_path).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&img, w, h, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(CapturedFrame {
        png_bytes: png,
        width: w,
        height: h,
        device_name: device_name.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_camera_returns_no_device_cleanly() {
        let res = capture_still_with_devices(&[], 0);
        assert_eq!(res.unwrap_err(), WebcamError::NoDevice);
    }

    #[test]
    fn crop_png_by_uv_produces_exact_cropped_dimensions() {
        let img = image::RgbaImage::from_pixel(40, 20, image::Rgba([10, 80, 200, 255]));
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&img, 40, 20, image::ExtendedColorType::Rgba8)
            .unwrap();
        let (cropped, cw, ch) = crop_png_by_uv(&png, [0.25, 0.0, 0.75, 0.5]).unwrap();
        assert_eq!((cw, ch), (20, 10));
        assert!(cropped.starts_with(&[0x89, b'P', b'N', b'G']));
    }
}
