//! Minimal canonical CBOR (RFC 8949 definite lengths) for Nemo maps.
//! Map keys are unsigned integers in increasing order (also encoded-byte order for small ints).

use crate::error::{Result, WireError};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Uint(u64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Value>),
    Map(Vec<(u64, Value)>),
}

pub fn encode(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_value(&mut out, value);
    out
}

fn write_value(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Uint(n) => write_head(out, 0, *n),
        Value::Bytes(b) => {
            write_head(out, 2, b.len() as u64);
            out.extend_from_slice(b);
        }
        Value::Text(s) => {
            write_head(out, 3, s.len() as u64);
            out.extend_from_slice(s.as_bytes());
        }
        Value::Array(items) => {
            write_head(out, 4, items.len() as u64);
            for v in items {
                write_value(out, v);
            }
        }
        Value::Map(pairs) => {
            let mut sorted = pairs.clone();
            sorted.sort_by_key(|a| a.0);
            write_head(out, 5, sorted.len() as u64);
            for (k, v) in sorted {
                write_head(out, 0, k);
                write_value(out, &v);
            }
        }
    }
}

fn write_head(out: &mut Vec<u8>, major: u8, n: u64) {
    if n < 24 {
        out.push((major << 5) | (n as u8));
    } else if n <= u8::MAX as u64 {
        out.push((major << 5) | 24);
        out.push(n as u8);
    } else if n <= u16::MAX as u64 {
        out.push((major << 5) | 25);
        out.extend_from_slice(&(n as u16).to_be_bytes());
    } else if n <= u32::MAX as u64 {
        out.push((major << 5) | 26);
        out.extend_from_slice(&(n as u32).to_be_bytes());
    } else {
        out.push((major << 5) | 27);
        out.extend_from_slice(&n.to_be_bytes());
    }
}

/// Maximum nesting depth the decoder accepts. Nemo's v1 encodings nest only a
/// few levels; a hard cap turns maliciously deep input into an error instead of
/// unbounded recursion (a stack overflow aborts the whole process, and these
/// routes decode before any authentication).
const MAX_DEPTH: usize = 16;

/// Maximum total number of CBOR values one `decode` may produce. Each `Value` is
/// ~32 bytes, so without a cap a definite array/map header can make the decoder
/// allocate ~32x the input (an 18 MB body → ~576 MB) on routes that decode
/// before authentication (M-2). Nemo's real messages hold only a handful of
/// values; this bound (~256 Ki values, a few MB) sits far above any legitimate
/// message and far below a memory-exhaustion DoS.
const MAX_VALUES: usize = 1 << 18;

/// Initial capacity cap for a decoded array/map so a large definite length in
/// the header cannot force a huge up-front allocation; the vector still grows as
/// real elements are parsed (each consumes input and one unit of the budget).
const PREALLOC_CAP: usize = 128;

pub fn decode(bytes: &[u8]) -> Result<Value> {
    let mut budget = MAX_VALUES;
    let (v, rest) = read_value(bytes, 0, &mut budget)?;
    if !rest.is_empty() {
        return Err(WireError::Cbor("trailing bytes"));
    }
    Ok(v)
}

