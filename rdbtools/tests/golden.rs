use rdbtools::callbacks::{
    DiffCallback, JsonCallback, KeyValsOnlyCallback, KeysOnlyCallback, ProtocolCallback,
};
use rdbtools::{Escape, Filter, RdbParser};
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.pop();
    p.push("tests");
    p.push("fixtures");
    p.push(name);
    p
}

// ----- JSON -----

#[test]
fn json_non_ascii_utf8() {
    let mut buf = Vec::new();
    {
        let cb = JsonCallback::new(&mut buf, Some(Escape::Utf8));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"[{\r\n\"int_value\":\"123\",\r\n\"ascii\":\"\\u0000! ~0\\n\\t\\rAb\",\r\n\"bin\":\"\\u0000$ ~0\\u007f\\\\xFF\\n\\\\xAA\\t\\\\x80\\rAb\",\r\n\"printable\":\"!+ Ab^~\",\r\n\"378\":\"int_key_name\",\r\n\"utf8\":\"\\u05d1\\u05d3\\u05d9\\u05e7\\u05d4\\ud800\\udc0f123\\u05e2\\u05d1\\u05e8\\u05d9\\u05ea\"}]";
    assert_eq!(buf, expect, "\nGot:    {}\nExpect: {}", String::from_utf8_lossy(&buf), String::from_utf8_lossy(expect));
}

#[test]
fn json_non_ascii_raw() {
    let mut buf = Vec::new();
    {
        let cb = JsonCallback::new(&mut buf, Some(Escape::Raw));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"[{\r\n\"int_value\":\"123\",\r\n\"ascii\":\"\\u0000! ~0\\n\\t\\rAb\",\r\n\"bin\":\"\\u0000$ ~0\\u007f\\u00ff\\n\\u00aa\\t\\u0080\\rAb\",\r\n\"printable\":\"!+ Ab^~\",\r\n\"378\":\"int_key_name\",\r\n\"utf8\":\"\\u00d7\\u0091\\u00d7\\u0093\\u00d7\\u0099\\u00d7\\u00a7\\u00d7\\u0094\\u00f0\\u0090\\u0080\\u008f123\\u00d7\\u00a2\\u00d7\\u0091\\u00d7\\u00a8\\u00d7\\u0099\\u00d7\\u00aa\"}]";
    assert_eq!(buf, expect);
}

#[test]
fn json_non_ascii_print() {
    let mut buf = Vec::new();
    {
        let cb = JsonCallback::new(&mut buf, Some(Escape::Print));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"[{\r\n\"int_value\":\"123\",\r\n\"ascii\":\"\\\\x00! ~0\\\\x0A\\\\x09\\\\x0DAb\",\r\n\"bin\":\"\\\\x00$ ~0\\\\x7F\\\\xFF\\\\x0A\\\\xAA\\\\x09\\\\x80\\\\x0DAb\",\r\n\"printable\":\"!+ Ab^~\",\r\n\"378\":\"int_key_name\",\r\n\"utf8\":\"\\\\xD7\\\\x91\\\\xD7\\\\x93\\\\xD7\\\\x99\\\\xD7\\\\xA7\\\\xD7\\\\x94\\\\xF0\\\\x90\\\\x80\\\\x8F123\\\\xD7\\\\xA2\\\\xD7\\\\x91\\\\xD7\\\\xA8\\\\xD7\\\\x99\\\\xD7\\\\xAA\"}]";
    assert_eq!(buf, expect);
}

#[test]
fn json_non_ascii_base64() {
    let mut buf = Vec::new();
    {
        let cb = JsonCallback::new(&mut buf, Some(Escape::Base64));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"[{\r\n\"int_value\":\"MTIz\",\r\n\"ascii\":\"ACEgfjAKCQ1BYg==\",\r\n\"bin\":\"ACQgfjB//wqqCYANQWI=\",\r\n\"printable\":\"ISsgQWJefg==\",\r\n\"378\":\"aW50X2tleV9uYW1l\",\r\n\"utf8\":\"15HXk9eZ16fXlPCQgI8xMjPXoteR16jXmdeq\"}]";
    assert_eq!(buf, expect);
}

// ----- Diff -----

#[test]
fn diff_non_ascii_print() {
    let mut buf = Vec::new();
    {
        let cb = DiffCallback::new(&mut buf, Some(Escape::Print));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"db=0 int_value -> 123\r\ndb=0 ascii -> \\x00! ~0\\x0A\\x09\\x0DAb\r\ndb=0 bin -> \\x00$ ~0\\x7F\\xFF\\x0A\\xAA\\x09\\x80\\x0DAb\r\ndb=0 printable -> !+ Ab^~\r\ndb=0 378 -> int_key_name\r\ndb=0 utf8 -> \\xD7\\x91\\xD7\\x93\\xD7\\x99\\xD7\\xA7\\xD7\\x94\\xF0\\x90\\x80\\x8F123\\xD7\\xA2\\xD7\\x91\\xD7\\xA8\\xD7\\x99\\xD7\\xAA\r\n";
    assert_eq!(buf, expect);
}

#[test]
fn diff_non_ascii_raw() {
    let mut buf = Vec::new();
    {
        let cb = DiffCallback::new(&mut buf, Some(Escape::Raw));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"db=0 int_value -> 123\r\ndb=0 ascii -> \x00! ~0\n\t\rAb\r\ndb=0 bin -> \x00$ ~0\x7f\xff\n\xaa\t\x80\rAb\r\ndb=0 printable -> !+ Ab^~\r\ndb=0 378 -> int_key_name\r\ndb=0 utf8 -> \xd7\x91\xd7\x93\xd7\x99\xd7\xa7\xd7\x94\xf0\x90\x80\x8f123\xd7\xa2\xd7\x91\xd7\xa8\xd7\x99\xd7\xaa\r\n";
    assert_eq!(buf, expect);
}

#[test]
fn diff_non_ascii_utf8() {
    let mut buf = Vec::new();
    {
        let cb = DiffCallback::new(&mut buf, Some(Escape::Utf8));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"db=0 int_value -> 123\r\ndb=0 ascii -> \x00! ~0\n\t\rAb\r\ndb=0 bin -> \x00$ ~0\x7f\\xFF\n\\xAA\t\\x80\rAb\r\ndb=0 printable -> !+ Ab^~\r\ndb=0 378 -> int_key_name\r\ndb=0 utf8 -> \xd7\x91\xd7\x93\xd7\x99\xd7\xa7\xd7\x94\xf0\x90\x80\x8f123\xd7\xa2\xd7\x91\xd7\xa8\xd7\x99\xd7\xaa\r\n";
    assert_eq!(buf, expect);
}

#[test]
fn diff_non_ascii_base64() {
    let mut buf = Vec::new();
    {
        let cb = DiffCallback::new(&mut buf, Some(Escape::Base64));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"db=0 int_value -> MTIz\r\ndb=0 ascii -> ACEgfjAKCQ1BYg==\r\ndb=0 bin -> ACQgfjB//wqqCYANQWI=\r\ndb=0 printable -> ISsgQWJefg==\r\ndb=0 378 -> aW50X2tleV9uYW1l\r\ndb=0 utf8 -> 15HXk9eZ16fXlPCQgI8xMjPXoteR16jXmdeq\r\n";
    assert_eq!(buf, expect);
}

// ----- Protocol -----

#[test]
fn protocol_non_ascii_raw() {
    let mut buf = Vec::new();
    {
        let cb = ProtocolCallback::new(&mut buf, Some(Escape::Raw), true, 0);
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"*2\r\n$6\r\nSELECT\r\n$1\r\n0\r\n*3\r\n$3\r\nSET\r\n$9\r\nint_value\r\n$3\r\n123\r\n*3\r\n$3\r\nSET\r\n$5\r\nascii\r\n$10\r\n\x00! ~0\n\t\rAb\r\n*3\r\n$3\r\nSET\r\n$3\r\nbin\r\n$14\r\n\x00$ ~0\x7f\xff\n\xaa\t\x80\rAb\r\n*3\r\n$3\r\nSET\r\n$9\r\nprintable\r\n$7\r\n!+ Ab^~\r\n*3\r\n$3\r\nSET\r\n$3\r\n378\r\n$12\r\nint_key_name\r\n*3\r\n$3\r\nSET\r\n$4\r\nutf8\r\n$27\r\n\xd7\x91\xd7\x93\xd7\x99\xd7\xa7\xd7\x94\xf0\x90\x80\x8f123\xd7\xa2\xd7\x91\xd7\xa8\xd7\x99\xd7\xaa\r\n";
    assert_eq!(buf, expect);
}

#[test]
fn protocol_non_ascii_print() {
    let mut buf = Vec::new();
    {
        let cb = ProtocolCallback::new(&mut buf, Some(Escape::Print), true, 0);
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"*2\r\n$6\r\nSELECT\r\n$1\r\n0\r\n*3\r\n$3\r\nSET\r\n$9\r\nint_value\r\n$3\r\n123\r\n*3\r\n$3\r\nSET\r\n$5\r\nascii\r\n$22\r\n\\x00! ~0\\x0A\\x09\\x0DAb\r\n*3\r\n$3\r\nSET\r\n$3\r\nbin\r\n$38\r\n\\x00$ ~0\\x7F\\xFF\\x0A\\xAA\\x09\\x80\\x0DAb\r\n*3\r\n$3\r\nSET\r\n$9\r\nprintable\r\n$7\r\n!+ Ab^~\r\n*3\r\n$3\r\nSET\r\n$3\r\n378\r\n$12\r\nint_key_name\r\n*3\r\n$3\r\nSET\r\n$4\r\nutf8\r\n$99\r\n\\xD7\\x91\\xD7\\x93\\xD7\\x99\\xD7\\xA7\\xD7\\x94\\xF0\\x90\\x80\\x8F123\\xD7\\xA2\\xD7\\x91\\xD7\\xA8\\xD7\\x99\\xD7\\xAA\r\n";
    assert_eq!(buf, expect);
}

#[test]
fn protocol_non_ascii_base64() {
    let mut buf = Vec::new();
    {
        let cb = ProtocolCallback::new(&mut buf, Some(Escape::Base64), true, 0);
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"*2\r\n$8\r\nU0VMRUNU\r\n$4\r\nMA==\r\n*3\r\n$4\r\nU0VU\r\n$12\r\naW50X3ZhbHVl\r\n$4\r\nMTIz\r\n*3\r\n$4\r\nU0VU\r\n$8\r\nYXNjaWk=\r\n$16\r\nACEgfjAKCQ1BYg==\r\n*3\r\n$4\r\nU0VU\r\n$4\r\nYmlu\r\n$20\r\nACQgfjB//wqqCYANQWI=\r\n*3\r\n$4\r\nU0VU\r\n$12\r\ncHJpbnRhYmxl\r\n$12\r\nISsgQWJefg==\r\n*3\r\n$4\r\nU0VU\r\n$4\r\nMzc4\r\n$16\r\naW50X2tleV9uYW1l\r\n*3\r\n$4\r\nU0VU\r\n$8\r\ndXRmOA==\r\n$36\r\n15HXk9eZ16fXlPCQgI8xMjPXoteR16jXmdeq\r\n";
    assert_eq!(buf, expect);
}

#[test]
fn protocol_keys_with_expiry_basic() {
    let mut buf = Vec::new();
    {
        let cb = ProtocolCallback::new(&mut buf, None, true, 0);
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("keys_with_expiry.rdb")).unwrap();
    }
    let expect: &[u8] = b"*2\r\n$6\r\nSELECT\r\n$1\r\n0\r\n*3\r\n$3\r\nSET\r\n$20\r\nexpires_ms_precision\r\n$27\r\n2022-12-25 10:11:12.573 UTC\r\n*3\r\n$8\r\nEXPIREAT\r\n$20\r\nexpires_ms_precision\r\n$10\r\n1671963072\r\n";
    assert_eq!(buf, expect);
}

#[test]
fn protocol_keys_with_expiry_amend() {
    let mut buf = Vec::new();
    {
        let cb = ProtocolCallback::new(&mut buf, None, true, 2000);
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("keys_with_expiry.rdb")).unwrap();
    }
    let expect: &[u8] = b"*2\r\n$6\r\nSELECT\r\n$1\r\n0\r\n*3\r\n$3\r\nSET\r\n$20\r\nexpires_ms_precision\r\n$27\r\n2022-12-25 10:11:12.573 UTC\r\n*3\r\n$8\r\nEXPIREAT\r\n$20\r\nexpires_ms_precision\r\n$10\r\n1671965072\r\n";
    assert_eq!(buf, expect);
}

#[test]
fn protocol_keys_with_expiry_negative_amend_ignored() {
    // Python sets _amend_expire only when amend_expire > 0, so negative values are ignored.
    let mut buf = Vec::new();
    {
        let cb = ProtocolCallback::new(&mut buf, None, true, -100);
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("keys_with_expiry.rdb")).unwrap();
    }
    let expect: &[u8] = b"*2\r\n$6\r\nSELECT\r\n$1\r\n0\r\n*3\r\n$3\r\nSET\r\n$20\r\nexpires_ms_precision\r\n$27\r\n2022-12-25 10:11:12.573 UTC\r\n*3\r\n$8\r\nEXPIREAT\r\n$20\r\nexpires_ms_precision\r\n$10\r\n1671963072\r\n";
    assert_eq!(buf, expect);
}

#[test]
fn protocol_keys_with_expiry_skip() {
    let mut buf = Vec::new();
    {
        let cb = ProtocolCallback::new(&mut buf, None, false, 0);
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("keys_with_expiry.rdb")).unwrap();
    }
    let expect: &[u8] = b"*2\r\n$6\r\nSELECT\r\n$1\r\n0\r\n*3\r\n$3\r\nSET\r\n$20\r\nexpires_ms_precision\r\n$27\r\n2022-12-25 10:11:12.573 UTC\r\n";
    assert_eq!(buf, expect);
}

// ----- Keys / KeyVals -----

#[test]
fn keys_only_non_ascii() {
    let mut buf = Vec::new();
    {
        let cb = KeysOnlyCallback::new(&mut buf, Some(Escape::Raw));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    assert_eq!(buf, b"int_value\nascii\nbin\nprintable\n378\nutf8\n");
}

#[test]
fn keyvals_non_ascii_raw() {
    let mut buf = Vec::new();
    {
        let cb = KeyValsOnlyCallback::new(&mut buf, Some(Escape::Raw));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"\r\nint_value 123,\r\nascii \x00! ~0\n\t\rAb,\r\nbin \x00$ ~0\x7f\xff\n\xaa\t\x80\rAb,\r\nprintable !+ Ab^~,\r\n378 int_key_name,\r\nutf8 \xd7\x91\xd7\x93\xd7\x99\xd7\xa7\xd7\x94\xf0\x90\x80\x8f123\xd7\xa2\xd7\x91\xd7\xa8\xd7\x99\xd7\xaa";
    assert_eq!(buf, expect);
}

#[test]
fn keyvals_non_ascii_print() {
    let mut buf = Vec::new();
    {
        let cb = KeyValsOnlyCallback::new(&mut buf, Some(Escape::Print));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"\r\nint_value 123,\r\nascii \\x00! ~0\\x0A\\x09\\x0DAb,\r\nbin \\x00$ ~0\\x7F\\xFF\\x0A\\xAA\\x09\\x80\\x0DAb,\r\nprintable !+ Ab^~,\r\n378 int_key_name,\r\nutf8 \\xD7\\x91\\xD7\\x93\\xD7\\x99\\xD7\\xA7\\xD7\\x94\\xF0\\x90\\x80\\x8F123\\xD7\\xA2\\xD7\\x91\\xD7\\xA8\\xD7\\x99\\xD7\\xAA";
    assert_eq!(buf, expect);
}

#[test]
fn keyvals_non_ascii_base64() {
    let mut buf = Vec::new();
    {
        let cb = KeyValsOnlyCallback::new(&mut buf, Some(Escape::Base64));
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("non_ascii_values.rdb")).unwrap();
    }
    let expect: &[u8] = b"\r\nint_value MTIz,\r\nascii ACEgfjAKCQ1BYg==,\r\nbin ACQgfjB//wqqCYANQWI=,\r\nprintable ISsgQWJefg==,\r\n378 aW50X2tleV9uYW1l,\r\nutf8 15HXk9eZ16fXlPCQgI8xMjPXoteR16jXmdeq";
    assert_eq!(buf, expect);
}

// ----- Empty / multi-db / streams smoke -----

#[test]
fn empty_db_json() {
    let mut buf = Vec::new();
    {
        let cb = JsonCallback::new(&mut buf, None);
        let mut p = RdbParser::new(cb);
        p.parse_path(fixture("empty_database.rdb")).unwrap();
    }
    assert_eq!(buf, b"[]");
}

#[test]
fn parse_all_dumps_smoke() {
    use std::fs;
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.pop();
    p.push("tests");
    p.push("fixtures");
    let mut count = 0;
    for entry in fs::read_dir(&p).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.extension().map(|e| e == "rdb").unwrap_or(false) {
            let mut buf = Vec::new();
            let cb = JsonCallback::new(&mut buf, Some(Escape::Utf8));
            let mut parser = RdbParser::new(cb);
            parser.parse_path(&path).expect(&format!("failed: {:?}", path));
            count += 1;
        }
    }
    assert!(count >= 25, "expected at least 25 fixtures, found {}", count);
}
