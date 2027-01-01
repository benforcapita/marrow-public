use eng_assets::{AssetError, Folder, Pack, ProjectPath, Revision, Snapshot, Source, load, sha256};
use serde_json::{Value, json};

type Checked<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn assemble(index: &str, payload: &[u8]) -> Vec<u8> {
    let mut bytes = b"MARROWPK\x01\0\0\0".to_vec();
    bytes.extend((index.len() as u64).to_le_bytes());
    bytes.extend(index.as_bytes());
    bytes.extend(payload);
    bytes
}

fn packed(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut offset = 0;
    let entries: Vec<_> = files
        .iter()
        .map(|(path, data)| {
            let entry = format!(
                "{{\"path\":{},\"offset\":{offset},\"length\":{},\"sha256\":\"{}\"}}",
                json!(path),
                data.len(),
                sha256::hex_digest(data)
            );
            offset += data.len();
            entry
        })
        .collect();
    let payload: Vec<_> = files.iter().flat_map(|(_, data)| data.to_vec()).collect();
    assemble(&format!("{{\"files\":[{}]}}", entries.join(",")), &payload)
}

fn open(source: &dyn Source) -> Result<Revision, AssetError> {
    let mut snapshot = Snapshot::new(source)?;
    snapshot.read(&ProjectPath::parse("game.toml")?)?;
    let items = load(&mut snapshot)?;
    snapshot.seal(items)
}

fn project() -> Vec<u8> {
    packed(&[
        ("assets.json", br#"{"schema_version":1}"#),
        ("game.toml", b"[bricks]\n"),
    ])
}

fn survives(bytes: Vec<u8>, what: &str) -> bool {
    match Pack::open(bytes).and_then(|pack| open(&pack)) {
        Ok(_) => true,
        Err(error) => {
            assert!(error.code.starts_with("asset."), "{what}: {error:?}");
            assert!(!error.hint.is_empty(), "{what}");
            false
        }
    }
}

fn code(bytes: Vec<u8>) -> Option<&'static str> {
    Pack::open(bytes).err().map(|error| error.code)
}

#[test]
fn every_unfinished_pack_is_refused() -> Checked {
    let whole = project();
    assert!(survives(whole.clone(), "whole"));
    for end in 0..whole.len() {
        assert_eq!(
            code(whole[..end].to_vec()),
            Some("asset.invalid_pack"),
            "{end} bytes"
        );
    }
    Ok(())
}

#[test]
fn no_value_of_any_byte_of_a_pack_loads_as_the_same_project() {
    let whole = project();
    for at in 0..whole.len() {
        for value in 0..=255 {
            if value != whole[at] {
                let mut bytes = whole.clone();
                bytes[at] = value;
                let what = format!("byte {at} = {value}");
                assert!(!survives(bytes, &what), "{what} loaded");
            }
        }
    }
}

#[test]
fn hostile_index_fields_are_refused() {
    let digest = sha256::hex_digest(b"");
    let good = json!({"path":"game.toml","offset":0,"length":0,"sha256":digest});
    for (field, values) in [
        (
            "offset",
            vec![
                "1",
                "-1",
                "0.0",
                "18446744073709551615",
                "18446744073709551616",
                "null",
                "\"0\"",
            ],
        ),
        (
            "length",
            vec![
                "1",
                "-1",
                "268435457",
                "1073741825",
                "9223372036854775807",
                "18446744073709551615",
                "1e3",
                "null",
            ],
        ),
        ("sha256", vec!["\"\"", "null", "7", "\"zz\"", "[]"]),
        ("path", vec!["null", "7", "[]", "{}"]),
    ] {
        for value in values {
            let mut entry = String::from("{");
            for (index, name) in ["path", "offset", "length", "sha256"].iter().enumerate() {
                let text = if *name == field {
                    value.to_owned()
                } else {
                    good[*name].to_string()
                };
                entry.push_str(if index == 0 { "" } else { "," });
                entry.push_str(&format!("\"{name}\":{text}"));
            }
            let index = format!("{{\"files\":[{entry}}}]}}");
            assert_eq!(
                code(assemble(&index, b"")),
                Some("asset.invalid_pack"),
                "{field} = {value}"
            );
        }
    }
    let upper = digest.to_uppercase();
    let index = json!({"files":[]}).to_string().replace(
        "[]",
        &format!("[{{\"path\":\"a\",\"offset\":0,\"length\":0,\"sha256\":\"{upper}\"}}]"),
    );
    assert_eq!(code(assemble(&index, b"")), Some("asset.invalid_pack"));
}

