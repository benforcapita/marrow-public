use eng_assets::{AssetError, Image, ProjectPath};

type Checked<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn decode(bytes: &[u8]) -> Result<Image, AssetError> {
    Image::from_png(&ProjectPath::parse("art/hero.png")?, bytes)
}

fn survives(bytes: &[u8], what: &str) -> Option<Image> {
    match decode(bytes) {
        Ok(image) => {
            assert_eq!(
                image.rgba.len() as u64,
                u64::from(image.width) * u64::from(image.height) * 4,
                "{what}"
            );
            Some(image)
        }
        Err(error) => {
            assert!(
                matches!(
                    error.code,
                    "asset.invalid_data" | "asset.unsupported_format"
                ),
                "{what}: {error:?}"
            );
            assert_eq!(error.file.as_deref(), Some("art/hero.png"), "{what}");
            assert!(!error.hint.is_empty(), "{what}");
            None
        }
    }
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

fn chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut body = tag.to_vec();
    body.extend(data);
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend(&body);
    out.extend(crc(&body).to_be_bytes());
    out
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let (a, b) = data.iter().fold((1_u32, 0_u32), |(a, b), byte| {
        let a = (a + u32::from(*byte)) % 65_521;
        (a, (b + a) % 65_521)
    });
    let mut out = vec![0x78, 0x01];
    let mut blocks = data.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        let length = block.len() as u16;
        out.push(u8::from(blocks.peek().is_none()));
        out.extend(length.to_le_bytes());
        out.extend((!length).to_le_bytes());
        out.extend(block);
    }
    out.extend(((b << 16) | a).to_be_bytes());
    out
}

fn header(width: u32, height: u32, color: u8, interlace: u8) -> Vec<u8> {
    let mut data = [width.to_be_bytes(), height.to_be_bytes()].concat();
    data.extend([8, color, 0, 0, interlace]);
    chunk(b"IHDR", &data)
}

fn file(chunks: &[Vec<u8>]) -> Vec<u8> {
    [SIGNATURE.to_vec(), chunks.concat()].concat()
}

fn rows(width: usize, height: usize, channels: usize) -> Vec<u8> {
    (0..height)
        .flat_map(|y| {
            std::iter::once(0).chain((0..width * channels).map(move |x| (y * 31 + x * 7) as u8))
        })
        .collect()
}

fn rgb(width: u32, height: u32) -> Vec<u8> {
    file(&[
        header(width, height, 2, 0),
        chunk(b"IDAT", &zlib(&rows(width as usize, height as usize, 3))),
        chunk(b"IEND", &[]),
    ])
}

fn palette() -> Vec<u8> {
    file(&[
        header(3, 1, 3, 0),
        chunk(b"PLTE", &[1, 2, 3, 4, 5, 6, 7, 8, 9]),
        chunk(b"tRNS", &[0, 128]),
        chunk(b"tEXt", b"Title\0hero"),
        chunk(b"IDAT", &zlib(&[0, 0, 1, 2])),
        chunk(b"IEND", &[]),
    ])
}

#[test]
fn the_handmade_files_are_valid_before_they_are_damaged() -> Checked {
    assert_eq!(
        decode(&palette())?.rgba,
        [1, 2, 3, 0, 4, 5, 6, 128, 7, 8, 9, 255]
    );
    assert_eq!(decode(&rgb(5, 4))?.rgba.len(), 80);
    Ok(())
}

#[test]
fn every_unfinished_png_is_refused() {
    for whole in [palette(), rgb(5, 4)] {
        for end in 0..whole.len() {
            assert_eq!(
                survives(&whole[..end], &format!("{end} bytes")),
                None,
                "{end} of {} bytes decoded",
                whole.len()
            );
        }
    }
}

#[test]
fn every_single_damaged_byte_in_a_png_is_noticed() {
    for whole in [palette(), rgb(5, 4)] {
        for at in 0..whole.len() {
            for flip in [0x01, 0x20, 0x80, 0xFF] {
                let mut bytes = whole.clone();
                bytes[at] ^= flip;
                let what = format!("byte {at} xor {flip:#x}");
                assert_eq!(survives(&bytes, &what), None, "{what} decoded");
            }
        }
    }
}

#[test]
fn a_png_with_forged_checksums_never_crashes_the_decoder() {
    let parts: [(&[u8; 4], Vec<u8>); 5] = [
        (
            b"IHDR",
            [
                3_u32.to_be_bytes().as_slice(),
                &1_u32.to_be_bytes(),
                &[8, 3, 0, 0, 0],
            ]
            .concat(),
        ),
        (b"PLTE", vec![1, 2, 3, 4, 5, 6, 7, 8, 9]),
        (b"tRNS", vec![0, 128]),
        (b"IDAT", zlib(&[0, 0, 1, 2])),
        (b"IEND", vec![]),
    ];
    for target in 0..parts.len() {
        for at in 0..parts[target].1.len() {
            for value in 0..=255 {
                let chunks: Vec<_> = parts
                    .iter()
                    .enumerate()
                    .map(|(index, (tag, data))| {
                        let mut data = data.clone();
                        if index == target {
                            data[at] = value;
                        }
                        chunk(tag, &data)
                    })
                    .collect();
                survives(
                    &file(&chunks),
                    &format!("chunk {target} byte {at} = {value}"),
                );
            }
        }
    }
}

