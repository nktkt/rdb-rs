use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RdbValue {
    Bytes(Vec<u8>),
    Int(i64),
}

impl RdbValue {
    pub fn to_ascii_bytes(&self) -> Cow<'_, [u8]> {
        match self {
            RdbValue::Bytes(b) => Cow::Borrowed(b),
            RdbValue::Int(i) => Cow::Owned(i.to_string().into_bytes()),
        }
    }

    pub fn is_all_printable(&self) -> bool {
        match self {
            RdbValue::Bytes(b) => b.iter().all(|&c| (0x20..=0x7E).contains(&c)),
            RdbValue::Int(_) => true,
        }
    }
}

impl From<Vec<u8>> for RdbValue {
    fn from(b: Vec<u8>) -> Self { RdbValue::Bytes(b) }
}
impl From<&[u8]> for RdbValue {
    fn from(b: &[u8]) -> Self { RdbValue::Bytes(b.to_vec()) }
}
impl From<i64> for RdbValue {
    fn from(i: i64) -> Self { RdbValue::Int(i) }
}
