//! The wgpu 31 device work: adapter pick, BLAS/TLAS build, RT
//! pipeline creation, trace, and readback.
//!
//! Everything here runs only behind `HwRtConfig::enabled`
//! (checked in `lib.rs` before geometry extraction). The Vulkan
//! backend is requested explicitly: wgpu's RT pipelines are
//! Vulkan-only in practice, and on Joey's PC that is the backend
//! the RX 9070 XT exposes them through.

use std::time::Instant;

use glam::Vec3;
use treebuild::render::TextureSpec;

use crate::geometry::HwGeometry;
use crate::shader::{hw_rt_wgsl, FaceGpu, HwUniforms};
use crate::{HwRtCamera, HwRtConfig, HwRtError, HwRtFrame, HwRtStats, HwRtSupport};

pub const REQUIRED_FEATURES: wgpu::Features = wgpu::Features::EXPERIMENTAL_RAY_TRACING_PIPELINES
    .union(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
    // The closest-hit shader maps primitive_index / 2 to the
    // per-face record; the WGSL extension is feature-gated.
    .union(wgpu::Features::PRIMITIVE_INDEX);

fn instance() -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    wgpu::Instance::new(desc)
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

/// Pick the best Vulkan adapter: one with the required features
/// beats one without; discrete beats integrated beats software.
async fn pick_adapter() -> Result<wgpu::Adapter, HwRtError> {
    let adapters = instance().enumerate_adapters(wgpu::Backends::VULKAN).await;
    adapters
        .into_iter()
        .max_by_key(|adapter| {
            let supported = adapter.features().contains(REQUIRED_FEATURES);
            (supported, device_rank(&adapter.get_info()))
        })
        .ok_or_else(|| HwRtError::Unsupported("no Vulkan adapter found".to_string()))
}

/// Full capability ladder for the best Vulkan adapter: RT
/// rungs from adapter features, FSR rungs from vendor/device
/// type and signed-DLL presence. Creates no device.
pub fn probe_caps() -> Result<crate::HwCaps, HwRtError> {
    let adapter = pollster::block_on(pick_adapter())?;
    let info = adapter.get_info();
    let features = adapter.features();
    let dll = crate::fsr_dll_path();
    Ok(crate::caps_from_inputs(&crate::CapsInputs {
        adapter_name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        device_type: format!("{:?}", info.device_type),
        vendor: info.vendor,
        driver: if info.driver_info.is_empty() {
            info.driver.clone()
        } else {
            format!("{} {}", info.driver, info.driver_info)
        },
        ray_tracing_pipelines: features
            .contains(wgpu::Features::EXPERIMENTAL_RAY_TRACING_PIPELINES),
        ray_query: features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY),
        primitive_index: features.contains(wgpu::Features::PRIMITIVE_INDEX),
        max_ray_recursion_depth: adapter.limits().max_ray_recursion_depth,
        fsr_dll_present: dll.is_some(),
        fsr_dll_path: dll.map(|p| p.display().to_string()),
    }))
}

pub fn probe_support() -> Result<HwRtSupport, HwRtError> {
    let adapter = pollster::block_on(pick_adapter())?;
    let info = adapter.get_info();
    let features = adapter.features();
    Ok(HwRtSupport {
        adapter_name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        device_type: format!("{:?}", info.device_type),
        ray_tracing_pipelines: features
            .contains(wgpu::Features::EXPERIMENTAL_RAY_TRACING_PIPELINES),
        ray_query: features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY),
        primitive_index: features.contains(wgpu::Features::PRIMITIVE_INDEX),
        max_ray_recursion_depth: adapter.limits().max_ray_recursion_depth,
    })
}

fn create_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.len() as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, bytes);
    buffer
}

fn camera_basis(camera: &HwRtCamera) -> (Vec3, Vec3, Vec3) {
    let eye = Vec3::from_array(camera.eye);
    let target = Vec3::from_array(camera.target);
    let fwd = (target - eye).normalize_or_zero();
    // Grid-space up is +z (same basis as treebuild::RtCamera).
    let right = fwd.cross(Vec3::Z).normalize_or_zero();
    let up = right.cross(fwd);
    (fwd, right, up)
}

fn uniforms(
    config: &HwRtConfig,
    camera: &HwRtCamera,
    prev_camera: Option<&HwRtCamera>,
    jitter: [f32; 2],
    size: (u32, u32),
    shadows_active: bool,
    ao_mode: u32,
    level_blocks: f32,
    textures_present: bool,
    mv_enabled: bool,
) -> HwUniforms {
    let eye = Vec3::from_array(camera.eye);
    let (fwd, right, up) = camera_basis(camera);
    let (prev_pos, prev_fwd, prev_right, prev_up) = match prev_camera {
        Some(prev) => {
            let (pf, pr, pu) = camera_basis(prev);
            (
                [prev.eye[0], prev.eye[1], prev.eye[2], 1.0],
                [pf.x, pf.y, pf.z, (prev.fov_y_deg.to_radians() * 0.5).tan()],
                [pr.x, pr.y, pr.z, prev.aspect],
                [pu.x, pu.y, pu.z, 0.0],
            )
        }
        None => ([0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4]),
    };
    HwUniforms {
        cam_pos: [eye.x, eye.y, eye.z, config.max_distance],
        cam_fwd: [
            fwd.x,
            fwd.y,
            fwd.z,
            (camera.fov_y_deg.to_radians() * 0.5).tan(),
        ],
        cam_right: [right.x, right.y, right.z, camera.aspect],
        cam_up: [up.x, up.y, up.z, 0.0],
        params: [size.0, size.1, u32::from(shadows_active), ao_mode],
        tex_params: [
            level_blocks,
            if textures_present { 1.0 } else { 0.0 },
            treebuild::lod::LOD_BIAS,
            treebuild::lod::NDOTV_WEIGHT,
        ],
        prev_cam_pos: prev_pos,
        prev_cam_fwd: prev_fwd,
        prev_cam_right: prev_right,
        prev_cam_up: prev_up,
        jitter: [jitter[0], jitter[1], if mv_enabled { 1.0 } else { 0.0 }, 0.0],
    }
}

/// GPU form of a `TextureSpec` (or the 1x1 dummy when the scene
/// has none, so the bind-group layout never changes) — the
/// wgpu-31 twin of treebuild's `TextureSet::from_spec`: CPU mip
/// chains, trilinear sampler with Nearest magnification, Repeat
/// addressing, lookup buffers resolved through the spec's
/// fallback rules.
struct HwTextureSet {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    _macro_texture: wgpu::Texture,
    macro_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    layers_buffer: wgpu::Buffer,
    macros_buffer: wgpu::Buffer,
    blends_buffer: wgpu::Buffer,
    side_split_buffer: wgpu::Buffer,
}

