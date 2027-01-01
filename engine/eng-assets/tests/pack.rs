use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use eng_assets::{
    AssetError, Folder, Items, Pack, ProjectPath, Revision, Snapshot, Source, Stamp, load, sha256,
};

type Checked<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn revision(source: &dyn Source) -> Result<Revision, AssetError> {
    let mut snapshot = Snapshot::new(source)?;
    let items = load(&mut snapshot)?;
    snapshot.seal(items)
}

fn from_folder(label: &str, seconds: u64) -> Checked<Revision> {
    let root = std::env::temp_dir().join(format!("marrow-pack-{label}-{}", std::process::id()));
    fs::create_dir(&root)?;
    let manifest = root.join("assets.json");
    fs::write(
        &manifest,
        br#"{"schema_version":1,"clips":{"jump":"jump.wav"}}"#,
    )?;
    fs::File::open(&manifest)?.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))?;
    fs::write(root.join("jump.wav"), b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\x05\0")?;
    let result = revision(&Folder::new(&root)?);
    fs::remove_dir_all(root)?;
    Ok(result?)
}

#[test]
fn a_pack_gives_what_the_folder_gave() -> Checked {
    let loose = from_folder("round-trip", 10)?;
    let bytes = loose.pack();
    let digest = sha256::hex_digest(&bytes);
    let pack = Pack::open(bytes);
    assert_eq!(pack.as_ref().map(|_| ()).map_err(|e| e.code), Ok(()));
    let packed = revision(&pack?)?;
    assert_eq!(loose.digest(), digest);
    assert_eq!(packed.digest(), loose.digest());
    assert_eq!(packed.items(), loose.items());
    assert_eq!(packed.files(), loose.files());
    Ok(())
}

#[test]
fn two_folders_give_the_same_bytes() -> Checked {
    let first = from_folder("first", 10)?;
    let second = from_folder("second", 90)?;
    let manifest = ProjectPath::parse("assets.json")?;
    assert_ne!(first.asked()[&manifest], second.asked()[&manifest]);
    assert!(first.pack().starts_with(b"MARROWPK"));
    assert_eq!(first.pack(), second.pack());
    Ok(())
}

fn with_index(index: &str, payload: &[u8]) -> Vec<u8> {
    let mut bytes = b"MARROWPK".to_vec();
    bytes.extend(1_u32.to_le_bytes());
    bytes.extend((index.len() as u64).to_le_bytes());
    bytes.extend(index.as_bytes());
    bytes.extend(payload);
    bytes
}

fn entry(path: &str, offset: u64, data: &[u8]) -> String {
    format!(
        r#"{{"path":"{path}","offset":{offset},"length":{},"sha256":"{}"}}"#,
        data.len(),
        sha256::hex_digest(data)
    )
}

