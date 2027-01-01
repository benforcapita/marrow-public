use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use eng_assets::{
    AssetError, Clip, Folder, Image, Library, Manifest, ProjectPath, Snapshot, Source, Stamp, load,
};
use eng_control::capture::Picture;
use eng_control::png;

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-review-pr1-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root)?;
        Ok(Self(root))
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> Test {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
        Ok(())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    png::encode(&Picture {
        width,
        height,
        rgba: rgba.to_vec(),
    })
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
    let size = (bytes.len() as u32) - 8;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
    bytes
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    let mut crc_src = Vec::from(*kind);
    crc_src.extend(data);
    out.extend(crc32(&crc_src).to_be_bytes());
    out
}

fn png_header_only(width: u32, height: u32, depth: u8, color: u8) -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([depth, color, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(png_chunk(b"IHDR", &ihdr));
    png
}

fn refused_png(bytes: &[u8], code: &str) -> Test {
    let error = Image::from_png(&ProjectPath::parse("art/hero.png")?, bytes)
        .err()
        .ok_or("accepted a bad PNG")?;
    assert_eq!(error.code, code);
    assert_eq!(error.file.as_deref(), Some("art/hero.png"));
    assert!(!error.hint.is_empty());
    Ok(())
}

fn refused_wav(bytes: &[u8], code: &str) -> Test {
    let error = Clip::from_wav(&ProjectPath::parse("sounds/jump.wav")?, bytes)
        .err()
        .ok_or("accepted a bad WAV")?;
    assert_eq!(error.code, code);
    assert_eq!(error.file.as_deref(), Some("sounds/jump.wav"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn pr1_plain_manifest_is_read() -> Test {
    let project = Project::new("plain")?;
    project.write(
        "assets.json",
        r#"{"schema_version":1,"images":{"hero":"art/hero.png"}}"#,
    )?;
    let folder = Folder::new(&project.0)?;
    let manifest = Manifest::read(&folder)?;
    assert_eq!(
        manifest.images.get("hero").map(ProjectPath::as_str),
        Some("art/hero.png")
    );
    Ok(())
}

#[test]
fn pr1_path_that_leaves_the_project_is_refused() {
    for path in [
        "../x.png",
        "/x.png",
        r"a\b.png",
        "c:x.png",
        "a/./b.png",
        "a%2fb.png",
        "",
        "a//x.png",
        "a/",
    ] {
        assert_eq!(
            ProjectPath::parse(path).map_err(|error| error.code),
            Err("asset.invalid_path"),
            "{path:?}"
        );
    }
    assert_eq!(
        ProjectPath::parse("art/hero.png").map(|path| path.as_str().to_owned()),
        Ok("art/hero.png".into())
    );
}

#[cfg(unix)]
#[test]
fn pr1_link_that_leaves_the_project_is_refused() -> Test {
    use std::os::unix::fs::symlink;

    let project = Project::new("escape")?;
    let root = project.0.join("game");
    let outside = project.0.join("outside");
    fs::create_dir_all(root.join("art"))?;
    fs::create_dir(&outside)?;
    fs::write(outside.join("secret.png"), b"outside")?;
    symlink("../../outside/secret.png", root.join("art/hero.png"))?;
    let folder = Folder::new(&root)?;
    let path = ProjectPath::parse("art/hero.png")?;
    assert_eq!(
        folder.read(&path).map_err(|error| error.code),
        Err("asset.invalid_path")
    );
    Ok(())
}

#[test]
fn pr1_path_in_another_case_is_missing() -> Test {
    let project = Project::new("case")?;
    project.write("art/hero.png", rgba_png(1, 1, &[1, 2, 3, 255]))?;
    let folder = Folder::new(&project.0)?;
    let error = folder
        .read(&ProjectPath::parse("art/Hero.png")?)
        .err()
        .ok_or("read a path in another case")?;
    assert_eq!(error.code, "asset.missing_file");
    assert!(error.hint.contains("hero.png"));
    folder.read(&ProjectPath::parse("art/hero.png")?)?;
    Ok(())
}

#[test]
fn pr1_repeated_key_and_unknown_field_are_refused() {
    for text in [
        r#"{"schema_version":1,"images":{"hero":"a.png","hero":"b.png"}}"#,
        r#"{"schema_version":1,"pictures":{}}"#,
        r#"{"schema_version":2}"#,
        r#"{"schema_version":1,"images":{"Hero":"a.png"}}"#,
        r#"{"schema_version":1,"images":{"hero#run":"a.png"}}"#,
    ] {
        assert_eq!(
            Manifest::parse(text.as_bytes()).map_err(|error| error.code),
            Err("asset.invalid_manifest"),
            "{text}"
        );
    }
}

#[test]
fn pr1_manifest_error_names_its_file_and_line() -> Test {
    let error = Manifest::parse(b"{\n\"schema_version\": 1,\n\"pictures\": {}\n}")
        .err()
        .ok_or("accepted an unknown field")?;
    assert_eq!(error.code, "asset.invalid_manifest");
    assert_eq!(error.file.as_deref(), Some("assets.json"));
    assert_eq!(error.line, Some(3));
    assert!(!error.hint.is_empty());
    Ok(())
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01, 0x01];
    let len = data.len() as u16;
    out.extend(len.to_le_bytes());
    out.extend((!len).to_le_bytes());
    out.extend(data);
    out.extend(adler32(data).to_be_bytes());
    out
}

fn png_image(
    width: u32,
    height: u32,
    color: u8,
    extra: &[(&[u8; 4], &[u8])],
    raw: &[u8],
) -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, color, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(png_chunk(b"IHDR", &ihdr));
    for (kind, data) in extra {
        png.extend(png_chunk(kind, data));
    }
    png.extend(png_chunk(b"IDAT", &zlib_store(raw)));
    png.extend(png_chunk(b"IEND", &[]));
    png
}

#[test]
fn pr1_gray_rgb_and_palette_pngs_become_rgba() -> Test {
    let gray = Image::from_png(
        &ProjectPath::parse("art/hero.png")?,
        &png_image(1, 2, 0, &[], &[0, 11, 0, 25]),
    )?;
    assert_eq!(gray.rgba, [11, 11, 11, 255, 25, 25, 25, 255]);
    let rgb = Image::from_png(
        &ProjectPath::parse("art/hero.png")?,
        &png_image(1, 1, 2, &[], &[0, 1, 2, 3]),
    )?;
    assert_eq!(rgb.rgba, [1, 2, 3, 255]);
    let palette = Image::from_png(
        &ProjectPath::parse("art/hero.png")?,
        &png_image(
            2,
            1,
            3,
            &[(b"PLTE", &[255, 0, 0, 0, 0, 0]), (b"tRNS", &[255, 0])],
            &[0, 0, 1],
        ),
    )?;
    assert_eq!(palette.rgba, [255, 0, 0, 255, 0, 0, 0, 0]);
    Ok(())
}

#[test]
fn pr1_rgba_png_from_file_equals_code() -> Test {
    let pixels = [9, 8, 7, 255, 1, 2, 3, 255];
    let bytes = rgba_png(2, 1, &pixels);
    let image = Image::from_png(&ProjectPath::parse("art/hero.png")?, &bytes)?;
    let mut library = Library::new();
    library.image(
        "hero",
        Image {
            width: 2,
            height: 1,
            rgba: pixels.to_vec(),
        },
    );
    let items = library.finish()?;
    assert_eq!(items.image("hero"), Some(&image));
    Ok(())
}

#[test]
fn pr1_png_claiming_100000_pixels_is_refused_before_decoding() -> Test {
    refused_png(&png_header_only(100_000, 1, 8, 2), "asset.invalid_data")?;
    refused_png(&png_header_only(1, 100_000, 8, 2), "asset.invalid_data")?;
    refused_png(&png_header_only(4097, 1, 8, 2), "asset.invalid_data")?;
    Ok(())
}

#[test]
fn pr1_16_bit_png_is_refused() -> Test {
    refused_png(&png_header_only(1, 1, 16, 0), "asset.unsupported_format")
}

#[test]
fn pr1_truncated_and_zero_length_png_are_refused() -> Test {
    let bytes = rgba_png(1, 1, &[1, 2, 3, 255]);
    refused_png(&[], "asset.invalid_data")?;
    refused_png(&bytes[..bytes.len() / 2], "asset.invalid_data")?;
    Ok(())
}

#[test]
fn pr1_stereo_wav_equals_samples() -> Test {
    let bytes = wav(48_000, 2, 16, &[1, 0, 255, 255, 2, 0, 254, 255]);
    let clip = Clip::from_wav(&ProjectPath::parse("sounds/jump.wav")?, &bytes)?;
    let mut library = Library::new();
    library.clip(
        "jump",
        Clip {
            rate: 48_000,
            channels: 2,
            samples: vec![1, -1, 2, -2],
        },
    );
    let items = library.finish()?;
    assert_eq!(items.clip("jump"), Some(&clip));
    assert_eq!(clip.samples, [1, -1, 2, -2]);
    Ok(())
}

#[test]
fn pr1_8_bit_and_truncated_wav_are_refused() -> Test {
    refused_wav(&wav(8_000, 1, 8, &[128, 129]), "asset.unsupported_format")?;
    refused_wav(&[], "asset.invalid_data")?;
    let good = wav(8_000, 1, 16, &[0, 0]);
    refused_wav(&good[..good.len() / 2], "asset.invalid_data")?;
    let mut long = wav(8_000, 1, 16, &[0, 0]);
    long[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    refused_wav(&long, "asset.invalid_data")?;
    Ok(())
}

#[test]
fn pr1_clip_named_twice_is_refused() -> Test {
    let mut library = Library::new();
    let clip = Clip {
        rate: 8_000,
        channels: 1,
        samples: vec![0],
    };
    library.clip("jump", clip.clone()).clip("jump", clip);
    assert_eq!(
        library.finish().map_err(|error| error.code),
        Err("asset.duplicate_id")
    );
    Ok(())
}

#[test]
fn pr1_wav_rate_bounds_are_accepted_and_refused() -> Test {
    for rate in [8_000, 48_000] {
        let clip = Clip::from_wav(
            &ProjectPath::parse("sounds/jump.wav")?,
            &wav(rate, 1, 16, &[0, 0]),
        )?;
        assert_eq!(clip.rate, rate);
    }
    refused_wav(&wav(7_999, 1, 16, &[0, 0]), "asset.unsupported_format")?;
    refused_wav(&wav(48_001, 1, 16, &[0, 0]), "asset.unsupported_format")?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn pr1_non_ascii_case_collision_is_refused() -> Test {
    let project = Project::new("unicode")?;
    project.write("art/straße.png", rgba_png(1, 1, &[1, 1, 1, 255]))?;
    project.write("art/STRASSE.png", rgba_png(1, 1, &[2, 2, 2, 255]))?;
    project.write(
        "assets.json",
        r#"{"schema_version":1,"images":{"one":"art/straße.png","two":"art/STRASSE.png"}}"#,
    )?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let error = load(&mut snapshot)
        .err()
        .ok_or("accepted two paths that differ only in case")?;
    assert_eq!(error.code, "asset.duplicate_path");
    Ok(())
}

#[test]
fn pr1_empty_project_has_no_content() -> Test {
    let project = Project::new("empty")?;
    fs::create_dir(project.0.join("scenes"))?;
    fs::create_dir(project.0.join("prefabs"))?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let items = load(&mut snapshot)?;
    assert!(items.image("hero").is_none());
    snapshot.seal(items)?;
    Ok(())
}

struct SizedFiles {
    files: BTreeMap<String, u64>,
}

impl Source for SizedFiles {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        self.files
            .get(path.as_str())
            .map(|length| vec![0; *length as usize])
            .ok_or_else(|| AssetError {
                code: "asset.missing_file",
                message: "missing".into(),
                hint: "add".into(),
                file: Some(path.as_str().into()),
                line: None,
            })
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        Ok(self.files.get(path.as_str()).map(|length| Stamp {
            length: *length,
            modified: UNIX_EPOCH,
        }))
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        let prefix = format!("{}/", directory.as_str());
        self.files
            .keys()
            .filter(|name| name.starts_with(&prefix))
            .map(|name| ProjectPath::parse(name))
            .collect()
    }
}

#[test]
fn pr1_file_over_256_mib_is_refused_on_the_stamp() -> Test {
    let source = SizedFiles {
        files: BTreeMap::from([("huge.bin".into(), (256 << 20) + 1)]),
    };
    let mut snapshot = Snapshot::new(&source)?;
    let error = snapshot
        .read(&ProjectPath::parse("huge.bin")?)
        .err()
        .ok_or("read a file over 256 MiB")?;
    assert_eq!(error.code, "asset.invalid_data");
    Ok(())
}

#[test]
fn pr1_revision_over_1_gib_is_refused_on_the_sum() -> Test {
    let chunk = 256 << 20;
    let mut files = BTreeMap::new();
    for index in 0..4 {
        files.insert(format!("part{index}.bin"), chunk);
    }
    files.insert("part4.bin".into(), 1);
    let source = SizedFiles { files };
    let mut snapshot = Snapshot::new(&source)?;
    for index in 0..4 {
        snapshot.read(&ProjectPath::parse(&format!("part{index}.bin"))?)?;
    }
    let error = snapshot
        .read(&ProjectPath::parse("part4.bin")?)
        .err()
        .ok_or("accepted a revision over 1 GiB")?;
    assert_eq!(error.code, "asset.invalid_data");
    Ok(())
}

#[test]
fn pr1_items_are_named_by_id_not_path() -> Test {
    let project = Project::new("ids")?;
    project.write("art/hero.png", rgba_png(1, 1, &[4, 5, 6, 255]))?;
    project.write(
        "assets.json",
        r#"{"schema_version":1,"images":{"hero":"art/hero.png"}}"#,
    )?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let items = load(&mut snapshot)?;
    assert_eq!(
        items.image("hero").map(|image| image.rgba.clone()),
        Some(vec![4, 5, 6, 255])
    );
    assert!(items.image("art/hero.png").is_none());
    Ok(())
}
