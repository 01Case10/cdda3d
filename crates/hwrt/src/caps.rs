//! Hardware capability ladder: one probe deciding RT and FSR
//! rungs, with a human-readable reason for every rung that
//! fails. The video options UI reads this to enable/disable
//! toggles; nothing here creates a device or loads the FSR DLL
//! (creation is slice 3; the DLL's own device check is
//! authoritative there — this probe only decides whether to
//! attempt it).

/// PCI vendor id for AMD.
pub const VENDOR_AMD: u32 = 0x1002;

/// FSR upscaling rung the hardware + install support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsrSupport {
    /// ML upscaling (FSR 4.1.2): AMD discrete GPU + signed DLL.
    Ml,
    /// Analytical FSR 3.1.6 via the same SDK DLL.
    Analytical,
    /// No FSR: render_scale fallback.
    None,
}

/// Raw probe inputs, separated from the ladder so the ladder
/// is unit-testable without hardware.
#[derive(Debug, Clone, Default)]
pub struct CapsInputs {
    pub adapter_name: String,
    pub backend: String,
    pub device_type: String,
    pub vendor: u32,
    pub driver: String,
    pub ray_tracing_pipelines: bool,
    pub ray_query: bool,
    pub primitive_index: bool,
    pub max_ray_recursion_depth: u32,
    /// Signed FSR DLL found beside the exe (or `CDDA_FSR_DLL`).
    pub fsr_dll_present: bool,
    pub fsr_dll_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HwCaps {
    pub adapter_name: String,
    pub backend: String,
    pub device_type: String,
    pub vendor: u32,
    pub driver: String,
    /// RT pipeline path usable (all three feature bits).
    pub hw_rt: bool,
    /// Shadow rays usable (recursion depth >= 2).
    pub hw_rt_shadows: bool,
    pub fsr: FsrSupport,
    /// One line per failed rung, for Options disabled-reasons
    /// and the startup log.
    pub reasons: Vec<String>,
}

impl HwCaps {
    pub fn summary(&self) -> String {
        format!(
            "adapter={} ({}, {}) vendor=0x{:04x} driver={} hw_rt={} shadows={} fsr={:?}",
            self.adapter_name,
            self.backend,
            self.device_type,
            self.vendor,
            self.driver,
            self.hw_rt,
            self.hw_rt_shadows,
            self.fsr,
        )
    }
}

/// The ladder. Pure: same inputs, same caps.
pub fn caps_from_inputs(inputs: &CapsInputs) -> HwCaps {
    let mut reasons = Vec::new();
    let hw_rt = inputs.ray_tracing_pipelines && inputs.ray_query && inputs.primitive_index;
    if !hw_rt {
        let mut missing = Vec::new();
        if !inputs.ray_tracing_pipelines {
            missing.push("ray tracing pipelines");
        }
        if !inputs.ray_query {
            missing.push("ray query");
        }
        if !inputs.primitive_index {
            missing.push("primitive index");
        }
        reasons.push(format!(
            "hardware RT unavailable: adapter lacks {}",
            missing.join(", ")
        ));
    }
    let hw_rt_shadows = hw_rt && inputs.max_ray_recursion_depth >= 2;
    if hw_rt && !hw_rt_shadows {
        reasons.push(format!(
            "RT shadows unavailable: max ray recursion depth {} < 2",
            inputs.max_ray_recursion_depth
        ));
    }

    let fsr = if !inputs.fsr_dll_present {
        reasons.push(
            "FSR unavailable: signed FSR DLL not found beside the executable \
             (amd_fidelityfx_upscaler_vk.dll)"
                .into(),
        );
        FsrSupport::None
    } else if inputs.vendor != VENDOR_AMD {
        // The SDK's analytical upscaler runs anywhere; ML is
        // AMD-only. Driver >= Adrenalin 26.10.1 is required for
        // Vulkan ML and is enforced by the DLL at context
        // creation (slice 3), not guessed here from version
        // strings.
        reasons.push(format!(
            "FSR ML upscaling unavailable: vendor 0x{:04x} is not AMD; \
             analytical FSR 3.1.6 available",
            inputs.vendor
        ));
        FsrSupport::Analytical
    } else if inputs.device_type != "DiscreteGpu" {
        reasons.push(format!(
            "FSR ML upscaling unavailable: {} is not a discrete AMD GPU; \
             analytical FSR 3.1.6 available",
            inputs.device_type
        ));
        FsrSupport::Analytical
    } else {
        FsrSupport::Ml
    };

    HwCaps {
        adapter_name: inputs.adapter_name.clone(),
        backend: inputs.backend.clone(),
        device_type: inputs.device_type.clone(),
        vendor: inputs.vendor,
        driver: inputs.driver.clone(),
        hw_rt,
        hw_rt_shadows,
        fsr,
        reasons,
    }
}

/// Where the signed FSR DLL is expected: `$CDDA_FSR_DLL`, else
/// beside the executable. Returns the first existing path.
pub fn fsr_dll_path() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("CDDA_FSR_DLL") {
        let path = std::path::PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    for name in [
        "amd_fidelityfx_upscaler_vk.dll",
        "amd_fidelityfx_upscaler_vk.so",
    ] {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amd_discrete() -> CapsInputs {
        CapsInputs {
            adapter_name: "AMD Radeon RX 9070 XT".into(),
            backend: "Vulkan".into(),
            device_type: "DiscreteGpu".into(),
            vendor: VENDOR_AMD,
            driver: "26.10.1".into(),
            ray_tracing_pipelines: true,
            ray_query: true,
            primitive_index: true,
            max_ray_recursion_depth: 31,
            fsr_dll_present: true,
            fsr_dll_path: Some("amd_fidelityfx_upscaler_vk.dll".into()),
        }
    }

    #[test]
    fn full_amd_discrete_gets_everything() {
        let caps = caps_from_inputs(&amd_discrete());
        assert!(caps.hw_rt && caps.hw_rt_shadows);
        assert_eq!(caps.fsr, FsrSupport::Ml);
        assert!(caps.reasons.is_empty());
    }

    #[test]
    fn missing_dll_drops_fsr_only() {
        let mut inputs = amd_discrete();
        inputs.fsr_dll_present = false;
        let caps = caps_from_inputs(&inputs);
        assert!(caps.hw_rt);
        assert_eq!(caps.fsr, FsrSupport::None);
        assert!(caps.reasons.iter().any(|r| r.contains("DLL not found")));
    }

    #[test]
    fn non_amd_gets_analytical() {
        let mut inputs = amd_discrete();
        inputs.vendor = 0x10de;
        let caps = caps_from_inputs(&inputs);
        assert_eq!(caps.fsr, FsrSupport::Analytical);
    }

    #[test]
    fn integrated_amd_gets_analytical() {
        let mut inputs = amd_discrete();
        inputs.device_type = "IntegratedGpu".into();
        let caps = caps_from_inputs(&inputs);
        assert_eq!(caps.fsr, FsrSupport::Analytical);
    }

    #[test]
    fn missing_rt_features_disable_hw_rt_with_reason() {
        let mut inputs = amd_discrete();
        inputs.ray_tracing_pipelines = false;
        inputs.primitive_index = false;
        let caps = caps_from_inputs(&inputs);
        assert!(!caps.hw_rt && !caps.hw_rt_shadows);
        assert!(caps
            .reasons
            .iter()
            .any(|r| r.contains("ray tracing pipelines") && r.contains("primitive index")));
    }

    #[test]
    fn shallow_recursion_disables_shadows_only() {
        let mut inputs = amd_discrete();
        inputs.max_ray_recursion_depth = 1;
        let caps = caps_from_inputs(&inputs);
        assert!(caps.hw_rt && !caps.hw_rt_shadows);
    }
}