fn upload_layer_array(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    tile_size: u32,
    layers: &[Vec<u8>],
) -> Result<(wgpu::Texture, wgpu::TextureView, u32), HwRtError> {
    if tile_size == 0 || layers.is_empty() {
        return Err(HwRtError::InvalidInput(format!(
            "texture set {label}: tile_size {tile_size}, {} layers",
            layers.len()
        )));
    }
    let expect = (tile_size * tile_size * 4) as usize;
    for (i, layer) in layers.iter().enumerate() {
        if layer.len() != expect {
            return Err(HwRtError::InvalidInput(format!(
                "texture layer {i} has {} bytes, expected {expect}",
                layer.len()
            )));
        }
    }
    // Only level 0 crosses the bus; the mip chain is generated
    // on GPU (MIP_WGSL, the compute twin of the CPU chain).
    let mip_levels = 32 - tile_size.leading_zeros();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: tile_size,
            height: tile_size,
            depth_or_array_layers: layers.len() as u32,
        },
        mip_level_count: mip_levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
    });
    for (i, layer) in layers.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: i as u32,
                },
                aspect: wgpu::TextureAspect::All,
            },
            layer,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(tile_size * 4),
                rows_per_image: Some(tile_size),
            },
            wgpu::Extent3d {
                width: tile_size,
                height: tile_size,
                depth_or_array_layers: 1,
            },
        );
    }
    if mip_levels > 1 {
        generate_mips(
            device,
            queue,
            &texture,
            tile_size,
            layers.len() as u32,
            mip_levels,
        );
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    Ok((texture, view, mip_levels))
}

/// GPU mip chain: alpha-sum level 0, then per level a
/// premultiplied downsample + alpha-coverage rescale (via a
/// scratch array copied back, since one mip cannot be sampled
/// and storage-written in the same pass).
fn generate_mips(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    tile_size: u32,
    layer_count: u32,
    mip_levels: u32,
) {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("hwrt-mip-shader"),
        source: wgpu::ShaderSource::Wgsl(crate::shader::MIP_WGSL.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("hwrt-mip-pipeline"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let layout = pipeline.get_bind_group_layout(0);
    let sums = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("hwrt-mip-sums"),
        size: (layer_count as u64) * 2 * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let params = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("hwrt-mip-params"),
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mip_view = |level: u32| {
        texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_mip_level: level,
            mip_level_count: Some(1),
            ..Default::default()
        })
    };
    let dispatch = |src_view: &wgpu::TextureView,
                    dst_view: &wgpu::TextureView,
                    src_size: u32,
                    dst_size: u32,
                    mode: u32| {
        queue.write_buffer(
            &params,
            0,
            bytemuck::cast_slice(&[src_size, dst_size, layer_count, mode]),
        );
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hwrt-mip-bind-group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(dst_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: sums.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        let grid = if mode == 0 { src_size } else { dst_size };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("hwrt-mip-pass"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("hwrt-mip-compute"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(grid.div_ceil(8), grid.div_ceil(8), layer_count);
        }
        queue.submit([encoder.finish()]);
    };

    // Mode 0: level-0 alpha sums (dst binding unused; bind
    // level 1's view to satisfy the layout).
    queue.write_buffer(&sums, 0, &vec![0u8; (layer_count as usize) * 8]);
    dispatch(&mip_view(0), &mip_view(1), tile_size, tile_size, 0);

    let mut src_size = tile_size;
    for level in 1..mip_levels {
        let dst_size = (src_size / 2).max(1);
        // Clear the generated-level sums (second half).
        queue.write_buffer(
            &sums,
            (layer_count as u64) * 4,
            &vec![0u8; (layer_count as usize) * 4],
        );
        dispatch(
            &mip_view(level - 1),
            &mip_view(level),
            src_size,
            dst_size,
            1,
        );
        // Rescale into scratch, copy back over the level.
        let scratch = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hwrt-mip-scratch"),
            size: wgpu::Extent3d {
                width: dst_size,
                height: dst_size,
                depth_or_array_layers: layer_count,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
        });
        let scratch_view = scratch.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        dispatch(&mip_view(level), &scratch_view, tile_size, dst_size, 2);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("hwrt-mip-copy-back"),
        });
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &scratch,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: dst_size,
                height: dst_size,
                depth_or_array_layers: layer_count,
            },
        );
        queue.submit([encoder.finish()]);
        src_size = dst_size;
    }
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
}

fn storage_buffer<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    data: &[T],
) -> wgpu::Buffer {
    create_buffer(
        device,
        queue,
        label,
        bytemuck::cast_slice(data),
        wgpu::BufferUsages::STORAGE,
    )
}

fn upload_textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    spec: Option<&TextureSpec>,
) -> Result<HwTextureSet, HwRtError> {
    let dummy_layers = vec![vec![255u8, 255, 255, 255]];
    let (tile_size, layers, material_layers) = match spec {
        Some(spec) => (
            spec.tile_size,
            &spec.layers,
            if spec.material_layers.is_empty() {
                vec![[0, 0, 0, 0]]
            } else {
                spec.material_layers.clone()
            },
        ),
        None => (1, &dummy_layers, vec![[0, 0, 0, 0]]),
    };
    let (texture, view, mip_levels) =
        upload_layer_array(device, queue, "hwrt-texture-array", tile_size, layers)?;
    let (macro_size, macro_layers, material_macros, material_blends) = match spec {
        Some(spec) if spec.macro_size > 0 && !spec.macro_layers.is_empty() => (
            spec.macro_size,
            &spec.macro_layers,
            if spec.material_macros.is_empty() {
                vec![[0, 0, 0, 0]]
            } else {
                spec.material_macros.clone()
            },
            if spec.material_blends.is_empty() {
                vec![[0, 0, 0, 0]]
            } else {
                spec.material_blends.clone()
            },
        ),
        _ => (1, &dummy_layers, vec![[0, 0, 0, 0]], vec![[0, 0, 0, 0]]),
    };
    let (macro_texture, macro_view, _) =
        upload_layer_array(device, queue, "hwrt-macro-array", macro_size, macro_layers)?;
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("hwrt-texture-sampler"),
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        lod_min_clamp: 0.0,
        lod_max_clamp: (mip_levels - 1) as f32,
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        ..Default::default()
    });
    let side_split: Vec<[u32; 2]> = (0..material_layers.len())
        .map(|i| match spec {
            Some(spec) => spec.side_split_for(i),
            None => [0, 0],
        })
        .collect();
    Ok(HwTextureSet {
        _texture: texture,
        view,
        _macro_texture: macro_texture,
        macro_view,
        sampler,
        layers_buffer: storage_buffer(device, queue, "hwrt-material-layers", &material_layers),
        macros_buffer: storage_buffer(device, queue, "hwrt-material-macros", &material_macros),
        blends_buffer: storage_buffer(device, queue, "hwrt-material-blends", &material_blends),
        side_split_buffer: storage_buffer(device, queue, "hwrt-material-side-split", &side_split),
    })
}

