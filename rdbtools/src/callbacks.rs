use std::collections::HashMap;
use std::io::Write;

use crate::callback::{ExpiryMicros, KeyInfo, RdbCallback, StreamGroup};
use crate::escape::{
    apply_escape_bytes, bytes_to_unicode, json_dumps_str, python_float_str, Escape,
};
use crate::value::RdbValue;

#[inline]
fn w(out: &mut dyn Write, b: &[u8]) {
    let _ = out.write_all(b);
}

// ---------- JSON ----------

pub struct JsonCallback<'a> {
    out: &'a mut dyn Write,
    escape: Escape,
    is_first_db: bool,
    has_dbs: bool,
    is_first_key: bool,
    elements_in_key: u64,
    element_index: u64,
}

impl<'a> JsonCallback<'a> {
    pub fn new(out: &'a mut dyn Write, escape: Option<Escape>) -> Self {
        Self {
            out,
            escape: escape.unwrap_or(Escape::Utf8),
            is_first_db: true,
            has_dbs: false,
            is_first_key: true,
            elements_in_key: 0,
            element_index: 0,
        }
    }
    fn write_key(&mut self, k: &RdbValue) {
        let s = bytes_to_unicode(k, self.escape, true);
        let bytes = json_dumps_str(&s);
        w(self.out, &bytes);
    }
    fn write_val(&mut self, v: &RdbValue) {
        let s = bytes_to_unicode(v, self.escape, false);
        let bytes = json_dumps_str(&s);
        w(self.out, &bytes);
    }
    fn write_score(&mut self, score: f64) {
        let s = python_float_str(score);
        let v = RdbValue::Bytes(s.into_bytes());
        self.write_val(&v);
    }
    fn start_key(&mut self, length: u64) {
        if !self.is_first_key {
            w(self.out, b",");
        }
        w(self.out, b"\r\n");
        self.is_first_key = false;
        self.elements_in_key = length;
        self.element_index = 0;
    }
    fn write_comma(&mut self) {
        if 0 < self.element_index && self.element_index < self.elements_in_key {
            w(self.out, b",");
        }
        self.element_index += 1;
    }
}

impl<'a> RdbCallback for JsonCallback<'a> {
    fn start_rdb(&mut self) { w(self.out, b"["); }
    fn start_database(&mut self, _db: u32) {
        if !self.is_first_db { w(self.out, b"},"); }
        w(self.out, b"{");
        self.is_first_db = false;
        self.has_dbs = true;
        self.is_first_key = true;
    }
    fn end_rdb(&mut self) {
        if self.has_dbs { w(self.out, b"}"); }
        w(self.out, b"]");
    }
    fn set(&mut self, key: &RdbValue, value: &RdbValue, _expiry: ExpiryMicros, _info: &KeyInfo) {
        self.start_key(0);
        self.write_key(key);
        w(self.out, b":");
        self.write_val(value);
    }
    fn start_hash(&mut self, key: &RdbValue, length: u64, _expiry: ExpiryMicros, _info: &KeyInfo) {
        self.start_key(length);
        self.write_key(key);
        w(self.out, b":{");
    }
    fn hset(&mut self, _key: &RdbValue, field: &RdbValue, value: &RdbValue) {
        self.write_comma();
        self.write_key(field);
        w(self.out, b":");
        self.write_val(value);
    }
    fn end_hash(&mut self, _key: &RdbValue) { w(self.out, b"}"); }
    fn start_set(&mut self, key: &RdbValue, cardinality: u64, _expiry: ExpiryMicros, _info: &KeyInfo) {
        self.start_key(cardinality);
        self.write_key(key);
        w(self.out, b":[");
    }
    fn sadd(&mut self, _key: &RdbValue, member: &RdbValue) {
        self.write_comma();
        self.write_val(member);
    }
    fn end_set(&mut self, _key: &RdbValue) { w(self.out, b"]"); }
    fn start_list(&mut self, key: &RdbValue, _expiry: ExpiryMicros, _info: &KeyInfo) {
        self.start_key(0);
        self.write_key(key);
        w(self.out, b":[");
    }
    fn rpush(&mut self, _key: &RdbValue, value: &RdbValue) {
        self.elements_in_key += 1;
        self.write_comma();
        self.write_val(value);
    }
    fn end_list(&mut self, _key: &RdbValue, _info: &KeyInfo) { w(self.out, b"]"); }
    fn start_sorted_set(&mut self, key: &RdbValue, length: u64, _expiry: ExpiryMicros, _info: &KeyInfo) {
        self.start_key(length);
        self.write_key(key);
        w(self.out, b":{");
    }
    fn zadd(&mut self, _key: &RdbValue, score: f64, member: &RdbValue) {
        self.write_comma();
        self.write_key(member);
        w(self.out, b":");
        self.write_score(score);
    }
    fn end_sorted_set(&mut self, _key: &RdbValue) { w(self.out, b"}"); }
    fn start_stream(&mut self, key: &RdbValue, _listpacks: u64, _expiry: ExpiryMicros, _info: &KeyInfo) {
        self.start_key(0);
        self.write_key(key);
        w(self.out, b":{");
    }
    fn end_stream(&mut self, _key: &RdbValue, _items: u64, _last: &str, _groups: &[StreamGroup]) {
        w(self.out, b"}");
    }
    fn start_module(&mut self, key: Option<&RdbValue>, _name: &str, _expiry: ExpiryMicros, _info: &KeyInfo) -> bool {
        self.start_key(0);
        match key {
            Some(k) => self.write_key(k),
            None => self.write_key(&RdbValue::Bytes(b"__aux__".to_vec())),
        }
        w(self.out, b":{");
        false
    }
    fn end_module(&mut self, _key: Option<&RdbValue>, _size: usize, _buf: Option<&[u8]>) {
        w(self.out, b"}");
    }
}

