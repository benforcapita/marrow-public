use crate::{AssetError, Folder, LoadInputs, ProjectPath, Source, Stamp};

#[derive(PartialEq, Eq)]
struct Observation {
    stamps: Vec<Option<Stamp>>,
    names: Vec<ProjectPath>,
}

pub struct Watch {
    folder: Folder,
    paths: Vec<ProjectPath>,
    reported: Observation,
    pending: Option<Observation>,
}

fn document_names(
    mut list: impl FnMut(&ProjectPath) -> Result<Vec<ProjectPath>, AssetError>,
) -> Result<Vec<ProjectPath>, AssetError> {
    let mut names = list(&ProjectPath::parse("scenes")?)?;
    names.extend(list(&ProjectPath::parse("prefabs")?)?);
    Ok(names)
}

impl Watch {
    pub fn new(folder: Folder, asked: &LoadInputs) -> Result<Self, AssetError> {
        let reported = Observation {
            stamps: asked.values().copied().collect(),
            names: document_names(|directory| {
                asked
                    .directories
                    .get(directory)
                    .cloned()
                    .ok_or_else(|| crate::load::unstable(directory))
            })?,
        };
        Ok(Self {
            folder,
            paths: asked.keys().cloned().collect(),
            reported,
            pending: None,
        })
    }

    pub fn poll(&mut self) -> Result<bool, AssetError> {
        let previous = self.pending.take();
        let indexed = self.folder.indexed();
        let source = match indexed.as_deref() {
            Some(scan) => scan,
            None => &self.folder,
        };
        let current = Observation {
            stamps: self
                .paths
                .iter()
                .map(|path| source.stamp(path))
                .collect::<Result<_, _>>()?,
            names: document_names(|directory| source.list(directory))?,
        };
        if current == self.reported {
            return Ok(false);
        }
        if previous.as_ref() == Some(&current) {
            self.reported = current;
            return Ok(true);
        }
        self.pending = Some(current);
        Ok(false)
    }
}
