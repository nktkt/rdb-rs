use std::fs::File;
use std::io::{self, BufReader, Cursor, Read};
use std::path::Path;

use crate::callback::{ExpiryMicros, KeyInfo, RdbCallback, StreamConsumer, StreamGroup, StreamGroupPending};
use crate::filter::Filter;
use crate::lzf;
use crate::value::RdbValue;

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("invalid magic; expected REDIS")]
    InvalidMagic,
    #[error("invalid rdb version: {0}")]
    InvalidVersion(u32),
    #[error("invalid string encoding (length-byte 0x{0:02X})")]
    InvalidStringEncoding(u8),
    #[error("invalid object type {0}")]
    InvalidObjectType(u8),
    #[error("invalid module opcode {0}")]
    InvalidModuleOpcode(u64),
    #[error("ziplist: unexpected entry header 0x{0:02X}")]
    InvalidZiplistEntry(u8),
    #[error("ziplist: missing end marker, got 0x{0:02X}")]
    ZiplistMissingEnd(u8),
    #[error("zipmap: unexpected end")]
    ZipmapEnd,
    #[error("lzf: {0}")]
    Lzf(String),
    #[error("module type 6 unsupported")]
    LegacyModuleUnsupported,
    #[error("invalid intset encoding {0}")]
    InvalidIntsetEncoding(u32),
}

const REDIS_RDB_6BITLEN: u8 = 0;
const REDIS_RDB_14BITLEN: u8 = 1;
const REDIS_RDB_ENCVAL: u8 = 3;
const REDIS_RDB_32BITLEN: u8 = 0x80;
const REDIS_RDB_64BITLEN: u8 = 0x81;

const REDIS_RDB_ENC_INT8: u32 = 0;
const REDIS_RDB_ENC_INT16: u32 = 1;
const REDIS_RDB_ENC_INT32: u32 = 2;
const REDIS_RDB_ENC_LZF: u32 = 3;

const OPCODE_MODULE_AUX: u8 = 247;
const OPCODE_IDLE: u8 = 248;
const OPCODE_FREQ: u8 = 249;
const OPCODE_AUX: u8 = 250;
const OPCODE_RESIZEDB: u8 = 251;
const OPCODE_EXPIRETIME_MS: u8 = 252;
const OPCODE_EXPIRETIME: u8 = 253;
const OPCODE_SELECTDB: u8 = 254;
const OPCODE_EOF: u8 = 255;

const TYPE_STRING: u8 = 0;
const TYPE_LIST: u8 = 1;
const TYPE_SET: u8 = 2;
const TYPE_ZSET: u8 = 3;
const TYPE_HASH: u8 = 4;
const TYPE_ZSET_2: u8 = 5;
const TYPE_MODULE: u8 = 6;
const TYPE_MODULE_2: u8 = 7;
const TYPE_HASH_ZIPMAP: u8 = 9;
const TYPE_LIST_ZIPLIST: u8 = 10;
const TYPE_SET_INTSET: u8 = 11;
const TYPE_ZSET_ZIPLIST: u8 = 12;
const TYPE_HASH_ZIPLIST: u8 = 13;
const TYPE_LIST_QUICKLIST: u8 = 14;
const TYPE_STREAM_LISTPACKS: u8 = 15;

const MOD_OPC_EOF: u64 = 0;
const MOD_OPC_SINT: u64 = 1;
const MOD_OPC_UINT: u64 = 2;
const MOD_OPC_FLOAT: u64 = 3;
const MOD_OPC_DOUBLE: u64 = 4;
const MOD_OPC_STRING: u64 = 5;

const CAP_SECONDS: i64 = 221_925_052_800;

/// Result of length-with-encoding read.
#[derive(Debug, Clone, Copy)]
struct LengthEnc { length: u64, is_encoded: bool }

pub struct RdbParser<C: RdbCallback> {
    callback: C,
    filter: Filter,
    rdb_version: u32,
}

impl<C: RdbCallback> RdbParser<C> {
    pub fn new(callback: C) -> Self {
        Self { callback, filter: Filter::default(), rdb_version: 0 }
    }
    pub fn with_filter(callback: C, filter: Filter) -> Self {
        Self { callback, filter, rdb_version: 0 }
    }

