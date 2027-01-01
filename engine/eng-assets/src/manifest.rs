use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt;
use std::marker::PhantomData;

use serde::de::{Error, MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};

use crate::{AssetError, Font, Map, ProjectPath, Source, Sprite};

const FILE: &str = "assets.json";

#[derive(Debug, Default, PartialEq)]
pub struct Manifest {
    pub images: BTreeMap<String, ProjectPath>,
    pub sprites: BTreeMap<String, Sprite>,
    pub maps: BTreeMap<String, Map>,
    pub fonts: BTreeMap<String, Font>,
    pub meshes: BTreeMap<String, ProjectPath>,
    pub clips: BTreeMap<String, ProjectPath>,
}

impl Manifest {
    pub fn read(source: &dyn Source) -> Result<Self, AssetError> {
        let indexed = source.indexed();
        let source = match indexed.as_deref() {
            Some(scan) => scan,
            None => source,
        };
        let path = ProjectPath::parse(FILE)?;
        if source.stamp(&path)?.is_none() {
            return Ok(Self::default());
        }
        Self::parse(&source.read(&path)?)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, AssetError> {
        let Object(document) =
            serde_json::from_slice::<Object<Document>>(bytes).map_err(|cause| {
                let mut error = AssetError::new(
                    "asset.invalid_manifest",
                    format!("Cannot read {FILE}: {cause}."),
                    "Correct the indicated entry in assets.json using schema version 1.",
                )
                .in_file(FILE);
                error.line = u32::try_from(cause.line()).ok();
                error
            })?;
        Ok(Self {
            images: paths(document.images)?,
            sprites: document.sprites,
            maps: document.maps,
            fonts: document.fonts,
            meshes: paths(document.meshes)?,
            clips: paths(document.clips)?,
        })
    }
}

fn paths(raw: BTreeMap<String, String>) -> Result<BTreeMap<String, ProjectPath>, AssetError> {
    raw.into_iter()
        .map(|(id, name)| {
            let path = ProjectPath::parse(&name).map_err(|error| error.in_file(FILE))?;
            Ok((id, path))
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(rename = "schema_version", deserialize_with = "version_one")]
    _version: (),
    #[serde(default, deserialize_with = "section")]
    images: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "objects")]
    sprites: BTreeMap<String, Sprite>,
    #[serde(default, deserialize_with = "objects")]
    maps: BTreeMap<String, Map>,
    #[serde(default, deserialize_with = "objects")]
    fonts: BTreeMap<String, Font>,
    #[serde(default, deserialize_with = "section")]
    meshes: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "section")]
    clips: BTreeMap<String, String>,
}

fn version_one<'de, D: Deserializer<'de>>(input: D) -> Result<(), D::Error> {
    match u32::deserialize(input)? {
        1 => Ok(()),
        version => Err(D::Error::custom(format!(
            "Expected schema_version 1, found {version}"
        ))),
    }
}

fn check_id<E: Error>(id: &str) -> Result<(), E> {
    if id.split('/').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    }) {
        Ok(())
    } else {
        Err(E::custom(format!(
            "Invalid asset ID {id:?}, use lowercase letters, digits, - or _ in each /-separated part"
        )))
    }
}

pub(super) fn id<'de, D: Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    let value = String::deserialize(input)?;
    check_id(&value)?;
    Ok(value)
}

fn section<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<BTreeMap<String, T>, D::Error> {
    struct Entries<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("an object keyed by unique asset IDs")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
            let mut items = BTreeMap::new();
            while let Some(key) = entries.next_key::<String>()? {
                check_id(&key)?;
                match items.entry(key) {
                    Entry::Occupied(entry) => {
                        return Err(A::Error::custom(format!(
                            "Repeated asset ID {:?}",
                            entry.key()
                        )));
                    }
                    Entry::Vacant(entry) => {
                        entry.insert(entries.next_value()?);
                    }
                }
            }
            Ok(items)
        }
    }

    input.deserialize_map(Entries(PhantomData))
}

struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Fields<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, fields: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(fields)).map(Object)
            }
        }

        input.deserialize_map(Fields(PhantomData))
    }
}

fn objects<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<BTreeMap<String, T>, D::Error> {
    let items = section::<_, Object<T>>(input)?;
    Ok(items
        .into_iter()
        .map(|(id, Object(item))| (id, item))
        .collect())
}