/// One chunk's built BLAS plus the scene buffers it was built
/// from (kept alive with the cache entry).
struct ChunkBlas {
    blas: wgpu::Blas,
    _vertex: std::sync::Arc<wgpu::Buffer>,
    _index: std::sync::Arc<wgpu::Buffer>,
}

fn chunk_hash(geometry: &HwGeometry, chunk: &crate::geometry::HwChunk) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    mix(bytemuck::cast_slice(
        &geometry.positions[chunk.vertex_start..chunk.vertex_start + chunk.vertex_count],
    ));
    mix(bytemuck::cast_slice(
        &geometry.indices[chunk.index_start..chunk.index_start + chunk.index_count],
    ));
    hash
}

/// GPU state shared by every renderer on one device: the
/// RT pipeline, a texture-set cache keyed by spec content
/// hash (scene rebuilds with an unchanged spec stream
/// nothing; only a changed spec uploads, level 0 only, mips
/// are GPU-made), and a chunk-BLAS cache. Step 2 of the
/// readback-removal plan: the context is built from the
/// engine's shared device/queue (one device for world,
/// overlays, menus and HW RT); `own_device_context` is the
/// standalone form for gates/probes/one-shot renders.
pub struct HwContext {
    id: u64,
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_name: String,
    backend: String,
    max_recursion_depth: u32,
    max_blas_primitive_count: u32,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RayTracingPipeline,
    /// HDR pipeline (rgba16float colour), built lazily on
    /// the first HDR frame (plan phase 2) so SDR sessions
    /// never pay the second RT compile.
    hdr: std::sync::Mutex<Option<(wgpu::BindGroupLayout, wgpu::RayTracingPipeline)>>,
    tex_cache: std::sync::Mutex<Vec<(u64, std::sync::Arc<HwTextureSet>)>>,
    blas_cache: std::sync::Mutex<std::collections::HashMap<u64, std::sync::Arc<ChunkBlas>>>,
    /// Step 4 circuit breaker: consecutive render errors on
    /// this context. At 3, HW RT disables itself for the
    /// context's lifetime (the session, on the shared
    /// device) and the caller presents software frames.
    consecutive_render_errors: std::sync::atomic::AtomicU32,
    /// Test seam: queued injected render errors, consumed
    /// one per `render` call through the same recording
    /// path as a real validation failure.
    injected_render_errors: std::sync::atomic::AtomicU32,
}

fn spec_hash(spec: Option<&TextureSpec>) -> u64 {
    // FNV-1a over everything upload_textures consumes.
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    match spec {
        None => mix(&[0]),
        Some(spec) => {
            mix(&[1]);
            mix(&spec.tile_size.to_le_bytes());
            mix(&spec.macro_size.to_le_bytes());
            for layer in spec.layers.iter().chain(spec.macro_layers.iter()) {
                mix(&(layer.len() as u64).to_le_bytes());
                mix(layer);
            }
            for table in [
                &spec.material_layers,
                &spec.material_macros,
                &spec.material_blends,
            ] {
                for row in table.iter() {
                    for v in row {
                        mix(&v.to_le_bytes());
                    }
                }
            }
            for row in spec.material_side_split.iter() {
                for v in row {
                    mix(&v.to_le_bytes());
                }
            }
        }
    }
    hash
}

/// The RT bind-group layout; `color_format` is the only
/// difference between the SDR (`Rgba8Unorm`) and HDR
/// (`Rgba16Float`) pipelines (plan phase 2).
fn hw_layout(
    device: &wgpu::Device,
    color_format: wgpu::TextureFormat,
) -> wgpu::BindGroupLayout {
let storage = |read_only: bool| wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Storage { read_only },
    has_dynamic_offset: false,
    min_binding_size: None,
};
let texture_ty = wgpu::BindingType::Texture {
    sample_type: wgpu::TextureSampleType::Float { filterable: true },
    view_dimension: wgpu::TextureViewDimension::D2Array,
    multisampled: false,
};
let closest = wgpu::ShaderStages::CLOSEST_HIT;
let entry = |binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType| {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
};
device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
    label: Some("hwrt-bind-group-layout"),
    entries: &[
        entry(
            0,
            wgpu::ShaderStages::RAY_GENERATION | closest,
            wgpu::BindingType::AccelerationStructure {
                vertex_return: false,
            },
        ),
        entry(
            1,
            wgpu::ShaderStages::RAY_GENERATION | closest | wgpu::ShaderStages::MISS,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ),
        entry(2, closest, storage(true)),
        entry(
            3,
            wgpu::ShaderStages::RAY_GENERATION,
            wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: color_format,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
        ),
        entry(4, wgpu::ShaderStages::RAY_GENERATION, storage(false)),
        entry(5, closest, texture_ty),
        entry(
            6,
            closest,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ),
        entry(7, closest, storage(true)),
        entry(8, closest, texture_ty),
        entry(9, closest, storage(true)),
        entry(10, closest, storage(true)),
        entry(11, closest, storage(true)),
        entry(12, closest, storage(true)),
        entry(
            13,
            wgpu::ShaderStages::RAY_GENERATION,
            wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: wgpu::TextureFormat::Rg32Float,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
        ),
        entry(
            16,
            wgpu::ShaderStages::RAY_GENERATION,
            wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: wgpu::TextureFormat::R32Float,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
        ),
        entry(
            15,
            closest | wgpu::ShaderStages::MISS,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ),
        entry(
            14,
            closest,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ),
        // Black-unseen: background classifier, miss
        // stage only (primary miss; shadow miss
        // returns before reading it).
        entry(
            17,
            wgpu::ShaderStages::MISS,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ),
        entry(18, wgpu::ShaderStages::MISS, storage(true)),
    ],
})
}

/// One RT pipeline from a layout + WGSL source.
fn hw_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    wgsl: String,
    max_recursion_depth: u32,
    label: &'static str,
) -> wgpu::RayTracingPipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("hwrt-pipeline-layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    });
    let stage = |entry_point: &'static str| wgpu::RayTracingStage {
        module: &module,
        entry_point: Some(entry_point),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
    };
    device.create_ray_tracing_pipeline(&wgpu::RayTracingPipelineDescriptor {
        label: Some(label),
        layout: Some(&pipeline_layout),
        ray_generation: stage("ray_generation"),
        miss: stage("miss"),
        intersections: &[wgpu::RayTracingIntersectionDescriptor::Triangle {
            closest_hit: stage("closest_hit"),
            any_hit: None,
        }],
        max_recursion_depth,
        cache: None,
    })
}

