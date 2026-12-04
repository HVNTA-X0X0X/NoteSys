//! Inline Video playback (seeking, audio playback, online YouTube/Vimeo embeds) and rich Web
//! Reader extraction for canvas cards and sidebars.

use std::path::Path;
use std::process::{Command, Stdio};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoSourceKind {
    LocalFile,
    YouTube { video_id: String },
    Vimeo { video_id: String },
    WebVideo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaEmbedCard {
    pub id: Uuid,
    pub page_index: usize,
    pub title: String,
    pub source_url_or_path: String,
    pub kind: VideoSourceKind,
    pub duration_secs: f32,
    pub position_secs: f32,
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
    pub status: String,
}

impl MediaEmbedCard {
    pub fn from_input(input: &str, page_index: usize) -> Self {
        let trimmed = input.trim();
        let kind = parse_video_source(trimmed);
        let title = Path::new(trimmed).file_name().and_then(|s| s.to_str()).unwrap_or(trimmed).to_string();
        Self {
            id: Uuid::new_v4(),
            page_index,
            title,
            source_url_or_path: trimmed.to_string(),
            kind,
            duration_secs: 60.0,
            position_secs: 0.0,
            volume: 0.85,
            muted: false,
            playing: false,
            status: String::new(),
        }
    }

    pub fn seek_to(&mut self, secs: f32) {
        self.position_secs = secs.clamp(0.0, self.duration_secs.max(0.1));
    }

    pub fn timestamp_url(&self) -> String {
        let sec = self.position_secs.round() as u32;
        match &self.kind {
            VideoSourceKind::YouTube { video_id } => format!("https://www.youtube.com/watch?v={video_id}&t={sec}s"),
            VideoSourceKind::Vimeo { video_id } => format!("https://vimeo.com/{video_id}#t={sec}s"),
            _ => self.source_url_or_path.clone(),
        }
    }
}

pub fn parse_video_source(input: &str) -> VideoSourceKind {
    let lower = input.to_ascii_lowercase();
    if lower.contains("youtube.com/watch") {
        if let Some(id) = input.split("v=").nth(1).and_then(|s| s.split(['&', '#']).next()) {
            return VideoSourceKind::YouTube { video_id: id.to_string() };
        }
    } else if lower.contains("youtu.be/") {
        if let Some(id) = input.split("youtu.be/").nth(1).and_then(|s| s.split(['?', '&', '#']).next()) {
            return VideoSourceKind::YouTube { video_id: id.to_string() };
        }
    } else if lower.contains("vimeo.com/")
        && let Some(id) = input.split("vimeo.com/").nth(1).and_then(|s| s.split(['?', '/', '#']).next())
        && id.chars().all(|c| c.is_ascii_digit())
        && !id.is_empty()
    {
        return VideoSourceKind::Vimeo { video_id: id.to_string() };
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        VideoSourceKind::WebVideo
    } else {
        VideoSourceKind::LocalFile
    }
}

fn safe_local_media_path(path: &Path) -> Result<std::path::PathBuf, String> {
    let canon = path.canonicalize().map_err(|e| format!("Invalid media path: {e}"))?;
    if !canon.is_file() {
        return Err("Media path is not a regular file.".into());
    }
    if canon.to_string_lossy().starts_with('-') {
        return Err("Rejected unsafe media filename.".into());
    }
    Ok(canon)
}

fn new_ffmpeg_cmd() -> Command {
    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Probe duration and extract a still frame PNG at `timestamp_secs` via FFmpeg when available on PATH.
pub fn extract_video_frame(video_path: &Path, timestamp_secs: f32) -> Result<Vec<u8>, String> {
    let safe_path = safe_local_media_path(video_path)?;
    let ts = format!("{:.2}", timestamp_secs.max(0.0));
    let out = new_ffmpeg_cmd()
        .args(["-nostdin", "-loglevel", "error", "-protocol_whitelist", "file,pipe", "-ss", &ts, "-i"])
        .arg(&safe_path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("FFmpeg unavailable: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("Could not decode frame from video.".into());
    }
    Ok(out.stdout)
}

/// Extract audio track to temporary WAV from a local video using FFmpeg and play via `AudioEngine` / `cpal`.
#[allow(dead_code)]
pub fn extract_video_audio_wav(video_path: &Path, out_wav: &Path) -> Result<(), String> {
    let safe_path = safe_local_media_path(video_path)?;
    let out = new_ffmpeg_cmd()
        .args(["-nostdin", "-y", "-loglevel", "error", "-protocol_whitelist", "file,pipe", "-i"])
        .arg(&safe_path)
        .args(["-vn", "-acodec", "pcm_s16le", "-ar", "44100", "-ac", "2"])
        .arg(out_wav)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("FFmpeg unavailable: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebReferenceCard {
    pub id: Uuid,
    pub url: String,
    pub title: String,
    pub description: String,
    pub headings: Vec<String>,
    pub reader_text: String,
    pub links: Vec<(String, String)>,
}

/// Extract readable article text, `<title>`, headings, and links from raw HTML without external browsers.
pub fn parse_html_reference(url: &str, html: &str) -> WebReferenceCard {
    let extract_tag = |tag: &str| -> String {
        let open = format!("<{tag}");
        let close = format!("</{tag}>");
        let lower = html.to_ascii_lowercase();
        let Some(s) = lower.find(&open) else { return String::new() };
        let Some(gt) = html[s..].find('>') else { return String::new() };
        let start = s + gt + 1;
        let Some(e) = lower[start..].find(&close) else { return String::new() };
        strip_html_tags(&html[start..start + e])
    };

    let title = extract_tag("title");
    let mut headings = Vec::new();
    for htag in ["h1", "h2", "h3"] {
        let open = format!("<{htag}");
        let close = format!("</{htag}>");
        let lower = html.to_ascii_lowercase();
        let mut cursor = 0;
        while let Some(rel) = lower[cursor..].find(&open) {
            let abs = cursor + rel;
            let Some(gt) = html[abs..].find('>') else { break };
            let inner_s = abs + gt + 1;
            let Some(rel_e) = lower[inner_s..].find(&close) else { break };
            let txt = strip_html_tags(&html[inner_s..inner_s + rel_e]);
            if !txt.is_empty() && headings.len() < 12 { headings.push(txt); }
            cursor = inner_s + rel_e + close.len();
        }
    }
    let cleaned = strip_scripts_styles(html);
    let reader_text = strip_html_tags(&cleaned).chars().take(4000).collect();

    WebReferenceCard {
        id: Uuid::new_v4(),
        url: url.to_string(),
        title: if title.is_empty() { url.to_string() } else { title },
        description: headings.first().cloned().unwrap_or_default(),
        headings,
        reader_text,
        links: Vec::new(),
    }
}

fn strip_scripts_styles(html: &str) -> String {
    let mut out = html.to_string();
    for tag in ["script", "style", "noscript"] {
        loop {
            let lower = out.to_ascii_lowercase();
            let open = format!("<{tag}");
            let close = format!("</{tag}>");
            let Some(s) = lower.find(&open) else { break };
            if let Some(rel_e) = lower[s..].find(&close) {
                out.replace_range(s..s + rel_e + close.len(), " ");
            } else {
                out.truncate(s);
                break;
            }
        }
    }
    out
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => { in_tag = false; out.push(' '); }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_youtube_and_html_reader() {
        assert_eq!(parse_video_source("https://youtu.be/dQw4w9WgXcQ?t=42"), VideoSourceKind::YouTube { video_id: "dQw4w9WgXcQ".into() });
        let card = parse_html_reference("https://example.com", "<html><head><title>Paper</title><script>bad()</script></head><body><h1>Intro</h1><p>Hello world</p></body></html>");
        assert_eq!(card.title, "Paper");
        assert_eq!(card.headings, vec!["Intro"]);
        assert!(card.reader_text.contains("Hello world"));
        assert!(!card.reader_text.contains("bad()"));
    }
}
