//! FSR upscaling dispatch (slice 3): caps-gated attempt to
//! load AMD's signed FSR DLL and dispatch the upscaler on the
//! engine's Vulkan device via wgpu-hal.
//!
//! DECLARED STUB, honestly: the ffx C API signatures
//! (`ffxCreateContext` / `ffxDispatch` / `ffxDestroyContext` /
//! `ffxQuery` struct layouts) cannot be verified from any
//! local source on this VM, and the SDK/DLL must not be
//! downloaded here. So this module implements everything
//! around the dispatch — mode/env handling, the caps ladder
//! decision, runtime DLL load, entry-point presence check —
//! and then returns a declared `Unsupported` instead of
//! calling through invented signatures. On Joey's PC, with
//! the signed DLL present, the remaining work is filling in
//! the verified ffx structs and the hal image interop; until
//! then every FSR mode falls back to native-resolution
//! tracing, logged once. FSR is off by default (D1) and
//! frame generation is out (D2).

use std::fmt;
use std::sync::OnceLock;

use hwrt::{FsrMode, FsrSupport};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsrError {
    /// FSR cannot run here; caller traces at native res.
    /// The string is the human-readable rung reason.
    Unsupported(String),
}

impl fmt::Display for FsrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FsrError::Unsupported(msg) => write!(f, "FSR unsupported: {msg}"),
        }
    }
}

impl std::error::Error for FsrError {}

/// What a requested mode + caps rung decide, before any DLL
/// is touched. Pure, unit-tested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsrDecision {
    /// Mode off: native tracing, no FSR anything.
    Off,
    /// Mode on but caps rung forbids it: native tracing with
    /// this reason for the log / Options disabled-reason.
    FallbackNative(String),
    /// Mode on and caps allow attempting DLL dispatch.
    AttemptDispatch,
}

pub fn decide(mode: FsrMode, support: FsrSupport) -> FsrDecision {
    if !mode.is_on() {
        return FsrDecision::Off;
    }
    match support {
        FsrSupport::None => FsrDecision::FallbackNative(
            "caps rung is None (no signed FSR DLL beside the executable)".into(),
        ),
        FsrSupport::Ml | FsrSupport::Analytical => FsrDecision::AttemptDispatch,
    }
}

/// Entry points the dispatch needs, by their documented ffx
/// names. Presence is checked; none are called until their
/// signatures are verified against the SDK headers on PC.
const FFX_SYMBOLS: [&[u8]; 4] = [
    b"ffxCreateContext\0",
    b"ffxDispatch\0",
    b"ffxDestroyContext\0",
    b"ffxQuery\0",
];

/// A loaded FSR DLL ready to dispatch. Construction currently
/// always ends in the declared `Unsupported` (see module
/// docs); the type exists so the engine wiring and fallback
/// ladder are final-shape.
pub struct FsrUpscaler {
    _library: libloading::Library,
    pub mode: FsrMode,
    pub support: FsrSupport,
}

impl FsrUpscaler {
    pub fn try_create(mode: FsrMode) -> Result<Self, FsrError> {
        let caps = hwrt::probe_caps()
            .map_err(|e| FsrError::Unsupported(format!("caps probe failed: {e}")))?;
        Self::try_create_with_caps(mode, caps.fsr)
    }

    pub fn try_create_with_caps(mode: FsrMode, support: FsrSupport) -> Result<Self, FsrError> {
        match decide(mode, support) {
            FsrDecision::Off => Err(FsrError::Unsupported("FSR mode is off".into())),
            FsrDecision::FallbackNative(reason) => Err(FsrError::Unsupported(reason)),
            FsrDecision::AttemptDispatch => {
                let path = hwrt::fsr_dll_path().ok_or_else(|| {
                    FsrError::Unsupported(
                        "caps allowed FSR but the signed DLL path vanished".into(),
                    )
                })?;
                // SAFETY: loading a DLL runs its initializers;
                // this is AMD's signed FSR DLL beside the exe,
                // the documented distribution. Symbol lookups
                // below are presence checks only — nothing is
                // called through an unverified signature.
                let library = unsafe { libloading::Library::new(&path) }.map_err(|e| {
                    FsrError::Unsupported(format!("loading {}: {e}", path.display()))
                })?;
                for symbol in FFX_SYMBOLS {
                    let found: Result<libloading::Symbol<*const ()>, _> =
                        unsafe { library.get(symbol) };
                    if found.is_err() {
                        return Err(FsrError::Unsupported(format!(
                            "{} lacks entry point {}",
                            path.display(),
                            String::from_utf8_lossy(&symbol[..symbol.len() - 1])
                        )));
                    }
                }
                Err(FsrError::Unsupported(
                    "FSR DLL present with ffx entry points, but dispatch signatures \
                     are unverified on this machine; PC verification against the \
                     SDK 2.4 headers is required before calling through them"
                        .into(),
                ))
            }
        }
    }
}

/// Is FSR dispatch actually live (an upscaler running
/// on the frame)? Today: never — dispatch is the
/// declared stub above and every mode falls back to
/// native tracing. This is the one switch the TAA
/// effective-AA decision (`video::taa_effective`) reads:
/// when dispatch lands, this returns true while an
/// upscaler is active and TAA stands down (FSR's own
/// temporal accumulation owns the frame).
pub fn dispatch_live() -> bool {
    false
}

/// Attempt FSR creation once per process for `mode`; returns
/// the fallback reason to log, or `None` when mode is off.
/// (When dispatch lands, this caches the upscaler instead.)
pub fn attempt_once(mode: FsrMode) -> Option<String> {
    if !mode.is_on() {
        return None;
    }
    static ATTEMPT: OnceLock<Option<String>> = OnceLock::new();
    ATTEMPT
        .get_or_init(|| match FsrUpscaler::try_create(mode) {
            Ok(_) => None,
            Err(FsrError::Unsupported(reason)) => Some(reason),
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_ladder() {
        assert_eq!(decide(FsrMode::Off, FsrSupport::Ml), FsrDecision::Off);
        assert_eq!(decide(FsrMode::Off, FsrSupport::None), FsrDecision::Off);
        assert!(matches!(
            decide(FsrMode::Quality, FsrSupport::None),
            FsrDecision::FallbackNative(_)
        ));
        assert_eq!(
            decide(FsrMode::Quality, FsrSupport::Ml),
            FsrDecision::AttemptDispatch
        );
        assert_eq!(
            decide(FsrMode::Performance, FsrSupport::Analytical),
            FsrDecision::AttemptDispatch
        );
    }

    #[test]
    fn no_dll_rung_falls_back_cleanly() {
        // The VM path: caps rung None => declared Unsupported,
        // never a panic, whatever mode was requested.
        for mode in [
            FsrMode::Quality,
            FsrMode::Balanced,
            FsrMode::Performance,
            FsrMode::UltraPerformance,
        ] {
            match FsrUpscaler::try_create_with_caps(mode, FsrSupport::None) {
                Err(FsrError::Unsupported(reason)) => {
                    assert!(reason.contains("DLL"), "reason: {reason}");
                }
                Ok(_) => panic!("FSR created without a DLL rung"),
            }
        }
    }

    #[test]
    fn off_mode_never_attempts() {
        assert!(attempt_once(FsrMode::Off).is_none());
        assert!(matches!(
            FsrUpscaler::try_create_with_caps(FsrMode::Off, FsrSupport::Ml),
            Err(FsrError::Unsupported(_))
        ));
    }
}