    pub fn into_callback(self) -> C { self.callback }
    pub fn callback(&self) -> &C { &self.callback }

    pub fn parse_path<P: AsRef<Path>>(&mut self, path: P) -> Result<(), ParseError> {
        let f = File::open(path)?;
        let mut reader = BufReader::new(f);
        self.parse(&mut reader)
    }

    pub fn parse<R: Read>(&mut self, r: &mut R) -> Result<(), ParseError> {
        let mut magic = [0u8; 5];
        r.read_exact(&mut magic)?;
        if &magic != b"REDIS" { return Err(ParseError::InvalidMagic); }
        let mut ver = [0u8; 4];
        r.read_exact(&mut ver)?;
        let version = std::str::from_utf8(&ver).map_err(|_| ParseError::InvalidVersion(0))?;
        let version: u32 = version.trim().parse().map_err(|_| ParseError::InvalidVersion(0))?;
        if !(1..=11).contains(&version) {
            return Err(ParseError::InvalidVersion(version));
        }
        self.rdb_version = version;
        self.callback.start_rdb();

        let mut db_number: u32 = 0;
        let mut is_first_database = true;

        loop {
            let mut expiry: ExpiryMicros = None;
            let mut idle: Option<u64> = None;
            let mut freq: Option<u8> = None;

            let mut data_type = read_u8(r)?;

            if data_type == OPCODE_EXPIRETIME_MS {
                let ms = read_u64_le(r)?;
                expiry = Some(clamp_micros((ms as i64).saturating_mul(1000)));
                data_type = read_u8(r)?;
            } else if data_type == OPCODE_EXPIRETIME {
                let secs = read_u32_le(r)? as i64;
                expiry = Some(clamp_micros(secs.saturating_mul(1_000_000)));
                data_type = read_u8(r)?;
            }

            if data_type == OPCODE_IDLE {
                idle = Some(read_length(r)?);
                data_type = read_u8(r)?;
            }
            if data_type == OPCODE_FREQ {
                freq = Some(read_u8(r)?);
                data_type = read_u8(r)?;
            }

            match data_type {
                OPCODE_SELECTDB => {
                    if !is_first_database {
                        self.callback.end_database(db_number);
                    }
                    is_first_database = false;
                    db_number = read_length(r)? as u32;
                    self.callback.start_database(db_number);
                }
                OPCODE_AUX => {
                    let k = read_string(r)?;
                    let v = read_string(r)?;
                    if self.callback.aux_field(&k, &v) { break; }
                }
                OPCODE_RESIZEDB => {
                    let db_size = read_length(r)?;
                    let expire_size = read_length(r)?;
                    self.callback.db_size(db_size, expire_size);
                }
                OPCODE_MODULE_AUX => {
                    self.read_module(r, None, expiry, idle, freq)?;
                }
                OPCODE_EOF => {
                    self.callback.end_database(db_number);
                    self.callback.end_rdb();
                    if self.rdb_version >= 5 {
                        let mut crc = [0u8; 8];
                        r.read_exact(&mut crc)?;
                    }
                    break;
                }
                _ => {
                    // key/value record
                    if !self.filter.matches(db_number, None, None) {
                        // skip key + value
                        skip_string(r)?;
                        skip_object(r, data_type)?;
                    } else {
                        let key = read_string(r)?;
                        let key_bytes = key.to_ascii_bytes();
                        if self.filter.matches(db_number, Some(&key_bytes), Some(data_type)) {
                            let info = KeyInfo { idle, freq, ..Default::default() };
                            self.read_object(r, data_type, &key, expiry, info)?;
                        } else {
                            skip_object(r, data_type)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn read_object<R: Read>(
        &mut self,
        r: &mut R,
        data_type: u8,
        key: &RdbValue,
        expiry: ExpiryMicros,
        mut info: KeyInfo,
    ) -> Result<(), ParseError> {
        match data_type {
            TYPE_STRING => {
                info.encoding = "string";
                let v = read_string(r)?;
                self.callback.set(key, &v, expiry, &info);
            }
            TYPE_LIST => {
                info.encoding = "linkedlist";
                let length = read_length(r)?;
                self.callback.start_list(key, expiry, &info);
                for _ in 0..length {
                    let v = read_string(r)?;
                    self.callback.rpush(key, &v);
                }
                let end_info = KeyInfo { encoding: "linkedlist", ..Default::default() };
                self.callback.end_list(key, &end_info);
            }
            TYPE_SET => {
                info.encoding = "hashtable";
                let length = read_length(r)?;
                self.callback.start_set(key, length, expiry, &info);
                for _ in 0..length {
                    let v = read_string(r)?;
                    self.callback.sadd(key, &v);
                }
                self.callback.end_set(key);
            }
            TYPE_ZSET | TYPE_ZSET_2 => {
                info.encoding = "skiplist";
                let length = read_length(r)?;
                self.callback.start_sorted_set(key, length, expiry, &info);
                for _ in 0..length {
                    let member = read_string(r)?;
                    let score = if data_type == TYPE_ZSET_2 {
                        read_f64_le(r)?
                    } else {
                        read_legacy_float(r)?
                    };
                    self.callback.zadd(key, score, &member);
                }
                self.callback.end_sorted_set(key);
            }
            TYPE_HASH => {
                info.encoding = "hashtable";
                let length = read_length(r)?;
                self.callback.start_hash(key, length, expiry, &info);
                for _ in 0..length {
                    let f = read_string(r)?;
                    let v = read_string(r)?;
                    self.callback.hset(key, &f, &v);
                }
                self.callback.end_hash(key);
            }
            TYPE_HASH_ZIPMAP => {
                let raw = read_string_bytes(r)?;
                info.encoding = "zipmap";
                info.sizeof_value = Some(raw.len());
                let mut cur = Cursor::new(&raw[..]);
                let num_entries_byte = read_u8(&mut cur)?;
                self.callback.start_hash(key, num_entries_byte as u64, expiry, &info);
                loop {
                    match read_zipmap_next_length(&mut cur)? {
                        None => break,
                        Some(klen) => {
                            let mut kbuf = vec![0u8; klen];
                            cur.read_exact(&mut kbuf)?;
                            let vlen = read_zipmap_next_length(&mut cur)?.ok_or(ParseError::ZipmapEnd)?;
                            let free = read_u8(&mut cur)?;
                            let mut vbuf = vec![0u8; vlen];
                            cur.read_exact(&mut vbuf)?;
                            // try to parse as int
                            let value = match std::str::from_utf8(&vbuf).ok().and_then(|s| s.parse::<i64>().ok()) {
                                Some(i) => RdbValue::Int(i),
                                None => RdbValue::Bytes(vbuf),
                            };
                            // skip `free` padding bytes
                            let mut pad = vec![0u8; free as usize];
                            cur.read_exact(&mut pad)?;
                            self.callback.hset(key, &RdbValue::Bytes(kbuf), &value);
                        }
                    }
                }
                self.callback.end_hash(key);
            }
            TYPE_LIST_ZIPLIST => {
                let raw = read_string_bytes(r)?;
                info.encoding = "ziplist";
                info.sizeof_value = Some(raw.len());
                self.callback.start_list(key, expiry, &info);
                let mut cur = Cursor::new(&raw[..]);
                let _zlbytes = read_u32_le(&mut cur)?;
                let _tail = read_u32_le(&mut cur)?;
                let num_entries = read_u16_le(&mut cur)?;
                for _ in 0..num_entries {
                    let v = read_ziplist_entry(&mut cur)?;
                    self.callback.rpush(key, &v);
                }
                let end = read_u8(&mut cur)?;
                if end != 0xFF { return Err(ParseError::ZiplistMissingEnd(end)); }
                let end_info = KeyInfo { encoding: "ziplist", sizeof_value: Some(raw.len()), ..Default::default() };
                self.callback.end_list(key, &end_info);
            }
            TYPE_SET_INTSET => {
                let raw = read_string_bytes(r)?;
                let mut cur = Cursor::new(&raw[..]);
                let encoding = read_u32_le(&mut cur)?;
                let length = read_u32_le(&mut cur)? as u64;
                let mut info = info;
                info.encoding = "intset";
                info.sizeof_value = Some(raw.len());
                self.callback.start_set(key, length, expiry, &info);
                for _ in 0..length {
                    let n: i64 = match encoding {
                        2 => read_i16_le(&mut cur)? as i64,
                        4 => read_i32_le(&mut cur)? as i64,
                        8 => read_i64_le(&mut cur)?,
                        e => return Err(ParseError::InvalidIntsetEncoding(e)),
                    };
                    self.callback.sadd(key, &RdbValue::Int(n));
                }
                self.callback.end_set(key);
            }
            TYPE_ZSET_ZIPLIST => {
                let raw = read_string_bytes(r)?;
                let mut info = info;
                info.encoding = "ziplist";
                info.sizeof_value = Some(raw.len());
                let mut cur = Cursor::new(&raw[..]);
                let _zlbytes = read_u32_le(&mut cur)?;
                let _tail = read_u32_le(&mut cur)?;
                let num_entries = read_u16_le(&mut cur)?;
                let pair_count = num_entries / 2;
                self.callback.start_sorted_set(key, pair_count as u64, expiry, &info);
                for _ in 0..pair_count {
                    let member = read_ziplist_entry(&mut cur)?;
                    let score_v = read_ziplist_entry(&mut cur)?;
                    let score = match &score_v {
                        RdbValue::Int(i) => *i as f64,
                        RdbValue::Bytes(b) => std::str::from_utf8(b).ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(f64::NAN),
                    };
                    self.callback.zadd(key, score, &member);
                }
                let end = read_u8(&mut cur)?;
                if end != 0xFF { return Err(ParseError::ZiplistMissingEnd(end)); }
                self.callback.end_sorted_set(key);
            }
            TYPE_HASH_ZIPLIST => {
                let raw = read_string_bytes(r)?;
                let mut info = info;
                info.encoding = "ziplist";
                info.sizeof_value = Some(raw.len());
                let mut cur = Cursor::new(&raw[..]);
                let _zlbytes = read_u32_le(&mut cur)?;
                let _tail = read_u32_le(&mut cur)?;
                let num_entries = read_u16_le(&mut cur)?;
                let pair_count = num_entries / 2;
                self.callback.start_hash(key, pair_count as u64, expiry, &info);
                for _ in 0..pair_count {
                    let field = read_ziplist_entry(&mut cur)?;
                    let value = read_ziplist_entry(&mut cur)?;
                    self.callback.hset(key, &field, &value);
                }
                let end = read_u8(&mut cur)?;
                if end != 0xFF { return Err(ParseError::ZiplistMissingEnd(end)); }
                self.callback.end_hash(key);
            }
            TYPE_LIST_QUICKLIST => {
                let count = read_length(r)?;
                let mut info = info;
                info.encoding = "quicklist";
                info.zips = Some(count);
                self.callback.start_list(key, expiry, &info);
                let mut total_size = 0usize;
                for _ in 0..count {
                    let raw = read_string_bytes(r)?;
                    total_size += raw.len();
                    let mut cur = Cursor::new(&raw[..]);
                    let _zlbytes = read_u32_le(&mut cur)?;
                    let _tail = read_u32_le(&mut cur)?;
                    let num_entries = read_u16_le(&mut cur)?;
                    for _ in 0..num_entries {
                        let v = read_ziplist_entry(&mut cur)?;
                        self.callback.rpush(key, &v);
                    }
                    let end = read_u8(&mut cur)?;
                    if end != 0xFF { return Err(ParseError::ZiplistMissingEnd(end)); }
                }
                let end_info = KeyInfo {
                    encoding: "quicklist",
                    zips: Some(count),
                    sizeof_value: Some(total_size),
                    ..Default::default()
                };
                self.callback.end_list(key, &end_info);
            }
            TYPE_STREAM_LISTPACKS => {
                self.read_stream(r, key, expiry, info)?;
            }
            TYPE_MODULE => return Err(ParseError::LegacyModuleUnsupported),
            TYPE_MODULE_2 => {
                self.read_module(r, Some(key.clone()), expiry, info.idle, info.freq)?;
            }
            t => return Err(ParseError::InvalidObjectType(t)),
        }
        Ok(())
    }

    fn read_stream<R: Read>(
        &mut self,
        r: &mut R,
        key: &RdbValue,
        expiry: ExpiryMicros,
        info: KeyInfo,
    ) -> Result<(), ParseError> {
        let listpacks = read_length(r)?;
        let mut start_info = info;
        start_info.encoding = "listpack";
        self.callback.start_stream(key, listpacks, expiry, &start_info);
        for _ in 0..listpacks {
            let entry_id = read_string_bytes(r)?;
            let data = read_string_bytes(r)?;
            self.callback.stream_listpack(key, &entry_id, &data);
        }
        let items = read_length(r)?;
        let last_ms = read_length(r)?;
        let last_seq = read_length(r)?;
        let last_entry_id = format!("{}-{}", last_ms, last_seq);
        let cgroups = read_length(r)?;
        let mut groups = Vec::new();
        for _ in 0..cgroups {
            let cgname = read_string_bytes(r)?;
            let cg_last_ms = read_length(r)?;
            let cg_last_seq = read_length(r)?;
            let cg_last_id = format!("{}-{}", cg_last_ms, cg_last_seq);
            let pending = read_length(r)?;
            let mut pels = Vec::new();
            for _ in 0..pending {
                let mut eid = [0u8; 16];
                r.read_exact(&mut eid)?;
                let dt = read_u64_le(r)?;
                let dc = read_length(r)?;
                pels.push(StreamGroupPending { id: eid, delivery_time_ms: dt, delivery_count: dc });
            }
            let consumers_count = read_length(r)?;
            let mut consumers = Vec::new();
            for _ in 0..consumers_count {
                let cname = read_string_bytes(r)?;
                let seen = read_u64_le(r)?;
                let cpending = read_length(r)?;
                let mut cpels = Vec::new();
                for _ in 0..cpending {
                    let mut eid = [0u8; 16];
                    r.read_exact(&mut eid)?;
                    cpels.push(eid);
                }
                consumers.push(StreamConsumer { name: cname, seen_time_ms: seen, pending_ids: cpels });
            }
            groups.push(StreamGroup { name: cgname, last_entry_id: cg_last_id, pending: pels, consumers });
        }
        self.callback.end_stream(key, items, &last_entry_id, &groups);
        Ok(())
    }

    fn read_module<R: Read>(
        &mut self,
        r: &mut R,
        key: Option<RdbValue>,
        expiry: ExpiryMicros,
        idle: Option<u64>,
        freq: Option<u8>,
    ) -> Result<(), ParseError> {
        let LengthEnc { length, .. } = read_length_with_encoding(r)?;
        let module_name = decode_module_id(length);
        let info = KeyInfo { idle, freq, ..Default::default() };
        let _record = self.callback.start_module(key.as_ref(), &module_name, expiry, &info);
        // The Python parser records bytes when start_module returns truthy. Our parser
        // doesn't currently re-tee bytes for module recording — the buffer arg to
        // end_module will always be None. (No callback in this port uses it.)
        loop {
            let opcode = read_length(r)?;
            if opcode == MOD_OPC_EOF { break; }
            let data: RdbValue = match opcode {
                MOD_OPC_SINT | MOD_OPC_UINT => RdbValue::Int(read_length(r)? as i64),
                MOD_OPC_FLOAT => {
                    let f = read_f32_le(r)?;
                    RdbValue::Bytes(f.to_string().into_bytes())
                }
                MOD_OPC_DOUBLE => {
                    let f = read_f64_le(r)?;
                    RdbValue::Bytes(f.to_string().into_bytes())
                }
                MOD_OPC_STRING => read_string(r)?,
                o => return Err(ParseError::InvalidModuleOpcode(o)),
            };
            self.callback.handle_module_data(key.as_ref(), opcode, &data);
        }
        self.callback.end_module(key.as_ref(), 0, None);
        Ok(())
    }
}

// ---------- Reading helpers ----------

fn read_u8<R: Read>(r: &mut R) -> Result<u8, io::Error> {
    let mut b = [0u8; 1]; r.read_exact(&mut b)?; Ok(b[0])
}
fn read_i8<R: Read>(r: &mut R) -> Result<i8, io::Error> { Ok(read_u8(r)? as i8) }
fn read_u16_le<R: Read>(r: &mut R) -> Result<u16, io::Error> {
    let mut b = [0u8; 2]; r.read_exact(&mut b)?; Ok(u16::from_le_bytes(b))
}
fn read_i16_le<R: Read>(r: &mut R) -> Result<i16, io::Error> { Ok(read_u16_le(r)? as i16) }
fn read_u32_le<R: Read>(r: &mut R) -> Result<u32, io::Error> {
    let mut b = [0u8; 4]; r.read_exact(&mut b)?; Ok(u32::from_le_bytes(b))
}
fn read_i32_le<R: Read>(r: &mut R) -> Result<i32, io::Error> { Ok(read_u32_le(r)? as i32) }
fn read_u32_be<R: Read>(r: &mut R) -> Result<u32, io::Error> {
    let mut b = [0u8; 4]; r.read_exact(&mut b)?; Ok(u32::from_be_bytes(b))
}
fn read_u64_le<R: Read>(r: &mut R) -> Result<u64, io::Error> {
    let mut b = [0u8; 8]; r.read_exact(&mut b)?; Ok(u64::from_le_bytes(b))
}
fn read_i64_le<R: Read>(r: &mut R) -> Result<i64, io::Error> { Ok(read_u64_le(r)? as i64) }
fn read_u64_be<R: Read>(r: &mut R) -> Result<u64, io::Error> {
    let mut b = [0u8; 8]; r.read_exact(&mut b)?; Ok(u64::from_be_bytes(b))
}
fn read_f32_le<R: Read>(r: &mut R) -> Result<f32, io::Error> {
    Ok(f32::from_bits(read_u32_le(r)?))
}
fn read_f64_le<R: Read>(r: &mut R) -> Result<f64, io::Error> {
    Ok(f64::from_bits(read_u64_le(r)?))
}

fn clamp_micros(us: i64) -> i64 {
    let cap = CAP_SECONDS.saturating_mul(1_000_000);
    if us > cap { cap } else { us }
}

fn read_length_with_encoding<R: Read>(r: &mut R) -> Result<LengthEnc, ParseError> {
    let b = read_u8(r)?;
    let top2 = (b & 0xC0) >> 6;
    match top2 {
        REDIS_RDB_ENCVAL => Ok(LengthEnc { length: (b & 0x3F) as u64, is_encoded: true }),
        REDIS_RDB_6BITLEN => Ok(LengthEnc { length: (b & 0x3F) as u64, is_encoded: false }),
        REDIS_RDB_14BITLEN => {
            let b1 = read_u8(r)?;
            let len = (((b & 0x3F) as u64) << 8) | (b1 as u64);
            Ok(LengthEnc { length: len, is_encoded: false })
        }
        2 => {
            if b == REDIS_RDB_32BITLEN {
                Ok(LengthEnc { length: read_u32_be(r)? as u64, is_encoded: false })
            } else if b == REDIS_RDB_64BITLEN {
                Ok(LengthEnc { length: read_u64_be(r)?, is_encoded: false })
            } else {
                Err(ParseError::InvalidStringEncoding(b))
            }
        }
        _ => unreachable!(),
    }
}

fn read_length<R: Read>(r: &mut R) -> Result<u64, ParseError> {
    Ok(read_length_with_encoding(r)?.length)
}

fn read_string<R: Read>(r: &mut R) -> Result<RdbValue, ParseError> {
    let LengthEnc { length, is_encoded } = read_length_with_encoding(r)?;
    if is_encoded {
        match length as u32 {
            REDIS_RDB_ENC_INT8 => Ok(RdbValue::Int(read_i8(r)? as i64)),
            REDIS_RDB_ENC_INT16 => Ok(RdbValue::Int(read_i16_le(r)? as i64)),
            REDIS_RDB_ENC_INT32 => Ok(RdbValue::Int(read_i32_le(r)? as i64)),
            REDIS_RDB_ENC_LZF => {
                let clen = read_length(r)? as usize;
                let ulen = read_length(r)? as usize;
                let mut buf = vec![0u8; clen];
                r.read_exact(&mut buf)?;
                let dec = lzf::decompress(&buf, ulen).map_err(ParseError::Lzf)?;
                Ok(RdbValue::Bytes(dec))
            }
            other => Err(ParseError::InvalidStringEncoding(other as u8)),
        }
    } else {
        let mut buf = vec![0u8; length as usize];
        r.read_exact(&mut buf)?;
        Ok(RdbValue::Bytes(buf))
    }
}

/// Read string but always return raw bytes (collapsing int encodings to ASCII).
fn read_string_bytes<R: Read>(r: &mut R) -> Result<Vec<u8>, ParseError> {
    Ok(match read_string(r)? {
        RdbValue::Bytes(b) => b,
        RdbValue::Int(i) => i.to_string().into_bytes(),
    })
}

fn skip_string<R: Read>(r: &mut R) -> Result<(), ParseError> {
    let LengthEnc { length, is_encoded } = read_length_with_encoding(r)?;
    if is_encoded {
        match length as u32 {
            REDIS_RDB_ENC_INT8 => { let _ = read_u8(r)?; }
            REDIS_RDB_ENC_INT16 => { let _ = read_u16_le(r)?; }
            REDIS_RDB_ENC_INT32 => { let _ = read_u32_le(r)?; }
            REDIS_RDB_ENC_LZF => {
                let clen = read_length(r)? as usize;
                let _ulen = read_length(r)?;
                let mut buf = vec![0u8; clen];
                r.read_exact(&mut buf)?;
            }
            other => return Err(ParseError::InvalidStringEncoding(other as u8)),
        }
    } else {
        let mut buf = vec![0u8; length as usize];
        r.read_exact(&mut buf)?;
    }
    Ok(())
}

fn skip_object<R: Read>(r: &mut R, data_type: u8) -> Result<(), ParseError> {
    match data_type {
        TYPE_STRING => skip_string(r)?,
        TYPE_LIST | TYPE_SET => {
            let n = read_length(r)?;
            for _ in 0..n { skip_string(r)?; }
        }
        TYPE_ZSET => {
            let n = read_length(r)?;
            for _ in 0..n {
                skip_string(r)?;
                let dbl_len = read_u8(r)?;
                if dbl_len < 253 {
                    let mut buf = vec![0u8; dbl_len as usize];
                    r.read_exact(&mut buf)?;
                }
            }
        }
        TYPE_ZSET_2 => {
            let n = read_length(r)?;
            for _ in 0..n {
                skip_string(r)?;
                let _ = read_u64_le(r)?;
            }
        }
        TYPE_HASH => {
            let n = read_length(r)?;
            for _ in 0..n { skip_string(r)?; skip_string(r)?; }
        }
        TYPE_HASH_ZIPMAP | TYPE_LIST_ZIPLIST | TYPE_SET_INTSET | TYPE_ZSET_ZIPLIST | TYPE_HASH_ZIPLIST => {
            skip_string(r)?;
        }
        TYPE_LIST_QUICKLIST => {
            let n = read_length(r)?;
            for _ in 0..n { skip_string(r)?; }
        }
        TYPE_STREAM_LISTPACKS => {
            let listpacks = read_length(r)?;
            for _ in 0..listpacks { skip_string(r)?; skip_string(r)?; }
            let _items = read_length(r)?;
            let _ms = read_length(r)?;
            let _seq = read_length(r)?;
            let cgroups = read_length(r)?;
            for _ in 0..cgroups {
                skip_string(r)?;
                let _ = read_length(r)?;
                let _ = read_length(r)?;
                let pending = read_length(r)?;
                for _ in 0..pending {
                    let mut eid = [0u8; 16];
                    r.read_exact(&mut eid)?;
                    let _ = read_u64_le(r)?;
                    let _ = read_length(r)?;
                }
                let consumers = read_length(r)?;
                for _ in 0..consumers {
                    skip_string(r)?;
                    let _ = read_u64_le(r)?;
                    let cpending = read_length(r)?;
                    for _ in 0..cpending {
                        let mut eid = [0u8; 16];
                        r.read_exact(&mut eid)?;
                    }
                }
            }
        }
        TYPE_MODULE => return Err(ParseError::LegacyModuleUnsupported),
        TYPE_MODULE_2 => {
            let _ = read_length(r)?;
            loop {
                let opcode = read_length(r)?;
                if opcode == MOD_OPC_EOF { break; }
                match opcode {
                    MOD_OPC_SINT | MOD_OPC_UINT => { let _ = read_length(r)?; }
                    MOD_OPC_FLOAT => { let _ = read_u32_le(r)?; }
                    MOD_OPC_DOUBLE => { let _ = read_u64_le(r)?; }
                    MOD_OPC_STRING => { skip_string(r)?; }
                    o => return Err(ParseError::InvalidModuleOpcode(o)),
                }
            }
        }
        t => return Err(ParseError::InvalidObjectType(t)),
    }
    Ok(())
}

fn read_legacy_float<R: Read>(r: &mut R) -> Result<f64, ParseError> {
    let dbl_len = read_u8(r)?;
    match dbl_len {
        253 => Ok(f64::NAN),
        254 => Ok(f64::INFINITY),
        255 => Ok(f64::NEG_INFINITY),
        n => {
            let mut buf = vec![0u8; n as usize];
            r.read_exact(&mut buf)?;
            let s = std::str::from_utf8(&buf).unwrap_or("0");
            Ok(s.parse::<f64>().unwrap_or(0.0))
        }
    }
}

fn read_zipmap_next_length<R: Read>(r: &mut R) -> Result<Option<usize>, ParseError> {
    let n = read_u8(r)?;
    Ok(match n {
        n if n < 254 => Some(n as usize),
        254 => Some(read_u32_le(r)? as usize),
        255 => None,
        _ => unreachable!(),
    })
}

fn read_ziplist_entry(cur: &mut Cursor<&[u8]>) -> Result<RdbValue, ParseError> {
    let prev_length = read_u8(cur)?;
    if prev_length == 254 {
        let _ = read_u32_le(cur)?;
    }
    let header = read_u8(cur)?;
    let top2 = header & 0xC0;
    if top2 == 0x00 {
        let length = (header & 0x3F) as usize;
        let mut buf = vec![0u8; length];
        cur.read_exact(&mut buf)?;
        return Ok(RdbValue::Bytes(buf));
    }
    if top2 == 0x40 {
        let b1 = read_u8(cur)?;
        let length = (((header & 0x3F) as usize) << 8) | (b1 as usize);
        let mut buf = vec![0u8; length];
        cur.read_exact(&mut buf)?;
        return Ok(RdbValue::Bytes(buf));
    }
    if top2 == 0x80 {
        let length = read_u32_be(cur)? as usize;
        let mut buf = vec![0u8; length];
        cur.read_exact(&mut buf)?;
        return Ok(RdbValue::Bytes(buf));
    }
    let top4 = header & 0xF0;
    match top4 {
        0xC0 => Ok(RdbValue::Int(read_i16_le(cur)? as i64)),
        0xD0 => Ok(RdbValue::Int(read_i32_le(cur)? as i64)),
        0xE0 => Ok(RdbValue::Int(read_i64_le(cur)?)),
        _ => match header {
            0xF0 => {
                let b1 = read_u8(cur)?;
                let b2 = read_u8(cur)?;
                let b3 = read_u8(cur)?;
                let s = i32::from_le_bytes([0x30, b1, b2, b3]);
                Ok(RdbValue::Int((s >> 8) as i64))
            }
            0xFE => Ok(RdbValue::Int(read_i8(cur)? as i64)),
            n if (0xF1..=0xFD).contains(&n) => Ok(RdbValue::Int((n as i64) - 241)),
            _ => Err(ParseError::InvalidZiplistEntry(header)),
        },
    }
}

fn decode_module_id(mut module_id: u64) -> String {
    let charset: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut name = [b' '; 9];
    module_id >>= 10;
    for i in (0..9).rev() {
        name[i] = charset[(module_id & 63) as usize];
        module_id >>= 6;
    }
    String::from_utf8(name.to_vec()).unwrap()
}
