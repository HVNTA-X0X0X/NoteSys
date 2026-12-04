//! Hardware-agnostic document display list, event-driven frame scheduler, and device-loss recovery.

use crate::viewport::Rect2D;

/// GPU/renderer-agnostic drawing primitives emitted by the document/ink/text engines.
#[derive(Debug, Clone, PartialEq)]
pub enum RenderCommand {
    PushClip(Rect2D),
    PopClip,
    FillRect {
        rect: Rect2D,
        radius: f32,
        rgba: [u8; 4],
    },
    StrokePolyline {
        points: Vec<[f32; 2]>,
        width: f32,
        rgba: [u8; 4],
    },
    TriangleRibbon {
        vertices: Vec<[f32; 2]>,
        indices: Vec<u32>,
        rgba: [u8; 4],
    },
    ImageBlit {
        dest: Rect2D,
        texture_id: u64,
        opacity: f32,
    },
    TextGlyphRun {
        origin: [f32; 2],
        text: String,
        font_size_px: f32,
        rgba: [u8; 4],
    },
}

/// Reusable per-frame command list; `.clear()` retains backing capacity to avoid frame allocations.
#[derive(Debug, Default, Clone)]
pub struct DisplayList {
    pub commands: Vec<RenderCommand>,
}

impl DisplayList {
    pub fn clear(&mut self) {
        self.commands.clear();
    }

    pub fn push(&mut self, cmd: RenderCommand) {
        self.commands.push(cmd);
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

/// GPU device health state machine supporting graceful WGPU device-loss recovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeviceState {
    #[default]
    Ready,
    SurfaceOutdated,
    Lost { recovery_attempts: u32 },
}

impl DeviceState {
    pub fn on_surface_error(self) -> Self {
        match self {
            Self::Ready => Self::SurfaceOutdated,
            Self::SurfaceOutdated => Self::Lost { recovery_attempts: 1 },
            Self::Lost { recovery_attempts } => Self::Lost {
                recovery_attempts: recovery_attempts.saturating_add(1),
            },
        }
    }

    pub fn on_recovered(&mut self) {
        *self = Self::Ready;
    }

    pub fn needs_cache_rebuild(self) -> bool {
        matches!(self, Self::Lost { .. })
    }
}

/// Trait implemented by WGPU/Iced custom primitives or the legacy GL/software compositor.
pub trait RendererBackend {
    type Error;

    fn device_state(&self) -> DeviceState;
    fn recover_device(&mut self) -> Result<(), Self::Error>;
    fn submit(&mut self, list: &DisplayList) -> Result<(), Self::Error>;
}

/// Adaptive event-driven frame scheduler (Section 4 & Section 9).
/// Keeps idle redraws at zero while honoring 60 Hz (16.67 ms) or 120 Hz (8.33 ms) budgets.
#[derive(Debug, Clone, Copy)]
pub struct FrameScheduler {
    pub target_hz: u16,
    dirty_doc: bool,
    live_ink: bool,
    active_animation: bool,
    last_frame_ms: f32,
}

impl Default for FrameScheduler {
    fn default() -> Self {
        Self {
            target_hz: 120,
            dirty_doc: false,
            live_ink: false,
            active_animation: false,
            last_frame_ms: 0.0,
        }
    }
}

impl FrameScheduler {
    pub fn frame_budget_ms(&self) -> f32 {
        1000.0 / f32::from(self.target_hz.max(30))
    }

    pub fn request_document_redraw(&mut self) {
        self.dirty_doc = true;
    }

    pub fn set_live_ink(&mut self, active: bool) {
        self.live_ink = active;
    }

    pub fn set_animation_active(&mut self, active: bool) {
        self.active_animation = active;
    }

    /// Returns `true` only when visible content, live ink, or an active transition requires a frame.
    pub fn should_render(&self) -> bool {
        self.dirty_doc || self.live_ink || self.active_animation
    }

    /// Record completed frame duration and clear one-shot document dirty flag.
    pub fn finish_frame(&mut self, elapsed_ms: f32) {
        self.last_frame_ms = elapsed_ms;
        self.dirty_doc = false;
    }

    pub fn over_budget(&self) -> bool {
        self.last_frame_ms > self.frame_budget_ms()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_scheduler_requests_zero_frames_and_tracks_120hz_budget() {
        let mut sched = FrameScheduler::default();
        assert!((sched.frame_budget_ms() - 8.3333).abs() < 0.01);
        assert!(!sched.should_render());

        sched.request_document_redraw();
        assert!(sched.should_render());
        sched.finish_frame(4.2);
        assert!(!sched.should_render());
        assert!(!sched.over_budget());

        sched.finish_frame(11.0);
        assert!(sched.over_budget());
    }

    #[test]
    fn device_loss_triggers_cache_rebuild_and_recovers() {
        let mut state = DeviceState::Ready;
        state = state.on_surface_error();
        assert_eq!(state, DeviceState::SurfaceOutdated);
        state = state.on_surface_error();
        assert!(state.needs_cache_rebuild());
        state.on_recovered();
        assert_eq!(state, DeviceState::Ready);
    }
}