impl HwContext {
    fn textures_for(
        &self,
        spec: Option<&TextureSpec>,
    ) -> Result<std::sync::Arc<HwTextureSet>, HwRtError> {
        let hash = spec_hash(spec);
        {
            let cache = self.tex_cache.lock().expect("tex cache lock");
            if let Some((_, set)) = cache.iter().find(|(h, _)| *h == hash) {
                return Ok(set.clone());
            }
        }
        let set = std::sync::Arc::new(upload_textures(&self.device, &self.queue, spec)?);
        let mut cache = self.tex_cache.lock().expect("tex cache lock");
        cache.push((hash, set.clone()));
        // Keep the two most recent sets resident (current scene
        // + one predecessor for A/B rebuilds).
        while cache.len() > 2 {
            cache.remove(0);
        }
        Ok(set)
    }
}

/// The limits the shared engine+HW device requests: the
/// union of the engine's limits (16 storage buffers per
/// stage, 2,048 texture array layers, 512 MiB buffers — see
/// `treebuild::render::rt_device_limits`) and the HW RT
/// pipeline's (acceleration-structure values, minimum RT
/// pipeline values, recursion depth at most 2, adapter-max
/// storage binding / buffer sizes), clamped to the adapter's
/// maxima so the request never exceeds what the adapter
/// offers. Pure function; gate-tested.
pub fn union_limits(adapter_limits: &wgpu::Limits) -> wgpu::Limits {
    let engine = treebuild::render::rt_device_limits();
    let mut limits = wgpu::Limits::default()
        .or_better_values_from(&engine)
        .using_acceleration_structure_values(adapter_limits.clone())
        .using_minimum_supported_ray_tracing_pipeline_values()
        .or_worse_values_from(adapter_limits);
    limits.max_ray_recursion_depth = adapter_limits.max_ray_recursion_depth.min(2);
    limits.max_ray_dispatch_count = limits
        .max_ray_dispatch_count
        .min(adapter_limits.max_ray_dispatch_count);
    limits.max_storage_buffer_binding_size = adapter_limits.max_storage_buffer_binding_size;
    limits.max_buffer_size = adapter_limits.max_buffer_size;
    // Texture array layers: real specs reach 659 layers
    // (macro worst case 1,808), so request the engine
    // device's 2,048. The wgpu default (256) made dense
    // specs validation-fail in `create_texture` and the
    // frame silently fell back to software
    // (readback-removal plan Step 0.1; gate:
    // `dense_texture_spec_over_256_layers_traces_without_fallback`).
    limits.max_texture_array_layers = adapter_limits.max_texture_array_layers.min(2048);
    limits
}

/// Standalone context on its own Vulkan device (gates, the
/// probe example, one-shot renders). The live engine path
/// builds its context from the shared device instead
/// ([`HwContext::new`]).
pub fn own_device_context() -> Result<std::sync::Arc<HwContext>, HwRtError> {
    pollster::block_on(async {
        let adapter = pick_adapter().await?;
        let info = adapter.get_info();
        let features = adapter.features();
        if !features.contains(REQUIRED_FEATURES) {
            return Err(HwRtError::Unsupported(format!(
                "adapter '{}' ({:?}) lacks EXPERIMENTAL_RAY_TRACING_PIPELINES / \
                 EXPERIMENTAL_RAY_QUERY / PRIMITIVE_INDEX \
                 (pipelines={}, ray_query={}, primitive_index={})",
                info.name,
                info.backend,
                features.contains(wgpu::Features::EXPERIMENTAL_RAY_TRACING_PIPELINES),
                features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY),
                features.contains(wgpu::Features::PRIMITIVE_INDEX),
            )));
        }
        if adapter.limits().max_ray_recursion_depth == 0 {
            return Err(HwRtError::Unsupported(format!(
                "adapter '{}' reports max_ray_recursion_depth 0",
                info.name
            )));
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("hwrt-device"),
                required_features: REQUIRED_FEATURES,
                required_limits: union_limits(&adapter.limits()),
                default_queue: wgpu::QueueDescriptor { label: None },
                // SAFETY: opting into wgpu's experimental RT
                // pipeline API is the entire point of this crate;
                // validation errors are captured and surfaced as
                // HwRtError::Validation instead of being ignored.
                experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
                memory_hints: wgpu::MemoryHints::default(),
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|e| HwRtError::Device(e.to_string()))?;
        HwContext::new(device, queue, Some(&info))
    })
}

