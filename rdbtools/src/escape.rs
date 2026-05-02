use crate::value::RdbValue;
use base64::Engine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Escape {
    Raw,
    Print,
    Utf8,
    Base64,
}

impl Escape {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "raw" => Some(Escape::Raw),
            "print" => Some(Escape::Print),
            "utf8" => Some(Escape::Utf8),
            "base64" => Some(Escape::Base64),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Escape::Raw => "raw",
            Escape::Print => "print",
            Escape::Utf8 => "utf8",
            Escape::Base64 => "base64",
        }
    }
}

/// Apply escape to RdbValue. Mirrors Python's apply_escape_bytes.
pub fn apply_escape_bytes(v: &RdbValue, escape: Escape, skip_printable: bool) -> Vec<u8> {
    match v {
        RdbValue::Int(i) => {
            let s = i.to_string();
            let raw = s.as_bytes();
            if skip_printable {
                return raw.to_vec();
            }
            apply_escape_raw_bytes(raw, escape, false)
        }
        RdbValue::Bytes(b) => apply_escape_raw_bytes(b, escape, skip_printable),
    }
}

fn apply_escape_raw_bytes(bytes: &[u8], escape: Escape, skip_printable: bool) -> Vec<u8> {
    let effective = if skip_printable && bytes.iter().all(|&c| (0x20..=0x7E).contains(&c)) {
        Escape::Raw
    } else {
        escape
    };
    match effective {
        Escape::Raw => bytes.to_vec(),
        Escape::Print => escape_ascii_bytes(bytes),
        Escape::Utf8 => escape_utf8_bytes(bytes),
        Escape::Base64 => base64::engine::general_purpose::STANDARD.encode(bytes).into_bytes(),
    }
}

/// Convert RdbValue to a unicode String under the given escape mode.
pub fn bytes_to_unicode(v: &RdbValue, escape: Escape, skip_printable: bool) -> String {
    match v {
        RdbValue::Int(i) => {
            if skip_printable {
                return i.to_string();
            }
            let s = i.to_string();
            bytes_to_unicode_raw(s.as_bytes(), escape, false)
        }
        RdbValue::Bytes(b) => bytes_to_unicode_raw(b, escape, skip_printable),
    }
}

fn bytes_to_unicode_raw(bytes: &[u8], escape: Escape, skip_printable: bool) -> String {
    let effective = if skip_printable && bytes.iter().all(|&c| (0x20..=0x7E).contains(&c)) {
        Escape::Raw
    } else {
        escape
    };
    match effective {
        Escape::Raw => bytes.iter().map(|&b| b as char).collect(),
        Escape::Print => escape_ascii_string(bytes),
        Escape::Utf8 => escape_utf8_string(bytes),
        Escape::Base64 => base64::engine::general_purpose::STANDARD.encode(bytes),
    }
}

fn escape_ascii_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for &b in bytes {
        if (0x20..=0x7E).contains(&b) {
            out.push(b);
        } else {
            out.extend_from_slice(format!("\\x{:02X}", b).as_bytes());
        }
    }
    out
}

fn escape_ascii_string(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len());
    for &b in bytes {
        if (0x20..=0x7E).contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("\\x{:02X}", b));
        }
    }
    s
}

fn escape_utf8_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match std::str::from_utf8(&bytes[i..]) {
            Ok(s) => {
                out.push_str(s);
                i = bytes.len();
            }
            Err(e) => {
                let valid = e.valid_up_to();
                let valid_str = std::str::from_utf8(&bytes[i..i + valid]).unwrap();
                out.push_str(valid_str);
                let bad_len = e.error_len().unwrap_or(bytes.len() - i - valid);
                for &b in &bytes[i + valid..i + valid + bad_len] {
                    out.push_str(&format!("\\x{:02X}", b));
                }
                i += valid + bad_len;
            }
        }
    }
    out
}

fn escape_utf8_bytes(bytes: &[u8]) -> Vec<u8> {
    escape_utf8_string(bytes).into_bytes()
}

/// JSON-encode using Python json.dumps(ensure_ascii=True) semantics.
pub fn json_dumps_str(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 2);
    out.push(b'"');
    for c in s.chars() {
        let cp = c as u32;
        match c {
            '\\' => out.extend_from_slice(b"\\\\"),
            '"' => out.extend_from_slice(b"\\\""),
            '\x08' => out.extend_from_slice(b"\\b"),
            '\x0C' => out.extend_from_slice(b"\\f"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            _ if cp < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", cp).as_bytes());
            }
            _ if cp >= 0x7F => {
                if cp > 0xFFFF {
                    let v = cp - 0x10000;
                    let hi = 0xD800 + (v >> 10);
                    let lo = 0xDC00 + (v & 0x3FF);
                    out.extend_from_slice(format!("\\u{:04x}\\u{:04x}", hi, lo).as_bytes());
                } else {
                    out.extend_from_slice(format!("\\u{:04x}", cp).as_bytes());
                }
            }
            _ => {
                let mut buf = [0u8; 4];
                let s = c.encode_utf8(&mut buf);
                out.extend_from_slice(s.as_bytes());
            }
        }
    }
    out.push(b'"');
    out
}

