//! Structural tests mirroring redis-rdb-tools/tests/parser_tests.py.
//! Each test parses a fixture and verifies in-memory key/value structure.

use rdbtools::callback::{ExpiryMicros, KeyInfo, RdbCallback, StreamGroup};
use rdbtools::value::RdbValue;
use rdbtools::{Filter, RdbParser};
use std::collections::HashMap;
use std::path::PathBuf;
use regex::bytes::Regex;

fn fixture(name: &str) -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.pop();
    p.push("tests");
    p.push("fixtures");
    p.push(name);
    p
}

#[derive(Default, Debug)]
struct MockRedis {
    rdb_started: bool,
    rdb_ended: bool,
    databases: HashMap<u32, HashMap<RdbValue, ParsedValue>>,
    lengths: HashMap<u32, HashMap<RdbValue, u64>>,
    expiries: HashMap<u32, HashMap<RdbValue, i64>>,
    current_key: Option<RdbValue>,
}

#[derive(Debug, Clone, PartialEq)]
enum ParsedValue {
    Str(RdbValue),
    Hash(HashMap<RdbValue, RdbValue>),
    List(Vec<RdbValue>),
    Set(Vec<RdbValue>),
    Zset(Vec<(RdbValue, f64)>),
    Stream { items: u64, listpacks: u64 },
    Module { name: String },
}

impl MockRedis {
    fn db(&self, db: u32) -> &HashMap<RdbValue, ParsedValue> {
        self.databases.get(&db).unwrap()
    }
    fn db_mut(&mut self, db: u32) -> &mut HashMap<RdbValue, ParsedValue> {
        self.databases.entry(db).or_default()
    }
    fn current_db(&self) -> u32 {
        // last-inserted db key; tests track explicitly
        *self.databases.keys().last().unwrap_or(&0)
    }
}

#[derive(Default)]
struct MockCb {
    state: MockRedis,
    db_now: u32,
    list_buf: Vec<RdbValue>,
    set_buf: Vec<RdbValue>,
    hash_buf: HashMap<RdbValue, RdbValue>,
    zset_buf: Vec<(RdbValue, f64)>,
}