impl HwContext {
    /// Build the HW RT context on an existing device/queue
    /// (the engine's shared device). Fails `Unsupported`
    /// when the device was not created with
    /// [`REQUIRED_FEATURES`] or reports no ray recursion —
    /// the caller keeps the software path then. `info` is
    /// the adapter identity for stats/logs; `None` records
    /// "unknown".
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        info: Option<&wgpu::AdapterInfo>,
    ) -> Result<std::sync::Arc<Self>, HwRtError> {
        pollster::block_on(Self::new_async(device, queue, info))
    }

    /// Unique id per context (renderer cache keying: a
    /// renderer built on one context must not render on
    /// another device).
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn backend(&self) -> &str {
        &self.backend
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// True once 3 consecutive render errors have disabled
    /// HW RT on this context for its lifetime (plan Step 4).
    /// The HDR layout+pipeline, built on first use under a
    /// validation error scope (the SDR pair is built the
    /// same way at context creation).
    fn hdr_pipeline(
        &self,
    ) -> Result<(wgpu::BindGroupLayout, wgpu::RayTracingPipeline), HwRtError> {
        let mut slot = self.hdr.lock().expect("hdr pipeline lock");
        if let Some(pair) = slot.as_ref() {
            return Ok(pair.clone());
        }
        let scope = self
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = hw_layout(&self.device, wgpu::TextureFormat::Rgba16Float);
        let pipeline = hw_pipeline(
            &self.device,
            &layout,
            crate::shader::hw_rt_wgsl_hdr(),
            self.max_recursion_depth,
            "hwrt-pipeline-hdr",
        );
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(HwRtError::Validation(format!(
                "HDR pipeline: {error}"
            )));
        }
        let pair = (layout, pipeline);
        *slot = Some(pair.clone());
        Ok(pair)
    }

    pub fn hw_disabled(&self) -> bool {
        self.consecutive_render_errors
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 3
    }

    /// Queue one injected render error for the next
    /// `render` call (Step 4 gate seam). It flows through
    /// the same recording path as a real render failure.
    #[doc(hidden)]
    pub fn inject_render_error(&self) {
        self.injected_render_errors
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn record_render_success(&self) {
        self.consecutive_render_errors
            .store(0, std::sync::atomic::Ordering::Relaxed);
    }

    fn record_render_error(&self) {
        let count = self
            .consecutive_render_errors
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        if count == 3 {
            eprintln!(
                "[hwrt] 3 consecutive render errors on '{}';                  HW RT disabled for the session, software tracer takes over",
                self.adapter_name
            );
        }
    }

    fn take_injected_error(&self) -> bool {
        self.injected_render_errors
            .fetch_update(
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
                |n| n.checked_sub(1),
            )
            .is_ok()
    }

    async fn new_async(
        device: wgpu::Device,
        queue: wgpu::Queue,
        info: Option<&wgpu::AdapterInfo>,
    ) -> Result<std::sync::Arc<Self>, HwRtError> {
        let (adapter_name, backend) = match info {
            Some(info) => (info.name.clone(), format!("{:?}", info.backend)),
            None => ("unknown".to_string(), "unknown".to_string()),
        };
        let features = device.features();
        if !features.contains(REQUIRED_FEATURES) {
            return Err(HwRtError::Unsupported(format!(
                "device on adapter '{adapter_name}' ({backend}) was not created with \
                 EXPERIMENTAL_RAY_TRACING_PIPELINES / EXPERIMENTAL_RAY_QUERY / \
                 PRIMITIVE_INDEX (pipelines={}, ray_query={}, primitive_index={})",
                features.contains(wgpu::Features::EXPERIMENTAL_RAY_TRACING_PIPELINES),
                features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY),
                features.contains(wgpu::Features::PRIMITIVE_INDEX),
            )));
        }
        let device_limits = device.limits();
        let max_recursion_depth = device_limits.max_ray_recursion_depth.min(2);
        if max_recursion_depth == 0 {
            return Err(HwRtError::Unsupported(format!(
                "device on adapter '{adapter_name}' reports max_ray_recursion_depth 0"
            )));
        }
        let error_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = hw_layout(&device, wgpu::TextureFormat::Rgba8Unorm);
        let pipeline = hw_pipeline(
            &device,
            &layout,
            crate::shader::hw_rt_wgsl(),
            max_recursion_depth,
            "hwrt-pipeline",
        );
        if let Some(error) = error_scope.pop().await {
            return Err(HwRtError::Validation(error.to_string()));
        }
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Ok(std::sync::Arc::new(Self {
            id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            device,
            queue,
            adapter_name,
            backend,
            max_recursion_depth,
            max_blas_primitive_count: device_limits.max_blas_primitive_count,
            layout,
            pipeline,
            hdr: std::sync::Mutex::new(None),
            tex_cache: std::sync::Mutex::new(Vec::new()),
            blas_cache: std::sync::Mutex::new(std::collections::HashMap::new()),
            consecutive_render_errors: std::sync::atomic::AtomicU32::new(0),
            injected_render_errors: std::sync::atomic::AtomicU32::new(0),
        }))
    }
}

/// Persistent hardware renderer for one scene: BLAS/TLAS,
/// texture arrays and pipeline are built once at
/// construction; a frame is a uniform write plus one
/// `trace_rays` dispatch into fresh output textures/buffer
/// on the shared device (Step 3 GPU handover — no CPU
/// readback, no async ring, current camera). The engine
/// holds one per built scene (its scene cache already
/// rebuilds only when scene inputs change), so steady-state
/// live frames do no CPU geometry, upload, or AS work.
pub struct HwRtRenderer {
    context: std::sync::Arc<HwContext>,
    level_blocks: f32,
    textures_present: bool,
    cells: usize,
    faces: usize,
    triangles: usize,
    blas_build_ms: f64,
    // Kept alive for the bind group / TLAS.
    _chunk_blas: Vec<std::sync::Arc<ChunkBlas>>,
    tlas: wgpu::Tlas,
    offsets_buffer: wgpu::Buffer,
    chunks_built: usize,
    chunks_reused: usize,
    face_buffer: wgpu::Buffer,
    uniform_buffer: wgpu::Buffer,
    emitter_buffer: wgpu::Buffer,
    sky_buffer: wgpu::Buffer,
    /// Black-unseen background state (bindings 17/18). The
    /// grid buffer is fixed-capacity (4 MiB = 4M tiles,
    /// ~11x the full 132x132x21 bubble packed) so slot bind
    /// groups never need rebuilding for it; uploads happen
    /// on grid version change. An over-capacity grid fails
    /// closed to black rather than classifying truncated.
    bg_uniform_buffer: wgpu::Buffer,
    bg_grid_buffer: wgpu::Buffer,
    bg_grid_version: u64,
    /// Last submitted background flip key; a change resets
    /// temporal history so a stale sky frame never seeds
    /// accumulation indoors (D6).
    prev_bg_flip: Option<(u32, bool)>,
    textures: std::sync::Arc<HwTextureSet>,
    /// Last traced size; a change resets temporal history.
    last_size: Option<(u32, u32)>,
    /// Force `reset` on the next frame (software fallback
    /// presented in between — see
    /// [`HwRtRenderer::note_software_fallback`]).
    reset_next: bool,
    /// Last submitted camera, for motion-vector reprojection.
    prev_camera: Option<HwRtCamera>,
    /// Last submitted FSR mode; a change invalidates motion
    /// history (reset + jitter phase restart), like a resize.
    prev_fsr_mode: Option<crate::FsrMode>,
    prev_hdr: Option<bool>,
    /// Submitted-frame counter driving the jitter sequence.
    frame_index: u64,
}

impl HwRtRenderer {
    /// Build the renderer for `geometry` + `spec` on
    /// `context`'s device. All the expensive work (BLAS
    /// build, texture upload with CPU mip chains) happens
    /// here, once.
    pub fn new(
        context: std::sync::Arc<HwContext>,
        geometry: &HwGeometry,
        spec: Option<&TextureSpec>,
        level_blocks: f32,
    ) -> Result<Self, HwRtError> {
        pollster::block_on(Self::new_async(context, geometry, spec, level_blocks))
    }

    async fn new_async(
        context: std::sync::Arc<HwContext>,
        geometry: &HwGeometry,
        spec: Option<&TextureSpec>,
        level_blocks: f32,
    ) -> Result<Self, HwRtError> {
        let device = &context.device;
        let queue = &context.queue;
        let triangles = geometry.triangle_count();
        if triangles as u64 > context.max_blas_primitive_count as u64 {
            return Err(HwRtError::Unsupported(format!(
                "scene has {triangles} triangles, adapter BLAS limit is {}",
                context.max_blas_primitive_count
            )));
        }
        let error_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);