fn read_value<'a>(input: &'a [u8], depth: usize, budget: &mut usize) -> Result<(Value, &'a [u8])> {
    if depth >= MAX_DEPTH {
        return Err(WireError::Cbor("nesting too deep"));
    }
    // One unit of the value budget per decoded value, container or scalar: caps
    // total allocation (M-2) so a definite length cannot amplify input to memory.
    *budget = budget
        .checked_sub(1)
        .ok_or(WireError::Cbor("too many items"))?;
    let (major, n, rest) = read_head(input)?;
    match major {
        0 => Ok((Value::Uint(n), rest)),
        2 => {
            let n = usize::try_from(n).map_err(|_| WireError::Cbor("bstr too large"))?;
            if rest.len() < n {
                return Err(WireError::Cbor("truncated bstr"));
            }
            Ok((Value::Bytes(rest[..n].to_vec()), &rest[n..]))
        }
        3 => {
            let n = usize::try_from(n).map_err(|_| WireError::Cbor("tstr too large"))?;
            if rest.len() < n {
                return Err(WireError::Cbor("truncated tstr"));
            }
            let s =
                std::str::from_utf8(&rest[..n]).map_err(|_| WireError::Cbor("tstr not utf-8"))?;
            Ok((Value::Text(s.to_owned()), &rest[n..]))
        }
        4 => {
            let count = usize::try_from(n).map_err(|_| WireError::Cbor("array too large"))?;
            // Each element needs ≥1 byte; reject before with_capacity (HPKE noise
            // can look like an 8-byte array length and overflow RawVec).
            if count > rest.len() {
                return Err(WireError::Cbor("array too large"));
            }
            let mut rest = rest;
            let mut items = Vec::with_capacity(count.min(PREALLOC_CAP));
            for _ in 0..count {
                let (v, r) = read_value(rest, depth + 1, budget)?;
                items.push(v);
                rest = r;
            }
            Ok((Value::Array(items), rest))
        }
        5 => {
            let count = usize::try_from(n).map_err(|_| WireError::Cbor("map too large"))?;
            // Each map entry needs a key (≥1 byte); same capacity-overflow guard.
            if count > rest.len() {
                return Err(WireError::Cbor("map too large"));
            }
            let mut rest = rest;
            let mut pairs = Vec::with_capacity(count.min(PREALLOC_CAP));
            let mut last_key: Option<u64> = None;
            for _ in 0..count {
                let (k, r) = read_value(rest, depth + 1, budget)?;
                let Value::Uint(key) = k else {
                    return Err(WireError::Cbor("map key must be uint"));
                };
                if let Some(prev) = last_key {
                    if key <= prev {
                        return Err(WireError::Cbor("map keys not strictly increasing"));
                    }
                }
                last_key = Some(key);
                let (v, r) = read_value(r, depth + 1, budget)?;
                pairs.push((key, v));
                rest = r;
            }
            Ok((Value::Map(pairs), rest))
        }
        _ => Err(WireError::Cbor("unsupported major type")),
    }
}

fn read_head(input: &[u8]) -> Result<(u8, u64, &[u8])> {
    let first = *input.first().ok_or(WireError::Cbor("empty"))?;
    let major = first >> 5;
    let ai = first & 0x1f;
    let rest = &input[1..];
    match ai {
        n @ 0..=23 => Ok((major, n as u64, rest)),
        24 => {
            let b = *rest.first().ok_or(WireError::Cbor("truncated u8"))?;
            Ok((major, b as u64, &rest[1..]))
        }
        25 => {
            if rest.len() < 2 {
                return Err(WireError::Cbor("truncated u16"));
            }
            let n = u16::from_be_bytes([rest[0], rest[1]]) as u64;
            Ok((major, n, &rest[2..]))
        }
        26 => {
            if rest.len() < 4 {
                return Err(WireError::Cbor("truncated u32"));
            }
            let n = u32::from_be_bytes(rest[..4].try_into().unwrap()) as u64;
            Ok((major, n, &rest[4..]))
        }
        27 => {
            if rest.len() < 8 {
                return Err(WireError::Cbor("truncated u64"));
            }
            let n = u64::from_be_bytes(rest[..8].try_into().unwrap());
            Ok((major, n, &rest[8..]))
        }
        _ => Err(WireError::Cbor("indefinite or reserved additional info")),
    }
}

pub fn map_get(map: &[(u64, Value)], key: u64) -> Result<&Value> {
    map_get_opt(map, key).ok_or(WireError::Cbor("missing map key"))
}

pub fn map_get_opt(map: &[(u64, Value)], key: u64) -> Option<&Value> {
    map.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}

pub fn expect_bytes(v: &Value) -> Result<&[u8]> {
    match v {
        Value::Bytes(b) => Ok(b),
        _ => Err(WireError::Cbor("expected bstr")),
    }
}

pub fn expect_text(v: &Value) -> Result<&str> {
    match v {
        Value::Text(s) => Ok(s),
        _ => Err(WireError::Cbor("expected tstr")),
    }
}