/// Format f64 like Python's str(): scientific when abs(f) < 1e-4 or >= 1e16,
/// positional otherwise. Exponent is signed with min-2 digits.
pub fn python_float_str(f: f64) -> String {
    if f.is_nan() { return "nan".into(); }
    if f.is_infinite() { return if f > 0.0 { "inf".into() } else { "-inf".into() }; }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let mut buf = ryu::Buffer::new();
    let s = buf.format(f);

    // Split optional exponent
    let (mantissa_part, ryu_exp): (&str, i32) = if let Some(epos) = s.find('e') {
        let (m, e) = s.split_at(epos);
        (m, e[1..].parse().unwrap_or(0))
    } else {
        (s, 0)
    };

    // Sign
    let (sign, body) = if let Some(stripped) = mantissa_part.strip_prefix('-') {
        ("-", stripped)
    } else {
        ("", mantissa_part)
    };

    // Extract digits and decimal point position
    let (digits, decimal_pos): (String, i32) = if let Some(dot) = body.find('.') {
        let mut d = String::with_capacity(body.len());
        d.push_str(&body[..dot]);
        d.push_str(&body[dot + 1..]);
        (d, dot as i32)
    } else {
        (body.to_string(), body.len() as i32)
    };

    // Strip leading zeros (adjust decimal_pos accordingly)
    let leading = digits.bytes().take_while(|&b| b == b'0').count() as i32;
    let mut digits: String = digits.chars().skip(leading as usize).collect();
    let decimal_pos = decimal_pos - leading;

    // Strip trailing zeros (ryu already does this for shortest, but be safe)
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    if digits.is_empty() {
        return format!("{}0.0", sign);
    }

    // Total decimal exponent of the most-significant digit
    let total_exp = decimal_pos - 1 + ryu_exp;

    let abs = f.abs();
    let use_scientific = abs < 1e-4 || abs >= 1e16;

    if use_scientific {
        let mantissa_str = if digits.len() == 1 {
            digits.clone()
        } else {
            format!("{}.{}", &digits[..1], &digits[1..])
        };
        let exp_sign = if total_exp >= 0 { '+' } else { '-' };
        let exp_abs = total_exp.unsigned_abs();
        format!("{}{}e{}{:02}", sign, mantissa_str, exp_sign, exp_abs)
    } else if total_exp >= 0 {
        let int_digits = (total_exp + 1) as usize;
        if digits.len() <= int_digits {
            let pad = int_digits - digits.len();
            format!("{}{}{}.0", sign, digits, "0".repeat(pad))
        } else {
            let (int_part, frac_part) = digits.split_at(int_digits);
            format!("{}{}.{}", sign, int_part, frac_part)
        }
    } else {
        let leading_zeros = (-total_exp - 1) as usize;
        format!("{}0.{}{}", sign, "0".repeat(leading_zeros), digits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn print_escape_uppercase_hex() {
        let v = RdbValue::Bytes(vec![0x00, b'!', b' ', b'~', b'0', b'\n', b'\t', b'\r', b'A', b'b']);
        let out = apply_escape_bytes(&v, Escape::Print, false);
        assert_eq!(out, b"\\x00! ~0\\x0A\\x09\\x0DAb");
    }
    #[test]
    fn raw_passthrough() {
        let v = RdbValue::Bytes(vec![0x00, 0xFF]);
        let out = apply_escape_bytes(&v, Escape::Raw, false);
        assert_eq!(out, vec![0x00, 0xFF]);
    }
    #[test]
    fn base64_simple() {
        let v = RdbValue::Bytes(b"123".to_vec());
        let out = apply_escape_bytes(&v, Escape::Base64, false);
        assert_eq!(out, b"MTIz");
    }
    #[test]
    fn json_dumps_basic() {
        assert_eq!(json_dumps_str("hello"), b"\"hello\"");
        assert_eq!(json_dumps_str("\n"), b"\"\\n\"");
        assert_eq!(json_dumps_str("\u{05D1}"), b"\"\\u05d1\"");
    }
    #[test]
    fn skip_printable_int_true() {
        let v = RdbValue::Int(378);
        let out = apply_escape_bytes(&v, Escape::Base64, true);
        assert_eq!(out, b"378");
    }
    #[test]
    fn skip_printable_int_false_base64() {
        let v = RdbValue::Int(123);
        let out = apply_escape_bytes(&v, Escape::Base64, false);
        assert_eq!(out, b"MTIz");
    }
    #[test]
    fn float_format() {
        // Common cases
        assert_eq!(python_float_str(1.0), "1.0");
        assert_eq!(python_float_str(2.37), "2.37");
        assert_eq!(python_float_str(-0.5), "-0.5");
        assert_eq!(python_float_str(3.423), "3.423");
        assert_eq!(python_float_str(2.718), "2.718");
        // Boundary at 1e-4: positional
        assert_eq!(python_float_str(1e-4), "0.0001");
        assert_eq!(python_float_str(0.001), "0.001");
        // Below 1e-4: scientific with 2-digit exponent
        assert_eq!(python_float_str(1e-5), "1e-05");
        assert_eq!(python_float_str(1e-6), "1e-06");
        assert_eq!(python_float_str(-1e-5), "-1e-05");
        // Above 1e16: scientific
        assert_eq!(python_float_str(1e16), "1e+16");
        assert_eq!(python_float_str(1e20), "1e+20");
        // Zero
        assert_eq!(python_float_str(0.0), "0.0");
        // Integer-valued
        assert_eq!(python_float_str(100.0), "100.0");
        assert_eq!(python_float_str(-3.0), "-3.0");
    }
}