        // --- Per-chunk BLAS (cached by content hash) + TLAS ---
        let build_t0 = Instant::now();
        let vertex_buffer = std::sync::Arc::new(create_buffer(
            device,
            queue,
            "hwrt-vertices",
            bytemuck::cast_slice(&geometry.positions),
            wgpu::BufferUsages::BLAS_INPUT,
        ));
        let index_buffer = std::sync::Arc::new(create_buffer(
            device,
            queue,
            "hwrt-indices",
            bytemuck::cast_slice(&geometry.indices),
            wgpu::BufferUsages::BLAS_INPUT,
        ));
        let mut chunk_blas: Vec<std::sync::Arc<ChunkBlas>> = Vec::new();
        let mut build_entries: Vec<(usize, wgpu::BlasTriangleGeometrySizeDescriptor)> = Vec::new();
        let mut chunks_built = 0usize;
        let mut chunks_reused = 0usize;
        {
            let cache = context.blas_cache.lock().expect("blas cache lock");
            for (i, chunk) in geometry.chunks.iter().enumerate() {
                let hash = chunk_hash(geometry, chunk);
                if let Some(cached) = cache.get(&hash) {
                    chunk_blas.push(cached.clone());
                    chunks_reused += 1;
                } else {
                    let size_desc = wgpu::BlasTriangleGeometrySizeDescriptor {
                        vertex_format: wgpu::VertexFormat::Float32x3,
                        vertex_count: geometry.positions.len() as u32,
                        index_format: Some(wgpu::IndexFormat::Uint32),
                        index_count: Some(chunk.index_count as u32),
                        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
                    };
                    let blas = device.create_blas(
                        &wgpu::CreateBlasDescriptor {
                            label: Some("hwrt-chunk-blas"),
                            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                        },
                        wgpu::BlasGeometrySizeDescriptors::Triangles {
                            descriptors: vec![size_desc.clone()],
                        },
                    );
                    chunk_blas.push(std::sync::Arc::new(ChunkBlas {
                        blas,
                        _vertex: vertex_buffer.clone(),
                        _index: index_buffer.clone(),
                    }));
                    build_entries.push((i, size_desc));
                    chunks_built += 1;
                }
            }
        }
        let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("hwrt-tlas"),
            max_instances: geometry.chunks.len().max(1) as u32,
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        });
        for (i, chunk) in chunk_blas.iter().enumerate() {
            let mut instance = wgpu::TlasInstance::from_blas_untransformed(&chunk.blas);
            instance.mask = geometry.chunks[i].mask;
            tlas[i] = Some(instance);
        }
        let blas_entries: Vec<wgpu::BlasBuildEntry> = build_entries
            .iter()
            .map(|(i, size_desc)| wgpu::BlasBuildEntry {
                blas: &chunk_blas[*i].blas,
                geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                    wgpu::BlasTriangleGeometry {
                        size: size_desc,
                        vertex_buffer: &vertex_buffer,
                        first_vertex: 0,
                        vertex_stride: std::mem::size_of::<[f32; 3]>() as u64,
                        index_buffer: Some(&index_buffer),
                        first_index: Some(geometry.chunks[*i].index_start as u32),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    },
                ]),
            })
            .collect();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("hwrt-as-build"),
        });
        encoder.build_acceleration_structures(blas_entries.iter(), std::iter::once(&tlas));
        queue.submit([encoder.finish()]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let blas_build_ms = build_t0.elapsed().as_secs_f64() * 1000.0;
        // Publish fresh chunks to the cache (bounded: clear
        // when it grows past a few scenes' worth).
        {
            let mut cache = context.blas_cache.lock().expect("blas cache lock");
            if cache.len() > 1024 {
                cache.clear();
            }
            for (i, _) in &build_entries {
                cache.insert(
                    chunk_hash(geometry, &geometry.chunks[*i]),
                    chunk_blas[*i].clone(),
                );
            }
        }
        let offsets: Vec<u32> = geometry
            .chunks
            .iter()
            .map(|c| c.face_start as u32)
            .collect();
        let offsets_buffer = create_buffer(
            device,
            queue,
            "hwrt-instance-offsets",
            bytemuck::cast_slice(&offsets),
            wgpu::BufferUsages::STORAGE,
        );

        // --- Faces, textures, pipeline (once) -----------------
        let face_gpu: Vec<FaceGpu> = geometry
            .faces
            .iter()
            .map(|face| FaceGpu {
                normal: [face.normal[0], face.normal[1], face.normal[2], 0.0],
                color: face.color,
                meta: [face.material_id, face.lit as u32, face.flags, face.ao_occ],
                cell: [
                    face.cell_min[0],
                    face.cell_min[1],
                    face.cell_min[2],
                    face.cell_size,
                ],
            })
            .collect();
        let face_buffer = create_buffer(
            &device,
            &queue,
            "hwrt-faces",
            bytemuck::cast_slice(&face_gpu),
            wgpu::BufferUsages::STORAGE,
        );
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hwrt-uniforms"),
            size: std::mem::size_of::<HwUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let emitter_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hwrt-emitters"),
            size: std::mem::size_of::<lighting::EmitterUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sky_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hwrt-sky"),
            size: std::mem::size_of::<lighting::SkyUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bg_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hwrt-background-uniforms"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bg_grid_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hwrt-background-grid"),
            size: 4 * 1024 * 1024,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let textures = context.textures_for(spec)?;

        if let Some(error) = error_scope.pop().await {
            return Err(HwRtError::Validation(error.to_string()));
        }

        Ok(Self {
            context,
            level_blocks,
            textures_present: spec.is_some(),
            cells: geometry.cells,
            faces: geometry.faces.len(),
            triangles,
            blas_build_ms,
            _chunk_blas: chunk_blas,
            tlas,
            offsets_buffer,
            chunks_built,
            chunks_reused,
            face_buffer,
            uniform_buffer,
            emitter_buffer,
            sky_buffer,
            bg_uniform_buffer,
            bg_grid_buffer,
            bg_grid_version: 0,
            prev_bg_flip: None,
            textures,
            last_size: None,
            reset_next: false,
            prev_camera: None,
            prev_fsr_mode: None,
            prev_hdr: None,
            frame_index: 0,
        })
    }

    /// The caller presented a software-tracer frame instead
    /// of this renderer's (HW error fallback): temporal
    /// history no longer describes the presented image, so
    /// the next HW frame must reset (plan Step 3 reset
    /// semantics).
    pub fn note_software_fallback(&mut self) {
        self.reset_next = true;
        self.prev_camera = None;
        self.frame_index = 0;
    }

    /// Trace one frame and hand its GPU outputs to the
    /// caller (Step 3): the trace submits on the shared
    /// queue ahead of composition — queue order is the only
    /// synchronization, no wait, no fence, no readback. The
    /// returned frame is the current camera's (the async
    /// ring is gone). Output textures/buffer are allocated
    /// fresh per frame and owned by the returned frame;
    /// they stay valid while the caller holds them.
    pub fn render(
        &mut self,
        config: &HwRtConfig,
        camera: &HwRtCamera,
        size: (u32, u32),
    ) -> Result<HwRtFrame, HwRtError> {
        // Step 4 circuit breaker: after 3 consecutive render
        // errors HW RT stays off for the session; the caller
        // presents software frames instead.
        if self.context.hw_disabled() {
            return Err(HwRtError::Unsupported(
                "HW RT disabled after 3 consecutive render errors".into(),
            ));
        }
        if self.context.take_injected_error() {
            self.context.record_render_error();
            return Err(HwRtError::Validation(
                "injected render error (test seam)".into(),
            ));
        }
        // Reset semantics: first frame, resize, background
        // flip, FSR mode change, or a software fallback frame
        // in between all invalidate temporal history (motion
        // vectors would reproject against a frame that was
        // never presented, or a different size/mode).
        let bg_flip = config.background.flip_key();
        let flipped = self.prev_bg_flip.is_some() && self.prev_bg_flip != Some(bg_flip);
        self.prev_bg_flip = Some(bg_flip);
        let resized = self.last_size.is_some() && self.last_size != Some(size);
        let mode_changed =
            self.prev_fsr_mode.is_some() && self.prev_fsr_mode != Some(config.fsr_mode);
        let hdr_changed = self.prev_hdr.is_some() && self.prev_hdr != Some(config.hdr);
        if flipped || resized || mode_changed || hdr_changed {
            self.prev_camera = None;
            self.frame_index = 0;
        }
        // FSR's sequence wins when FSR is on; otherwise the
        // caller's temporal (TAA) jitter drives ray
        // generation + motion vectors at native res.
        let jitter = if config.fsr_mode.is_on() {
            config.fsr_mode.jitter_offset(self.frame_index)
        } else {
            config.temporal_jitter.unwrap_or([0.0, 0.0])
        };
        let prev_camera = self.prev_camera;
        let reset = prev_camera.is_none() || self.reset_next;
        self.reset_next = false;
        let mv_enabled = config.fsr_mode.is_on() || config.temporal_jitter.is_some();
        let shadows_active = config.shadows && self.context.max_recursion_depth >= 2;
        // RTAO rays are nested traceRays from closest-hit,
        // same recursion constraint as shadow rays: without
        // depth 2 RayTraced falls back to occupancy. None
        // (GTAO mode) holds regardless — shade AO off.
        let ao_mode = match config.ao {
            treebuild::render::AoShade::RayTraced
                if self.context.max_recursion_depth < 2 =>
            {
                treebuild::render::AoShade::Occupancy.as_u32()
            }
            ao => ao.as_u32(),
        };
        let device = &self.context.device;
        let queue = &self.context.queue;
        // Queue-ordered ahead of the trace submit, so sharing
        // one uniform buffer across frames is safe.
        queue.write_buffer(
            &self.uniform_buffer,
            0,
            bytemuck::bytes_of(&uniforms(
                config,
                camera,
                prev_camera.as_ref(),
                jitter,
                size,
                shadows_active,
                ao_mode,
                self.level_blocks,
                self.textures_present,
                mv_enabled,
            )),
        );
        queue.write_buffer(
            &self.emitter_buffer,
            0,
            bytemuck::cast_slice(&config.emitters.as_rows()),
        );
        queue.write_buffer(
            &self.sky_buffer,
            0,
            bytemuck::cast_slice(&config.sky.as_rows()),
        );
        // Black-unseen: classifier uniforms every frame
        // (queue-ordered ahead of the trace, like sky); the
        // grid payload only on version change.
        let bg_grid = &config.background_grid;
        let packed_len = bg_grid.classes.len().div_ceil(4).max(1);
        let mut bg_uniforms = lighting::BackgroundUniforms::new(&config.background, bg_grid);
        if packed_len > 1024 * 1024 {
            // Over the fixed buffer: fail closed to black
            // instead of classifying a truncated grid.
            bg_uniforms.mode = lighting::BackgroundMode::ForceBlack.as_u32();
        } else if self.bg_grid_version != bg_grid.version || bg_grid.version == 0 {
            queue.write_buffer(
                &self.bg_grid_buffer,
                0,
                bytemuck::cast_slice(&bg_grid.packed()),
            );
            self.bg_grid_version = bg_grid.version;
        }
        queue.write_buffer(
            &self.bg_uniform_buffer,
            0,
            bytemuck::cast_slice(&bg_uniforms.as_rows()),
        );

        // Fresh outputs per frame, owned by the returned
        // frame. Motion/reactive are 1x1 dummies when off
        // (the shader skips their stores via u.jitter.z).
        let output_texture = |label: &str, format: wgpu::TextureFormat, extent: (u32, u32)| {
            device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some(label),
                size: wgpu::Extent3d {
                    width: extent.0,
                    height: extent.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let (hdr_layout, hdr_pipeline) = if config.hdr {
            match self.context.hdr_pipeline() {
                Ok(pair) => (Some(pair.0), Some(pair.1)),
                Err(e) => {
                    self.context.record_render_error();
                    return Err(e);
                }
            }
        } else {
            (None, None)
        };
        let color = output_texture(
            "hwrt-color-out",
            if config.hdr {
                wgpu::TextureFormat::Rgba16Float
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            size,
        );
        let mv_extent = if mv_enabled { size } else { (1, 1) };
        let motion = output_texture("hwrt-motion-out", wgpu::TextureFormat::Rg32Float, mv_extent);
        let reactive = output_texture(
            "hwrt-reactive-out",
            wgpu::TextureFormat::R32Float,
            mv_extent,
        );
        let depth = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hwrt-depth-out"),
            size: size.0 as u64 * size.1 as u64 * 4,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let color_view = color.create_view(&Default::default());
        let motion_view = motion.create_view(&Default::default());
        let reactive_view = reactive.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hwrt-bind-group"),
            layout: hdr_layout.as_ref().unwrap_or(&self.context.layout),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.tlas.as_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.face_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: depth.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.textures.view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&self.textures.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: self.textures.layers_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(&self.textures.macro_view),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: self.textures.macros_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: self.textures.blends_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: self.textures.side_split_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: self.offsets_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: wgpu::BindingResource::TextureView(&motion_view),
                },
                wgpu::BindGroupEntry {
                    binding: 14,
                    resource: self.emitter_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 15,
                    resource: self.sky_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 16,
                    resource: wgpu::BindingResource::TextureView(&reactive_view),
                },
                wgpu::BindGroupEntry {
                    binding: 17,
                    resource: self.bg_uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 18,
                    resource: self.bg_grid_buffer.as_entire_binding(),
                },
            ],
        });
        let submitted = Instant::now();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("hwrt-trace"),
        });
        {
            let mut pass = encoder.begin_ray_tracing_pass(&wgpu::RayTracingPassDescriptor {
                label: Some("hwrt-ray-tracing-pass"),
            });
            pass.set_pipeline(
                hdr_pipeline.as_ref().unwrap_or(&self.context.pipeline),
            );
            pass.set_bind_group(0, &bind_group, &[]);
            pass.trace_rays(size.0, size.1, 1);
        }
        queue.submit([encoder.finish()]);
        self.context.record_render_success();
        self.prev_camera = Some(*camera);
        self.prev_fsr_mode = Some(config.fsr_mode);
        self.prev_hdr = Some(config.hdr);
        self.last_size = Some(size);
        self.frame_index += 1;
        Ok(HwRtFrame {
            width: size.0,
            height: size.1,
            device: self.context.device.clone(),
            queue: self.context.queue.clone(),
            color,
            depth,
            camera: *camera,
            motion: if mv_enabled { Some(motion) } else { None },
            reactive: if mv_enabled { Some(reactive) } else { None },
            jitter,
            fsr_mode: config.fsr_mode,
            reset,
            stats: HwRtStats {
                cells: self.cells,
                faces: self.faces,
                triangles: self.triangles,
                adapter_name: self.context.adapter_name.clone(),
                backend: self.context.backend.clone(),
                blas_build_ms: self.blas_build_ms,
                chunks_built: self.chunks_built,
                chunks_reused: self.chunks_reused,
                // Submit-side wall time only: the trace runs
                // async on the shared queue ahead of
                // composition (no readback wait to measure).
                trace_ms: submitted.elapsed().as_secs_f64() * 1000.0,
                shadows_active,
                max_recursion_depth: self.context.max_recursion_depth,
            },
        })
    }
}