#[test]
fn a_chunk_that_claims_more_than_the_file_holds_is_refused() {
    for tag in [
        b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"tEXt", b"iCCP", b"eXIf", b"fdAT", b"IEND",
    ] {
        for length in [0x7FFF_FFFF_u32, 0x8000_0000, u32::MAX, 1 << 28] {
            let mut bytes = SIGNATURE.to_vec();
            if tag != b"IHDR" {
                bytes.extend(header(3, 1, 3, 0));
            }
            bytes.extend(length.to_be_bytes());
            bytes.extend(tag);
            bytes.extend([7; 64]);
            assert_eq!(survives(&bytes, &format!("{tag:?} {length}")), None);
        }
    }
}

#[test]
fn a_png_with_too_few_rows_or_no_size_is_refused() {
    for (width, height, data) in [
        (5, 4, rows(5, 3, 3)),
        (5, 4, vec![]),
        (4096, 4096, rows(1, 1, 3)),
        (0, 4, rows(0, 4, 3)),
        (5, 0, vec![]),
        (0, 0, vec![]),
    ] {
        let bytes = file(&[
            header(width, height, 2, 0),
            chunk(b"IDAT", &zlib(&data)),
            chunk(b"IEND", &[]),
        ]);
        let what = format!("{width}x{height} with {} bytes", data.len());
        assert_eq!(survives(&bytes, &what), None, "{what}");
    }
}

#[test]
fn repeated_and_misplaced_chunks_never_crash_the_decoder() {
    let head = header(3, 1, 3, 0);
    let colors = chunk(b"PLTE", &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    let clear = chunk(b"tRNS", &[0, 128]);
    let data = chunk(b"IDAT", &zlib(&[0, 0, 1, 2]));
    let end = chunk(b"IEND", &[]);
    let parts = [head, colors, clear, data, end];
    let count = parts.len();
    for order in 0..count.pow(5) {
        let chosen: Vec<_> = (0..5)
            .map(|place| parts[order / count.pow(place) % count].clone())
            .collect();
        survives(&file(&chosen), &format!("order {order}"));
    }
}

#[test]
fn an_interlaced_png_gives_the_pixels_of_a_plain_one() -> Checked {
    let (width, height) = (9_usize, 7_usize);
    let plain = rows(width, height, 3);
    let pixel = |x: usize, y: usize| {
        let at = y * (width * 3 + 1) + 1 + x * 3;
        plain[at..at + 3].to_vec()
    };
    let mut passes = Vec::new();
    for (x0, y0, dx, dy) in [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ] {
        for y in (y0..height).step_by(dy) {
            let row: Vec<_> = (x0..width).step_by(dx).flat_map(|x| pixel(x, y)).collect();
            if !row.is_empty() {
                passes.push(0);
                passes.extend(row);
            }
        }
    }
    let interlaced = file(&[
        header(width as u32, height as u32, 2, 1),
        chunk(b"IDAT", &zlib(&passes)),
        chunk(b"IEND", &[]),
    ]);
    assert_eq!(
        decode(&interlaced)?,
        decode(&rgb(width as u32, height as u32))?
    );
    Ok(())
}

#[test]
fn an_animated_png_shows_its_still_image() -> Checked {
    let (width, height) = (5_u32, 4_u32);
    let frame = |order: u32, width: u32, height: u32| {
        let mut data = [
            order.to_be_bytes(),
            width.to_be_bytes(),
            height.to_be_bytes(),
            [0; 4],
            [0; 4],
        ]
        .concat();
        data.extend([0, 1, 0, 1, 0, 0]);
        chunk(b"fcTL", &data)
    };
    let later = [2_u32.to_be_bytes().to_vec(), zlib(&rows(1, 1, 3))].concat();
    let still = chunk(b"IDAT", &zlib(&rows(width as usize, height as usize, 3)));
    let animation = chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]);
    let animated = file(&[
        header(width, height, 2, 0),
        animation.clone(),
        frame(0, width, height),
        still.clone(),
        frame(1, 1, 1),
        chunk(b"fdAT", &later),
        chunk(b"IEND", &[]),
    ]);
    assert_eq!(decode(&animated)?, decode(&rgb(width, height))?);
    let small_first = file(&[
        header(width, height, 2, 0),
        animation,
        frame(0, 1, 1),
        still,
        chunk(b"IEND", &[]),
    ]);
    assert_eq!(survives(&small_first, "a first frame of 1x1"), None);
    Ok(())
}

#[test]
fn a_gray_png_honours_its_transparent_shade() -> Checked {
    let bytes = file(&[
        header(3, 1, 0, 0),
        chunk(b"tRNS", &[0, 9]),
        chunk(b"IDAT", &zlib(&[0, 8, 9, 10])),
        chunk(b"IEND", &[]),
    ]);
    assert_eq!(
        decode(&bytes)?.rgba,
        [8, 8, 8, 255, 9, 9, 9, 0, 10, 10, 10, 255]
    );
    Ok(())
}

#[test]
fn the_largest_allowed_png_decodes() -> Checked {
    let side = 4096_u32;
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, side, side);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fastest);
    encoder
        .write_header()?
        .write_image_data(&vec![77; side as usize * side as usize * 4])?;
    let image = decode(&bytes)?;
    assert_eq!((image.width, image.height), (side, side));
    assert!(image.rgba.iter().all(|value| *value == 77));
    Ok(())
}