impl RdbCallback for MockCb {
    fn start_rdb(&mut self) { self.state.rdb_started = true; }
    fn end_rdb(&mut self) { self.state.rdb_ended = true; }
    fn start_database(&mut self, db: u32) {
        self.db_now = db;
        self.state.databases.entry(db).or_default();
        self.state.lengths.entry(db).or_default();
        self.state.expiries.entry(db).or_default();
    }
    fn set(&mut self, key: &RdbValue, value: &RdbValue, expiry: ExpiryMicros, _info: &KeyInfo) {
        let db = self.db_now;
        self.state.db_mut(db).insert(key.clone(), ParsedValue::Str(value.clone()));
        if let Some(us) = expiry {
            self.state.expiries.entry(db).or_default().insert(key.clone(), us);
        }
    }
    fn start_hash(&mut self, key: &RdbValue, length: u64, expiry: ExpiryMicros, _info: &KeyInfo) {
        self.hash_buf.clear();
        self.state.lengths.entry(self.db_now).or_default().insert(key.clone(), length);
        if let Some(us) = expiry {
            self.state.expiries.entry(self.db_now).or_default().insert(key.clone(), us);
        }
    }
    fn hset(&mut self, _key: &RdbValue, field: &RdbValue, value: &RdbValue) {
        self.hash_buf.insert(field.clone(), value.clone());
    }
    fn end_hash(&mut self, key: &RdbValue) {
        let db = self.db_now;
        let buf = std::mem::take(&mut self.hash_buf);
        self.state.db_mut(db).insert(key.clone(), ParsedValue::Hash(buf));
    }
    fn start_set(&mut self, key: &RdbValue, cardinality: u64, expiry: ExpiryMicros, _info: &KeyInfo) {
        self.set_buf.clear();
        self.state.lengths.entry(self.db_now).or_default().insert(key.clone(), cardinality);
        if let Some(us) = expiry {
            self.state.expiries.entry(self.db_now).or_default().insert(key.clone(), us);
        }
    }
    fn sadd(&mut self, _key: &RdbValue, member: &RdbValue) {
        self.set_buf.push(member.clone());
    }
    fn end_set(&mut self, key: &RdbValue) {
        let db = self.db_now;
        let buf = std::mem::take(&mut self.set_buf);
        self.state.db_mut(db).insert(key.clone(), ParsedValue::Set(buf));
    }
    fn start_list(&mut self, key: &RdbValue, expiry: ExpiryMicros, _info: &KeyInfo) {
        self.list_buf.clear();
        if let Some(us) = expiry {
            self.state.expiries.entry(self.db_now).or_default().insert(key.clone(), us);
        }
    }
    fn rpush(&mut self, _key: &RdbValue, value: &RdbValue) {
        self.list_buf.push(value.clone());
    }
    fn end_list(&mut self, key: &RdbValue, _info: &KeyInfo) {
        let db = self.db_now;
        let len = self.list_buf.len() as u64;
        self.state.lengths.entry(db).or_default().insert(key.clone(), len);
        let buf = std::mem::take(&mut self.list_buf);
        self.state.db_mut(db).insert(key.clone(), ParsedValue::List(buf));
    }
    fn start_sorted_set(&mut self, key: &RdbValue, length: u64, expiry: ExpiryMicros, _info: &KeyInfo) {
        self.zset_buf.clear();
        self.state.lengths.entry(self.db_now).or_default().insert(key.clone(), length);
        if let Some(us) = expiry {
            self.state.expiries.entry(self.db_now).or_default().insert(key.clone(), us);
        }
    }
    fn zadd(&mut self, _key: &RdbValue, score: f64, member: &RdbValue) {
        self.zset_buf.push((member.clone(), score));
    }
    fn end_sorted_set(&mut self, key: &RdbValue) {
        let db = self.db_now;
        let buf = std::mem::take(&mut self.zset_buf);
        self.state.db_mut(db).insert(key.clone(), ParsedValue::Zset(buf));
    }
    fn start_stream(&mut self, key: &RdbValue, listpacks: u64, _expiry: ExpiryMicros, _info: &KeyInfo) {
        self.state.lengths.entry(self.db_now).or_default().insert(key.clone(), listpacks);
        self.state.current_key = Some(key.clone());
    }
    fn end_stream(&mut self, key: &RdbValue, items: u64, _last: &str, _groups: &[StreamGroup]) {
        let db = self.db_now;
        let lp = *self.state.lengths.entry(db).or_default().get(key).unwrap_or(&0);
        // mirror parser_tests: lengths[db][stream_key] reflects items not listpacks for streams
        // actually parser_tests asserts lengths == 4 for redis_50_with_streams; let's check:
        // python: callback.start_stream(key, listpacks=N) then end_stream(key, items, ...).
        // MockRedis in python: start_stream sets length to listpacks_count? Actually MockRedis isn't shown — but the test asserts `lengths[0][b"mystream"] == 4`. The fixture has 4 messages. If listpacks=1, we'd see 1 not 4. So end_stream must be where it sets length=items.
        self.state.lengths.entry(db).or_default().insert(key.clone(), items);
        self.state.db_mut(db).insert(key.clone(), ParsedValue::Stream { items, listpacks: lp });
    }
    fn start_module(&mut self, key: Option<&RdbValue>, name: &str, _expiry: ExpiryMicros, _info: &KeyInfo) -> bool {
        if let Some(k) = key {
            let db = self.db_now;
            self.state.db_mut(db).insert(k.clone(), ParsedValue::Module { name: name.to_string() });
        }
        false
    }
}

fn load(file: &str) -> MockRedis {
    let cb = MockCb::default();
    let mut p = RdbParser::new(cb);
    p.parse_path(fixture(file)).unwrap();
    p.into_callback().state
}

