use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::Value;

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-review-cli-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("art"))?;
        fs::write(root.join("game.toml"), "[bricks]\n")?;
        fs::write(
            root.join("assets.json"),
            r#"{"schema_version":1,"images":{"hero":"art/hero.png"}}"#,
        )?;
        fs::write(root.join("art/hero.png"), eng_control_png())?;
        Ok(Self(root))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn eng_control_png() -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend(minimal_png());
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

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    let mut crc_src = Vec::from(*kind);
    crc_src.extend(data);
    out.extend(crc32(&crc_src).to_be_bytes());
    out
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

fn minimal_png() -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend(1u32.to_be_bytes());
    ihdr.extend(1u32.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    let mut out = chunk(b"IHDR", &ihdr);
    out.extend(chunk(b"IDAT", &zlib_store(&[0, 9, 8, 7, 255])));
    out.extend(chunk(b"IEND", &[]));
    out
}

fn run(args: &[&str]) -> Test<(ExitCode, Value, String)> {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let exit = eng_cli::execute(
        args.iter().copied().map(Into::into),
        &mut stdout,
        &mut stderr,
    );
    let text = if stdout.is_empty() {
        String::from_utf8(stderr)?
    } else {
        String::from_utf8(stdout)?
    };
    Ok((exit, serde_json::from_str(text.trim())?, text))
}

#[test]
fn pr3_cli_check_list_and_pack() -> Test {
    let project = Project::new("cmds")?;
    let path = project.0.display().to_string();
    let (exit, checked, _) = run(&["check", "--path", &path])?;
    assert_eq!(exit, ExitCode::SUCCESS);
    assert_eq!(checked["ok"], true);
    let (exit, listing, _) = run(&["asset", "list", "--path", &path])?;
    assert_eq!(exit, ExitCode::SUCCESS);
    let out = project.0.join("game.pack");
    let out_text = out.display().to_string();
    let (exit, packed, _) = run(&["asset", "pack", "--path", &path, "--out", &out_text])?;
    assert_eq!(exit, ExitCode::SUCCESS);
    assert_eq!(packed["digest"], listing["digest"]);
    let (exit, packed_list, _) = run(&["asset", "list", "--pack", &out_text])?;
    assert_eq!(exit, ExitCode::SUCCESS);
    assert_eq!(packed_list, listing);
    Ok(())
}

#[test]
fn pr3_cli_refuses_a_folder_and_a_pack_together() -> Test {
    let (exit, error, _) = run(&["asset", "list", "--path", ".", "--pack", "game.pack"])?;
    assert_eq!(exit, ExitCode::from(2));
    assert_eq!(error["code"], "asset.invalid_args");
    Ok(())
}

#[test]
fn pr1_cli_does_not_depend_on_eng_assets() -> Test {
    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
        ])
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml"))
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout)?;
    let packages = metadata["packages"].as_array().ok_or("packages")?;
    let cli = packages
        .iter()
        .find(|package| package["name"] == "eng-cli")
        .ok_or("eng-cli")?;
    let deps = cli["dependencies"].as_array().ok_or("dependencies")?;
    assert!(
        deps.iter().all(|dep| dep["name"] != "eng-assets"),
        "{deps:?}"
    );
    Ok(())
}

#[test]
fn pr4_cli_reload_without_a_game_is_refused() -> Test {
    let (exit, error, _) = run(&["reload"])?;
    assert_eq!(exit, ExitCode::from(1));
    assert_eq!(error["code"], "reload.no_game");
    Ok(())
}
