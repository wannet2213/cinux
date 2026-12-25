const ENCODE_TABLE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode(input: &[u8]) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut out = Vec::with_capacity(input.len().div_ceil(3) * 4);
    let mut chunks = input.chunks_exact(3);
    for c in &mut chunks {
        let n = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32);
        out.push(ENCODE_TABLE[((n >> 18) & 0x3F) as usize]);
        out.push(ENCODE_TABLE[((n >> 12) & 0x3F) as usize]);
        out.push(ENCODE_TABLE[((n >> 6) & 0x3F) as usize]);
        out.push(ENCODE_TABLE[(n & 0x3F) as usize]);
    }
    match chunks.remainder() {
        [a] => {
            let n = (*a as u32) << 16;
            out.push(ENCODE_TABLE[((n >> 18) & 0x3F) as usize]);
            out.push(ENCODE_TABLE[((n >> 12) & 0x3F) as usize]);
            out.push(b'=');
            out.push(b'=');
        }
        [a, b] => {
            let n = ((*a as u32) << 16) | ((*b as u32) << 8);
            out.push(ENCODE_TABLE[((n >> 18) & 0x3F) as usize]);
            out.push(ENCODE_TABLE[((n >> 12) & 0x3F) as usize]);
            out.push(ENCODE_TABLE[((n >> 6) & 0x3F) as usize]);
            out.push(b'=');
        }
        _ => {}
    }
    // Safe because out only contains ASCII bytes from ENCODE_TABLE and '='.
    String::from_utf8(out).expect("base64 output is valid ASCII")
}

fn decode_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

pub fn decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(input.len());
    let mut saw_pad = false;
    for &b in input {
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            b'=' => {
                saw_pad = true;
            }
            _ => {
                if saw_pad {
                    return None;
                }
                vals.push(decode_val(b)?);
            }
        }
    }

    if vals.len() % 4 == 1 {
        return None;
    }

    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut chunks = vals.chunks_exact(4);
    for c in &mut chunks {
        let n = ((c[0] as u32) << 18)
            | ((c[1] as u32) << 12)
            | ((c[2] as u32) << 6)
            | (c[3] as u32);
        out.push(((n >> 16) & 0xFF) as u8);
        out.push(((n >> 8) & 0xFF) as u8);
        out.push((n & 0xFF) as u8);
    }
    match chunks.remainder() {
        [a, b] => {
            let n = ((*a as u32) << 18) | ((*b as u32) << 12);
            out.push(((n >> 16) & 0xFF) as u8);
        }
        [a, b, c] => {
            let n = ((*a as u32) << 18) | ((*b as u32) << 12) | ((*c as u32) << 6);
            out.push(((n >> 16) & 0xFF) as u8);
            out.push(((n >> 8) & 0xFF) as u8);
        }
        [] => {}
        _ => return None,
    }
    Some(out)
}

pub fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