fn load_filtered(file: &str, filter: Filter) -> MockRedis {
    let cb = MockCb::default();
    let mut p = RdbParser::with_filter(cb, filter);
    p.parse_path(fixture(file)).unwrap();
    p.into_callback().state
}

fn floateq(a: f64, b: f64) -> bool { (a - b).abs() < 0.00001 }

fn bv(s: &[u8]) -> RdbValue { RdbValue::Bytes(s.to_vec()) }

// ----- tests -----

#[test]
fn empty_rdb() {
    let m = load("empty_database.rdb");
    assert!(m.rdb_started && m.rdb_ended);
    // Python test asserts len(databases)==0; our Mock doesn't add db unless start_database fires.
    // empty_database.rdb may have AUX but no SELECTDB.
    assert!(m.databases.is_empty(), "expected no databases for empty rdb, got {:?}", m.databases.keys().collect::<Vec<_>>());
}

#[test]
fn multiple_databases() {
    let m = load("multiple_databases.rdb");
    assert!(!m.databases.contains_key(&1));
    let v0 = m.db(0).get(&bv(b"key_in_zeroth_database")).unwrap();
    assert_eq!(*v0, ParsedValue::Str(bv(b"zero")));
    let v2 = m.db(2).get(&bv(b"key_in_second_database")).unwrap();
    assert_eq!(*v2, ParsedValue::Str(bv(b"second")));
}

#[test]
fn keys_with_expiry() {
    let m = load("keys_with_expiry.rdb");
    let us = m.expiries.get(&0).and_then(|h| h.get(&bv(b"expires_ms_precision"))).unwrap();
    // 2022-12-25 10:11:12.573 UTC — Python datetime to micros
    // 1671963072 secs * 1e6 + 573000 us = 1671963072573000
    assert_eq!(*us, 1_671_963_072_573_000);
}

#[test]
fn integer_keys() {
    let m = load("integer_keys.rdb");
    let db0 = m.db(0);
    assert_eq!(*db0.get(&RdbValue::Int(125)).unwrap(), ParsedValue::Str(bv(b"Positive 8 bit integer")));
    assert_eq!(*db0.get(&RdbValue::Int(0xABAB)).unwrap(), ParsedValue::Str(bv(b"Positive 16 bit integer")));
    assert_eq!(*db0.get(&RdbValue::Int(0x0AEDD325)).unwrap(), ParsedValue::Str(bv(b"Positive 32 bit integer")));
    assert_eq!(*db0.get(&RdbValue::Int(-123)).unwrap(), ParsedValue::Str(bv(b"Negative 8 bit integer")));
    assert_eq!(*db0.get(&RdbValue::Int(-0x7325)).unwrap(), ParsedValue::Str(bv(b"Negative 16 bit integer")));
    assert_eq!(*db0.get(&RdbValue::Int(-0x0AEDD325)).unwrap(), ParsedValue::Str(bv(b"Negative 32 bit integer")));
}

#[test]
fn string_compression() {
    let m = load("easily_compressible_string_key.rdb");
    let key = bv(&[b'a'; 200]);
    assert_eq!(*m.db(0).get(&key).unwrap(), ParsedValue::Str(bv(b"Key that redis should compress easily")));
}

#[test]
fn zipmap_compresses_easily() {
    let m = load("zipmap_that_compresses_easily.rdb");
    if let ParsedValue::Hash(h) = m.db(0).get(&bv(b"zipmap_compresses_easily")).unwrap() {
        assert_eq!(h.get(&bv(b"a")), Some(&bv(b"aa")));
        assert_eq!(h.get(&bv(b"aa")), Some(&bv(b"aaaa")));
        assert_eq!(h.get(&bv(b"aaaaa")), Some(&RdbValue::Bytes(vec![b'a'; 14])));
    } else { panic!("expected hash") }
}