pub fn expect_uint(v: &Value) -> Result<u64> {
    match v {
        Value::Uint(n) => Ok(*n),
        _ => Err(WireError::Cbor("expected uint")),
    }
}

pub fn expect_map(v: &Value) -> Result<&[(u64, Value)]> {
    match v {
        Value::Map(m) => Ok(m),
        _ => Err(WireError::Cbor("expected map")),
    }
}

pub fn expect_array(v: &Value) -> Result<&[Value]> {
    match v {
        Value::Array(a) => Ok(a),
        _ => Err(WireError::Cbor("expected array")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_map() {
        let v = Value::Map(vec![
            (0, Value::Uint(1)),
            (1, Value::Bytes(vec![1, 2, 3])),
            (2, Value::Text("ab".into())),
        ]);
        let bytes = encode(&v);
        assert_eq!(decode(&bytes).unwrap(), v);
        // definite map of 3, keys 0,1,2
        assert_eq!(bytes[0], (5 << 5) | 3);
    }

    #[test]
    fn roundtrip_array() {
        let v = Value::Array(vec![Value::Text("relay".into()), Value::Uint(1)]);
        let bytes = encode(&v);
        assert_eq!(decode(&bytes).unwrap(), v);
        assert_eq!(bytes[0], (4 << 5) | 2);
    }

    #[test]
    fn oversized_array_length_is_error_not_panic() {
        // major 4, ai=27: definite array with a huge u64 count (HPKE-like noise).
        let mut bytes = vec![0x9bu8];
        bytes.extend_from_slice(&u64::MAX.to_be_bytes());
        bytes.extend_from_slice(&[0u8; 32]);
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn oversized_map_length_is_error_not_panic() {
        let mut bytes = vec![0xbbu8];
        bytes.extend_from_slice(&u64::MAX.to_be_bytes());
        bytes.extend_from_slice(&[0u8; 32]);
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn deeply_nested_input_is_error_not_stack_overflow() {
        // Each 0x81 opens a one-element array. Without a depth cap this recurses
        // until the thread stack overflows, which aborts the whole process.
        let mut bytes = vec![0x81u8; 10_000];
        bytes.push(0x00);
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn nesting_within_the_limit_still_decodes() {
        // 15 nested single-element arrays around a uint stays under MAX_DEPTH.
        let mut bytes = vec![0x81u8; 15];
        bytes.push(0x00);
        let v = decode(&bytes).unwrap();
        let mut cur = &v;
        for _ in 0..15 {
            match cur {
                Value::Array(items) if items.len() == 1 => cur = &items[0],
                other => panic!("expected nested array, got {other:?}"),
            }
        }
        assert_eq!(cur, &Value::Uint(0));
    }

    #[test]
    fn nesting_at_the_limit_is_rejected() {
        // 16 nested single-element arrays put the inner value at depth 16, which
        // the cap must reject — the off-by-one above the 15 that still decodes.
        let mut bytes = vec![0x81u8; 16];
        bytes.push(0x00);
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn oversized_array_header_is_rejected_not_allocated() {
        // M-2: a definite array header can claim far more elements than any real
        // message. The value budget must reject it rather than allocating ~32 B
        // per claimed element. 500 000 one-byte elements (> MAX_VALUES) with just
        // enough filler to pass the length guard must error, not OOM.
        let count: u32 = 500_000;
        let mut bytes = Vec::with_capacity(5 + count as usize);
        bytes.push(0x9au8); // major 4 (array), 4-byte length follows
        bytes.extend_from_slice(&count.to_be_bytes());
        bytes.resize(bytes.len() + count as usize, 0x00);
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn array_within_the_value_budget_still_decodes() {
        // A modest array (well under MAX_VALUES) still round-trips.
        let items: Vec<Value> = (0..1000u64).map(Value::Uint).collect();
        let bytes = encode(&Value::Array(items.clone()));
        assert_eq!(decode(&bytes).unwrap(), Value::Array(items));
    }
}
