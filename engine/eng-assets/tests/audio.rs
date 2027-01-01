use eng_assets::{AssetError, Clip, Library, ProjectPath};

fn decode(bytes: &[u8]) -> Result<Clip, AssetError> {
    Clip::from_wav(&ProjectPath::parse("sounds/jump.wav")?, bytes)
}

fn wav(rate: u32, channels: u16, bits: u16, data: &[u8]) -> Vec<u8> {
    let frame_bytes = channels * (bits / 8);
    let byte_rate = rate * u32::from(frame_bytes);
    let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
    bytes.extend(channels.to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend(byte_rate.to_le_bytes());
    bytes.extend(frame_bytes.to_le_bytes());
    bytes.extend(bits.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend(data);
    if data.len() % 2 == 1 {
        bytes.push(0);
    }
    set_riff_size(&mut bytes);
    bytes
}

fn set_riff_size(bytes: &mut [u8]) {
    let size = bytes.len() as u32 - 8;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
}

#[test]
fn a_stereo_wav_becomes_its_samples() -> Result<(), AssetError> {
    let bytes = wav(48_000, 2, 16, &[1, 0, 255, 255, 2, 0, 254, 255]);
    let clip = decode(&bytes)?;
    assert_eq!(clip.rate, 48_000);
    assert_eq!(clip.samples, [1, -1, 2, -2]);
    assert_eq!(clip.channels, 2);
    Ok(())
}

fn refused(bytes: &[u8], code: &str) {
    let error = decode(bytes).err();
    assert_eq!(error.as_ref().map(|e| e.code), Some(code));
    if let Some(error) = error {
        assert_eq!(error.file.as_deref(), Some("sounds/jump.wav"));
        assert_eq!(error.line, None);
        assert!(!error.message.is_empty());
        assert!(!error.hint.is_empty());
    }
}

#[test]
fn an_8_bit_wav_is_refused() {
    refused(&wav(8_000, 1, 8, &[128, 129]), "asset.unsupported_format");
}

#[test]
fn only_pcm_at_the_supported_rates_and_channel_counts_is_accepted() {
    for (rate, channels, bits) in [
        (7_999, 1, 16),
        (48_001, 2, 16),
        (44_100, 0, 16),
        (44_100, 3, 16),
        (44_100, 1, 24),
    ] {
        refused(
            &wav(rate, channels, bits, &[0; 12]),
            "asset.unsupported_format",
        );
    }
    let mut bytes = wav(44_100, 1, 16, &[0; 2]);
    bytes[20..22].copy_from_slice(&3_u16.to_le_bytes());
    refused(&bytes, "asset.unsupported_format");
}

#[test]
fn a_data_chunk_longer_than_the_file_is_refused() {
    let mut bytes = wav(8_000, 1, 16, &[0; 2]);
    for size in [3, u32::MAX] {
        bytes[40..44].copy_from_slice(&size.to_le_bytes());
        refused(&bytes, "asset.invalid_data");
    }
}

#[test]
fn riff_and_chunk_lengths_must_match_the_bytes_present() {
    let bytes = wav(8_000, 1, 16, &[0; 2]);
    for end in 0..bytes.len() {
        let mut prefix = bytes[..end].to_vec();
        refused(&prefix, "asset.invalid_data");
        if end >= 8 {
            set_riff_size(&mut prefix);
            refused(&prefix, "asset.invalid_data");
        }
    }
    for offset in [0, 4, 8, 12, 16, 28, 32, 36] {
        let mut damaged = bytes.clone();
        damaged[offset] ^= 1;
        refused(&damaged, "asset.invalid_data");
    }
    for offset in [4, 16] {
        let mut damaged = bytes.clone();
        damaged[offset..offset + 4].fill(255);
        refused(&damaged, "asset.invalid_data");
    }
}

#[test]
fn only_one_format_followed_by_one_data_chunk_is_valid() {
    let bytes = wav(8_000, 1, 16, &[0; 2]);
    let format = &bytes[12..36];
    let data = &bytes[36..];
    for chunks in [
        [format, format, data],
        [format, data, data],
        [data, format, &[]],
        [format, data, b"junk"],
        [format, data, b"JUNK\x01\0\0\0A"],
        [format, data, b"JUNK\xff\xff\xff\xff"],
    ] {
        let mut damaged = bytes[..12].to_vec();
        damaged.extend(chunks.concat());
        set_riff_size(&mut damaged);
        refused(&damaged, "asset.invalid_data");
    }
}

#[test]
fn the_format_chunk_must_hold_its_fields_and_any_declared_extension() -> Result<(), AssetError> {
    let mut bytes = wav(44_100, 1, 16, &[5, 0]);
    bytes.splice(36..36, [0, 0]);
    bytes[16] = 18;
    set_riff_size(&mut bytes);
    assert_eq!(decode(&bytes)?.samples, [5]);
    bytes[36] = 2;
    refused(&bytes, "asset.invalid_data");
    for size in [0, 14, 15, 17] {
        let mut damaged = bytes.clone();
        damaged[16] = size;
        damaged.drain(20 + usize::from(size.next_multiple_of(2))..38);
        set_riff_size(&mut damaged);
        refused(&damaged, "asset.invalid_data");
    }
    Ok(())
}

#[test]
fn a_mono_wav_skips_padded_metadata_and_matches_a_clip_built_in_code() -> Result<(), AssetError> {
    let mut bytes = wav(8_000, 1, 16, &[0, 128, 255, 127]);
    bytes.splice(12..12, *b"JUNK\x03\0\0\0abc\0");
    bytes.extend(b"LIST\x04\0\0\0INFO");
    set_riff_size(&mut bytes);
    let mut library = Library::new();
    library.clip("jump", decode(&bytes)?);
    let content = library.finish()?;
    let expected = Clip {
        rate: 8_000,
        channels: 1,
        samples: vec![i16::MIN, i16::MAX],
    };
    assert_eq!(content.clip("jump"), Some(&expected));
    assert_eq!(content.clip("missing"), None);
    Ok(())
}

#[test]
fn a_wav_without_frames_is_refused() {
    refused(&wav(44_100, 2, 16, &[]), "asset.invalid_data");
}

#[test]
fn partial_samples_and_partial_stereo_frames_are_refused() {
    refused(&wav(8_000, 1, 16, &[0]), "asset.invalid_data");
    refused(&wav(8_000, 2, 16, &[0; 2]), "asset.invalid_data");
}

#[test]
fn the_limit_counts_whole_frames_instead_of_samples() -> Result<(), AssetError> {
    let mut bytes = wav(44_100, 2, 16, &[]);
    bytes.resize(44 + 40_000_000, 0);
    bytes[40..44].copy_from_slice(&40_000_000_u32.to_le_bytes());
    set_riff_size(&mut bytes);
    assert_eq!(decode(&bytes)?.samples.len(), 20_000_000);
    bytes.extend([0; 4]);
    bytes[40..44].copy_from_slice(&40_000_004_u32.to_le_bytes());
    set_riff_size(&mut bytes);
    refused(&bytes, "asset.invalid_data");
    Ok(())
}

#[test]
fn a_clip_named_twice_is_refused() -> Result<(), AssetError> {
    let clip = decode(&wav(44_100, 1, 16, &[1, 0]))?;
    let mut library = Library::new();
    library.clip("jump", clip.clone()).clip("jump", clip);
    assert_eq!(
        library.finish().map(drop).map_err(|e| e.code),
        Err("asset.duplicate_id")
    );
    Ok(())
}

#[test]
fn the_library_also_checks_clips_built_in_code() {
    for (rate, channels, count) in [
        (7_999, 1, 1),
        (48_001, 2, 2),
        (8_000, 0, 0),
        (48_000, 3, 3),
        (44_100, 2, 1),
        (44_100, 1, 10_000_001),
    ] {
        let mut library = Library::new();
        library.clip(
            "jump",
            Clip {
                rate,
                channels,
                samples: vec![0; count],
            },
        );
        assert_eq!(
            library.finish().map(drop).map_err(|e| e.code),
            Err("asset.invalid_data")
        );
    }
}

#[test]
fn metadata_counts_toward_the_file_size_limit() -> Result<(), AssetError> {
    let header = wav(8_000, 1, 16, &[5, 0]);
    for length in [268_435_456, 268_435_458] {
        let mut bytes = vec![0; length];
        bytes[..46].copy_from_slice(&header);
        bytes[46..50].copy_from_slice(b"JUNK");
        bytes[50..54].copy_from_slice(&(length as u32 - 54).to_le_bytes());
        set_riff_size(&mut bytes);
        if length == 268_435_456 {
            assert_eq!(decode(&bytes)?.samples, [5]);
        } else {
            refused(&bytes, "asset.invalid_data");
        }
    }
    Ok(())
}
