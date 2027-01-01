use eng_assets::{AssetError, Clip, ProjectPath};

fn decode(bytes: &[u8]) -> Result<Clip, AssetError> {
    Clip::from_wav(&ProjectPath::parse("sounds/jump.wav")?, bytes)
}

fn survives(bytes: &[u8], what: &str) -> Option<Clip> {
    match decode(bytes) {
        Ok(clip) => {
            assert!(matches!(clip.channels, 1 | 2), "{what}");
            assert!((8_000..=48_000).contains(&clip.rate), "{what}");
            assert_eq!(clip.samples.len() % usize::from(clip.channels), 0, "{what}");
            assert!(clip.samples.len() * 2 <= bytes.len(), "{what}");
            Some(clip)
        }
        Err(error) => {
            assert!(
                matches!(
                    error.code,
                    "asset.invalid_data" | "asset.unsupported_format"
                ),
                "{what}: {error:?}"
            );
            assert_eq!(error.file.as_deref(), Some("sounds/jump.wav"), "{what}");
            None
        }
    }
}

fn chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = tag.to_vec();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out.extend(vec![0; data.len() % 2]);
    out
}

fn format() -> Vec<u8> {
    let mut data = vec![1, 0, 2, 0];
    data.extend(44_100_u32.to_le_bytes());
    data.extend(176_400_u32.to_le_bytes());
    data.extend([4, 0, 16, 0]);
    chunk(b"fmt ", &data)
}

fn file(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body = [b"WAVE".to_vec(), chunks.concat()].concat();
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

fn stereo() -> Vec<u8> {
    file(&[
        format(),
        chunk(b"LIST", b"odd"),
        chunk(b"data", &[1, 0, 2, 0, 3, 0, 4, 0]),
    ])
}

#[test]
fn every_unfinished_wav_is_refused() {
    let whole = stereo();
    assert_eq!(
        survives(&whole, "whole").map(|clip| clip.samples),
        Some(vec![1, 2, 3, 4])
    );
    for end in 0..whole.len() {
        assert_eq!(survives(&whole[..end], "a prefix"), None, "{end} bytes");
    }
}

#[test]
fn no_value_of_any_byte_crashes_the_wav_reader() {
    let whole = stereo();
    for at in 0..whole.len() {
        for value in 0..=255 {
            let mut bytes = whole.clone();
            bytes[at] = value;
            survives(&bytes, &format!("byte {at} = {value}"));
        }
    }
}

#[test]
fn chunk_sizes_near_the_32_bit_limit_are_refused() {
    let whole = stereo();
    for at in [4, 16, 40, 52] {
        for size in [u32::MAX, u32::MAX - 1, 0x8000_0000, 0x7FFF_FFFF] {
            let mut bytes = whole.clone();
            bytes[at..at + 4].copy_from_slice(&size.to_le_bytes());
            let what = format!("size at {at} = {size}");
            assert_eq!(survives(&bytes, &what), None, "{what}");
        }
    }
}

#[test]
fn chunks_that_overlap_or_repeat_are_refused() {
    let data = chunk(b"data", &[1, 0, 2, 0, 3, 0, 4, 0]);
    let mut nested = format();
    nested[4..8].copy_from_slice(&(16 + data.len() as u32).to_le_bytes());
    for chunks in [
        vec![nested, data.clone()],
        vec![format(), format(), data.clone()],
        vec![format(), data.clone(), data.clone()],
        vec![data.clone(), format()],
        vec![format()],
        vec![data],
        vec![],
    ] {
        assert_eq!(survives(&file(&chunks), "layout"), None, "{chunks:?}");
    }
}

#[test]
fn a_wav_of_very_many_empty_chunks_is_read() {
    let mut chunks = vec![format()];
    chunks.extend(std::iter::repeat_n(chunk(b"JUNK", &[]), 200_000));
    chunks.push(chunk(b"data", &[5, 0, 6, 0]));
    assert_eq!(
        survives(&file(&chunks), "many chunks").map(|clip| clip.samples),
        Some(vec![5, 6])
    );
}