fn fixture(entries: &[String], payload: &[u8]) -> Vec<u8> {
    with_index(&format!(r#"{{"files":[{}]}}"#, entries.join(",")), payload)
}

fn refused(bytes: Vec<u8>) -> Checked<AssetError> {
    let error = Pack::open(bytes).err().ok_or("accepted an invalid pack")?;
    assert_eq!(error.code, "asset.invalid_pack");
    assert!(!error.message.is_empty());
    assert!(!error.hint.is_empty());
    Ok(error)
}

#[test]
fn the_pack_limit_includes_the_full_index_and_revision() {
    let prefix = with_index("", &[]).len() as u64;
    assert_eq!(Pack::MAX_BYTES, prefix + (16 << 20) + (1 << 30));
}

#[test]
fn a_pack_matches_the_version_one_layout() -> Checked {
    let bytes = with_index(
        concat!(
            r#"{"files":[{"path":"a","offset":0,"length":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"},"#,
            r#"{"path":"z","offset":3,"length":2,"sha256":"769a4e6d0003189c7e96c5d9b7e810a0d11c3a12832527ec94b0f86d277f51ca"}]}"#
        ),
        b"abcxy",
    );
    let source = Pack::open(bytes.clone())?;
    let mut snapshot = Snapshot::new(&source)?;
    for name in ["z", "a", "z"] {
        snapshot.read(&ProjectPath::parse(name)?)?;
    }
    let revision = snapshot.seal(Items::default())?;
    assert_eq!(revision.pack(), bytes);
    assert_eq!(revision.digest(), sha256::hex_digest(&bytes));
    Ok(())
}

#[test]
fn an_empty_project_has_an_empty_index() -> Checked {
    let bytes = with_index(r#"{"files":[]}"#, &[]);
    let empty = revision(&Pack::open(bytes.clone())?)?;
    assert_eq!(empty.pack(), bytes);
    assert_eq!(empty.items(), &Items::default());
    Ok(())
}

#[test]
fn a_pack_with_another_version_is_refused() -> Checked {
    let mut bytes = fixture(&[], &[]);
    bytes[8..12].copy_from_slice(&2_u32.to_le_bytes());
    refused(bytes)?;
    let mut malformed = with_index("!", &[]);
    malformed[11] = 1;
    assert_eq!(refused(malformed)?.line, None);
    Ok(())
}

#[test]
fn wrong_magic_and_incomplete_headers_are_refused() -> Checked {
    let mut bytes = fixture(&[], &[]);
    for end in 0..20 {
        refused(bytes[..end].to_vec())?;
    }
    bytes[0] = b'X';
    refused(bytes)?;
    Ok(())
}

#[test]
fn an_index_longer_than_the_file_is_refused() -> Checked {
    for length in [13, u64::MAX] {
        let mut bytes = fixture(&[], &[]);
        bytes[12..20].copy_from_slice(&length.to_le_bytes());
        refused(bytes)?;
    }
    Ok(())
}

#[test]
fn only_an_index_within_16_mib_reaches_the_json_reader() -> Checked {
    let mut index = "!".repeat(16 << 20);
    assert_eq!(refused(with_index(&index, &[]))?.line, Some(1));
    index.push('!');
    assert_eq!(refused(with_index(&index, &[]))?.line, None);
    Ok(())
}

#[test]
fn the_index_must_be_compact_and_have_only_the_declared_fields() -> Checked {
    for index in [
        r#"{"files":[] }"#,
        r#"{"files":[],"files":[]}"#,
        r#"{"files":[],"extra":0}"#,
        r#"[[]]"#,
        r#"{"files":null}"#,
    ] {
        refused(with_index(index, &[]))?;
    }
    let valid = entry("a", 0, b"a");
    for field in [r#""path":"a","#, r#""extra":0,"#] {
        refused(fixture(
            &[valid.replacen('{', &format!("{{{field}"), 1)],
            b"a",
        ))?;
    }
    Ok(())
}

#[test]
fn unsorted_or_duplicate_paths_are_refused() -> Checked {
    for (first, second) in [("b", "a"), ("a", "a"), ("A", "a")] {
        refused(fixture(
            &[entry(first, 0, b"x"), entry(second, 1, b"y")],
            b"xy",
        ))?;
    }
    refused(fixture(&[entry("../x", 0, b"x")], b"x"))?;
    Ok(())
}

#[test]
fn gaps_and_overlapping_payloads_are_refused() -> Checked {
    refused(fixture(&[entry("a", 1, b"x")], b" x"))?;
    for offset in [0, 2] {
        refused(fixture(
            &[entry("a", 0, b"x"), entry("b", offset, b"x")],
            b"xx",
        ))?;
    }
    Ok(())
}

#[test]
fn a_pack_with_a_wrong_length_is_refused() -> Checked {
    refused(fixture(&[entry("a", 0, b"xy")], b"x"))?;
    refused(fixture(&[entry("a", 0, b"x")], b"xy"))?;
    refused(fixture(&[], b"x"))?;
    Ok(())
}

#[test]
fn offsets_that_overflow_are_refused() -> Checked {
    let too_long = entry("b", 1, b"x").replace(r#""length":1"#, r#""length":18446744073709551615"#);
    refused(fixture(&[entry("a", 0, b"x"), too_long], b"xx"))?;
    refused(fixture(&[entry("a", u64::MAX, b"x")], b"x"))?;
    Ok(())
}

#[test]
fn a_wrong_sha256_is_refused() -> Checked {
    let error = refused(fixture(&[entry("a", 0, b"x")], b"y"))?;
    assert_eq!(error.file.as_deref(), Some("a"));
    Ok(())
}

#[test]
fn a_file_that_nothing_read_is_refused() -> Checked {
    let pack: Box<dyn Source> = Box::new(Pack::open(fixture(&[entry("scenes/x", 0, b"")], &[]))?);
    let path = ProjectPath::parse("scenes/x")?;
    let mut first = Snapshot::new(&*pack)?;
    first.read(&path)?;
    first.seal(Items::default())?;
    let second = Snapshot::new(&*pack)?;
    let error = second
        .seal(Items::default())
        .err()
        .ok_or("sealed an unread file")?;
    assert_eq!(error.code, "asset.invalid_pack");
    assert_eq!(error.file.as_deref(), Some("scenes/x"));
    Ok(())
}

#[test]
fn a_pack_lists_descendants_and_stamps_only_exact_paths() -> Checked {
    let pack = Pack::open(fixture(
        &[
            entry("art/a", 0, b""),
            entry("art/b/c", 0, b"xy"),
            entry("artist/d", 2, b"z"),
        ],
        b"xyz",
    ))?;
    let file = ProjectPath::parse("art/b/c")?;
    assert_eq!(
        pack.list(&ProjectPath::parse("art")?)?,
        [ProjectPath::parse("art/a")?, file.clone()]
    );
    assert_eq!(
        pack.stamp(&file)?,
        Some(Stamp {
            length: 2,
            modified: UNIX_EPOCH
        })
    );
    assert_eq!(pack.read(&file)?, b"xy");
    let absent = ProjectPath::parse("art/b/C")?;
    assert_eq!(pack.stamp(&absent)?, None);
    assert_eq!(
        pack.read(&absent).map_err(|e| (e.code, e.file)),
        Err(("asset.missing_file", Some("art/b/C".into())))
    );
    Ok(())
}

#[test]
fn pack_paths_use_full_unicode_case_folding_without_normalizing() -> Checked {
    let pair = |a, b| fixture(&[entry(a, 0, b"x"), entry(b, 1, b"y")], b"xy");
    for (a, b) in [
        ("SS", "ß"),
        ("ss", "ẞ"),
        ("Σ", "ς"),
        ("ς", "σ"),
        ("FFI", "ﬃ"),
    ] {
        refused(pair(a, b))?;
    }
    for (a, b) in [("I", "ı"), ("i", "İ"), ("e\u{301}", "é")] {
        Pack::open(pair(a, b))?;
    }
    Ok(())
}