#[test]
fn zipmap_doesnt_compress() {
    let m = load("zipmap_that_doesnt_compress.rdb");
    if let ParsedValue::Hash(h) = m.db(0).get(&bv(b"zimap_doesnt_compress")).unwrap() {
        assert_eq!(h.get(&bv(b"MKD1G6")), Some(&RdbValue::Int(2)));
        assert_eq!(h.get(&bv(b"YNNXK")), Some(&bv(b"F7TI")));
    } else { panic!("expected hash") }
}

#[test]
fn zipmap_with_big_values() {
    let m = load("zipmap_with_big_values.rdb");
    if let ParsedValue::Hash(h) = m.db(0).get(&bv(b"zipmap_with_big_values")).unwrap() {
        let b = |k: &[u8], n: usize| {
            let v = h.get(&bv(k)).expect("missing field");
            match v {
                RdbValue::Bytes(bs) => assert_eq!(bs.len(), n, "field {:?}", k),
                _ => panic!("expected bytes"),
            }
        };
        b(b"253bytes", 253);
        b(b"254bytes", 254);
        b(b"255bytes", 255);
        b(b"300bytes", 300);
        b(b"20kbytes", 20000);
    } else { panic!("expected hash") }
}

#[test]
fn hash_as_ziplist() {
    let m = load("hash_as_ziplist.rdb");
    if let ParsedValue::Hash(h) = m.db(0).get(&bv(b"zipmap_compresses_easily")).unwrap() {
        assert_eq!(h.get(&bv(b"a")), Some(&bv(b"aa")));
        assert_eq!(h.get(&bv(b"aa")), Some(&bv(b"aaaa")));
        assert_eq!(h.get(&bv(b"aaaaa")), Some(&RdbValue::Bytes(vec![b'a'; 14])));
    } else { panic!("expected hash") }
}

#[test]
fn dictionary() {
    let m = load("dictionary.rdb");
    let len = m.lengths.get(&0).unwrap().get(&bv(b"force_dictionary")).copied().unwrap();
    assert_eq!(len, 1000);
    if let ParsedValue::Hash(h) = m.db(0).get(&bv(b"force_dictionary")).unwrap() {
        assert_eq!(
            h.get(&bv(b"ZMU5WEJDG7KU89AOG5LJT6K7HMNB3DEI43M6EYTJ83VRJ6XNXQ")),
            Some(&bv(b"T63SOS8DQJF0Q0VJEZ0D1IQFCYTIPSBOUIAI9SB0OV57MQR1FI"))
        );
        assert_eq!(
            h.get(&bv(b"UHS5ESW4HLK8XOGTM39IK1SJEUGVV9WOPK6JYA5QBZSJU84491")),
            Some(&bv(b"6VULTCV52FXJ8MGVSFTZVAGK2JXZMGQ5F8OVJI0X6GEDDR27RZ"))
        );
    } else { panic!("expected hash") }
}

#[test]
fn ziplist_compresses_easily() {
    let m = load("ziplist_that_compresses_easily.rdb");
    let len = m.lengths.get(&0).unwrap().get(&bv(b"ziplist_compresses_easily")).copied().unwrap();
    assert_eq!(len, 6);
    if let ParsedValue::List(l) = m.db(0).get(&bv(b"ziplist_compresses_easily")).unwrap() {
        let expected: Vec<RdbValue> = (1..=6).map(|i| bv(&vec![b'a'; i*6])).collect();
        assert_eq!(*l, expected);
    } else { panic!("expected list") }
}

#[test]
fn ziplist_doesnt_compress() {
    let m = load("ziplist_that_doesnt_compress.rdb");
    let len = m.lengths.get(&0).unwrap().get(&bv(b"ziplist_doesnt_compress")).copied().unwrap();
    assert_eq!(len, 2);
    if let ParsedValue::List(l) = m.db(0).get(&bv(b"ziplist_doesnt_compress")).unwrap() {
        assert!(l.contains(&bv(b"aj2410")));
        assert!(l.contains(&bv(b"cc953a17a8e096e76a44169ad3f9ac87c5f8248a403274416179aa9fbd852344")));
    } else { panic!("expected list") }
}

