use eng_assets::{Image, ProjectPath};
use png::{BitDepth, ColorType, Encoder};

type Checked = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_palette_png_becomes_rgba() -> Checked {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, 2, 1);
    encoder.set_color(ColorType::Indexed);
    encoder.set_depth(BitDepth::Eight);
    encoder.set_palette(&[255, 0, 0, 0, 0, 0]);
    encoder.set_trns(&[255, 0]);
    encoder.write_header()?.write_image_data(&[0, 1])?;

    let image = decode(&bytes)?;
    assert_eq!(image.rgba, [255, 0, 0, 255, 0, 0, 0, 0]);
    assert_eq!((image.width, image.height), (2, 1));
    Ok(())
}

fn decode(bytes: &[u8]) -> Result<Image, eng_assets::AssetError> {
    Image::from_png(&ProjectPath::parse("art/hero.png")?, bytes)
}

fn png(
    width: u32,
    height: u32,
    color: ColorType,
    depth: BitDepth,
    data: &[u8],
) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, width, height);
    encoder.set_color(color);
    encoder.set_depth(depth);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(data)?;
    writer.finish()?;
    Ok(bytes)
}

#[test]
fn gray_with_and_without_alpha_becomes_rgba() -> Checked {
    let gray = png(1, 2, ColorType::Grayscale, BitDepth::Eight, &[11, 25])?;
    assert_eq!(decode(&gray)?.rgba, [11, 11, 11, 255, 25, 25, 25, 255]);
    let alpha = png(
        2,
        1,
        ColorType::GrayscaleAlpha,
        BitDepth::Eight,
        &[17, 40, 7, 0],
    )?;
    assert_eq!(decode(&alpha)?.rgba, [17, 17, 17, 40, 7, 7, 7, 0]);
    Ok(())
}

#[test]
fn rgb_with_and_without_alpha_becomes_rgba() -> Checked {
    let rgb = png(1, 1, ColorType::Rgb, BitDepth::Eight, &[1, 2, 3])?;
    assert_eq!(decode(&rgb)?.rgba, [1, 2, 3, 255]);
    let rgba = png(1, 1, ColorType::Rgba, BitDepth::Eight, &[4, 5, 6, 7])?;
    assert_eq!(decode(&rgba)?.rgba, [4, 5, 6, 7]);
    Ok(())
}

#[test]
fn a_color_profile_does_not_change_samples_or_transparency() -> Checked {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, 2, 1);
    encoder.set_color(ColorType::Rgb);
    encoder.set_trns(&[0, 12, 0, 23, 0, 34]);
    encoder.set_source_gamma(png::ScaledFloat::new(0.5));
    let mut writer = encoder.write_header()?;
    writer.write_chunk(png::chunk::iCCP, b"profile\0\0invalid")?;
    writer.write_image_data(&[12, 23, 34, 12, 23, 35])?;
    writer.finish()?;
    assert_eq!(decode(&bytes)?.rgba, [12, 23, 34, 0, 12, 23, 35, 255]);
    Ok(())
}

#[test]
fn a_png_that_claims_100000_pixels_is_refused_before_decoding() -> Checked {
    for (width, height) in [(100_000, 1), (1, 100_000), (4097, 1), (1, 4097)] {
        let mut bytes = Vec::new();
        Encoder::new(&mut bytes, width, height).write_header()?;
        let error = decode(&bytes).err().ok_or("accepted an oversized header")?;
        assert_eq!(error.code, "asset.invalid_data");
        assert!(error.message.contains(&format!("{width}x{height}")));
        assert!(error.hint.contains("4096"));
        assert_eq!(error.file.as_deref(), Some("art/hero.png"));
    }
    Ok(())
}

#[test]
fn either_side_can_be_4096_pixels() -> Checked {
    for (width, height) in [(4096, 1), (1, 4096)] {
        let bytes = png(
            width,
            height,
            ColorType::Grayscale,
            BitDepth::Eight,
            &[9; 4096],
        )?;
        let image = decode(&bytes)?;
        assert_eq!((image.width, image.height), (width, height));
        assert_eq!(image.rgba, [9, 9, 9, 255].repeat(4096));
    }
    Ok(())
}

#[test]
fn a_16_bit_png_is_refused() -> Checked {
    let bytes = png(1, 1, ColorType::Grayscale, BitDepth::Sixteen, &[10, 20])?;
    let error = decode(&bytes).err().ok_or("accepted 16-bit samples")?;
    assert_eq!(error.code, "asset.unsupported_format");
    assert_eq!(error.file.as_deref(), Some("art/hero.png"));
    assert!(error.hint.contains("8-bit"));
    Ok(())
}

#[test]
fn packed_samples_are_not_eight_bit() -> Checked {
    for depth in [BitDepth::One, BitDepth::Two, BitDepth::Four] {
        let bytes = png(1, 1, ColorType::Grayscale, depth, &[0])?;
        assert_eq!(
            decode(&bytes).map_err(|e| e.code),
            Err("asset.unsupported_format")
        );
    }
    Ok(())
}

#[test]
fn a_truncated_png_is_refused() -> Checked {
    let bytes = png(1, 1, ColorType::Rgb, BitDepth::Eight, &[1, 2, 3])?;
    for end in 0..bytes.len() {
        let error = decode(&bytes[..end])
            .err()
            .ok_or("accepted a truncated image")?;
        assert_eq!(error.code, "asset.invalid_data", "prefix of {end} bytes");
        assert_eq!(error.file.as_deref(), Some("art/hero.png"));
        assert_eq!(error.line, None);
        assert!(!error.hint.is_empty());
    }
    Ok(())
}

#[test]
fn a_corrupt_checksum_is_refused() -> Checked {
    let mut bytes = png(1, 1, ColorType::Rgb, BitDepth::Eight, &[1, 2, 3])?;
    let last = bytes.last_mut().ok_or("missing end chunk")?;
    *last ^= 1;
    assert_eq!(
        decode(&bytes).map_err(|e| e.code),
        Err("asset.invalid_data")
    );
    Ok(())
}

fn indexed(colors: &[u8], alpha: &[u8], pixel: u8) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(ColorType::Indexed);
    encoder.set_palette(colors);
    if !alpha.is_empty() {
        encoder.set_trns(alpha);
    }
    encoder.write_header()?.write_image_data(&[pixel])?;
    Ok(bytes)
}

#[test]
fn omitted_palette_alpha_is_opaque() -> Checked {
    let colors = [1, 2, 3, 4, 5, 6];
    for alpha in [&[][..], &[50]] {
        assert_eq!(decode(&indexed(&colors, alpha, 1)?)?.rgba, [4, 5, 6, 255]);
    }
    let full = [12; 768];
    assert_eq!(
        decode(&indexed(&full, &[17; 256], 255)?)?.rgba,
        [12, 12, 12, 17]
    );
    Ok(())
}

#[test]
fn a_broken_palette_is_refused() -> Checked {
    for bytes in [
        indexed(&[1, 2, 3], &[], 1)?,
        indexed(&[1, 2], &[], 0)?,
        indexed(&[1, 2, 3, 4], &[], 0)?,
        indexed(&[1, 2, 3], &[0, 1], 0)?,
        indexed(&[1; 771], &[], 0)?,
    ] {
        assert_eq!(
            decode(&bytes).map_err(|e| e.code),
            Err("asset.invalid_data")
        );
    }
    Ok(())
}
