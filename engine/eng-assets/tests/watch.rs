use std::fs;
use std::path::PathBuf;

use eng_assets::{Folder, ProjectPath, Snapshot, Watch, load};

type Checked<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Project(PathBuf);

impl Project {
    fn new(label: &str) -> Checked<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-watch-{label}-{}", std::process::id()));
        fs::create_dir(&root)?;
        let project = Self(root);
        fs::write(project.0.join("game.toml"), "original")?;
        Ok(project)
    }

    fn watch(&self) -> Checked<Watch> {
        let folder = Folder::new(&self.0)?;
        let mut snapshot = Snapshot::new(&folder)?;
        snapshot.read(&ProjectPath::parse("game.toml")?)?;
        let items = load(&mut snapshot)?;
        let revision = snapshot.seal(items)?;
        Ok(Watch::new(folder, revision.asked())?)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_file_written_in_two_parts_is_reported_once() -> Checked {
    let project = Project::new("parts")?;
    let mut watch = project.watch()?;
    let file = project.0.join("game.toml");
    fs::write(&file, "first")?;
    let partial = watch.poll()?;
    fs::write(&file, "first and second")?;
    assert_eq!(
        [partial, watch.poll()?, watch.poll()?],
        [false, false, true]
    );
    assert!(!watch.poll()?);
    Ok(())
}

fn assert_reported_once(watch: &mut Watch) -> Checked {
    assert_eq!(
        [watch.poll()?, watch.poll()?, watch.poll()?],
        [false, true, false]
    );
    Ok(())
}

#[test]
fn a_delete_and_rename_save_is_reported_once() -> Checked {
    let project = Project::new("rename")?;
    let mut watch = project.watch()?;
    let file = project.0.join("game.toml");
    let replacement = project.0.join("game.tmp");
    fs::write(&replacement, "replacement")?;
    fs::remove_file(&file)?;
    assert!(!watch.poll()?);
    fs::rename(replacement, file)?;
    assert_reported_once(&mut watch)
}

#[test]
fn a_missing_file_that_appears_is_reported() -> Checked {
    let project = Project::new("missing")?;
    let mut watch = project.watch()?;
    fs::write(project.0.join("assets.json"), r#"{"schema_version":1}"#)?;
    assert_reported_once(&mut watch)
}

#[test]
fn a_new_scene_file_is_reported() -> Checked {
    let project = Project::new("scene")?;
    let mut watch = project.watch()?;
    fs::create_dir_all(project.0.join("scenes/level"))?;
    fs::write(project.0.join("scenes/level/new.scene.json"), "{}")?;
    assert_reported_once(&mut watch)
}

#[test]
fn file_stamps_and_prefab_names_must_settle_together() -> Checked {
    let project = Project::new("together")?;
    fs::create_dir(project.0.join("prefabs"))?;
    let old = project.0.join("prefabs/old.prefab.json");
    fs::write(&old, "{}")?;
    let mut watch = project.watch()?;
    fs::write(project.0.join("unrelated"), "ignored")?;
    assert_eq!([watch.poll()?, watch.poll()?], [false, false]);
    fs::write(project.0.join("game.toml"), "edited")?;
    assert!(!watch.poll()?);
    fs::rename(old, project.0.join("prefabs/new.prefab.json"))?;
    assert_reported_once(&mut watch)
}

#[test]
fn a_reverted_change_interrupts_two_matching_polls() -> Checked {
    let project = Project::new("revert")?;
    let mut watch = project.watch()?;
    let file = project.0.join("game.toml");
    let backup = project.0.join("backup");
    fs::rename(&file, &backup)?;
    assert!(!watch.poll()?);
    fs::rename(&backup, &file)?;
    assert!(!watch.poll()?);
    fs::rename(&file, &backup)?;
    assert_reported_once(&mut watch)?;
    fs::rename(backup, file)?;
    assert_reported_once(&mut watch)
}

#[test]
fn either_length_or_modification_time_can_change() -> Checked {
    use std::time::{Duration, UNIX_EPOCH};

    let project = Project::new("stamp")?;
    let path = project.0.join("game.toml");
    let file = fs::File::open(&path)?;
    file.set_modified(UNIX_EPOCH + Duration::from_secs(100))?;
    let mut watch = project.watch()?;
    let later = UNIX_EPOCH + Duration::from_secs(200);
    file.set_modified(later)?;
    assert_eq!([watch.poll()?, watch.poll()?], [false, true]);
    fs::write(path, "longer file")?;
    file.set_modified(later)?;
    assert_eq!([watch.poll()?, watch.poll()?], [false, true]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_failed_poll_interrupts_confirmation() -> Checked {
    let project = Project::new("error")?;
    let mut watch = project.watch()?;
    fs::write(project.0.join("game.toml"), "changed")?;
    assert!(!watch.poll()?);
    let link = project.0.join("scenes");
    std::os::unix::fs::symlink("..", &link)?;
    assert_eq!(
        watch.poll().map_err(|error| error.code),
        Err("asset.invalid_path")
    );
    fs::remove_file(link)?;
    assert_eq!([watch.poll()?, watch.poll()?], [false, true]);
    Ok(())
}

#[test]
fn a_prefab_removed_before_watching_counts_even_if_it_was_never_read() -> Checked {
    let project = Project::new("unread")?;
    fs::create_dir(project.0.join("prefabs"))?;
    let prefab = project.0.join("prefabs/item.prefab.json");
    fs::write(&prefab, "{}")?;
    let folder = Folder::new(&project.0)?;
    let snapshot = Snapshot::new(&folder)?;
    let asked = snapshot.asked().clone();
    fs::remove_file(prefab)?;
    assert_reported_once(&mut Watch::new(folder, &asked)?)
}
