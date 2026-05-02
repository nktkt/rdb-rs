use crate::value::RdbValue;

/// Optional info accompanying start_* callbacks.
#[derive(Debug, Default, Clone)]
pub struct KeyInfo {
    pub encoding: &'static str,
    pub idle: Option<u64>,
    pub freq: Option<u8>,
    pub sizeof_value: Option<usize>,
    pub zips: Option<u64>,
}

/// Expiry as microseconds since Unix epoch (UTC). None when key has no TTL.
pub type ExpiryMicros = Option<i64>;

#[derive(Debug, Clone)]
pub struct StreamConsumer {
    pub name: Vec<u8>,
    pub seen_time_ms: u64,
    pub pending_ids: Vec<[u8; 16]>,
}

#[derive(Debug, Clone)]
pub struct StreamGroupPending {
    pub id: [u8; 16],
    pub delivery_time_ms: u64,
    pub delivery_count: u64,
}

#[derive(Debug, Clone)]
pub struct StreamGroup {
    pub name: Vec<u8>,
    pub last_entry_id: String,
    pub pending: Vec<StreamGroupPending>,
    pub consumers: Vec<StreamConsumer>,
}

/// Callback trait. Default implementations are no-ops so callbacks can implement
/// only the methods they care about.
pub trait RdbCallback {
    fn start_rdb(&mut self) {}
    /// Returns true to abort parsing.
    fn aux_field(&mut self, _key: &RdbValue, _value: &RdbValue) -> bool { false }
    fn start_database(&mut self, _db_number: u32) {}
    fn db_size(&mut self, _db_size: u64, _expires_size: u64) {}

    fn set(&mut self, _key: &RdbValue, _value: &RdbValue, _expiry: ExpiryMicros, _info: &KeyInfo) {}

    fn start_hash(&mut self, _key: &RdbValue, _length: u64, _expiry: ExpiryMicros, _info: &KeyInfo) {}
    fn hset(&mut self, _key: &RdbValue, _field: &RdbValue, _value: &RdbValue) {}
    fn end_hash(&mut self, _key: &RdbValue) {}

    fn start_set(&mut self, _key: &RdbValue, _cardinality: u64, _expiry: ExpiryMicros, _info: &KeyInfo) {}
    fn sadd(&mut self, _key: &RdbValue, _member: &RdbValue) {}
    fn end_set(&mut self, _key: &RdbValue) {}

    fn start_list(&mut self, _key: &RdbValue, _expiry: ExpiryMicros, _info: &KeyInfo) {}
    fn rpush(&mut self, _key: &RdbValue, _value: &RdbValue) {}
    fn end_list(&mut self, _key: &RdbValue, _info: &KeyInfo) {}

    fn start_sorted_set(&mut self, _key: &RdbValue, _length: u64, _expiry: ExpiryMicros, _info: &KeyInfo) {}
    fn zadd(&mut self, _key: &RdbValue, _score: f64, _member: &RdbValue) {}
    fn end_sorted_set(&mut self, _key: &RdbValue) {}

    fn start_stream(&mut self, _key: &RdbValue, _listpacks_count: u64, _expiry: ExpiryMicros, _info: &KeyInfo) {}
    fn stream_listpack(&mut self, _key: &RdbValue, _entry_id: &[u8], _data: &[u8]) {}
    fn end_stream(&mut self, _key: &RdbValue, _items: u64, _last_entry_id: &str, _groups: &[StreamGroup]) {}

    /// Returns true if the parser should record raw bytes for end_module.buffer.
    fn start_module(&mut self, _key: Option<&RdbValue>, _module_name: &str, _expiry: ExpiryMicros, _info: &KeyInfo) -> bool { false }
    fn handle_module_data(&mut self, _key: Option<&RdbValue>, _opcode: u64, _data: &RdbValue) {}
    fn end_module(&mut self, _key: Option<&RdbValue>, _buffer_size: usize, _buffer: Option<&[u8]>) {}

    fn end_database(&mut self, _db_number: u32) {}
    fn end_rdb(&mut self) {}
}
