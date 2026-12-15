//! FSR upscaling mode, render-resolution scaling, and the
//! Halton(2,3) sub-pixel jitter sequence FSR's temporal
//! accumulation expects. Pure math, no GPU: the renderer
//! applies the jitter and emits motion vectors (slice 2); the
//! dispatch itself is slice 3.
//!
//! Default is `Off` (Joey D1, 2026-12-14: FSR off until
//! toggled, native resolution by default).

/// FSR upscaling quality mode. Scale factors are AMD's
/// published per-axis ratios for FSR 2/3/4 quality modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FsrMode {
    #[default]
    Off,
    /// 1.5x per axis (~44% of display pixels).
    Quality,
    /// 1.7x per axis.
    Balanced,
    /// 2.0x per axis (25% of display pixels).
    Performance,
    /// 3.0x per axis.
    UltraPerformance,
}

impl FsrMode {
    /// Per-axis display/render ratio; 1.0 when off.
    pub fn scale_factor(self) -> f32 {
        match self {
            FsrMode::Off => 1.0,
            FsrMode::Quality => 1.5,
            FsrMode::Balanced => 1.7,
            FsrMode::Performance => 2.0,
            FsrMode::UltraPerformance => 3.0,
        }
    }

    pub fn is_on(self) -> bool {
        self != FsrMode::Off
    }

    /// Render resolution for a display size: display / scale,
    /// rounded, at least 1px per axis. `Off` is identity.
    pub fn render_size(self, display: (u32, u32)) -> (u32, u32) {
        let scale = self.scale_factor();
        (
            ((display.0 as f32 / scale).round() as u32).max(1),
            ((display.1 as f32 / scale).round() as u32).max(1),
        )
    }

    /// Jitter phase count: FSR's recommended
    /// `8 * scale^2` phases (rounded), 1 when off.
    pub fn jitter_phase_count(self) -> u32 {
        if !self.is_on() {
            return 1;
        }
        let scale = self.scale_factor();
        (8.0 * scale * scale).round() as u32
    }

    /// Sub-pixel jitter offset in render-resolution pixels for
    /// `frame_index`, Halton(2,3) centered on zero, cycling
    /// through the mode's phase count. `[0, 0]` when off, so
    /// the unjittered path is byte-identical to pre-FSR.
    pub fn jitter_offset(self, frame_index: u64) -> [f32; 2] {
        if !self.is_on() {
            return [0.0, 0.0];
        }
        let phase = (frame_index % u64::from(self.jitter_phase_count())) as u32 + 1;
        [halton(phase, 2) - 0.5, halton(phase, 3) - 0.5]
    }

    /// Parse the `CDDA_VOXEL_FSR` env value; unknown/`off`/
    /// absent is `Off`.
    pub fn parse_env(value: Option<&str>) -> FsrMode {
        match value {
            Some("quality") => FsrMode::Quality,
            Some("balanced") => FsrMode::Balanced,
            Some("performance") => FsrMode::Performance,
            Some("ultra") | Some("ultra-performance") => FsrMode::UltraPerformance,
            _ => FsrMode::Off,
        }
    }

    pub fn from_env() -> FsrMode {
        Self::parse_env(std::env::var("CDDA_VOXEL_FSR").ok().as_deref())
    }
}

/// Radical-inverse Halton sequence element (index >= 1).
fn halton(mut index: u32, base: u32) -> f32 {
    let mut result = 0.0f32;
    let mut fraction = 1.0f32 / base as f32;
    while index > 0 {
        result += fraction * (index % base) as f32;
        index /= base;
        fraction /= base as f32;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_is_identity_everywhere() {
        assert_eq!(FsrMode::default(), FsrMode::Off);
        assert_eq!(FsrMode::Off.render_size((1920, 1080)), (1920, 1080));
        assert_eq!(FsrMode::Off.jitter_offset(0), [0.0, 0.0]);
        assert_eq!(FsrMode::Off.jitter_offset(12345), [0.0, 0.0]);
        assert_eq!(FsrMode::Off.jitter_phase_count(), 1);
    }

    #[test]
    fn render_sizes_match_amd_scale_factors() {
        assert_eq!(FsrMode::Quality.render_size((1920, 1080)), (1280, 720));
        assert_eq!(FsrMode::Performance.render_size((1920, 1080)), (960, 540));
        assert_eq!(
            FsrMode::UltraPerformance.render_size((1920, 1080)),
            (640, 360)
        );
        assert_eq!(FsrMode::Balanced.render_size((1920, 1080)), (1129, 635));
        assert_eq!(FsrMode::Performance.render_size((1, 1)), (1, 1));
    }

    #[test]
    fn jitter_is_halton_centered_and_cycles() {
        // Phase counts: 8*scale^2 rounded.
        assert_eq!(FsrMode::Quality.jitter_phase_count(), 18);
        assert_eq!(FsrMode::Performance.jitter_phase_count(), 32);
        // First Halton(2,3) element is (1/2, 1/3), centered.
        let first = FsrMode::Quality.jitter_offset(0);
        assert!((first[0] - 0.0).abs() < 1e-6);
        assert!((first[1] - (1.0 / 3.0 - 0.5)).abs() < 1e-6);
        // Second is (1/4, 2/3), centered.
        let second = FsrMode::Quality.jitter_offset(1);
        assert!((second[0] - (-0.25)).abs() < 1e-6);
        assert!((second[1] - (2.0 / 3.0 - 0.5)).abs() < 1e-6);
        // All offsets stay within half a pixel, and the
        // sequence repeats after the phase count.
        for i in 0..64u64 {
            let j = FsrMode::Performance.jitter_offset(i);
            assert!(j[0].abs() <= 0.5 && j[1].abs() <= 0.5, "jitter {j:?}");
        }
        assert_eq!(
            FsrMode::Quality.jitter_offset(18),
            FsrMode::Quality.jitter_offset(0)
        );
    }

    #[test]
    fn env_parse() {
        assert_eq!(FsrMode::parse_env(None), FsrMode::Off);
        assert_eq!(FsrMode::parse_env(Some("off")), FsrMode::Off);
        assert_eq!(FsrMode::parse_env(Some("quality")), FsrMode::Quality);
        assert_eq!(FsrMode::parse_env(Some("balanced")), FsrMode::Balanced);
        assert_eq!(
            FsrMode::parse_env(Some("performance")),
            FsrMode::Performance
        );
        assert_eq!(FsrMode::parse_env(Some("ultra")), FsrMode::UltraPerformance);
        assert_eq!(FsrMode::parse_env(Some("banana")), FsrMode::Off);
    }
}
