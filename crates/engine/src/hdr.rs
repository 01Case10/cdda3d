//! HDR output (plan 2026-12-28): the opt-in HDR path beside
//! today's SDR path, for raster, software RT and hardware RT.
//!
//! Rules (the plan's, non-negotiable):
//! - SDR stays byte-identical: same formats, same shader
//!   output, no golden changes.
//! - HDR matches SDR up to reference white (linear 1.0); only
//!   emissive light, effects, sky highlights and specular may
//!   go above 1.0.
//! - The game's lit-band cap stays: HDR never reveals what
//!   the game marks dark or unseen.
//! - Opt-in `--hdr auto|off`, default off, until it passes on
//!   real hardware.
//!
//! The composed scene texture's format is the switch
//! (`CaptureArgs::scene_format`): `Rgba8UnormSrgb` is SDR,
//! `Rgba16Float` is HDR (linear values stored directly, so
//! overlays blending decoded linear values land where the
//! sRGB target's decode-blend-encode put them, below 1.0).

/// The SDR scene format: today's composed-frame format
/// (`render::CAPTURE_FORMAT`, kept as the canonical name
/// there; this alias is for HDR-side comparisons).
pub const SDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The HDR scene format: linear half float, highlights
/// above 1.0 preserved.
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// `--hdr auto|off` (default off). `Auto` asks for HDR where
/// it can be had: the live loop chooses from the surface's
/// `format_capabilities` and falls back to today's SDR
/// surface; headless capture renders the offscreen HDR frame
/// (no surface, float readback).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HdrMode {
    #[default]
    Off,
    Auto,
}

impl HdrMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(HdrMode::Off),
            "auto" => Some(HdrMode::Auto),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            HdrMode::Off => "off",
            HdrMode::Auto => "auto",
        }
    }
}

/// Is this scene format the HDR frame?
pub fn is_hdr(format: wgpu::TextureFormat) -> bool {
    format == HDR_FORMAT
}

/// Extended sRGB decode (CPU mirror of the WGSL
/// `srgb_to_linear_ext` both RT tracers' HDR variants run at
/// the final colour store): the standard sRGB EOTF extended
/// past 1.0, so an emissive encoded value of 1.6/2.2 decodes
/// to roughly 2.9/6.0 linear — highlights need no retune.
pub fn srgb_to_linear_ext(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c.max(0.0) + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear -> sRGB-encoded (the inverse, extended): used to
/// encode HDR float readback into the 8-bit comparison PNG
/// and by the parity gate. Values above 1.0 encode above
/// 1.0; callers clamp for 8-bit output.
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055
    }
}

/// Encode one linear channel to an 8-bit sRGB byte, clamped
/// (the SDR presentation of an HDR value).
pub fn encode_u8(linear: f32) -> u8 {
    (linear_to_srgb(linear).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// IEEE 754 half -> f32 (float readback; the workspace has
/// no `half` dependency on the engine's own path).
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) & 1) as u32;
    let exp = ((bits >> 10) & 0x1f) as i32;
    let frac = (bits & 0x3ff) as u32;
    let value = if exp == 0 {
        // Subnormal (or zero): frac / 1024 * 2^-14.
        (frac as f32 / 1024.0) * 2f32.powi(-14)
    } else if exp == 31 {
        if frac == 0 {
            f32::INFINITY
        } else {
            f32::NAN
        }
    } else {
        (1.0 + frac as f32 / 1024.0) * 2f32.powi(exp - 15)
    };
    if sign == 1 {
        -value
    } else {
        value
    }
}

/// Log a forced-off decision once per process (HDR forces
/// TAA and FSR off in this version; the log is the plan's
/// requirement, the once is so the live loop does not spam).
pub fn log_once(flag: &'static std::sync::atomic::AtomicBool, message: &str) {
    if !flag.swap(true, std::sync::atomic::Ordering::Relaxed) {
        eprintln!("[hdr] {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_mode_parses_and_defaults_off() {
        assert_eq!(HdrMode::default(), HdrMode::Off);
        assert_eq!(HdrMode::parse("off"), Some(HdrMode::Off));
        assert_eq!(HdrMode::parse("auto"), Some(HdrMode::Auto));
        assert_eq!(HdrMode::parse("on"), None);
        assert_eq!(HdrMode::parse(""), None);
    }

    #[test]
    fn srgb_ext_decode_matches_standard_and_extends() {
        // Standard sRGB points.
        assert!((srgb_to_linear_ext(0.0) - 0.0).abs() < 1e-6);
        assert!((srgb_to_linear_ext(1.0) - 1.0).abs() < 1e-6);
        assert!((srgb_to_linear_ext(0.5) - 0.2140).abs() < 1e-3);
        // The plan's emissive boosts decode to ~2.9 / ~6.
        assert!((srgb_to_linear_ext(1.6) - 2.9).abs() < 0.1);
        assert!((srgb_to_linear_ext(2.2) - 6.0).abs() < 0.2);
        // Round-trip through the encode.
        for c in [0.0f32, 0.01, 0.18, 0.5, 1.0, 1.6, 2.2, 8.0] {
            let back = linear_to_srgb(srgb_to_linear_ext(c));
            assert!((back - c).abs() < 1e-4, "round trip {c} -> {back}");
        }
        // Encode clamps for 8-bit.
        assert_eq!(encode_u8(0.0), 0);
        assert_eq!(encode_u8(1.0), 255);
        assert_eq!(encode_u8(6.0), 255);
        assert_eq!(encode_u8(0.18), 118);
    }

    #[test]
    fn f16_decode() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0x4000), 2.0);
        assert_eq!(f16_to_f32(0x4800), 8.0);
        assert_eq!(f16_to_f32(0xbc00), -1.0);
        assert!((f16_to_f32(0x3555) - 0.33325).abs() < 1e-3);
        assert!(f16_to_f32(0x7c00).is_infinite());
    }
}
