//! The separable logic of the windowed run: the adapter override's parsing.
//! The loop itself is proven end-to-end by the windowed scenario under
//! ENG_WINDOWED_PROOF=1.

use eng_gpu::AdapterOverride;
use eng_platform::windowed::parse_adapter_override;

#[test]
fn eng_gpu_adapter_parses_exactly() -> Result<(), String> {
    for (value, want) in [
        (None, AdapterOverride::Auto),
        (Some("auto"), AdapterOverride::Auto),
        (Some("software"), AdapterOverride::Software),
        (Some("none"), AdapterOverride::None),
    ] {
        if parse_adapter_override(value) != Ok(want) {
            return Err(format!("{value:?} did not parse as {want:?}"));
        }
    }
    match parse_adapter_override(Some("bogus")) {
        Err(error) if error.code == "platform.invalid_adapter_override" => Ok(()),
        other => Err(format!("'bogus' was not rejected closed: {other:?}")),
    }
}

#[test]
fn gpu_error_converts_into_platform_error_field_by_field() {
    let gpu = eng_gpu::GpuError::new(
        "platform.no_adapter",
        "No graphics adapter satisfies the request.",
        "Install software Vulkan drivers or run simulation-only.",
    );
    let platform = eng_platform::PlatformError::from(gpu.clone());
    assert_eq!(platform.code, gpu.code);
    assert_eq!(platform.message, gpu.message);
    assert_eq!(platform.hint, gpu.hint);
}
