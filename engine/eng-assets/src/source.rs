use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::{AssetError, ProjectPath};

const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub length: u64,
    pub modified: SystemTime,
}

pub trait Source: Send {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError>;
    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError>;
    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError>;

    fn indexed(&self) -> Option<Box<dyn Source>> {
        None
    }
}

#[derive(Clone)]
pub struct Folder {
    root: PathBuf,
    #[cfg(test)]
    listings: Arc<std::sync::atomic::AtomicUsize>,
}

fn read_error(name: &str, cause: io::Error) -> AssetError {
    let code = match cause.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => "asset.missing_file",
        _ => "io.failed",
    };
    AssetError::new(
        code,
        format!("Cannot read {name:?}: {cause}."),
        "Check the name and read permissions of the file and its folders.",
    )
    .in_file(name)
}

struct Directory {
    entries: BTreeSet<OsString>,
    first_spelling: BTreeMap<String, String>,
}

impl Directory {
    fn matches(&self, part: &str, name: &str) -> Result<bool, AssetError> {
        if self.entries.contains(OsStr::new(part)) {
            return Ok(true);
        }
        if let Some(actual) = self.first_spelling.get(&crate::path::case_key(part)) {
            return Err(AssetError::new(
                "asset.missing_file",
                format!("The spelling of {name:?} differs from the name on disk."),
                format!("Use {actual:?} in place of {part:?}."),
            )
            .in_file(name));
        }
        Ok(false)
    }
}

impl Folder {
    pub fn new(root: impl AsRef<Path>) -> Result<Self, AssetError> {
        let root = root
            .as_ref()
            .canonicalize()
            .map_err(|cause| read_error(".", cause))?;
        if !root.is_dir() {
            return Err(AssetError::new(
                "asset.invalid_path",
                "The project root is not a folder.",
                "Choose the folder containing game.toml.",
            )
            .in_file("."));
        }
        Ok(Self {
            root,
            #[cfg(test)]
            listings: Default::default(),
        })
    }

    fn scan(&self) -> Scan {
        Scan {
            folder: self.clone(),
            directories: RefCell::default(),
        }
    }

    fn directory(&self, dir: &Path, name: &str) -> Result<Directory, AssetError> {
        #[cfg(test)]
        self.listings
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let failure = |cause| read_error(name, cause);
        let entries = fs::read_dir(dir)
            .map_err(failure)?
            .map(|entry| entry.map(|e| e.file_name()))
            .collect::<io::Result<BTreeSet<_>>>()
            .map_err(failure)?;
        let mut first_spelling = BTreeMap::new();
        for spelling in entries.iter().filter_map(|entry| entry.to_str()) {
            first_spelling
                .entry(crate::path::case_key(spelling))
                .or_insert_with(|| spelling.to_owned());
        }
        Ok(Directory {
            entries,
            first_spelling,
        })
    }

    fn contained(&self, candidate: &Path, name: &str) -> Result<PathBuf, AssetError> {
        let resolved = candidate
            .canonicalize()
            .map_err(|cause| read_error(name, cause))?;
        if !resolved.starts_with(&self.root) {
            return Err(AssetError::new(
                "asset.invalid_path",
                format!("A link in {name:?} leads outside the project."),
                "Point the link to a file or folder inside the project.",
            )
            .in_file(name));
        }
        Ok(resolved)
    }
}

struct Scan {
    folder: Folder,
    directories: RefCell<BTreeMap<PathBuf, Arc<Directory>>>,
}

impl Scan {
    fn directory(&self, dir: &Path, name: &str) -> Result<Arc<Directory>, AssetError> {
        let mut directories = self.directories.borrow_mut();
        if let Some(entries) = directories.get(dir) {
            return Ok(Arc::clone(entries));
        }
        let entries = Arc::new(self.folder.directory(dir, name)?);
        directories.insert(dir.to_owned(), Arc::clone(&entries));
        Ok(entries)
    }