#[test]
fn ziplist_with_integers() {
    let m = load("ziplist_with_integers.rdb");
    if let ParsedValue::List(l) = m.db(0).get(&bv(b"ziplist_with_integers")).unwrap() {
        let want: Vec<i64> = (0..=12).chain([-2, 13, 25, -61, 63, 16380, -16000, 65535, -65523, 4194304, 0x7fffffffffffffff]).collect();
        assert_eq!(l.len(), want.len(), "list length: got {} want {}", l.len(), want.len());
        for n in want {
            assert!(l.contains(&RdbValue::Int(n)), "missing {}", n);
        }
    } else { panic!("expected list") }
}

#[test]
fn linkedlist() {
    let m = load("linkedlist.rdb");
    let len = m.lengths.get(&0).unwrap().get(&bv(b"force_linkedlist")).copied().unwrap();
    assert_eq!(len, 1000);
    if let ParsedValue::List(l) = m.db(0).get(&bv(b"force_linkedlist")).unwrap() {
        assert!(l.contains(&bv(b"JYY4GIFI0ETHKP4VAJF5333082J4R1UPNPLE329YT0EYPGHSJQ")));
        assert!(l.contains(&bv(b"TKBXHJOX9Q99ICF4V78XTCA2Y1UYW6ERL35JCIL1O0KSGXS58S")));
    } else { panic!("expected list") }
}

#[test]
fn intset_16() {
    let m = load("intset_16.rdb");
    if let ParsedValue::Set(s) = m.db(0).get(&bv(b"intset_16")).unwrap() {
        assert_eq!(s.len(), 3);
        for n in [0x7ffe, 0x7ffd, 0x7ffc] {
            assert!(s.contains(&RdbValue::Int(n as i64)));
        }
    } else { panic!("expected set") }
}

#[test]
fn intset_32() {
    let m = load("intset_32.rdb");
    if let ParsedValue::Set(s) = m.db(0).get(&bv(b"intset_32")).unwrap() {
        for n in [0x7ffefffe, 0x7ffefffd, 0x7ffefffc] {
            assert!(s.contains(&RdbValue::Int(n as i64)), "missing {}", n);
        }
    } else { panic!("expected set") }
}

#[test]
fn intset_64() {
    let m = load("intset_64.rdb");
    if let ParsedValue::Set(s) = m.db(0).get(&bv(b"intset_64")).unwrap() {
        for n in [0x7ffefffefffefffe_i64, 0x7ffefffefffefffd, 0x7ffefffefffefffc] {
            assert!(s.contains(&RdbValue::Int(n)));
        }
    } else { panic!("expected set") }
}

#[test]
fn regular_set() {
    let m = load("regular_set.rdb");
    if let ParsedValue::Set(s) = m.db(0).get(&bv(b"regular_set")).unwrap() {
        for n in [b"alpha", b"beta\0", b"gamma", b"delta", b"phi\0\0", b"kappa"] {
            // "alpha","beta","gamma","delta","phi","kappa" — the array literals above had nulls; fix:
            let _ = n;
        }
        for n in [&b"alpha"[..], b"beta", b"gamma", b"delta", b"phi", b"kappa"] {
            assert!(s.contains(&bv(n)), "missing {:?}", n);
        }
    } else { panic!("expected set") }
}

#[test]
fn sorted_set_as_ziplist() {
    let m = load("sorted_set_as_ziplist.rdb");
    let len = m.lengths.get(&0).unwrap().get(&bv(b"sorted_set_as_ziplist")).copied().unwrap();
    assert_eq!(len, 3);
    if let ParsedValue::Zset(z) = m.db(0).get(&bv(b"sorted_set_as_ziplist")).unwrap() {
        let find = |needle: &[u8]| z.iter().find(|(m, _)| matches!(m, RdbValue::Bytes(b) if b == needle)).map(|(_, s)| *s);
        assert!(floateq(find(b"8b6ba6718a786daefa69438148361901").unwrap(), 1.0));
        assert!(floateq(find(b"cb7a24bb7528f934b841b34c3a73e0c7").unwrap(), 2.37));
        assert!(floateq(find(b"523af537946b79c4f8369ed39ba78605").unwrap(), 3.423));
    } else { panic!("expected zset") }
}