#[test]
fn a_packed_path_cannot_name_a_place_outside_the_project() {
    for path in [
        "",
        "/",
        "/etc/passwd",
        "..",
        "../game.toml",
        "a/../../b",
        "a/..",
        "./a",
        "a/./b",
        "a//b",
        "a/",
        "C:/a",
        "c:a",
        "file:a",
        "a\\b",
        "..\\a",
        "a%2fb",
        "a\0b",
        "\\\\host\\share",
    ] {
        assert_eq!(
            code(packed(&[(path, b"")])),
            Some("asset.invalid_pack"),
            "{path:?}"
        );
    }
}

#[test]
fn a_path_that_hides_behind_an_escape_is_refused() {
    let digest = sha256::hex_digest(b"");
    for path in ["\\u0067ame.toml", "..\\/game.toml", "\\ud800"] {
        let index = format!(
            "{{\"files\":[{{\"path\":\"{path}\",\"offset\":0,\"length\":0,\"sha256\":\"{digest}\"}}]}}"
        );
        assert_eq!(
            code(assemble(&index, b"")),
            Some("asset.invalid_pack"),
            "{path}"
        );
    }
}

#[test]
fn two_entries_cannot_share_their_bytes_or_their_name() {
    let digest = sha256::hex_digest(b"same");
    let entry = |path: &str, offset: usize| {
        format!("{{\"path\":\"{path}\",\"offset\":{offset},\"length\":4,\"sha256\":\"{digest}\"}}")
    };
    for (entries, payload) in [
        ([entry("a", 0), entry("b", 0)], b"same".as_slice()),
        ([entry("a", 0), entry("b", 2)], b"samesame"),
        ([entry("a", 0), entry("a", 4)], b"samesame"),
        ([entry("A", 0), entry("a", 4)], b"samesame"),
        ([entry("b", 0), entry("a", 4)], b"samesame"),
        ([entry("a", 4), entry("b", 0)], b"samesame"),
    ] {
        let index = format!("{{\"files\":[{}]}}", entries.join(","));
        assert_eq!(
            code(assemble(&index, payload)),
            Some("asset.invalid_pack"),
            "{index}"
        );
    }
}

#[test]
fn a_pack_of_very_many_files_opens_and_loads() -> Checked {
    let count = 50_000;
    let names: Vec<_> = (0..count)
        .map(|index| format!("s/{index:06}.wav"))
        .collect();
    let wav: &[u8] = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\x05\0";
    let clips: serde_json::Map<String, Value> = names
        .iter()
        .enumerate()
        .map(|(index, name)| (format!("c{index}"), json!(name)))
        .collect();
    let manifest = json!({"schema_version":1,"clips":clips}).to_string();
    let mut files: Vec<(&str, &[u8])> = vec![
        ("assets.json", manifest.as_bytes()),
        ("game.toml", b"[bricks]\n"),
    ];
    files.extend(names.iter().map(|name| (name.as_str(), wav)));
    let bytes = packed(&files);
    let revision = open(&Pack::open(bytes.clone())?)?;
    assert_eq!(revision.files().len(), count + 2);
    assert!(revision.items().clip("c49999").is_some());
    assert_eq!(revision.pack(), bytes);
    Ok(())
}

#[test]
fn names_that_differ_only_by_normalisation_keep_their_bytes_in_a_pack() -> Checked {
    let (composed, split) = ("art/\u{e9}.png", "art/e\u{301}.png");
    let root = std::env::temp_dir().join(format!("marrow-break-nfc-{}", std::process::id()));
    std::fs::create_dir_all(root.join("art"))?;
    for (name, shade) in [(composed, 1), (split, 2)] {
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header()?.write_image_data(&[shade; 4])?;
        std::fs::write(root.join(name), png)?;
    }
    std::fs::write(root.join("game.toml"), "[bricks]\n")?;
    std::fs::write(
        root.join("assets.json"),
        json!({"schema_version":1,"images":{"one":composed,"two":split}}).to_string(),
    )?;
    let loose = open(&Folder::new(&root)?);
    std::fs::remove_dir_all(&root)?;
    let loose = loose?;
    let packed = open(&Pack::open(loose.pack())?)?;
    for revision in [&loose, &packed] {
        let shade = |id| revision.items().image(id).map(|image| image.rgba[0]);
        assert_eq!((shade("one"), shade("two")), (Some(1), Some(2)));
    }
    assert_eq!(loose.digest(), packed.digest());
    Ok(())
}
