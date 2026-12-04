//! Upscayl (`upscayl-ncnn`) AI Image Upscaling bridge & crisp native Rust fallback.
//!
//! Invokes the standalone `upscayl-ncnn` Vulkan Real-ESRGAN binary as an external subprocess
//! (preserving clean AGPL-3.0 separation from NoteSys's native Rust binary), with automatic
//! discovery across `%LOCALAPPDATA%\NoteSys\upscayl`, `C:\Program Files\Upscayl\resources\bin`,
//! and `PATH`, plus a fast native Rust Lanczos3 + unsharp-mask fallback for non-Vulkan systems.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use image::{DynamicImage, GenericImageView, ImageEncoder, RgbaImage, imageops::FilterType};

use crate::cloud::http::{HttpRequest, default_client};

/// Global runtime toggle synced from Settings (`app.tools.auto_upscale_images`).
static AUTO_UPSCALE_ENABLED: AtomicBool = AtomicBool::new(false);

pub fn is_auto_upscale_enabled() -> bool {
    AUTO_UPSCALE_ENABLED.load(Ordering::Relaxed)
}

pub fn set_auto_upscale_enabled(on: bool) {
    AUTO_UPSCALE_ENABLED.store(on, Ordering::Relaxed);
}

/// Official Upscayl Real-ESRGAN NCNN models.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum UpscaylModel {
    #[default]
    Standard4x,
    Lite4x,
    Remacri4x,
    UltramixBalanced4x,
    Ultrasharp4x,
    DigitalArt4x,
    HighFidelity4x,
}