    fn resolve(&self, path: &ProjectPath) -> Result<Option<PathBuf>, AssetError> {
        let name = path.as_str();
        let mut current = self.folder.root.clone();
        for part in name.split('/') {
            if !self.directory(&current, name)?.matches(part, name)? {
                return Ok(None);
            }
            current = self.folder.contained(&current.join(part), name)?;
        }
        Ok(Some(current))
    }
}

fn read_limited(reader: impl Read, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    let length = reader.take(limit + 1).read_to_end(&mut bytes)?;
    Ok((length as u64 <= limit).then_some(bytes))
}

impl Source for Folder {
    fn indexed(&self) -> Option<Box<dyn Source>> {
        Some(Box::new(self.scan()))
    }

    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        self.scan().read(path)
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        self.scan().stamp(path)
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        self.scan().list(directory)
    }
}

impl Source for Scan {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        let name = path.as_str();
        let file = self.resolve(path)?.ok_or_else(|| {
            AssetError::new(
                "asset.missing_file",
                format!("The file {name:?} is missing."),
                "Add the file or correct the path.",
            )
            .in_file(name)
        })?;
        let metadata = file
            .symlink_metadata()
            .map_err(|cause| read_error(name, cause))?;
        if !metadata.is_file() {
            return Err(AssetError::new(
                "asset.invalid_path",
                format!("{name:?} is not a regular file."),
                "Choose a regular file in the project.",
            )
            .in_file(name));
        }
        let too_large = || {
            AssetError::new(
                "asset.invalid_data",
                format!("{name:?} exceeds 256 MiB."),
                "Reduce the file to at most 256 MiB.",
            )
            .in_file(name)
        };
        if metadata.len() > MAX_FILE_BYTES {
            return Err(too_large());
        }
        fs::File::open(file)
            .and_then(|file| read_limited(file, MAX_FILE_BYTES))
            .map_err(|cause| read_error(name, cause))?
            .ok_or_else(too_large)
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        let Some(file) = self.resolve(path)? else {
            return Ok(None);
        };
        let metadata = file
            .metadata()
            .map_err(|cause| read_error(path.as_str(), cause))?;
        let modified = metadata
            .modified()
            .map_err(|cause| read_error(path.as_str(), cause))?;
        Ok(Some(Stamp {
            length: metadata.len(),
            modified,
        }))
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        let Some(base) = self.resolve(directory)? else {
            return Ok(Vec::new());
        };
        let mut pending = BTreeSet::from([(false, directory.clone(), base)]);
        let mut visited = BTreeSet::new();
        let mut files = Vec::new();
        while let Some((_, relative, dir)) = pending.pop_first() {
            if !visited.insert(dir.clone()) {
                continue;
            }
            let name = relative.as_str();
            for entry in &self.directory(&dir, name)?.entries {
                let part = entry.to_str().ok_or_else(|| {
                    AssetError::new(
                        "asset.invalid_path",
                        format!("A name in {name:?} is not UTF-8."),
                        "Rename the entry using UTF-8.",
                    )
                    .in_file(name)
                })?;
                let path = ProjectPath::parse(&format!("{name}/{part}"))?;
                let candidate = dir.join(part);
                let resolved = self.folder.contained(&candidate, path.as_str())?;
                if resolved.is_dir() {
                    let is_symlink = candidate
                        .symlink_metadata()
                        .map_err(|cause| read_error(path.as_str(), cause))?
                        .is_symlink();
                    pending.insert((is_symlink, path, resolved));
                } else {
                    files.push(path);
                }
            }
        }
        files.sort();
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Snapshot, Watch, load};
    use std::sync::atomic::Ordering::Relaxed;

    fn two_images(label: &str) -> Result<Folder, Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("marrow-{label}-{}", std::process::id()));
        let art = root.join("art");
        fs::create_dir_all(&art)?;
        fs::write(
            root.join("assets.json"),
            br#"{"schema_version":1,"images":{"hero":"art/hero.png","sky":"art/sky.png"}}"#,
        )?;
        for name in ["hero.png", "sky.png"] {
            let file = fs::File::create(art.join(name))?;
            png::Encoder::new(file, 1, 1)
                .write_header()?
                .write_image_data(&[42])?;
        }
        Ok(Folder::new(root)?)
    }

    #[test]
    fn load_lists_each_directory_once() -> Result<(), Box<dyn std::error::Error>> {
        let folder = two_images("load-listings")?;
        let mut snapshot = Snapshot::new(&folder)?;
        let items = load(&mut snapshot)?;
        let loading = folder.listings.swap(0, Relaxed);
        let revision = snapshot.seal(items)?;
        fs::remove_dir_all(&folder.root)?;
        assert_eq!(revision.files().len(), 3);
        assert_eq!(loading, 2);
        assert_eq!(folder.listings.load(Relaxed), 2);
        Ok(())
    }

    #[test]
    fn each_poll_lists_each_directory_once() -> Result<(), Box<dyn std::error::Error>> {
        let folder = two_images("poll-listings")?;
        let mut snapshot = Snapshot::new(&folder)?;
        load(&mut snapshot)?;
        let mut watch = Watch::new(folder.clone(), snapshot.asked())?;
        folder.listings.store(0, Relaxed);
        assert!(!watch.poll()?);
        let first = folder.listings.swap(0, Relaxed);
        fs::remove_file(folder.root.join("art/sky.png"))?;
        assert!(!watch.poll()?);
        let second = folder.listings.swap(0, Relaxed);
        assert!(watch.poll()?);
        fs::remove_dir_all(&folder.root)?;
        assert_eq!([first, second, folder.listings.load(Relaxed)], [2, 2, 2]);
        Ok(())
    }

    #[test]
    fn reads_and_stamps_list_each_folder_once() -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("marrow-listings-{}", std::process::id()));
        let art = root.join("art");
        fs::create_dir_all(&art)?;
        fs::write(art.join("hero.png"), b"hero")?;
        fs::write(art.join("sky.png"), b"sky")?;
        let project = Folder::new(&root)?;
        let folder = project.indexed().ok_or("Missing folder index")?;
        for file in ["hero", "sky"] {
            let path = ProjectPath::parse(&format!("art/{file}.png"))?;
            assert_eq!(folder.read(&path)?, file.as_bytes());
            assert_eq!(
                folder.stamp(&path)?.map(|s| s.length),
                Some(file.len() as u64)
            );
        }
        assert_eq!(
            folder.list(&ProjectPath::parse("art")?)?,
            [
                ProjectPath::parse("art/hero.png")?,
                ProjectPath::parse("art/sky.png")?,
            ]
        );
        let wrong_case = ProjectPath::parse("art/Hero.png")?;
        let error = folder.read(&wrong_case).err().ok_or("Accepted Hero.png")?;
        assert_eq!(error.code, "asset.missing_file");
        assert!(error.hint.contains("hero.png"));
        assert_eq!(folder.stamp(&ProjectPath::parse("art/missing.png")?)?, None);
        fs::write(art.join("hero.png"), b"edited")?;
        let edited = folder.stamp(&ProjectPath::parse("art/hero.png")?)?;
        assert_eq!(edited.map(|stamp| stamp.length), Some(6));
        assert_eq!(project.listings.load(Relaxed), 2);
        fs::rename(art.join("hero.png"), art.join("HERO.png"))?;
        let folder = project.indexed().ok_or("Missing folder index")?;
        assert_eq!(folder.read(&ProjectPath::parse("art/sky.png")?)?, b"sky");
        let error = folder
            .read(&ProjectPath::parse("art/hero.png")?)
            .err()
            .ok_or("Kept an old spelling")?;
        assert_eq!(error.code, "asset.missing_file");
        assert!(error.hint.contains("HERO.png"));
        assert_eq!(project.listings.load(Relaxed), 4);
        fs::write(root.join("assets.json"), br#"{"schema_version":1}"#)?;
        assert_eq!(crate::Manifest::read(&project)?, crate::Manifest::default());
        fs::remove_dir_all(root)?;
        assert_eq!(project.listings.load(Relaxed), 5);
        Ok(())
    }

    #[test]
    fn a_growing_file_is_refused_after_one_extra_byte() -> io::Result<()> {
        let mut input = &b"abcde"[..];
        assert_eq!(read_limited(&mut input, 3)?, None);
        assert_eq!(input, b"e");
        Ok(())
    }
}