/// Install the device-lost + uncaptured-error handlers on
/// `device` (plan Step 4): a lost device logs clearly and
/// exits the process — a full rebuild is a separate
/// project, and on the shared device a GPU fault takes
/// presentation and menus with it, so limping on would
/// present garbage. Uncaptured errors log; the render
/// circuit breaker handles repeated HW failures.
/// Installed once per device by the engine's device helper
/// (the device-lost slot is single; temporary contexts must
/// not override it).
pub fn install_device_lost_exit_handler(device: &wgpu::Device) {
    install_device_lost_handler(device, |reason, message| {
        eprintln!(
            "[gpu] device lost ({reason:?}): {message} — exiting;              restart the game (device rebuild is not implemented)"
        );
        std::process::exit(1);
    });
}

/// [`install_device_lost_exit_handler`] with a custom
/// device-lost callback (the destroy gate records instead
/// of exiting). Also installs the uncaptured-error logger.
pub fn install_device_lost_handler(
    device: &wgpu::Device,
    on_lost: impl Fn(wgpu::DeviceLostReason, String) + Send + 'static,
) {
    device.set_device_lost_callback(on_lost);
    device.on_uncaptured_error(std::sync::Arc::new(|error: wgpu::Error| {
        eprintln!("[gpu] uncaptured error: {error}");
    }));
}

