use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use egui::{TextureHandle, Ui};
use uuid::Uuid;

const WIDTH: usize = 480;
const HEIGHT: usize = 270;

#[derive(Default)]
pub struct VideoPlayer {
    source: Option<Playback>,
    error: Option<(Uuid, String)>,
    seen: Option<Instant>,
}

struct Playback {
    id: Uuid,
    child: Option<Child>,
    media: Option<tempfile::NamedTempFile>,
    frames: Receiver<Vec<u8>>,
    texture: Option<TextureHandle>,
}

impl Drop for Playback {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let media = self.media.take();
            let _ = child.kill();
            if !matches!(child.try_wait(), Ok(Some(_))) {
                // Reap off the UI thread so stopping video never freezes the frame loop.
                std::thread::spawn(move || {
                    let _ = child.wait();
                    drop(media);
                });
            }
        }
    }
}

impl VideoPlayer {
    pub fn tick(&mut self) {
        if self.source.is_some() && self.seen.is_some_and(|seen| seen.elapsed() > Duration::from_secs(2)) {
            self.source = None;
        }
    }

    fn start(&mut self, ui: &Ui, id: Uuid, bytes: &[u8]) -> Result<(), String> {
        self.source = None;
        let mut media = tempfile::Builder::new().suffix(".media").tempfile().map_err(|error| error.to_string())?;
        media.write_all(bytes).map_err(|error| error.to_string())?;
        let local_decoder = std::env::current_exe().ok()
            .and_then(|path| path.parent().map(|path| path.join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" })))
            .filter(|path| path.is_file());
        let mut decoder = Command::new(local_decoder.unwrap_or_else(|| "ffmpeg".into()));
        #[cfg(windows)] {
            use std::os::windows::process::CommandExt;
            decoder.creation_flags(0x0800_0000);
        }
        let mut child = decoder.args(["-nostdin", "-hide_banner", "-loglevel", "error",
            "-protocol_whitelist", "file,pipe", "-format_whitelist", "mov,matroska,avi",
            "-threads", "2", "-re", "-i"]).arg(media.path())
            .args(["-an", "-sn", "-dn", "-filter_threads", "1",
                "-vf", "fps=24,scale=480:270:force_original_aspect_ratio=decrease,pad=480:270:(ow-iw)/2:(oh-ih)/2",
                "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
            .map_err(|error| format!("Could not start the FFmpeg video decoder: {error}. Install FFmpeg or put it beside NoteSys."))?;
        let mut pipe = child.stdout.take().ok_or("The decoder did not open its output.")?;
        let (send, frames) = mpsc::sync_channel(2);
        let repaint = ui.ctx().clone();
        std::thread::spawn(move || {
            loop {
                let mut bytes = vec![0; WIDTH * HEIGHT * 3];
                if pipe.read_exact(&mut bytes).is_err() || send.send(bytes).is_err() { break; }
                repaint.request_repaint();
            }
            repaint.request_repaint();
        });
        self.source = Some(Playback {id, child: Some(child), media: Some(media), frames, texture:None});
        self.seen = Some(Instant::now());
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui, id: Uuid, bytes: &[u8]) {
        let playing = self.source.as_ref().is_some_and(|source| source.id == id);
        if !playing {
            if ui.button("Play video inline").clicked() {
                self.error = self.start(ui, id, bytes).err().map(|error| (id, error));
            }
            if let Some((owner, error)) = &self.error && *owner == id { ui.weak(error); }
            return;
        }
        self.seen = Some(Instant::now());
        if ui.button("Stop video").clicked() { self.source = None; return; }
        let Some(source) = &mut self.source else { return; };
        let mut latest = None;
        let ended = loop {
            match source.frames.try_recv() {
                Ok(frame) => latest = Some(frame),
                Err(TryRecvError::Empty) => break false,
                Err(TryRecvError::Disconnected) => break true,
            }
        };
        if let Some(frame) = latest {
            let image = egui::ColorImage::from_rgb([WIDTH, HEIGHT], &frame);
            if let Some(texture) = &mut source.texture { texture.set(image, egui::TextureOptions::LINEAR); }
            else { source.texture = Some(ui.ctx().load_texture("inline video", image, egui::TextureOptions::LINEAR)); }
        }
        if let Some(texture) = &source.texture {
            let width = ui.available_width().clamp(48.0, WIDTH as f32);
            ui.image((texture.id(), egui::vec2(width, width * HEIGHT as f32 / WIDTH as f32)));
        } else if ended {
            self.error = Some((id, "The decoder returned no video frames. Check the file format and your FFmpeg installation.".into()));
            self.source = None;
            ui.ctx().request_repaint();
        } else { ui.weak("Opening video…"); }
    }
}
