//! Regression gate for the real-bubble device-limits panics found
//! by the all-scenarios capture sweep (2026-12-24/25,
//! `your_files/all-scenarios-2026-12-24/report.md`): main panicked
//! seating material-rich real city bubbles because
//! `rt_device_limits()` was sized for the sim city wire spec
//! (281 texture-array layers), not a real 132x132x3 bubble:
//!
//! - `raster-texture-array` needed 659 layers > the requested
//!   `max_texture_array_layers` of 512;
//! - Crazy Party's `chunk-vertices` buffer needed 290,248,000
//!   bytes > the WebGPU-default `max_buffer_size` of
//!   268,435,456 (256 MiB), which `rt_device_limits()` never
//!   raised.
//!
//! The CPU half pins the requested limits to cover the observed
//! real bubble with stated headroom (>= 2x the observed layer
//! count, >= 1.5x the observed vertex-buffer bytes), so a future
//! "tidy the limits back down" change fails here instead of in a
//! capture run. The GPU half (adapter-conditional, the established
//! pattern) creates a device with exactly those limits and seats
//! a 659-layer texture array plus a 290,248,000-byte vertex buffer
//! on it under a validation error scope — the two allocations that
//! panicked — and prints the adapter's own limits for the record.

/// Layers the observed material-rich bubble seated (all-scenarios
/// sweep, 2026-12-24).
const OBSERVED_LAYERS: u32 = 659;
/// Bytes of Crazy Party's largest pass vertex buffer in the same
/// sweep (5,183,000 vertices x 56-byte `engine::render::Vertex`).
const OBSERVED_VERTEX_BYTES: u64 = 290_248_000;

#[test]
fn rt_device_limits_cover_observed_real_bubble_with_headroom() {
    let limits = treebuild::render::rt_device_limits();
    assert!(
        limits.max_texture_array_layers >= 2 * OBSERVED_LAYERS,
        "max_texture_array_layers {} must cover the observed real-bubble \
         {OBSERVED_LAYERS} layers with >= 2x headroom",
        limits.max_texture_array_layers
    );
    assert!(
        limits.max_buffer_size >= OBSERVED_VERTEX_BYTES * 3 / 2,
        "max_buffer_size {} must cover the observed real-bubble vertex \
         buffer {OBSERVED_VERTEX_BYTES} bytes with >= 1.5x headroom",
        limits.max_buffer_size
    );
}

#[test]
fn device_with_rt_limits_seats_observed_real_bubble_allocations() {
    let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
    instance_desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(instance_desc);
    let adapter = match pollster::block_on(instance.request_adapter(
        &wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        },
    )) {
        Ok(adapter) => adapter,
        Err(_) => {
            eprintln!("device-limits GPU half: no wgpu adapter — NOT RUN");
            return;
        }
    };
    let info = adapter.get_info();
    let adapter_limits = adapter.limits();
    eprintln!(
        "device-limits adapter '{}' ({:?}): max_texture_array_layers={}, \
         max_buffer_size={}, max_storage_buffer_binding_size={}",
        info.name,
        info.backend,
        adapter_limits.max_texture_array_layers,
        adapter_limits.max_buffer_size,
        adapter_limits.max_storage_buffer_binding_size
    );
    let (device, _queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            default_queue: wgpu::QueueDescriptor { label: None },
            label: Some("device-limits-gate-device"),
            required_features: wgpu::Features::empty(),
            required_limits: treebuild::render::rt_device_limits(),
            memory_hints: Default::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            trace: wgpu::Trace::Off,
        },
    ))
    .expect("device creation with rt_device_limits() must succeed on this adapter");

    let error_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    // The raster texture array at the observed layer count (tiny
    // XY: the panic was the layer cap, not the texel count).
    let _texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("device-limits-raster-texture-array"),
        size: wgpu::Extent3d {
            width: 4,
            height: 4,
            depth_or_array_layers: OBSERVED_LAYERS,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    // The Crazy Party chunk-vertices buffer at its observed size.
    let _vertices = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("device-limits-chunk-vertices"),
        size: OBSERVED_VERTEX_BYTES,
        usage: wgpu::BufferUsages::VERTEX,
        mapped_at_creation: false,
    });
    let error = pollster::block_on(error_scope.pop());
    assert!(
        error.is_none(),
        "seating the observed real-bubble allocations on an \
         rt_device_limits() device must not raise a validation error: {error:?}"
    );
}
