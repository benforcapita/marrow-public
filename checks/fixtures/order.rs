use std::collections::BTreeMap;

fn main() {
    let places: BTreeMap<u64, u64> = BTreeMap::new();
    let _ = places.values().count();
}

#[cfg(feature = "invalid-order")]
pub mod invalid {
    pub type Places = std::collections::HashMap<u64, u64>; // reject clippy::disallowed_types
    pub type Seen = std::collections::HashSet<u64>; // reject clippy::disallowed_types
    pub type State = std::hash::RandomState; // reject clippy::disallowed_types
}
