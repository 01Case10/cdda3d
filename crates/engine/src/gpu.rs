//! One shared wgpu device for the whole engine (readback-
//! removal plan Step 2): world, overlays, Blitz menus and
//! the HW RT pipeline all run on the device created here.
//!
//! Adapter pick prefers a surface-compatible Vulkan adapter
//! with the HW RT features; the device then requests those
//! features, the experimental opt-in, and the union limits
//! (`hwrt::union_limits`). If that request fails — or the
//! adapter has no RT features — creation retries as a plain
//! device (engine limits, no experimental features) and HW
//! RT stays off for the session; the software tracer and
//! menus still run. `CDDA_VOXEL_NO_RT_DEVICE=1` (read once
//! at startup) forces the plain device, the escape hatch
//! for a driver that mishandles the RT device.

use std::sync::Arc;

/// A created device plus its HW RT context when the RT
/// device path succeeded.
pub struct GpuDevice {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// `Some` only on the RT device; seat it in
    /// `CaptureArgs::hw_context` for the frame path.
    pub hw_context: Option<Arc<hwrt::HwContext>>,
    /// The device was created with the HW RT features +
    /// experimental opt-in (vs the plain fallback device).
    pub rt_device: bool,
}

/// `CDDA_VOXEL_NO_RT_DEVICE=1`, read once at startup.
fn no_rt_device() -> bool {
    static NO_RT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NO_RT.get_or_init(|| {
        matches!(
            std::env::var("CDDA_VOXEL_NO_RT_DEVICE").ok().as_deref(),
            Some("1") | Some("on") | Some("true")
        )
    })
}

fn device_rank(info: &wgpu::AdapterInfo) -> u32 {
    match info.device_type {
        wgpu::DeviceType::DiscreteGpu => 4,
        wgpu::DeviceType::IntegratedGpu => 3,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Other => 1,
        wgpu::DeviceType::Cpu => 0,
    }
}

/// Rank: RT features first (HW RT is default-on), then
/// Vulkan (the backend RT pipelines run on), then device
/// type. Surface compatibility is a filter, not a rank —
/// a surface the adapter cannot present to is useless.
fn adapter_rank(adapter: &wgpu::Adapter) -> (bool, bool, u32) {
    let info = adapter.get_info();
    (
        adapter.features().contains(hwrt::REQUIRED_FEATURES),
        info.backend == wgpu::Backend::Vulkan,
        device_rank(&info),
    )
}

/// Create the shared device. `surface` (windowed path)
/// restricts the pick to adapters that can present to it.
/// Returns `None` only when no adapter exists at all.
pub fn create_device(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
    label: &str,
) -> Option<GpuDevice> {
    create_device_with_options(instance, surface, label, false)
}

/// [`create_device`] with a forced RT-device failure, for
/// the fallback gate: the plain-device retry must still
/// start and render (software path).
#[doc(hidden)]
pub fn create_device_with_options(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
    label: &str,
    force_rt_failure: bool,
) -> Option<GpuDevice> {
    pollster::block_on(create_device_async(
        instance,
        surface,
        label,
        force_rt_failure,
    ))
}

async fn create_device_async(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
    label: &str,
    force_rt_failure: bool,
) -> Option<GpuDevice> {
    let adapters = instance.enumerate_adapters(wgpu::Backends::all()).await;
    let adapter = adapters
        .into_iter()
        .filter(|adapter| match surface {
            Some(surface) => adapter.is_surface_supported(surface),
            None => true,
        })
        .max_by_key(adapter_rank)?;
    let info = adapter.get_info();
    let want_rt = !no_rt_device()
        && adapter.features().contains(hwrt::REQUIRED_FEATURES)
        && adapter.limits().max_ray_recursion_depth > 0;
    if want_rt && !force_rt_failure {
        let requested = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some(label),
                required_features: hwrt::REQUIRED_FEATURES,
                required_limits: hwrt::union_limits(&adapter.limits()),
                default_queue: wgpu::QueueDescriptor { label: None },
                // SAFETY: opting into wgpu's experimental RT
                // pipeline API is the point of the shared
                // device; HW RT validation errors are captured
                // in hwrt error scopes and surfaced as
                // HwRtError::Validation (software fallback).
                experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
                memory_hints: wgpu::MemoryHints::default(),
                trace: wgpu::Trace::Off,
            })
            .await;
        match requested {
            Ok((device, queue)) => {
                match hwrt::HwContext::new(device.clone(), queue.clone(), Some(&info)) {
                    Ok(hw_context) => {
                        // Step 4: device loss logs + exits
                        // (plan choice; no rebuild). Installed
                        // once here, on the shared device.
                        hwrt::install_device_lost_exit_handler(&device);
                        return Some(GpuDevice {
                            adapter,
                            device,
                            queue,
                            hw_context: Some(hw_context),
                            rt_device: true,
                        });
                    }
                    Err(error) => {
                        eprintln!(
                            "[gpu] HW RT context failed on '{}' ({error}); \
                             retrying as a plain device",
                            info.name
                        );
                    }
                }
            }
            Err(error) => {
                eprintln!(
                    "[gpu] RT device request failed on '{}' ({error}); \
                     retrying as a plain device",
                    info.name
                );
            }
        }
    }
    // Plain device: engine limits clamped to the adapter,
    // no experimental features. HW RT off; software tracer,
    // raster and menus unaffected.
    let mut limits = treebuild::render::rt_device_limits()
        .or_worse_values_from(&adapter.limits());
    limits.max_buffer_size = limits.max_buffer_size.min(adapter.limits().max_buffer_size);
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some(label),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            default_queue: wgpu::QueueDescriptor { label: None },
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
        })
        .await
        .ok()?;
    hwrt::install_device_lost_exit_handler(&device);
    Some(GpuDevice {
        adapter,
        device,
        queue,
        hw_context: None,
        rt_device: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Step 2 gate (readback-removal plan): a forced RT
    /// device-creation failure still yields a plain device
    /// that renders (software path), with no HW context.
    #[test]
    fn forced_rt_failure_falls_back_to_plain_device_and_renders() {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(desc);
        let Some(gpu) = create_device_with_options(&instance, None, "gpu-fallback-gate", true)
        else {
            assert!(
                !hwrt::require_hw_rt(),
                "CDDA_VOXEL_REQUIRE_HW_RT=1 but no wgpu adapter"
            );
            eprintln!("gpu fallback gate: no adapter — NOT RUN");
            return;
        };
        assert!(!gpu.rt_device, "forced failure must not claim an RT device");
        assert!(gpu.hw_context.is_none());
        let mut args = crate::capture::CaptureArgs::default();
        args.size = (64, 64);
        let frame = crate::frame::render_frame(&gpu.device, &gpu.queue, &args)
            .expect("software frame on the plain device");
        assert_eq!(frame.size, (64, 64));
    }
}
