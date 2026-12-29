//! Session creation: modes, adapter selection and diagnostics.

use eng_gpu::{AdapterOverride, GpuError, Mode, Session};

const OFFSCREEN: Mode = Mode::Offscreen {
    width: 64,
    height: 36,
};

#[test]
fn a_missing_adapter_fails_closed_offscreen() -> Result<(), GpuError> {
    let error = Session::create(&OFFSCREEN, AdapterOverride::None).err();
    assert_eq!(error.map(|error| error.code), Some("platform.no_adapter"));
    Ok(())
}

#[test]
fn dormant_never_needs_an_adapter() -> Result<(), GpuError> {
    Session::create(&Mode::Dormant, AdapterOverride::None)?;
    Ok(())
}

#[test]
fn auto_selects_the_adapter_the_host_offers() -> Result<(), GpuError> {
    // Proof environments always offer one: hardware locally, lavapipe in CI.
    Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    Ok(())
}

#[test]
fn forcing_software_selects_a_cpu_adapter_or_fails_closed() -> Result<(), GpuError> {
    #[expect(
        clippy::disallowed_methods,
        reason = "Asks what the test host promises; no engine setting is parsed."
    )]
    let ci_software_driver =
        std::env::var_os("VK_DRIVER_FILES").is_some() || std::env::var_os("CI").is_some();
    match Session::create(&OFFSCREEN, AdapterOverride::Software) {
        Ok(session) => assert!(session.adapter_is_software()?),
        Err(error) => {
            assert!(
                !ci_software_driver,
                "software adapter must succeed when a Vulkan software driver is configured: {error}"
            );
            assert_eq!(error.code, "platform.no_adapter");
        }
    }
    Ok(())
}

#[test]
fn a_zero_sized_target_is_rejected() -> Result<(), GpuError> {
    for (width, height) in [(0, 36), (64, 0)] {
        let error =
            Session::create(&Mode::Offscreen { width, height }, AdapterOverride::Auto).err();
        assert_eq!(
            error.map(|error| error.code),
            Some("platform.invalid_target"),
            "did not reject {width}x{height} with platform.invalid_target"
        );
    }
    Ok(())
}

#[test]
fn an_oversize_target_is_rejected_on_create_and_resize() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let Some(limit) = session.texture_dimension_limit()? else {
        return Err(GpuError::new(
            "test.missing_limit",
            "live offscreen session returned no texture dimension limit",
            "ensure texture_dimension_limit returns Some for live sessions",
        ));
    };
    let over = limit.saturating_add(1);
    for (width, height) in [(over, 36), (64, over)] {
        let create_err =
            Session::create(&Mode::Offscreen { width, height }, AdapterOverride::Auto).err();
        assert_eq!(
            create_err.map(|error| error.code),
            Some("platform.invalid_target"),
            "create did not reject oversize {width}x{height}"
        );
        let resize_err = session.resize(width, height).err();
        assert_eq!(
            resize_err.map(|error| error.code),
            Some("platform.invalid_target"),
            "resize did not reject oversize {width}x{height}"
        );
    }
    Ok(())
}

#[test]
fn close_releases_gpu_state_and_subsequent_frames_are_noops() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    assert_eq!(access.target_size(), Some((64, 36)));
    session.close()?;
    assert_eq!(access.target_size(), None);
    let mut ran = false;
    let drawn = access.frame(|_| {
        ran = true;
    })?;
    assert!(!drawn);
    assert!(!ran);
    Ok(())
}
