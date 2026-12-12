//! Local SRT and WebVTT captions for notebook recordings.

use serde::{Deserialize, Serialize};

pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CUES: usize = 10_000;
const MAX_CUE_CHARS: usize = 2_000;
const MAX_SEGMENTS: usize = 256;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<Segment>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Segment {
    pub start_ms: u64,
    pub text: String,
}

pub fn asset_name(clip: uuid::Uuid) -> String {
    format!("transcript_{clip}.json")
}

fn timestamp(text: &str) -> Option<u64> {
    let (clock, fractional) = text.split_once(|character| character == '.' || character == ',')?;
    if !(1..=3).contains(&fractional.len()) {
        return None;
    }
    let mut fields = clock.rsplit(':');
    let seconds = fields.next()?.parse::<u64>().ok()?;
    let minutes = fields.next()?.parse::<u64>().ok()?;
    let hours = match fields.next() {
        Some(h) => h.parse::<u64>().ok()?,
        None => 0,
    };
    if fields.next().is_some() || seconds >= 60 || minutes >= 60 || hours >= 100 {
        return None;
    }
    let millis = fractional.parse::<u64>().ok()?;
    Some((hours * 3600 + minutes * 60 + seconds) * 1000
        + millis * 10_u64.pow(3 - fractional.len() as u32))
}

fn cue_from_lines(lines: &[&str]) -> Option<Cue> {
    if lines.first().is_some_and(|line| {
        let head = line.split_whitespace().next();
        matches!(head, Some("WEBVTT" | "NOTE" | "STYLE" | "REGION"))
    }) {
        return None;
    }
    let timing = lines.iter().take(2).position(|line| line.contains("-->"))?;
    let (start, end) = lines[timing].split_once("-->")?;
    let start_ms = timestamp(start.trim())?;
    let end_ms = timestamp(end.split_whitespace().next()?)?;
    let input = lines[timing + 1..].join(" ");
    let mut text = String::new();
    let mut segment = String::new();
    let mut segment_start = start_ms;
    let mut segments = Vec::new();
    let mut had_timing = false;
    let mut rest = input.as_str();
    while let Some((before, tag_start)) = rest.split_once('<') {
        text.push_str(before);
        segment.push_str(before);
        let Some((tag, after)) = tag_start.split_once('>') else {
            text.push('<');
            segment.push('<');
            rest = tag_start;
            break;
        };
        if let Some(boundary) = timestamp(tag)
            && boundary > segment_start && boundary < end_ms
        {
            had_timing = true;
            if segments.len() < MAX_SEGMENTS && !segment.trim().is_empty() {
                segments.push(Segment {
                    start_ms: segment_start,
                    text: segment.trim().chars().take(MAX_CUE_CHARS).collect(),
                });
            }
            segment.clear();
            segment_start = boundary;
        }
        rest = after;
    }
    text.push_str(rest);
    segment.push_str(rest);
    if had_timing && segments.len() < MAX_SEGMENTS && !segment.trim().is_empty() {
        segments.push(Segment {
            start_ms: segment_start,
            text: segment.trim().chars().take(MAX_CUE_CHARS).collect(),
        });
    }
    if start_ms >= end_ms || text.trim().is_empty() {
        return None;
    }
    Some(Cue {
        start_ms,
        end_ms,
        text: text.trim().chars().take(MAX_CUE_CHARS).collect(),
        segments,
    })
}

pub fn parse(text: &str) -> Result<Vec<Cue>, &'static str> {
    if text.len() as u64 > MAX_BYTES {
        return Err("Captions must be 2 MiB or smaller.");
    }
    let mut cues = Vec::new();
    let mut lines = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            if let Some(cue) = cue_from_lines(&lines) {
                cues.push(cue);
                if cues.len() > MAX_CUES {
                    return Err("Captions exceed 10,000 cues.");
                }
            }
            lines.clear();
        } else {
            lines.push(line);
        }
    }
    if cues.is_empty() {
        return Err("No valid caption cues were found in this SRT or WebVTT file.");
    }
    cues.sort_by_key(|cue| cue.start_ms);
    Ok(cues)
}

pub fn active_cue(cues: &[Cue], position_ms: u64) -> Option<usize> {
    let last = cues.partition_point(|cue| cue.start_ms <= position_ms).checked_sub(1)?;
    (position_ms < cues[last].end_ms).then_some(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_srt_and_crlf_with_a_bom() {
        let cues = parse("\u{feff}1\r\n00:00:01,250 --> 00:00:03,010\r\n<i>A line</i>\r\n").unwrap();
        assert_eq!(cues[0].start_ms, 1250);
        assert_eq!(cues[0].text, "A line");
        assert_eq!(active_cue(&cues, 1250), Some(0));
        assert_eq!(active_cue(&cues, 3010), None);
    }

    #[test]
    fn accepts_webvtt_settings_and_sorts_cues() {
        let cues = parse("WEBVTT\n\nNOTE ignored\n\n00:02.000 --> 00:02.8 align:start\nSecond\n\n00:01.000 --> 00:02.000\nFirst").unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "First");
        assert_eq!(active_cue(&cues, 2100), Some(1));
    }

    #[test]
    fn preserves_real_inline_caption_timestamps() {
        let cues = parse("WEBVTT\n\n00:01.000 --> 00:04.000\nFirst <00:02.500>next").unwrap();
        assert_eq!(cues[0].segments[1].start_ms, 2500);
        assert_eq!(cues[0].segments[1].text, "next");
    }
}
