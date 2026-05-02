use regex::bytes::Regex;

#[derive(Debug, Default)]
pub struct Filter {
    pub dbs: Option<Vec<u32>>,
    pub keys: Option<Regex>,
    pub not_keys: Option<Regex>,
    pub types: Option<Vec<String>>,
}

/// Maps RDB type opcode -> logical type string used by --type filter.
pub fn type_for_opcode(opcode: u8) -> Option<&'static str> {
    match opcode {
        0 => Some("string"),
        1 => Some("list"),
        2 => Some("set"),
        3 => Some("sortedset"),
        4 => Some("hash"),
        5 => Some("sortedset"),
        6 | 7 => Some("module"),
        9 => Some("hash"),
        10 => Some("list"),
        11 => Some("set"),
        12 => Some("sortedset"),
        13 => Some("hash"),
        14 => Some("list"),
        15 => Some("stream"),
        _ => None,
    }
}

impl Filter {
    pub fn matches(&self, db: u32, key: Option<&[u8]>, data_type: Option<u8>) -> bool {
        if let Some(ref dbs) = self.dbs {
            if !dbs.contains(&db) {
                return false;
            }
        }
        if let Some(k) = key {
            // Python `re.match` is anchored at start; `regex::is_match` searches.
            // Use `find` with start==0 to mimic anchored match.
            if let Some(ref nk) = self.not_keys {
                if let Some(m) = nk.find(k) {
                    if m.start() == 0 {
                        return false;
                    }
                }
            }
            if let Some(ref ks) = self.keys {
                let matched = ks.find(k).map(|m| m.start() == 0).unwrap_or(false);
                if !matched {
                    return false;
                }
            }
            // If `keys` is None: Python init compiles `re.compile(b".*")` (always-matches), so we treat None as match-all here.
        }
        if let (Some(t), Some(ref types)) = (data_type, &self.types) {
            if let Some(name) = type_for_opcode(t) {
                if !types.iter().any(|s| s == name) {
                    return false;
                }
            } else {
                return false;
            }
        }
        true
    }
}