impl UpscaylModel {
    pub const ALL: [Self; 7] = [
        Self::Standard4x,
        Self::Lite4x,
        Self::Remacri4x,
        Self::UltramixBalanced4x,
        Self::Ultrasharp4x,
        Self::DigitalArt4x,
        Self::HighFidelity4x,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Standard4x => "upscayl-standard-4x",
            Self::Lite4x => "upscayl-lite-4x",
            Self::Remacri4x => "remacri-4x",
            Self::UltramixBalanced4x => "ultramix-balanced-4x",
            Self::Ultrasharp4x => "ultrasharp-4x",
            Self::DigitalArt4x => "digital-art-4x",
            Self::HighFidelity4x => "high-fidelity-4x",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard4x => "Upscayl Standard 4x",
            Self::Lite4x => "Upscayl Lite 4x (Fast)",
            Self::Remacri4x => "Remacri 4x (Natural Photo)",
            Self::UltramixBalanced4x => "Ultramix Balanced 4x",
            Self::Ultrasharp4x => "Ultrasharp 4x (Text & Diagrams)",
            Self::DigitalArt4x => "Digital Art 4x (Illustrations)",
            Self::HighFidelity4x => "High Fidelity 4x (HFA2k)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct UpscaylOptions {
    pub model: UpscaylModel,
    pub scale: u8,
    pub gpu_id: Option<String>,
    pub allow_native_fallback: bool,
}

impl Default for UpscaylOptions {
    fn default() -> Self {
        Self {
            model: UpscaylModel::Ultrasharp4x,
            scale: 2,
            gpu_id: None,
            allow_native_fallback: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct UpscaylOutcome {
    pub engine: &'static str,
    pub orig_dims: (u32, u32),
    pub out_dims: (u32, u32),
}

/// Directory where NoteSys stores a user-downloaded `upscayl-ncnn` binary and its NCNN models.
pub fn install_dir() -> PathBuf {
    crate::model::archive::app_data_dir().join("upscayl")
}

/// Locate an installed `upscayl-ncnn` / `upscayl-bin` executable.
pub fn find_upscayl_binary() -> Option<PathBuf> {
    let bin_names = if cfg!(windows) {
        ["upscayl-bin.exe", "upscayl-ncnn.exe", "realesrgan-ncnn-vulkan.exe"]
    } else {
        ["upscayl-bin", "upscayl-ncnn", "realesrgan-ncnn-vulkan"]
    };

    let mut search_dirs = vec![
        install_dir(),
        install_dir().join("bin"),
        PathBuf::from(r"C:\Program Files\Upscayl\resources\bin"),
    ];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        search_dirs.push(PathBuf::from(local).join("Programs").join("Upscayl").join("resources").join("bin"));
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        search_dirs.extend(std::env::split_paths(&path_env));
    }

    for dir in search_dirs {
        for name in bin_names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Locate the Upscayl NCNN `models/` directory containing `.bin` + `.param` files.
pub fn find_models_dir(bin_path: Option<&Path>) -> Option<PathBuf> {
    let mut candidates = vec![
        install_dir().join("models"),
        PathBuf::from(r"C:\Program Files\Upscayl\resources\models"),
    ];
    if let Some(bin) = bin_path
        && let Some(parent) = bin.parent()
    {
        candidates.push(parent.join("models"));
        if let Some(grand) = parent.parent() {
            candidates.push(grand.join("models"));
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join("Programs").join("Upscayl").join("resources").join("models"));
    }
    candidates.into_iter().find(|d| d.is_dir())
}

/// Download the latest official `upscayl/upscayl-ncnn` binary ZIP from GitHub Releases into `%LOCALAPPDATA%\NoteSys\upscayl`.
pub fn download_upscayl_ncnn() -> Result<PathBuf, String> {
    let client = default_client();
    let req = HttpRequest::get("https://api.github.com/repos/upscayl/upscayl-ncnn/releases/latest")
        .header("User-Agent", "NoteSys-Upscayl-Bridge/3.7")
        .header("Accept", "application/vnd.github+json");
    let resp = client.send(&req).map_err(|e| e.to_string())?.checked().map_err(|e| e.to_string())?;
    let json = resp.json().map_err(|e| e.to_string())?;

    let target_os = if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" };
    let url = json
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|item| {
                let name = item.get("name")?.as_str()?.to_ascii_lowercase();
                if name.contains(target_os) && name.ends_with(".zip") {
                    item.get("browser_download_url")?.as_str().map(str::to_owned)
                } else {
                    None
                }
            })
        })
        .ok_or_else(|| format!("No {target_os} upscayl-ncnn release asset found."))?;

    let dl = client
        .send(&HttpRequest::get(&url).header("User-Agent", "NoteSys-Upscayl-Bridge/3.7"))
        .map_err(|e| e.to_string())?
        .checked()
        .map_err(|e| e.to_string())?;

    // Verify SHA-256 checksum when pinned via NOTESYS_UPSCAYL_SHA256 (recommended for supply-chain hardening).
    let actual_sha256 = sha256_hex(&dl.body);
    if let Ok(expected) = std::env::var("NOTESYS_UPSCAYL_SHA256") {
        let exp = expected.trim().to_ascii_lowercase();
        if !exp.is_empty() && actual_sha256 != exp {
            return Err(format!(
                "Upscayl SHA-256 mismatch: expected {exp}, got {actual_sha256}. Download aborted."
            ));
        }
    }
    let dest = install_dir();
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let _ = crate::model::archive::write_file_atomically(
        &dest.join("release.sha256"),
        format!("{actual_sha256}  {url}
").as_bytes(),
    );
    extract_zip_bounded(&dl.body, &dest, 256 * 1024 * 1024)?;
    find_upscayl_binary().ok_or_else(|| format!("Downloaded archive extracted to {}, but upscayl-bin was not found inside.", dest.display()))
}

fn extract_zip_bounded(bytes: &[u8], dest: &Path, max_total: u64) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("Invalid ZIP: {e}"))?;
    let mut total = 0u64;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else { continue };
        let out = dest.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        let remaining = max_total.saturating_sub(total);
        if remaining == 0 {
            return Err("Upscayl archive exceeds safety limit.".into());
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut buf = Vec::with_capacity(entry.size().min(16 * 1024 * 1024) as usize);
        entry.take(remaining + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
        if buf.len() as u64 > remaining {
            return Err("Upscayl archive exceeds safety limit.".into());
        }
        total = total.saturating_add(buf.len() as u64);
        crate::model::archive::write_file_atomically(&out, &buf)?;
    }
    Ok(())
}

/// Upscale an image file to `output` using `upscayl-ncnn` Vulkan AI when installed, or native
/// Rust Lanczos3 + unsharp-mask fallback when `opts.allow_native_fallback` is true.
pub fn upscale_file(input: &Path, output: &Path, opts: &UpscaylOptions) -> Result<UpscaylOutcome, String> {
    let src_bytes = fs::read(input).map_err(|e| format!("Read {}: {e}", input.display()))?;
    let src_img = image::load_from_memory(&src_bytes).map_err(|e| format!("Decode image: {e}"))?;
    let orig_dims = src_img.dimensions();
    let scale = opts.scale.clamp(2, 4);

    if let Some(bin) = find_upscayl_binary() {
        let mut cmd = Command::new(&bin);
        cmd.arg("-i")
            .arg(input)
            .arg("-o")
            .arg(output)
            .arg("-s")
            .arg(scale.to_string())
            .arg("-n")
            .arg(opts.model.id())
            .arg("-f")
            .arg("png")
            .stdin(Stdio::null());
        if let Some(models_dir) = find_models_dir(Some(&bin)) {
            cmd.arg("-m").arg(models_dir);
        }
        if let Some(gpu) = opts.gpu_id.as_deref().filter(|s| !s.trim().is_empty()) {
            cmd.arg("-g").arg(gpu.trim());
        }
        if let Ok(res) = cmd.output()
            && res.status.success()
            && output.is_file()
            && let Ok(out_bytes) = fs::read(output)
            && let Ok(out_img) = image::load_from_memory(&out_bytes)
        {
            return Ok(UpscaylOutcome {
                engine: "Upscayl NCNN (Vulkan AI)",
                orig_dims,
                out_dims: out_img.dimensions(),
            });
        }
    }

    if !opts.allow_native_fallback {
        return Err("upscayl-ncnn binary not found or Vulkan GPU unavailable.".into());
    }

    let upscaled = upscale_native_lanczos_sharpen(&src_img, u32::from(scale), 4096);
    let out_dims = upscaled.dimensions();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(upscaled.as_raw(), out_dims.0, out_dims.1, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    crate::model::archive::write_file_atomically(output, &png)?;
    Ok(UpscaylOutcome {
        engine: "Native Lanczos3 + Unsharp",
        orig_dims,
        out_dims,
    })
}

/// Automatically upscale low-resolution imported images (`max_side < 1000 px`) in memory when
/// `is_auto_upscale_enabled()` is on, never exceeding `4096 px` to keep RAM/VRAM bounded.
pub fn maybe_auto_upscale_image(img: DynamicImage) -> DynamicImage {
    if !is_auto_upscale_enabled() {
        return img;
    }
    let (w, h) = img.dimensions();
    let max_side = w.max(h);
    if max_side == 0 || max_side >= 1000 {
        return img;
    }
    let scale = if max_side <= 400 { 3 } else { 2 };

    // If `upscayl-ncnn` is installed locally, run Vulkan Real-ESRGAN via a temp directory.
    if find_upscayl_binary().is_some()
        && let Ok(tmp) = tempfile::tempdir()
    {
        let inp = tmp.path().join("in.png");
        let out = tmp.path().join("out.png");
        if img.save(&inp).is_ok()
            && upscale_file(
                &inp,
                &out,
                &UpscaylOptions {
                    model: UpscaylModel::Ultrasharp4x,
                    scale,
                    gpu_id: None,
                    allow_native_fallback: false,
                },
            )
            .is_ok()
            && let Ok(bytes) = fs::read(&out)
            && let Ok(enhanced) = image::load_from_memory(&bytes)
        {
            return enhanced;
        }
    }

    DynamicImage::ImageRgba8(upscale_native_lanczos_sharpen(&img, u32::from(scale), 4096))
}

/// High-clarity native Rust 2x-4x upscaler using Lanczos3 resampling + gentle unsharp mask.
pub fn upscale_native_lanczos_sharpen(img: &DynamicImage, scale: u32, max_side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let scale = scale.clamp(1, 4);
    let mut tw = w.saturating_mul(scale).max(1);
    let mut th = h.saturating_mul(scale).max(1);
    if tw > max_side || th > max_side {
        let f = max_side as f32 / tw.max(th) as f32;
        tw = ((tw as f32 * f).round() as u32).max(1);
        th = ((th as f32 * f).round() as u32).max(1);
    }
    let resized = img.resize_exact(tw, th, FilterType::Lanczos3);
    resized.unsharpen(0.85, 2).to_rgba8()
}

/// Compute lowercase hex SHA-256 digest of arbitrary bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_upscaler_doubles_resolution_within_bounds() {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 48, image::Rgba([20, 90, 200, 255])));
        let up = upscale_native_lanczos_sharpen(&img, 2, 4096);
        assert_eq!(up.dimensions(), (128, 96));

        let capped = upscale_native_lanczos_sharpen(&img, 4, 100);
        assert_eq!(capped.dimensions().0.max(capped.dimensions().1), 100);
    }
}