#[test]
fn filter_by_keys() {
    let mut f = Filter::default();
    f.keys = Some(Regex::new("k[0-9]").unwrap());
    let m = load_filtered("parser_filters.rdb", f);
    let db0 = m.db(0);
    assert_eq!(*db0.get(&bv(b"k1")).unwrap(), ParsedValue::Str(bv(b"ssssssss")));
    assert_eq!(*db0.get(&bv(b"k3")).unwrap(), ParsedValue::Str(bv(b"wwwwwwww")));
    assert_eq!(db0.len(), 2, "expected 2 keys after filter, got {}", db0.len());
}

#[test]
fn filter_by_type() {
    let mut f = Filter::default();
    f.types = Some(vec!["sortedset".into()]);
    let m = load_filtered("parser_filters.rdb", f);
    let db0 = m.db(0);
    for k in [b"z1", b"z2", b"z3", b"z4"] {
        assert!(db0.contains_key(&bv(k)), "missing {:?}", k);
    }
    assert_eq!(db0.len(), 4);
}

#[test]
fn filter_by_database() {
    let mut f = Filter::default();
    f.dbs = Some(vec![2]);
    let m = load_filtered("multiple_databases.rdb", f);
    assert!(m.databases.get(&0).map(|d| d.is_empty()).unwrap_or(true));
    assert_eq!(m.db(2).len(), 1);
    assert!(m.db(2).contains_key(&bv(b"key_in_second_database")));
}

#[test]
fn rdb_v5_with_checksum() {
    let m = load("rdb_version_5_with_checksum.rdb");
    let db0 = m.db(0);
    let asbytes = |s: &[u8]| ParsedValue::Str(bv(s));
    assert_eq!(*db0.get(&bv(b"abcd")).unwrap(), asbytes(b"efgh"));
    assert_eq!(*db0.get(&bv(b"foo")).unwrap(), asbytes(b"bar"));
    assert_eq!(*db0.get(&bv(b"bar")).unwrap(), asbytes(b"baz"));
    assert_eq!(*db0.get(&bv(b"abcdef")).unwrap(), asbytes(b"abcdef"));
    assert_eq!(*db0.get(&bv(b"longerstring")).unwrap(), asbytes(b"thisisalongerstring.idontknowwhatitmeans"));
}

#[test]
fn rdb_v8_with_64b_length_and_scores() {
    let m = load("rdb_version_8_with_64b_length_and_scores.rdb");
    let db0 = m.db(0);
    assert_eq!(*db0.get(&bv(b"foo")).unwrap(), ParsedValue::Str(bv(b"bar")));
    let len = m.lengths.get(&0).unwrap().get(&bv(b"bigset")).copied().unwrap();
    assert_eq!(len, 1000);
    if let ParsedValue::Zset(z) = db0.get(&bv(b"bigset")).unwrap() {
        let s = z.iter().find(|(m, _)| matches!(m, RdbValue::Bytes(b) if b == b"finalfield")).map(|(_, s)| *s).unwrap();
        assert!(floateq(s, 2.718));
    } else { panic!("expected zset") }
}

#[test]
fn rdb_v9_stream_smoke() {
    let m = load("redis_50_with_streams.rdb");
    let len = m.lengths.get(&0).unwrap().get(&bv(b"mystream")).copied().unwrap();
    assert_eq!(len, 4);
}

#[test]
fn rdb_v8_module() {
    let m = load("redis_40_with_module.rdb");
    if let ParsedValue::Module { name } = m.db(0).get(&bv(b"foo")).unwrap() {
        assert_eq!(name, "ReJSON-RL");
    } else { panic!("expected module") }
}