// ---------- Diff ----------

pub struct DiffCallback<'a> {
    out: &'a mut dyn Write,
    escape: Escape,
    db: u32,
    list_index: u64,
}

impl<'a> DiffCallback<'a> {
    pub fn new(out: &'a mut dyn Write, escape: Option<Escape>) -> Self {
        Self { out, escape: escape.unwrap_or(Escape::Print), db: 0, list_index: 0 }
    }
    fn write_dbstr(&mut self) {
        let s = format!("db={} ", self.db);
        w(self.out, s.as_bytes());
    }
    fn write_key(&mut self, k: &RdbValue) {
        let b = apply_escape_bytes(k, self.escape, true);
        w(self.out, &b);
    }
    fn write_val(&mut self, v: &RdbValue) {
        let b = apply_escape_bytes(v, self.escape, false);
        w(self.out, &b);
    }
}

impl<'a> RdbCallback for DiffCallback<'a> {
    fn start_database(&mut self, db: u32) { self.db = db; }
    fn set(&mut self, key: &RdbValue, value: &RdbValue, _expiry: ExpiryMicros, _info: &KeyInfo) {
        self.write_dbstr();
        self.write_key(key);
        w(self.out, b" -> ");
        self.write_val(value);
        w(self.out, b"\r\n");
    }
    fn hset(&mut self, key: &RdbValue, field: &RdbValue, value: &RdbValue) {
        self.write_dbstr();
        self.write_key(key);
        w(self.out, b" . ");
        self.write_key(field);
        w(self.out, b" -> ");
        self.write_val(value);
        w(self.out, b"\r\n");
    }
    fn sadd(&mut self, key: &RdbValue, member: &RdbValue) {
        self.write_dbstr();
        self.write_key(key);
        w(self.out, b" { ");
        self.write_val(member);
        w(self.out, b" }\r\n");
    }
    fn start_list(&mut self, _key: &RdbValue, _expiry: ExpiryMicros, _info: &KeyInfo) {
        self.list_index = 0;
    }
    fn rpush(&mut self, key: &RdbValue, value: &RdbValue) {
        self.write_dbstr();
        self.write_key(key);
        let s = format!("[{}]", self.list_index);
        w(self.out, s.as_bytes());
        w(self.out, b" -> ");
        self.write_val(value);
        w(self.out, b"\r\n");
        self.list_index += 1;
    }
    fn zadd(&mut self, key: &RdbValue, score: f64, member: &RdbValue) {
        self.write_dbstr();
        self.write_key(key);
        w(self.out, b" -> {");
        self.write_val(member);
        w(self.out, b", score=");
        let score_v = RdbValue::Bytes(python_float_str(score).into_bytes());
        self.write_val(&score_v);
        w(self.out, b"}\r\n");
    }
    fn end_stream(&mut self, key: &RdbValue, items: u64, _last: &str, _groups: &[StreamGroup]) {
        self.write_dbstr();
        self.write_key(key);
        let s = format!(" -> stream-items={}\r\n", items);
        w(self.out, s.as_bytes());
    }
    fn start_module(&mut self, key: Option<&RdbValue>, name: &str, _expiry: ExpiryMicros, _info: &KeyInfo) -> bool {
        self.write_dbstr();
        match key {
            Some(k) => self.write_key(k),
            None => self.write_key(&RdbValue::Bytes(b"__aux__".to_vec())),
        }
        let s = format!(" -> module-name={}\r\n", name);
        w(self.out, s.as_bytes());
        false
    }
}

