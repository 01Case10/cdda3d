//! Step 1 gate (readback-removal plan): every WGSL module
//! the engine hands to wgpu parses and validates under
//! naga 31, the shader frontend wgpu 31 ships. Runs without
//! a GPU adapter; the HW RT pipeline shader has its own
//! gate in hwrt (RT capabilities), and the vendored menu
//! stack's shaders are upstream's.

#[test]
fn all_engine_wgsl_validates_with_naga31() {
    let sources = engine::all_shader_sources();
    assert!(
        sources.len() >= 25,
        "shader registry shrank to {} modules — a source was dropped",
        sources.len()
    );
    for (name, src) in &sources {
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name} WGSL parse failed:\n{}", e.emit_to_string(src)));
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} WGSL validation failed: {e:?}"));
        println!("wgsl naga31: {name} ok ({} bytes)", src.len());
    }
}
