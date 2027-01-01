use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::{AssetError, ProjectPath, Source, Stamp, load::total_bytes, sha256::hex_digest};

const MAGIC_AND_VERSION: &[u8] = b"MARROWPK\x01\0\0\0";
const MAX_INDEX_BYTES: u64 = 16 << 20;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    files: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    offset: u64,
    length: usize,
    sha256: String,
}

fn invalid(message: impl Into<String>) -> AssetError {
    AssetError::new(
        "asset.invalid_pack",
        message,
        "Rebuild the pack from the project folder.",
    )
}

fn index_size(length: u64) -> Result<usize, AssetError> {
    if length > MAX_INDEX_BYTES {
        return Err(invalid("The pack index exceeds 16 MiB."));
    }
    Ok(length as usize)
}

impl Index {
    fn encode(&self) -> Result<Vec<u8>, AssetError> {
        serde_json::to_vec(self)
            .map_err(|cause| invalid(format!("Cannot encode the pack index: {cause}.")))
    }
}

pub(super) fn header(files: &BTreeMap<ProjectPath, Arc<[u8]>>) -> Result<Vec<u8>, AssetError> {
    let mut index = Index {
        files: Vec::with_capacity(files.len()),
    };
    let mut offset = 0;
    for (path, data) in files {
        index.files.push(Entry {
            path: path.as_str().into(),
            offset,
            length: data.len(),
            sha256: hex_digest(data),
        });
        offset += data.len() as u64;
    }
    let encoded = index.encode()?;
    let length = encoded.len() as u64;
    index_size(length)?;
    let mut header = MAGIC_AND_VERSION.to_vec();
    header.extend(length.to_le_bytes());
    header.extend(encoded);
    Ok(header)
}

pub struct Pack {
    bytes: Vec<u8>,
    files: BTreeMap<ProjectPath, Range<usize>>,
}

impl Pack {
    pub const MAX_BYTES: u64 = MAGIC_AND_VERSION.len() as u64
        + size_of::<u64>() as u64
        + MAX_INDEX_BYTES
        + crate::load::MAX_REVISION_BYTES;

    pub fn open(bytes: Vec<u8>) -> Result<Self, AssetError> {
        let (length, rest) = bytes
            .strip_prefix(MAGIC_AND_VERSION)
            .ok_or_else(|| invalid("Expected MARROWPK version 1."))?
            .split_first_chunk::<8>()
            .ok_or_else(|| invalid("Missing pack index length."))?;
        let length = index_size(u64::from_le_bytes(*length))?;
        let (encoded, mut payload) = rest
            .split_at_checked(length)
            .ok_or_else(|| invalid("The index is longer than the pack."))?;
        let index: Index = serde_json::from_slice(encoded).map_err(|cause| {
            let mut error = invalid(format!("Cannot read the pack index: {cause}."));
            error.line = u32::try_from(cause.line()).ok();
            error
        })?;
        if index.encode()? != encoded {
            return Err(invalid("The pack index is not in compact version 1 form."));
        }

        let mut files = BTreeMap::new();
        let mut spellings = BTreeSet::new();
        let mut offset = 0;
        let mut start = bytes.len() - payload.len();
        for entry in index.files {
            let path = ProjectPath::parse(&entry.path)
                .map_err(|cause| invalid(cause.message).in_file(&entry.path))?;
            if files
                .last_key_value()
                .is_some_and(|(last, _)| path.cmp(last).is_lt())
                || !spellings.insert(crate::path::case_key(&entry.path))
            {
                return Err(invalid("Pack paths must be sorted and unique.").in_file(&entry.path));
            }
            if entry.offset != offset {
                return Err(invalid("The packed files are not contiguous.").in_file(&entry.path));
            }
            let (data, remaining) = payload
                .split_at_checked(entry.length)
                .ok_or_else(|| invalid("The file extends past the pack.").in_file(&entry.path))?;
            offset = total_bytes(entry.offset, entry.length as u64)
                .map_err(|error| error.in_file(&entry.path))?;
            if hex_digest(data) != entry.sha256 {
                return Err(
                    invalid("The file does not match its SHA-256 digest.").in_file(&entry.path)
                );
            }
            let end = bytes.len() - remaining.len();
            files.insert(path, start..end);
            start = end;
            payload = remaining;
        }
        if !payload.is_empty() {
            return Err(invalid("The pack has bytes after the last file."));
        }
        Ok(Self { bytes, files })
    }
}

impl Source for Pack {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        let range = self.files.get(path).ok_or_else(|| {
            AssetError::new(
                "asset.missing_file",
                format!("The pack has no file named {:?}.", path.as_str()),
                "Correct the path or rebuild the pack with the missing file.",
            )
            .in_file(path.as_str())
        })?;
        Ok(self.bytes[range.clone()].to_vec())
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        Ok(self.files.get(path).map(|range| Stamp {
            length: range.len() as u64,
            modified: UNIX_EPOCH,
        }))
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        let prefix = format!("{}/", directory.as_str());
        Ok(self
            .files
            .keys()
            .filter(|path| path.as_str().starts_with(&prefix))
            .cloned()
            .collect())
    }

    fn check_reads(&self, was_read: &dyn Fn(&ProjectPath) -> bool) -> Result<(), AssetError> {
        if let Some(path) = self.files.keys().find(|path| !was_read(path)) {
            return Err(
                invalid("No part of the project read this packed file.").in_file(path.as_str())
            );
        }
        Ok(())
    }
}
