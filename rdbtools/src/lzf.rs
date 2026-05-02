/// Pure-Rust LZF decompressor matching Redis's LZF format.
pub fn decompress(input: &[u8], expected_len: usize) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::with_capacity(expected_len);
    let mut i = 0usize;
    while i < input.len() {
        let ctrl = input[i] as usize;
        i += 1;
        if ctrl < 32 {
            // Literal run: ctrl + 1 bytes follow.
            let n = ctrl + 1;
            if i + n > input.len() {
                return Err("lzf: literal run overruns input".into());
            }
            out.extend_from_slice(&input[i..i + n]);
            i += n;
        } else {
            // Back-reference.
            let mut length = ctrl >> 5;
            if length == 7 {
                if i >= input.len() {
                    return Err("lzf: extension byte missing".into());
                }
                length += input[i] as usize;
                i += 1;
            }
            if i >= input.len() {
                return Err("lzf: ref byte missing".into());
            }
            let r_offset = ((ctrl & 0x1F) << 8) | (input[i] as usize);
            i += 1;
            let copy_len = length + 2;
            if r_offset + 1 > out.len() {
                return Err("lzf: ref offset out of range".into());
            }
            let mut r = out.len() - r_offset - 1;
            for _ in 0..copy_len {
                let b = out[r];
                out.push(b);
                r += 1;
            }
        }
    }
    if out.len() != expected_len {
        return Err(format!("lzf: expected {} bytes, got {}", expected_len, out.len()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_only() {
        // ctrl=0 (literal of 1 byte) + 'a'
        let out = decompress(&[0x00, b'a'], 1).unwrap();
        assert_eq!(out, b"a");
    }
    #[test]
    fn back_reference() {
        // "aaaaaa" => 'a' literal + back-ref length 4 (3 bits=2, +2 = 4) at offset 0
        // ctrl = (length=2)<<5 | high5 of offset = 0x40, then 0x00 (offset low byte)
        // Total decompressed = 'a' + 4 copies of 'a' from pos 0 = 5 'a's? Want 6 -> length=3
        // ctrl=(3-2=? no, length stored = (copy_len-2)). Want copy_len=5: length=3 -> ctrl=0x60
        let out = decompress(&[0x00, b'a', 0x60, 0x00], 6).unwrap();
        assert_eq!(out, b"aaaaaa");
    }
}