// ---------- Protocol ----------

pub struct ProtocolCallback<'a> {
    out: &'a mut dyn Write,
    escape: Escape,
    emit_expire: bool,
    amend_expire_secs: i64,
    expires: HashMap<Vec<u8>, i64>,
}

impl<'a> ProtocolCallback<'a> {
    pub fn new(out: &'a mut dyn Write, escape: Option<Escape>, emit_expire: bool, amend_expire_secs: i64) -> Self {
        Self {
            out,
            escape: escape.unwrap_or(Escape::Raw),
            emit_expire,
            amend_expire_secs,
            expires: HashMap::new(),
        }
    }

    fn emit_v(&mut self, args: &[&RdbValue]) {
        let header = format!("*{}\r\n", args.len());
        w(self.out, header.as_bytes());
        for a in args {
            let escaped = apply_escape_bytes(a, self.escape, false);
            let len_line = format!("${}\r\n", escaped.len());
            w(self.out, len_line.as_bytes());
            w(self.out, &escaped);
            w(self.out, b"\r\n");
        }
    }

    fn pre_expiry(&mut self, key: &RdbValue, expiry: ExpiryMicros) {
        if !self.emit_expire { return; }
        if let Some(us) = expiry {
            // Python: amend_expire is only added when amend_expire > 0.
            let amend = if self.amend_expire_secs > 0 { self.amend_expire_secs } else { 0 };
            let secs = us.div_euclid(1_000_000) + amend;
            let kb = key.to_ascii_bytes().into_owned();
            self.expires.insert(kb, secs);
        }
    }
    fn post_expiry(&mut self, key: &RdbValue) {
        let kb = key.to_ascii_bytes().into_owned();
        if let Some(secs) = self.expires.remove(&kb) {
            let key_v = RdbValue::Bytes(kb);
            let secs_v = RdbValue::Int(secs);
            let cmd = RdbValue::Bytes(b"EXPIREAT".to_vec());
            self.emit_v(&[&cmd, &key_v, &secs_v]);
        }
    }
}

