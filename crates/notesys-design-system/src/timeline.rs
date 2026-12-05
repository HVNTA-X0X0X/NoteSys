//! Shotreel-inspired reusable keyframe animation timeline for Studio & handwriting replay.
//! Kept strictly separate from routine notebook editing.

use crate::motion::{Curve, EASE_IN_OUT, EASE_OUT};

/// 2D visual transform interpolated across keyframes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform2D {
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation_rad: f32,
    pub opacity: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_rad: 0.0,
            opacity: 1.0,
        }
    }
}

impl Transform2D {
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            scale_x: mix(self.scale_x, other.scale_x),
            scale_y: mix(self.scale_y, other.scale_y),
            rotation_rad: mix(self.rotation_rad, other.rotation_rad),
            opacity: mix(self.opacity, other.opacity).clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe {
    pub time_s: f32,
    pub value: Transform2D,
    pub easing: Curve,
}

#[derive(Debug, Clone)]
pub struct Track {
    pub target_id: String,
    pub keyframes: Vec<Keyframe>,
}

impl Track {
    pub fn new(target_id: impl Into<String>) -> Self {
        Self {
            target_id: target_id.into(),
            keyframes: Vec::new(),
        }
    }

    pub fn add_keyframe(&mut self, time_s: f32, value: Transform2D, easing: Curve) {
        self.keyframes.push(Keyframe {
            time_s: time_s.max(0.0),
            value,
            easing,
        });
        self.keyframes.sort_by(|a, b| a.time_s.total_cmp(&b.time_s));
    }

    pub fn sample(&self, time_s: f32) -> Transform2D {
        if self.keyframes.is_empty() {
            return Transform2D::default();
        }
        if time_s <= self.keyframes[0].time_s {
            return self.keyframes[0].value;
        }
        let Some(last) = self.keyframes.last() else { return Transform2D::default(); };
        if time_s >= last.time_s {
            return last.value;
        }
        for pair in self.keyframes.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if time_s >= a.time_s && time_s <= b.time_s {
                let span = (b.time_s - a.time_s).max(1e-5);
                let raw_t = ((time_s - a.time_s) / span).clamp(0.0, 1.0);
                let eased = b.easing.sample(raw_t);
                return a.value.lerp(b.value, eased);
            }
        }
        last.value
    }
}

/// Reusable Studio / presentation playback controller (scrub, speed, loop, pause/resume).
#[derive(Debug, Clone)]
pub struct Timeline {
    pub duration_s: f32,
    pub current_s: f32,
    pub speed: f32,
    pub looping: bool,
    pub playing: bool,
    pub tracks: Vec<Track>,
}

impl Timeline {
    pub fn new(duration_s: f32) -> Self {
        Self {
            duration_s: duration_s.max(0.05),
            current_s: 0.0,
            speed: 1.0,
            looping: false,
            playing: false,
            tracks: Vec::new(),
        }
    }

    /// Standard subtle slide-in presentation entrance preset.
    pub fn slide_in_preset(target_id: impl Into<String>, offset_x: f32, duration_s: f32) -> Self {
        let mut tl = Self::new(duration_s);
        let mut track = Track::new(target_id);
        track.add_keyframe(
            0.0,
            Transform2D { x: offset_x, opacity: 0.0, ..Default::default() },
            EASE_IN_OUT,
        );
        track.add_keyframe(duration_s, Transform2D::default(), EASE_OUT);
        tl.tracks.push(track);
        tl
    }

    pub fn play(&mut self) {
        self.playing = true;
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn scrub(&mut self, time_s: f32) {
        self.current_s = time_s.clamp(0.0, self.duration_s);
    }

    /// Advance by `dt_s`. Returns `true` only while playback remains active.
    pub fn advance(&mut self, dt_s: f32) -> bool {
        if !self.playing {
            return false;
        }
        let next = self.current_s + dt_s.max(0.0) * self.speed.clamp(0.1, 8.0);
        if next >= self.duration_s {
            if self.looping {
                self.current_s = next % self.duration_s;
                true
            } else {
                self.current_s = self.duration_s;
                self.playing = false;
                false
            }
        } else {
            self.current_s = next;
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_interpolates_scrubs_and_stops_when_finished() {
        let mut tl = Timeline::slide_in_preset("card-1", 40.0, 0.5);
        tl.play();
        assert!(tl.advance(0.25));
        let mid = tl.tracks[0].sample(tl.current_s);
        assert!(mid.x > 0.0 && mid.x < 40.0);
        assert!(mid.opacity > 0.0 && mid.opacity < 1.0);
        assert!(!tl.advance(0.30));
        assert!(!tl.playing);
        assert!((tl.tracks[0].sample(tl.current_s).x).abs() < 1e-4);
    }
}
