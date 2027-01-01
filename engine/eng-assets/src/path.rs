use crate::AssetError;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProjectPath(String);

impl ProjectPath {
    pub fn parse(path: &str) -> Result<Self, AssetError> {
        if path.contains(['\\', ':', '%', '\0'])
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(AssetError::new(
                "asset.invalid_path",
                format!("{path:?} is not a plain project path."),
                "Use a relative path with / between names, without ., .., empty parts, backslashes, colons, percent signs or NUL.",
            ).in_file(path));
        }
        Ok(Self(path.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub(crate) fn case_key(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_uppercase();
    }
    let mut key = String::with_capacity(name.len());
    for letter in name.chars().flat_map(char::to_lowercase) {
        if letter == 'ı' {
            key.push(letter);
        } else {
            key.extend(letter.to_uppercase());
        }
    }
    key
}