impl<'a> RdbCallback for ProtocolCallback<'a> {
    fn start_database(&mut self, db: u32) {
        self.expires.clear();
        let cmd = RdbValue::Bytes(b"SELECT".to_vec());
        let dbv = RdbValue::Int(db as i64);
        self.emit_v(&[&cmd, &dbv]);
    }
    fn set(&mut self, key: &RdbValue, value: &RdbValue, expiry: ExpiryMicros, _info: &KeyInfo) {
        self.pre_expiry(key, expiry);
        let cmd = RdbValue::Bytes(b"SET".to_vec());
        self.emit_v(&[&cmd, key, value]);
        self.post_expiry(key);
    }
    fn start_hash(&mut self, key: &RdbValue, _len: u64, expiry: ExpiryMicros, _info: &KeyInfo) {
        self.pre_expiry(key, expiry);
    }
    fn hset(&mut self, key: &RdbValue, field: &RdbValue, value: &RdbValue) {
        let cmd = RdbValue::Bytes(b"HSET".to_vec());
        self.emit_v(&[&cmd, key, field, value]);
    }
    fn end_hash(&mut self, key: &RdbValue) { self.post_expiry(key); }
    fn start_set(&mut self, key: &RdbValue, _card: u64, expiry: ExpiryMicros, _info: &KeyInfo) {
        self.pre_expiry(key, expiry);
    }
    fn sadd(&mut self, key: &RdbValue, member: &RdbValue) {
        let cmd = RdbValue::Bytes(b"SADD".to_vec());
        self.emit_v(&[&cmd, key, member]);
    }
    fn end_set(&mut self, key: &RdbValue) { self.post_expiry(key); }
    fn start_list(&mut self, key: &RdbValue, expiry: ExpiryMicros, _info: &KeyInfo) {
        self.pre_expiry(key, expiry);
    }
    fn rpush(&mut self, key: &RdbValue, value: &RdbValue) {
        let cmd = RdbValue::Bytes(b"RPUSH".to_vec());
        self.emit_v(&[&cmd, key, value]);
    }
    fn end_list(&mut self, key: &RdbValue, _info: &KeyInfo) { self.post_expiry(key); }
    fn start_sorted_set(&mut self, key: &RdbValue, _len: u64, expiry: ExpiryMicros, _info: &KeyInfo) {
        self.pre_expiry(key, expiry);
    }
    fn zadd(&mut self, key: &RdbValue, score: f64, member: &RdbValue) {
        let cmd = RdbValue::Bytes(b"ZADD".to_vec());
        let score_v = RdbValue::Bytes(python_float_str(score).into_bytes());
        self.emit_v(&[&cmd, key, &score_v, member]);
    }
    fn end_sorted_set(&mut self, key: &RdbValue) { self.post_expiry(key); }
}

// ---------- KeysOnly ----------

pub struct KeysOnlyCallback<'a> {
    out: &'a mut dyn Write,
    escape: Escape,
}

impl<'a> KeysOnlyCallback<'a> {
    pub fn new(out: &'a mut dyn Write, escape: Option<Escape>) -> Self {
        Self { out, escape: escape.unwrap_or(Escape::Raw) }
    }
    fn keyout(&mut self, k: &RdbValue) {
        let bytes = apply_escape_bytes(k, self.escape, true);
        w(self.out, &bytes);
        w(self.out, b"\n");
    }
}

impl<'a> RdbCallback for KeysOnlyCallback<'a> {
    fn set(&mut self, key: &RdbValue, _v: &RdbValue, _e: ExpiryMicros, _i: &KeyInfo) { self.keyout(key); }
    fn start_hash(&mut self, key: &RdbValue, _l: u64, _e: ExpiryMicros, _i: &KeyInfo) { self.keyout(key); }
    fn hset(&mut self, key: &RdbValue, _f: &RdbValue, _v: &RdbValue) { self.keyout(key); }
    fn start_set(&mut self, key: &RdbValue, _c: u64, _e: ExpiryMicros, _i: &KeyInfo) { self.keyout(key); }
    fn sadd(&mut self, key: &RdbValue, _m: &RdbValue) { self.keyout(key); }
    fn start_list(&mut self, key: &RdbValue, _e: ExpiryMicros, _i: &KeyInfo) { self.keyout(key); }
    fn rpush(&mut self, key: &RdbValue, _v: &RdbValue) { self.keyout(key); }
    fn start_sorted_set(&mut self, key: &RdbValue, _l: u64, _e: ExpiryMicros, _i: &KeyInfo) { self.keyout(key); }
    fn zadd(&mut self, key: &RdbValue, _s: f64, _m: &RdbValue) { self.keyout(key); }
    fn start_stream(&mut self, key: &RdbValue, _l: u64, _e: ExpiryMicros, _i: &KeyInfo) { self.keyout(key); }
    fn start_module(&mut self, key: Option<&RdbValue>, _n: &str, _e: ExpiryMicros, _i: &KeyInfo) -> bool {
        if let Some(k) = key { self.keyout(k); }
        false
    }
}

