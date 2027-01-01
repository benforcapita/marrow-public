use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::{Value, json};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Project(PathBuf);

impl Project {
    fn chain(tag: &str, length: usize) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-break-chain-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = Self(root);
        fs::create_dir_all(project.0.join("parts"))?;
        fs::write(
            project.0.join("game.toml"),
            "start_scene = \"start.scene.json\"\n[bricks]\n",
        )?;
        let refer =
            |index: usize| json!([{"id":"n","prefab":format!("parts/{index}.prefab.json")}]);
        fs::write(
            project.0.join("start.scene.json"),
            json!({"schema_version":1,"prefabs":refer(0)}).to_string(),
        )?;
        for index in 0..length {
            let part = if index + 1 == length {
                json!({"schema_version":1,"entities":[{"id":"e","kind":"k"}]})
            } else {
                json!({"schema_version":1,"prefabs":refer(index + 1)})
            };
            fs::write(
                project.0.join(format!("parts/{index}.prefab.json")),
                part.to_string(),
            )?;
        }
        Ok(project)
    }

    fn check(&self) -> std::io::Result<Output> {
        Command::new(env!("CARGO_BIN_EXE_eng"))
            .args(["check", "--path"])
            .arg(&self.0)
            .output()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_short_chain_of_prefabs_passes_check() -> Test {
    let output = Project::chain("short", 50)?.check()?;
    assert!(output.status.success(), "{output:?}");
    Ok(())
}

#[test]
fn a_very_deep_chain_of_prefabs_ends_in_an_answer() -> Test {
    let output = Project::chain("deep", 5_000)?.check()?;
    assert_eq!(
        output.status.signal(),
        None,
        "check was killed: {}",
        str::from_utf8(&output.stderr)?
    );
    let text = if output.status.success() {
        &output.stdout
    } else {
        &output.stderr
    };
    let answer: Value = serde_json::from_slice(text)?;
    assert!(answer.is_object());
    Ok(())
}
