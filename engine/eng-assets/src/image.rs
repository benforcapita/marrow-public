use std::io::Cursor;

use png::{BitDepth, ColorType, DecodeOptions, Decoder, Transformations};

use crate::load::DecodeBudget;
use crate::{AssetError, Image, MAX_SIDE, ProjectPath};

impl Image {
    pub fn from_png(path: &ProjectPath, bytes: &[u8]) -> Result<Self, AssetError> {
        Self::decode_png(path, bytes, &mut DecodeBudget::full())
    }

    pub(super) fn decode_png(
        path: &ProjectPath,
        bytes: &[u8],
        budget: &mut DecodeBudget,
    ) -> Result<Self, AssetError> {
        let file = path.as_str();
        let invalid = |cause: png::DecodingError| {
            AssetError::new(
                "asset.invalid_data",
                format!("Cannot decode {file:?}: {cause}."),
                "Replace the damaged file with a complete 8-bit PNG.",
            )
            .in_file(file)
        };
        let mut options = DecodeOptions::default();
        options.set_ignore_iccp_chunk(true);
        options.set_ignore_text_chunk(true);
        options.set_ignore_adler32(false);
        options.set_skip_ancillary_crc_failures(false);
        let mut decoder = Decoder::new_with_options(Cursor::new(bytes), options);
        let header = decoder.read_header_info().map_err(invalid)?;
        let (width, height) = header.size();
        if width > MAX_SIDE || height > MAX_SIDE {
            return Err(AssetError::new(
                "asset.invalid_data",
                format!("The PNG {file:?} is too large at {width}x{height}."),
                format!("Resize the image to at most {MAX_SIDE}x{MAX_SIDE} pixels."),
            )
            .in_file(file));
        }
        if header.bit_depth != BitDepth::Eight {
            return Err(AssetError::new(
                "asset.unsupported_format",
                format!(
                    "The PNG {file:?} uses {}-bit samples.",
                    header.bit_depth as u8
                ),
                "Export the PNG with 8-bit samples.",
            )
            .in_file(file));
        }
        let count = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| invalid(png::DecodingError::LimitsExceeded))?;
        budget.charge::<[u8; 4]>(count, path)?;
        if header.color_type != ColorType::Indexed {
            decoder.set_transformations(Transformations::ALPHA);
        }
        let mut reader = decoder.read_info().map_err(invalid)?;
        let mut pixels = vec![[0; 4]; count];
        let frame = reader
            .next_frame(pixels.as_flattened_mut())
            .map_err(invalid)?;
        reader.finish().map_err(invalid)?;
        match frame.color_type {
            ColorType::Indexed => expand_palette(reader.info(), &mut pixels, file)?,
            ColorType::GrayscaleAlpha => {
                for i in (0..count).rev() {
                    let [gray, alpha] = pixels.as_flattened().as_chunks::<2>().0[i];
                    pixels[i] = [gray, gray, gray, alpha];
                }
            }
            _ => {}
        }
        Ok(Self {
            width,
            height,
            rgba: pixels.into_flattened(),
        })
    }
}

fn expand_palette(
    info: &png::Info<'_>,
    pixels: &mut [[u8; 4]],
    file: &str,
) -> Result<(), AssetError> {
    let invalid = || {
        AssetError::new(
            "asset.invalid_data",
            format!("The PNG {file:?} has an invalid palette or color index."),
            "Export the PNG with a palette entry for each color it uses.",
        )
        .in_file(file)
    };
    let (colors, trailing) = info
        .palette
        .as_deref()
        .ok_or_else(invalid)?
        .as_chunks::<3>();
    let alpha = match info.trns.as_deref() {
        Some(values) => values,
        None => &[],
    };
    if !trailing.is_empty() || alpha.len() > colors.len() {
        return Err(invalid());
    }
    for i in (0..pixels.len()).rev() {
        let index = usize::from(pixels.as_flattened()[i]);
        let &[r, g, b] = colors.get(index).ok_or_else(invalid)?;
        pixels[i] = [r, g, b, alpha.get(index).map_or(255, |&value| value)];
    }
    Ok(())
}