// ---------- KeyValsOnly ----------

pub struct KeyValsOnlyCallback<'a> {
    out: &'a mut dyn Write,
    escape: Escape,
    is_first_key: bool,
    elements_in_key: u64,
    element_index: u64,
}

impl<'a> KeyValsOnlyCallback<'a> {
    pub fn new(out: &'a mut dyn Write, escape: Option<Escape>) -> Self {
        Self {
            out,
            escape: escape.unwrap_or(Escape::Raw),
            is_first_key: true,
            elements_in_key: 0,
            element_index: 0,
        }
    }
    fn write_key(&mut self, k: &RdbValue) {
        let b = apply_escape_bytes(k, self.escape, true);
        w(self.out, &b);
    }
    fn write_val(&mut self, v: &RdbValue) {
        let b = apply_escape_bytes(v, self.escape, false);
        w(self.out, &b);
    }
    fn write_score(&mut self, s: f64) {
        let v = RdbValue::Bytes(python_float_str(s).into_bytes());
        self.write_val(&v);
    }
    fn start_key(&mut self, length: u64) {
        if !self.is_first_key { w(self.out, b","); }
        w(self.out, b"\r\n");
        self.is_first_key = false;
        self.elements_in_key = length;
        self.element_index = 0;
    }
    fn write_comma(&mut self) {
        if 0 < self.element_index && self.element_index < self.elements_in_key {
            w(self.out, b",");
        }
        self.element_index += 1;
    }
}

impl<'a> RdbCallback for KeyValsOnlyCallback<'a> {
    fn start_database(&mut self, _db: u32) { self.is_first_key = true; }
    fn set(&mut self, key: &RdbValue, value: &RdbValue, _e: ExpiryMicros, _i: &KeyInfo) {
        self.start_key(0);
        self.write_key(key);
        w(self.out, b" ");
        self.write_val(value);
    }
    fn start_hash(&mut self, key: &RdbValue, length: u64, _e: ExpiryMicros, _i: &KeyInfo) {
        self.start_key(length);
        self.write_key(key);
        w(self.out, b" ");
    }
    fn hset(&mut self, _key: &RdbValue, field: &RdbValue, value: &RdbValue) {
        self.write_comma();
        self.write_key(field);
        w(self.out, b" ");
        self.write_val(value);
    }
    fn start_set(&mut self, key: &RdbValue, card: u64, _e: ExpiryMicros, _i: &KeyInfo) {
        self.start_key(card);
        self.write_key(key);
        w(self.out, b" ");
    }
    fn sadd(&mut self, _key: &RdbValue, member: &RdbValue) {
        self.write_comma();
        self.write_val(member);
    }
    fn start_list(&mut self, key: &RdbValue, _e: ExpiryMicros, _i: &KeyInfo) {
        self.start_key(0);
        self.write_key(key);
        w(self.out, b" ");
    }
    fn rpush(&mut self, _key: &RdbValue, value: &RdbValue) {
        self.elements_in_key += 1;
        self.write_comma();
        self.write_val(value);
    }
    fn start_sorted_set(&mut self, key: &RdbValue, length: u64, _e: ExpiryMicros, _i: &KeyInfo) {
        self.start_key(length);
        self.write_key(key);
        w(self.out, b" ");
    }
    fn zadd(&mut self, _key: &RdbValue, score: f64, member: &RdbValue) {
        self.write_comma();
        self.write_key(member);
        w(self.out, b" ");
        self.write_score(score);
    }
    fn start_stream(&mut self, key: &RdbValue, _l: u64, _e: ExpiryMicros, _i: &KeyInfo) {
        self.start_key(0);
        self.write_key(key);
        w(self.out, b" ");
    }
    fn start_module(&mut self, key: Option<&RdbValue>, _n: &str, _e: ExpiryMicros, _i: &KeyInfo) -> bool {
        if let Some(k) = key {
            self.start_key(0);
            self.write_key(k);
            w(self.out, b" ");
        }
        false
    }
}