/// One-shot render on `context`: build a renderer, trace
/// once, drop it. The live path holds an [`HwRtRenderer`]
/// instead.
pub fn render(
    context: std::sync::Arc<HwContext>,
    config: &HwRtConfig,
    geometry: &HwGeometry,
    spec: Option<&TextureSpec>,
    level_blocks: f32,
    camera: &HwRtCamera,
    size: (u32, u32),
) -> Result<HwRtFrame, HwRtError> {
    HwRtRenderer::new(context, geometry, spec, level_blocks)?.render(config, camera, size)
}

impl std::fmt::Debug for HwContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HwContext")
            .field("id", &self.id)
            .field("adapter_name", &self.adapter_name)
            .field("backend", &self.backend)
            .field("max_recursion_depth", &self.max_recursion_depth)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Step 2 gate (readback-removal plan): the union limits
    /// meet both the engine's and the HW pipeline's needs
    /// and never exceed the adapter's maxima.
    #[test]
    fn union_limits_meet_both_sets_within_adapter_maxima() {
        // A generous adapter: every union value is granted.
        let mut adapter = wgpu::Limits::default()
            .using_acceleration_structure_values(wgpu::Limits::default())
            .using_minimum_supported_ray_tracing_pipeline_values();
        adapter.max_storage_buffers_per_shader_stage = 32;
        adapter.max_texture_array_layers = 4096;
        adapter.max_buffer_size = 2 * 1024 * 1024 * 1024;
        adapter.max_storage_buffer_binding_size = 1024 * 1024 * 1024;
        adapter.max_ray_recursion_depth = 8;
        adapter.max_ray_dispatch_count = 1 << 30;
        adapter.max_blas_primitive_count = 1 << 28;
        let limits = union_limits(&adapter);
        // Engine needs.
        assert_eq!(limits.max_storage_buffers_per_shader_stage, 16);
        assert_eq!(limits.max_texture_array_layers, 2048);
        // HW needs: AS values + recursion capped at 2.
        assert_eq!(limits.max_ray_recursion_depth, 2);
        assert_eq!(
            limits.max_blas_primitive_count,
            adapter.max_blas_primitive_count
        );
        assert_eq!(limits.max_buffer_size, adapter.max_buffer_size);
        assert_eq!(
            limits.max_storage_buffer_binding_size,
            adapter.max_storage_buffer_binding_size
        );
        // Within adapter maxima everywhere.
        assert!(limits.check_limits(&adapter));

        // A stingy adapter: clamped, never above its maxima.
        let mut stingy = adapter.clone();
        stingy.max_storage_buffers_per_shader_stage = 8;
        stingy.max_texture_array_layers = 512;
        stingy.max_ray_recursion_depth = 1;
        let limits = union_limits(&stingy);
        assert_eq!(limits.max_storage_buffers_per_shader_stage, 8);
        assert_eq!(limits.max_texture_array_layers, 512);
        assert_eq!(limits.max_ray_recursion_depth, 1);
        assert!(limits.check_limits(&stingy));
    }
}
