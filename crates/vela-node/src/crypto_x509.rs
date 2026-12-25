//! Pure safe Rust X.509 certificate & asymmetric key parsing, inspection, and verification
//! backing `crypto.X509Certificate`, `KeyObject`, and `node:tls` certificate helpers.

use crate::crypto_ec::{Curve, PointForm};
use std::net::IpAddr;

// ---------------------------------------------------------------------------
// Minimal DER TLV helpers (zero-copy, exact slice boundaries)
// ---------------------------------------------------------------------------

/// Parse a single DER TLV, returning `(tag, full_tlv, value_bytes, remaining)`.
pub(crate) fn parse_tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8], &[u8])> {
    let &tag = input.first()?;
    let &len_byte = input.get(1)?;
    let (hdr_len, content_len) = if len_byte & 0x80 == 0 {
        (2usize, len_byte as usize)
    } else {
        let num_bytes = (len_byte & 0x7f) as usize;
        if num_bytes == 0 || num_bytes > 4 || input.len() < 2 + num_bytes {
            return None;
        }
        let mut len = 0usize;
        for &b in &input[2..2 + num_bytes] {
            len = (len << 8) | (b as usize);
        }
        (2 + num_bytes, len)
    };
    let end = hdr_len.checked_add(content_len)?;
    if end > input.len() {
        return None;
    }
    Some((tag, &input[..end], &input[hdr_len..end], &input[end..]))
}

pub(crate) fn decode_oid(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let first = bytes[0];
    let mut parts = vec![(first / 40) as u64, (first % 40) as u64];
    let mut i = 1;
    while i < bytes.len() {
        let mut val: u64 = 0;
        loop {
            let &b = bytes.get(i)?;
            i += 1;
            val = val.checked_shl(7)?.checked_add((b & 0x7f) as u64)?;
            if b & 0x80 == 0 {
                break;
            }
        }
        parts.push(val);
    }
    Some(
        parts
            .into_iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join("."),
    )
}

pub(crate) fn encode_der_len(len: usize, out: &mut Vec<u8>) {
    if len < 0x80 {
        out.push(len as u8);
    } else if len < 0x100 {
        out.push(0x81);
        out.push(len as u8);
    } else if len < 0x10000 {
        out.push(0x82);
        out.push((len >> 8) as u8);
        out.push((len & 0xff) as u8);
    } else {
        out.push(0x83);
        out.push((len >> 16) as u8);
        out.push(((len >> 8) & 0xff) as u8);
        out.push((len & 0xff) as u8);
    }
}

pub(crate) fn wrap_der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 5);
    out.push(tag);
    encode_der_len(content.len(), &mut out);
    out.extend_from_slice(content);
    out
}

// ---------------------------------------------------------------------------
// Base64 / PEM / JSON helpers
// ---------------------------------------------------------------------------

pub(crate) fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub(crate) fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            vals.push(255u8);
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        vals.push(v);
    }
    if vals.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() / 4 * 3);
    for chunk in vals.chunks(4) {
        let (a, b, c, d) = (chunk[0], chunk[1], chunk[2], chunk[3]);
        if a == 255 || b == 255 {
            return None;
        }
        out.push((a << 2) | (b >> 4));
        if c != 255 {
            out.push((b << 4) | (c >> 2));
            if d != 255 {
                out.push((c << 6) | d);
            }
        }
    }
    Some(out)
}

pub(crate) fn encode_pem(label: &str, der: &[u8]) -> String {
    let b64 = base64_encode(der);
    let mut out = String::with_capacity(b64.len() + label.len() * 2 + 40);
    out.push_str("-----BEGIN ");
    out.push_str(label);
    out.push_str("-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push('\n');
    }
    out.push_str("-----END ");
    out.push_str(label);
    out.push_str("-----\n");
    out
}

pub(crate) fn decode_pem_block(data: &[u8]) -> Option<(String, Vec<u8>)> {
    let s = std::str::from_utf8(data).ok()?;
    let begin_idx = s.find("-----BEGIN ")?;
    let after_begin = &s[begin_idx + 11..];
    let label_end = after_begin.find("-----")?;
    let label = after_begin[..label_end].trim().to_string();
    let body_start = &after_begin[label_end + 5..];
    let end_marker = format!("-----END {label}-----");
    let end_idx = body_start.find(&end_marker)?;
    let b64 = &body_start[..end_idx];
    let der = base64_decode(b64)?;
    Some((label, der))
}

pub(crate) fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn hex_colon(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(':');
        }
        out.push_str(&format!("{b:02X}"));
    }
    out
}

pub(crate) fn hex_upper(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02X}"));
    }
    out
}

// ---------------------------------------------------------------------------
// OID tables
// ---------------------------------------------------------------------------

fn attr_oid_short_name(oid: &str) -> &str {
    match oid {
        "2.5.4.3" => "CN",
        "2.5.4.4" => "SN",
        "2.5.4.5" => "serialNumber",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "ST",
        "2.5.4.9" => "street",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.12" => "title",
        "2.5.4.15" => "businessCategory",
        "2.5.4.17" => "postalCode",
        "2.5.4.42" => "GN",
        "1.2.840.113549.1.9.1" => "emailAddress",
        "0.9.2342.19200300.100.1.25" => "DC",
        "0.9.2342.19200300.100.1.1" => "UID",
        "1.3.6.1.4.1.311.60.2.1.1" => "jurisdictionL",
        "1.3.6.1.4.1.311.60.2.1.2" => "jurisdictionST",
        "1.3.6.1.4.1.311.60.2.1.3" => "jurisdictionC",
        other => other,
    }
}

fn sig_oid_name(oid: &str) -> Option<&'static str> {
    match oid {
        "1.2.840.113549.1.1.4" => Some("md5WithRSAEncryption"),
        "1.2.840.113549.1.1.5" => Some("sha1WithRSAEncryption"),
        "1.2.840.113549.1.1.10" => Some("rsassaPss"),
        "1.2.840.113549.1.1.11" => Some("sha256WithRSAEncryption"),
        "1.2.840.113549.1.1.12" => Some("sha384WithRSAEncryption"),
        "1.2.840.113549.1.1.13" => Some("sha512WithRSAEncryption"),
        "1.2.840.113549.1.1.14" => Some("sha224WithRSAEncryption"),
        "1.2.840.10045.4.1" => Some("ecdsa-with-SHA1"),
        "1.2.840.10045.4.3.1" => Some("ecdsa-with-SHA224"),
        "1.2.840.10045.4.3.2" => Some("ecdsa-with-SHA256"),
        "1.2.840.10045.4.3.3" => Some("ecdsa-with-SHA384"),
        "1.2.840.10045.4.3.4" => Some("ecdsa-with-SHA512"),
        "1.3.101.112" => Some("ED25519"),
        "1.3.101.113" => Some("ED448"),
        "1.2.840.10040.4.3" => Some("dsa-with-sha1"),
        "2.16.840.1.101.3.4.3.2" => Some("dsa_with_SHA256"),
        _ => None,
    }
}

fn curve_oid_info(oid: &str) -> Option<(&'static str, &'static str, usize)> {
    match oid {
        "1.2.840.10045.3.1.7" => Some(("prime256v1", "P-256", 256)),
        "1.3.132.0.34" => Some(("secp384r1", "P-384", 384)),
        "1.3.132.0.35" => Some(("secp521r1", "P-521", 521)),
        "1.3.132.0.10" => Some(("secp256k1", "secp256k1", 256)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// ASN.1 Time parsing & OpenSSL formatting
// ---------------------------------------------------------------------------

pub(crate) struct ParsedTime {
    openssl_str: String,
    unix_ms: Option<i64>,
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Convert UTC calendar date/time to Unix timestamp in milliseconds (exact Howard Hinnant civil formula).
fn utc_to_unix_ms(year: i64, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64; // [0, 399]
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    let days = era * 146097 + (doe as i64) - 719468;
    let secs = days * 86400 + (hour as i64) * 3600 + (min as i64) * 60 + (sec as i64);
    secs * 1000
}

fn parse_asn1_time(tag: u8, bytes: &[u8]) -> ParsedTime {
    let bad = || ParsedTime {
        openssl_str: "Bad time value".to_string(),
        unix_ms: None,
    };
    let Ok(s) = std::str::from_utf8(bytes) else {
        return bad();
    };
    let (year, rest): (i64, &str) = match tag {
        // UTCTime: YYMMDDHHMMSSZ (or YYMMDDHHMMZ)
        0x17 => {
            if s.len() < 11 || !s.ends_with('Z') {
                return bad();
            }
            let Ok(yy) = s[0..2].parse::<i64>() else {
                return bad();
            };
            let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
            (year, &s[2..s.len() - 1])
        }
        // GeneralizedTime: YYYYMMDDHHMMSSZ
        0x18 => {
            if s.len() < 13 || !s.ends_with('Z') {
                return bad();
            }
            let Ok(yyyy) = s[0..4].parse::<i64>() else {
                return bad();
            };
            (yyyy, &s[4..s.len() - 1])
        }
        _ => return bad(),
    };
    // Strip optional fractional seconds.
    let rest = rest.split('.').next().unwrap_or(rest);
    if rest.len() != 10 && rest.len() != 8 {
        return bad();
    }
    let Ok(month) = rest[0..2].parse::<u32>() else { return bad() };
    let Ok(day) = rest[2..4].parse::<u32>() else { return bad() };
    let Ok(hour) = rest[4..6].parse::<u32>() else { return bad() };
    let Ok(min) = rest[6..8].parse::<u32>() else { return bad() };
    let sec = if rest.len() == 10 {
        let Ok(v) = rest[8..10].parse::<u32>() else { return bad() };
        v
    } else {
        0
    };
    if !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || min > 59
        || sec > 59
    {
        return bad();
    }
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mon = MONTHS[(month - 1) as usize];
    let openssl_str = format!("{mon} {day:2} {hour:02}:{min:02}:{sec:02} {year} GMT");
    let unix_ms = Some(utc_to_unix_ms(year, month, day, hour, min, sec));
    ParsedTime {
        openssl_str,
        unix_ms,
    }
}

// ---------------------------------------------------------------------------
// X.509 Name parsing (preserving raw DER + distinguishing non-string tags)
// ---------------------------------------------------------------------------

pub(crate) struct NameAttr {
    key: String,
    value: Option<String>, // None if tag is not convertible by ASN1_STRING_to_UTF8
    raw_bytes: Vec<u8>,
}

fn decode_asn1_string(tag: u8, bytes: &[u8]) -> Option<String> {
    match tag {
        // UTF8String, PrintableString, IA5String, VisibleString, NumericString
        0x0C | 0x13 | 0x16 | 0x1A | 0x12 => std::str::from_utf8(bytes).ok().map(String::from),
        // T61String / TeletexString (Latin-1)
        0x14 => Some(bytes.iter().map(|&b| b as char).collect()),
        // BMPString (UTF-16BE)
        0x1E => {
            if bytes.len() % 2 != 0 {
                return None;
            }
            let u16s: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&u16s).ok()
        }
        // UniversalString (UTF-32BE)
        0x1C => {
            if bytes.len() % 4 != 0 {
                return None;
            }
            let mut s = String::new();
            for c in bytes.chunks_exact(4) {
                let cp = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
                s.push(char::from_u32(cp)?);
            }
            Some(s)
        }
        _ => None,
    }
}

fn parse_x509_name(name_content: &[u8]) -> Vec<Vec<NameAttr>> {
    let mut rdns = Vec::new();
    let mut cur = name_content;
    while !cur.is_empty() {
        let Some((tag, _, set_content, rest)) = parse_tlv(cur) else {
            break;
        };
        cur = rest;
        if tag != 0x31 {
            continue;
        }
        let mut attrs = Vec::new();
        let mut inner = set_content;
        while !inner.is_empty() {
            let Some((atag, _, seq_content, irest)) = parse_tlv(inner) else {
                break;
            };
            inner = irest;
            if atag != 0x30 {
                continue;
            }
            let Some((otag, _, oid_bytes, after_oid)) = parse_tlv(seq_content) else {
                continue;
            };
            if otag != 0x06 {
                continue;
            }
            let Some(oid) = decode_oid(oid_bytes) else {
                continue;
            };
            let Some((vtag, _, val_bytes, _)) = parse_tlv(after_oid) else {
                continue;
            };
            let key = attr_oid_short_name(&oid).to_string();
            let value = decode_asn1_string(vtag, val_bytes);
            attrs.push(NameAttr {
                key,
                value,
                raw_bytes: val_bytes.to_vec(),
            });
        }
        if !attrs.is_empty() {
            rdns.push(attrs);
        }
    }
    rdns
}

fn escape_x509_attr_value(v: &str, rfc2253_ctrl_raw: bool) -> String {
    let mut out = String::with_capacity(v.len());
    let chars: Vec<char> = v.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        let code = ch as u32;
        if code < 0x20 || code == 0x7f {
            if rfc2253_ctrl_raw {
                // Node unsets ASN1_STRFLGS_ESC_CTRL for DirName and lets outer JSON escaping handle ctrl chars.
                out.push(ch);
            } else {
                out.push_str(&format!("\\{:02X}", code));
            }
        } else if matches!(ch, ',' | '+' | '"' | '\\' | '<' | '>' | ';') {
            out.push('\\');
            out.push(ch);
        } else if idx == 0 && (ch == ' ' || ch == '#') {
            out.push('\\');
            out.push(ch);
        } else if idx + 1 == chars.len() && ch == ' ' {
            out.push('\\');
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    out
}

fn format_name_multiline(rdns: &[Vec<NameAttr>]) -> String {
    let mut lines = Vec::new();
    for rdn in rdns {
        let mut parts = Vec::new();
        for attr in rdn {
            if let Some(ref v) = attr.value {
                parts.push(format!("{}={}", attr.key, escape_x509_attr_value(v, false)));
            } else {
                parts.push(format!("{}=#{}", attr.key, hex_upper(&attr.raw_bytes)));
            }
        }
        if !parts.is_empty() {
            lines.push(parts.join(" + "));
        }
    }
    lines.join("\n")
}

fn format_name_rfc2253(rdns: &[Vec<NameAttr>]) -> String {
    let mut rdn_strs = Vec::new();
    for rdn in rdns.iter().rev() {
        let mut parts = Vec::new();
        for attr in rdn {
            if let Some(ref v) = attr.value {
                parts.push(format!("{}={}", attr.key, escape_x509_attr_value(v, true)));
            } else {
                parts.push(format!("{}=#{}", attr.key, hex_upper(&attr.raw_bytes)));
            }
        }
        if !parts.is_empty() {
            rdn_strs.push(parts.join("+"));
        }
    }
    rdn_strs.join(",")
}

fn format_name_legacy_json(rdns: &[Vec<NameAttr>]) -> String {
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for rdn in rdns {
        for attr in rdn {
            // Match OpenSSL ASN1_STRING_to_UTF8: skip attributes that cannot convert to UTF-8.
            let Some(ref v) = attr.value else {
                continue;
            };
            if !map.contains_key(&attr.key) {
                order.push(attr.key.clone());
            }
            map.entry(attr.key.clone()).or_default().push(v.clone());
        }
    }
    let mut parts = Vec::new();
    for k in order {
        let vals = &map[&k];
        if vals.len() == 1 {
            parts.push(format!("{}:{}", json_escape(&k), json_escape(&vals[0])));
        } else {
            let arr: Vec<String> = vals.iter().map(|s| json_escape(s)).collect();
            parts.push(format!("{}:[{}]", json_escape(&k), arr.join(",")));
        }
    }
    format!("{{{}}}", parts.join(","))
}

// ---------------------------------------------------------------------------
// Extensions: SAN, AIA (infoAccess), BasicConstraints, EKU
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(crate) enum SanEntry {
    Dns(String),
    Email(String),
    Uri(String),
    Ip(IpAddr),
    DirName(String),
    OtherName(String),
    Raw(String),
}

pub(crate) enum SanParseResult {
    Absent,
    Malformed,
    Present(Vec<SanEntry>),
}

fn decode_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

fn parse_othername_value(gval: &[u8]) -> String {
    // OtherName ::= SEQUENCE { type-id OBJECT IDENTIFIER, value [0] EXPLICIT ANY }
    let Some((0x06, _, oid_bytes, after_oid)) = parse_tlv(gval) else {
        return "<unsupported>".to_string();
    };
    let Some(oid) = decode_oid(oid_bytes) else {
        return "<unsupported>".to_string();
    };
    let Some((0xA0, _, explicit_inner, _)) = parse_tlv(after_oid) else {
        return "<unsupported>".to_string();
    };
    let Some((vtag, _, vbytes, _)) = parse_tlv(explicit_inner) else {
        return "<unsupported>".to_string();
    };
    match oid.as_str() {
        // id-on-xmppAddr (RFC 6120): must be UTF8String (0x0C)
        "1.3.6.1.5.5.7.8.5" if vtag == 0x0C => {
            if let Ok(s) = std::str::from_utf8(vbytes) {
                format!("XmppAddr:{s}")
            } else {
                "<unsupported>".to_string()
            }
        }
        // id-on-dnsSRV (RFC 4985): must be IA5String (0x16)
        "1.3.6.1.5.5.7.8.7" if vtag == 0x16 => {
            format!("SRVName:{}", decode_latin1(vbytes))
        }
        _ => "<unsupported>".to_string(),
    }
}

/// Node.js JSON-compatible escaping for SAN / AIA GeneralName values.
fn escape_general_name(val: &str, for_san: bool, escape_non_ascii: bool) -> String {
    let needs_escape = val.chars().any(|c| {
        let cp = c as u32;
        if cp < 0x20 || cp == 0x7f || c == '"' || c == '\\' {
            return true;
        }
        if for_san && c == ',' {
            return true;
        }
        if !for_san && c == '\n' {
            return true;
        }
        if escape_non_ascii && cp >= 0x80 {
            return true;
        }
        false
    });
    if !needs_escape {
        return val.to_string();
    }
    let mut out = String::with_capacity(val.len() + 8);
    out.push('"');
    for c in val.chars() {
        let cp = c as u32;
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            ',' if for_san => out.push_str("\\u002c"),
            _ if cp < 0x20 || cp == 0x7f || (escape_non_ascii && cp >= 0x80) => {
                out.push_str(&format!("\\u{cp:04x}"));
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn format_ip_openssl(ip: &IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => {
            let s = v6.segments();
            format!(
                "{:X}:{:X}:{:X}:{:X}:{:X}:{:X}:{:X}:{:X}",
                s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]
            )
        }
    }
}

fn parse_san_extension(extn_value: &[u8]) -> SanParseResult {
    let Some((tag, _, seq_content, rem)) = parse_tlv(extn_value) else {
        return SanParseResult::Malformed;
    };
    if tag != 0x30 || !rem.is_empty() || seq_content.is_empty() {
        // RFC 5280: GeneralNames ::= SEQUENCE SIZE (1..MAX) OF GeneralName
        return SanParseResult::Malformed;
    }
    let mut entries = Vec::new();
    let mut cur = seq_content;
    while !cur.is_empty() {
        let Some((gtag, _, gval, rest)) = parse_tlv(cur) else {
            return SanParseResult::Malformed;
        };
        cur = rest;
        match gtag {
            // [1] rfc822Name (IA5String)
            0x81 => {
                entries.push(SanEntry::Email(decode_latin1(gval)));
            }
            // [2] dNSName (IA5String)
            0x82 => {
                entries.push(SanEntry::Dns(decode_latin1(gval)));
            }
            // [6] uniformResourceIdentifier (IA5String)
            0x86 => {
                entries.push(SanEntry::Uri(decode_latin1(gval)));
            }
            // [7] iPAddress (OCTET STRING)
            0x87 => {
                if gval.len() == 4 {
                    entries.push(SanEntry::Ip(IpAddr::V4(std::net::Ipv4Addr::new(
                        gval[0], gval[1], gval[2], gval[3],
                    ))));
                } else if gval.len() == 16 {
                    let mut segs = [0u16; 8];
                    for i in 0..8 {
                        segs[i] = u16::from_be_bytes([gval[i * 2], gval[i * 2 + 1]]);
                    }
                    entries.push(SanEntry::Ip(IpAddr::V6(std::net::Ipv6Addr::from(segs))));
                } else {
                    entries.push(SanEntry::Raw(format!(
                        "IP Address:<invalid length={}>",
                        gval.len()
                    )));
                }
            }
            // [8] registeredID (OID)
            0x88 => {
                if let Some(oid) = decode_oid(gval) {
                    entries.push(SanEntry::Raw(format!("Registered ID:{oid}")));
                }
            }
            // [4] directoryName
            0xA4 => {
                if let Some((0x30, _, inner, _)) = parse_tlv(gval) {
                    let rdns = parse_x509_name(inner);
                    entries.push(SanEntry::DirName(format_name_rfc2253(&rdns)));
                }
            }
            // [0] otherName
            0xA0 => {
                entries.push(SanEntry::OtherName(parse_othername_value(gval)));
            }
            _ => {
                entries.push(SanEntry::Raw("othername:<unsupported>".to_string()));
            }
        }
    }
    if entries.is_empty() {
        return SanParseResult::Malformed;
    }
    SanParseResult::Present(entries)
}

fn format_san_entries(entries: &[SanEntry]) -> String {
    let mut parts = Vec::with_capacity(entries.len());
    for e in entries {
        match e {
            SanEntry::Dns(d) => parts.push(format!("DNS:{}", escape_general_name(d, true, true))),
            SanEntry::Email(m) => {
                parts.push(format!("email:{}", escape_general_name(m, true, true)))
            }
            SanEntry::Uri(u) => parts.push(format!("URI:{}", escape_general_name(u, true, true))),
            SanEntry::Ip(ip) => parts.push(format!("IP Address:{}", format_ip_openssl(ip))),
            SanEntry::DirName(dn) => {
                parts.push(format!("DirName:{}", escape_general_name(dn, true, false)))
            }
            SanEntry::OtherName(on) => {
                if on == "<unsupported>" {
                    parts.push("othername:<unsupported>".to_string());
                } else {
                    parts.push(format!(
                        "othername:{}",
                        escape_general_name(on, true, false)
                    ));
                }
            }
            SanEntry::Raw(o) => parts.push(o.clone()),
        }
    }
    parts.join(", ")
}

fn parse_aia_extension(extn_value: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some((0x30, _, seq_content, _)) = parse_tlv(extn_value) else {
        return out;
    };
    let mut cur = seq_content;
    while !cur.is_empty() {
        let Some((0x30, _, ad_content, rest)) = parse_tlv(cur) else {
            break;
        };
        cur = rest;
        let Some((0x06, _, oid_bytes, after_oid)) = parse_tlv(ad_content) else {
            continue;
        };
        let Some(oid) = decode_oid(oid_bytes) else {
            continue;
        };
        let method = match oid.as_str() {
            "1.3.6.1.5.5.7.48.1" => "OCSP".to_string(),
            "1.3.6.1.5.5.7.48.2" => "CA Issuers".to_string(),
            other => other.to_string(),
        };
        let Some((ltag, _, lval, _)) = parse_tlv(after_oid) else {
            continue;
        };
        let (kind, val) = match ltag {
            0x86 => ("URI", decode_latin1(lval)),
            0x82 => ("DNS", decode_latin1(lval)),
            0x81 => ("email", decode_latin1(lval)),
            0xA0 => ("othername", parse_othername_value(lval)),
            _ => continue,
        };
        out.push((format!("{method} - {kind}"), val));
    }
    out
}

fn parse_eku_extension(extn_value: &[u8]) -> Option<Vec<String>> {
    let (0x30, _, seq_content, _) = parse_tlv(extn_value)? else {
        return None;
    };
    let mut oids = Vec::new();
    let mut cur = seq_content;
    while !cur.is_empty() {
        let (0x06, _, oid_bytes, rest) = parse_tlv(cur)? else {
            return None;
        };
        cur = rest;
        oids.push(decode_oid(oid_bytes)?);
    }
    if oids.is_empty() {
        None
    } else {
        Some(oids)
    }
}

fn parse_basic_constraints_ca(extn_value: &[u8]) -> bool {
    let Some((0x30, _, seq_content, _)) = parse_tlv(extn_value) else {
        return false;
    };
    if let Some((0x01, _, val, _)) = parse_tlv(seq_content) {
        return val.first().copied().unwrap_or(0) != 0;
    }
    false
}

// ---------------------------------------------------------------------------
// SPKI & Public / Private Key helpers
// ---------------------------------------------------------------------------

#[allow(dead_code)]
pub(crate) struct SpkiInfo {
    pub(crate) alg_oid: String,
    pub(crate) param_oid: Option<String>,
    pub(crate) bitstring_bytes: Vec<u8>,
    pub(crate) spki_der: Vec<u8>,
    pub(crate) valid: bool,
    pub(crate) rsa_modulus: Option<Vec<u8>>,
    pub(crate) rsa_exponent: Option<Vec<u8>>,
    pub(crate) rsa_bits: Option<usize>,
    pub(crate) ec_curve_asn1: Option<&'static str>,
    pub(crate) ec_curve_nist: Option<&'static str>,
    pub(crate) ec_bits: Option<usize>,
}

pub(crate) fn parse_spki(spki_der: &[u8]) -> Option<SpkiInfo> {
    let (0x30, _, seq, rem) = parse_tlv(spki_der)? else {
        return None;
    };
    if !rem.is_empty() {
        return None;
    }
    let (0x30, _, alg_seq, after_alg) = parse_tlv(seq)? else {
        return None;
    };
    let (0x06, _, oid_bytes, alg_params) = parse_tlv(alg_seq)? else {
        return None;
    };
    let alg_oid = decode_oid(oid_bytes)?;
    let param_oid = if !alg_params.is_empty() {
        match parse_tlv(alg_params) {
            Some((0x06, _, pbytes, _)) => decode_oid(pbytes),
            _ => None,
        }
    } else {
        None
    };
    let (0x03, _, bs, after_bs) = parse_tlv(after_alg)? else {
        return None;
    };
    if !after_bs.is_empty() || bs.is_empty() {
        return None;
    }
    let unused_bits = bs[0];
    let key_bytes = &bs[1..];
    let mut info = SpkiInfo {
        alg_oid: alg_oid.clone(),
        param_oid: param_oid.clone(),
        bitstring_bytes: key_bytes.to_vec(),
        spki_der: spki_der.to_vec(),
        valid: unused_bits == 0 && !key_bytes.is_empty(),
        rsa_modulus: None,
        rsa_exponent: None,
        rsa_bits: None,
        ec_curve_asn1: None,
        ec_curve_nist: None,
        ec_bits: None,
    };

    if alg_oid == "1.2.840.113549.1.1.1" || alg_oid == "1.2.840.113549.1.1.10" {
        // Must parse cleanly as RSAPublicKey ::= SEQUENCE { modulus INTEGER, publicExponent INTEGER }
        info.valid = false;
        if unused_bits == 0
            && let Some((0x30, _, rsa_seq, rsa_rem)) = parse_tlv(key_bytes)
            && rsa_rem.is_empty()
            && let Some((0x02, _, mod_raw, after_mod)) = parse_tlv(rsa_seq)
            && let Some((0x02, _, exp_raw, after_exp)) = parse_tlv(after_mod)
            && after_exp.is_empty()
            && !mod_raw.is_empty()
            && !exp_raw.is_empty()
        {
            // Strip leading 0x00 sign byte(s)
            let mut m = mod_raw;
            while m.len() > 1 && m[0] == 0 {
                m = &m[1..];
            }
            let mut e = exp_raw;
            while e.len() > 1 && e[0] == 0 {
                e = &e[1..];
            }
            // Check non-negative DER integer (if original MSB was 1 without leading 0x00, invalid)
            if (mod_raw[0] & 0x80) == 0 && (exp_raw[0] & 0x80) == 0 && !m.is_empty() {
                let leading_zeros = m[0].leading_zeros() as usize;
                let bits = m.len() * 8 - leading_zeros;
                info.rsa_modulus = Some(m.to_vec());
                info.rsa_exponent = Some(e.to_vec());
                info.rsa_bits = Some(bits);
                info.valid = true;
            }
        }
    } else if alg_oid == "1.2.840.10045.2.1" {
        if let Some(ref poid) = param_oid
            && let Some((asn1, nist, bits)) = curve_oid_info(poid)
        {
            info.ec_curve_asn1 = Some(asn1);
            info.ec_curve_nist = Some(nist);
            info.ec_bits = Some(bits);
        }
    } else if alg_oid == "1.3.101.112" {
        // Ed25519 public key is 32 bytes
        info.valid = unused_bits == 0 && key_bytes.len() == 32;
    }

    Some(info)
}

// ---------------------------------------------------------------------------
// Full X.509 certificate parser (handling v1, v3, bad dates, malformed SAN/SPKI)
// ---------------------------------------------------------------------------

#[allow(dead_code)]
pub(crate) struct ParsedCert<'a> {
    pub(crate) der: &'a [u8],
    pub(crate) tbs_raw: &'a [u8],
    pub(crate) version: u8, // 0=v1, 1=v2, 2=v3
    pub(crate) serial_raw: &'a [u8],
    pub(crate) issuer_raw: &'a [u8],
    pub(crate) issuer_rdns: Vec<Vec<NameAttr>>,
    pub(crate) valid_from: ParsedTime,
    pub(crate) valid_to: ParsedTime,
    pub(crate) subject_raw: &'a [u8],
    pub(crate) subject_rdns: Vec<Vec<NameAttr>>,
    pub(crate) spki_raw: &'a [u8],
    pub(crate) spki: SpkiInfo,
    pub(crate) san: SanParseResult,
    pub(crate) aia: Vec<(String, String)>,
    pub(crate) eku: Option<Vec<String>>,
    pub(crate) is_ca: bool,
    pub(crate) has_basic_constraints: bool,
    pub(crate) sig_alg_oid: String,
    pub(crate) sig_alg_params: &'a [u8],
    pub(crate) sig_value: &'a [u8],
}

pub(crate) fn parse_cert_der(der: &[u8]) -> Result<ParsedCert<'_>, String> {
    let (0x30, _, cert_seq, rem) = parse_tlv(der).ok_or("Invalid X.509 certificate DER")? else {
        return Err("X.509 certificate must be a SEQUENCE".to_string());
    };
    if !rem.is_empty() {
        return Err("Trailing bytes after X.509 certificate".to_string());
    }
    let (0x30, tbs_raw, mut tbs, after_tbs) =
        parse_tlv(cert_seq).ok_or("Invalid TBSCertificate")?
    else {
        return Err("Invalid TBSCertificate tag".to_string());
    };
    let (0x30, _, sig_alg_seq, after_sig_alg) =
        parse_tlv(after_tbs).ok_or("Invalid signatureAlgorithm")?
    else {
        return Err("Invalid signatureAlgorithm tag".to_string());
    };
    let (0x06, _, sig_oid_bytes, sig_alg_params) =
        parse_tlv(sig_alg_seq).ok_or("Invalid signatureAlgorithm OID")?
    else {
        return Err("Invalid signatureAlgorithm OID tag".to_string());
    };
    let sig_alg_oid = decode_oid(sig_oid_bytes).ok_or("Malformed signatureAlgorithm OID")?;
    let (0x03, _, sig_bs, _) = parse_tlv(after_sig_alg).ok_or("Invalid signatureValue")? else {
        return Err("Invalid signatureValue tag".to_string());
    };
    if sig_bs.is_empty() {
        return Err("Empty signatureValue".to_string());
    }
    let sig_value = &sig_bs[1..];

    // TBSCertificate fields:
    // Optional [0] EXPLICIT version
    let mut version = 0u8;
    if tbs.first() == Some(&0xA0) {
        let (_, _, ver_inner, rest) = parse_tlv(tbs).ok_or("Invalid version")?;
        if let Some((0x02, _, vbytes, _)) = parse_tlv(ver_inner) {
            version = vbytes.last().copied().unwrap_or(0);
        }
        tbs = rest;
    }
    // serialNumber INTEGER
    let (0x02, _, serial_raw, rest) = parse_tlv(tbs).ok_or("Invalid serialNumber")? else {
        return Err("Invalid serialNumber tag".to_string());
    };
    tbs = rest;
    // signature AlgorithmIdentifier
    let (0x30, _, _, rest) = parse_tlv(tbs).ok_or("Invalid tbs.signature")? else {
        return Err("Invalid tbs.signature tag".to_string());
    };
    tbs = rest;
    // issuer Name
    let (0x30, issuer_raw, issuer_content, rest) = parse_tlv(tbs).ok_or("Invalid issuer")? else {
        return Err("Invalid issuer tag".to_string());
    };
    let issuer_rdns = parse_x509_name(issuer_content);
    tbs = rest;
    // validity Validity ::= SEQUENCE { notBefore Time, notAfter Time }
    let (0x30, _, val_content, rest) = parse_tlv(tbs).ok_or("Invalid validity")? else {
        return Err("Invalid validity tag".to_string());
    };
    let (nb_tag, _, nb_bytes, after_nb) = parse_tlv(val_content).ok_or("Invalid notBefore")?;
    let (na_tag, _, na_bytes, _) = parse_tlv(after_nb).ok_or("Invalid notAfter")?;
    let valid_from = parse_asn1_time(nb_tag, nb_bytes);
    let valid_to = parse_asn1_time(na_tag, na_bytes);
    tbs = rest;
    // subject Name
    let (0x30, subject_raw, subject_content, rest) =
        parse_tlv(tbs).ok_or("Invalid subject")?
    else {
        return Err("Invalid subject tag".to_string());
    };
    let subject_rdns = parse_x509_name(subject_content);
    tbs = rest;
    // subjectPublicKeyInfo SubjectPublicKeyInfo
    let (0x30, spki_raw, _, rest) = parse_tlv(tbs).ok_or("Invalid subjectPublicKeyInfo")? else {
        return Err("Invalid subjectPublicKeyInfo tag".to_string());
    };
    let spki = parse_spki(spki_raw).ok_or("Malformed subjectPublicKeyInfo")?;
    tbs = rest;

    // Optional issuerUniqueID [1], subjectUniqueID [2], extensions [3]
    let mut san = SanParseResult::Absent;
    let mut aia = Vec::new();
    let mut eku = None;
    let mut is_ca = false;
    let mut has_basic_constraints = false;

    while !tbs.is_empty() {
        let Some((etag, _, econtent, rest)) = parse_tlv(tbs) else {
            break;
        };
        tbs = rest;
        if etag == 0xA3 {
            // extensions ::= SEQUENCE OF Extension
            if let Some((0x30, _, mut exts, _)) = parse_tlv(econtent) {
                while !exts.is_empty() {
                    let Some((0x30, _, ext_seq, erest)) = parse_tlv(exts) else {
                        break;
                    };
                    exts = erest;
                    let Some((0x06, _, eoid_bytes, mut after_eoid)) = parse_tlv(ext_seq) else {
                        continue;
                    };
                    let Some(eoid) = decode_oid(eoid_bytes) else {
                        continue;
                    };
                    // Optional critical BOOLEAN
                    if after_eoid.first() == Some(&0x01) {
                        if let Some((_, _, _, r)) = parse_tlv(after_eoid) {
                            after_eoid = r;
                        }
                    }
                    let Some((0x04, _, extn_value, _)) = parse_tlv(after_eoid) else {
                        continue;
                    };
                    match eoid.as_str() {
                        "2.5.29.17" => {
                            san = parse_san_extension(extn_value);
                        }
                        "1.3.6.1.5.5.7.1.1" => {
                            aia = parse_aia_extension(extn_value);
                        }
                        "2.5.29.37" => {
                            eku = parse_eku_extension(extn_value);
                        }
                        "2.5.29.19" => {
                            has_basic_constraints = true;
                            is_ca = parse_basic_constraints_ca(extn_value);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    // OpenSSL X509_check_ca: for X.509 v1 certs with no BasicConstraints, self-signed v1 is CA
    if !has_basic_constraints && version == 0 && issuer_raw == subject_raw {
        is_ca = true;
    }

    Ok(ParsedCert {
        der,
        tbs_raw,
        version,
        serial_raw,
        issuer_raw,
        issuer_rdns,
        valid_from,
        valid_to,
        subject_raw,
        subject_rdns,
        spki_raw,
        spki,
        san,
        aia,
        eku,
        is_ca,
        has_basic_constraints,
        sig_alg_oid,
        sig_alg_params,
        sig_value,
    })
}

pub(crate) fn extract_cert_der(input: &[u8]) -> Result<Vec<u8>, String> {
    if let Some((label, der)) = decode_pem_block(input) {
        if label.contains("CERTIFICATE") {
            return Ok(der);
        }
    }
    Ok(input.to_vec())
}

// ---------------------------------------------------------------------------
// Inspection & Legacy object JSON serialization
// ---------------------------------------------------------------------------

pub(crate) fn inspect_cert_json(input: &[u8]) -> Result<(Vec<u8>, String), String> {
    let der = extract_cert_der(input)?;
    let cert = parse_cert_der(&der)?;
    let sha1 = crate::crypto::HashAlg::Sha1.digest(&der);
    let sha256 = crate::crypto::HashAlg::Sha256.digest(&der);
    let sha512 = crate::crypto::HashAlg::Sha512.digest(&der);

    let mut serial = cert.serial_raw;
    while serial.len() > 1 && serial[0] == 0 {
        serial = &serial[1..];
    }

    let subject_str = format_name_multiline(&cert.subject_rdns);
    let issuer_str = format_name_multiline(&cert.issuer_rdns);
    let pem = encode_pem("CERTIFICATE", &der);

    let (san_json, san_error) = match &cert.san {
        SanParseResult::Absent => ("null".to_string(), false),
        SanParseResult::Malformed => ("null".to_string(), true),
        SanParseResult::Present(entries) => (json_escape(&format_san_entries(entries)), false),
    };

    let info_access_json = if cert.aia.is_empty() {
        "null".to_string()
    } else {
        let lines: Vec<String> = cert
            .aia
            .iter()
            .map(|(k, v)| {
                let formatted = if k.ends_with("othername") && v == "<unsupported>" {
                    v.clone()
                } else {
                    escape_general_name(v, false, !k.ends_with("othername"))
                };
                format!("{k}:{formatted}")
            })
            .collect();
        json_escape(&lines.join("\n"))
    };

    let key_usage_json = match &cert.eku {
        None => "null".to_string(),
        Some(oids) => {
            let items: Vec<String> = oids.iter().map(|o| json_escape(o)).collect();
            format!("[{}]", items.join(","))
        }
    };

    let sig_alg_json = match sig_oid_name(&cert.sig_alg_oid) {
        Some(name) => json_escape(name),
        None => "null".to_string(),
    };

    let valid_from_ms = match cert.valid_from.unix_ms {
        Some(ms) => ms.to_string(),
        None => "null".to_string(),
    };
    let valid_to_ms = match cert.valid_to.unix_ms {
        Some(ms) => ms.to_string(),
        None => "null".to_string(),
    };

    let json = format!(
        concat!(
            "{{",
            "\"subject\":{},",
            "\"issuer\":{},",
            "\"subjectAltName\":{},",
            "\"sanError\":{},",
            "\"infoAccess\":{},",
            "\"validFrom\":{},",
            "\"validTo\":{},",
            "\"validFromMs\":{},",
            "\"validToMs\":{},",
            "\"fingerprint\":{},",
            "\"fingerprint256\":{},",
            "\"fingerprint512\":{},",
            "\"keyUsage\":{},",
            "\"serialNumber\":{},",
            "\"signatureAlgorithm\":{},",
            "\"signatureAlgorithmOid\":{},",
            "\"pem\":{},",
            "\"ca\":{},",
            "\"spkiBase64\":{},",
            "\"spkiValid\":{}",
            "}}"
        ),
        json_escape(&subject_str),
        json_escape(&issuer_str),
        san_json,
        san_error,
        info_access_json,
        json_escape(&cert.valid_from.openssl_str),
        json_escape(&cert.valid_to.openssl_str),
        valid_from_ms,
        valid_to_ms,
        json_escape(&hex_colon(&sha1)),
        json_escape(&hex_colon(&sha256)),
        json_escape(&hex_colon(&sha512)),
        key_usage_json,
        json_escape(&hex_upper(serial)),
        sig_alg_json,
        json_escape(&cert.sig_alg_oid),
        json_escape(&pem),
        cert.is_ca,
        json_escape(&base64_encode(cert.spki_raw)),
        cert.spki.valid,
    );

    Ok((der, json))
}

pub(crate) fn legacy_cert_json(der: &[u8]) -> Result<String, String> {
    let cert = parse_cert_der(der)?;
    let sha1 = crate::crypto::HashAlg::Sha1.digest(der);
    let sha256 = crate::crypto::HashAlg::Sha256.digest(der);
    let sha512 = crate::crypto::HashAlg::Sha512.digest(der);
    let raw_b64 = base64_encode(der);

    let mut serial = cert.serial_raw;
    while serial.len() > 1 && serial[0] == 0 {
        serial = &serial[1..];
    }

    let mut fields = Vec::new();
    fields.push(format!("\"subject\":{}", format_name_legacy_json(&cert.subject_rdns)));
    fields.push(format!("\"issuer\":{}", format_name_legacy_json(&cert.issuer_rdns)));

    match &cert.san {
        SanParseResult::Absent => {}
        SanParseResult::Malformed => {
            // Node's defense against CN fallback when SAN is present but malformed.
            fields.push("\"subjectaltname\":\"DNS:\"".to_string());
        }
        SanParseResult::Present(entries) => {
            fields.push(format!(
                "\"subjectaltname\":{}",
                json_escape(&format_san_entries(entries))
            ));
        }
    }

    if !cert.aia.is_empty() {
        let mut order: Vec<String> = Vec::new();
        let mut map: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
        for (k, v) in &cert.aia {
            if !map.contains_key(k) {
                order.push(k.clone());
            }
            map.entry(k.clone()).or_default().push(v.clone());
        }
        let mut aia_parts = Vec::new();
        for k in order {
            let vals: Vec<String> = map[&k].iter().map(|s| json_escape(s)).collect();
            aia_parts.push(format!("{}:[{}]", json_escape(&k), vals.join(",")));
        }
        fields.push(format!("\"infoAccess\":{{{}}}", aia_parts.join(",")));
    }

    if cert.spki.valid {
        if cert.spki.alg_oid == "1.2.840.113549.1.1.1" {
            // Standard RSA
            fields.push(format!(
                "\"pubkeyBase64\":{}",
                json_escape(&base64_encode(cert.spki_raw))
            ));
            if let Some(ref m) = cert.spki.rsa_modulus {
                fields.push(format!("\"modulus\":{}", json_escape(&hex_upper(m))));
            }
            if let Some(bits) = cert.spki.rsa_bits {
                fields.push(format!("\"bits\":{bits}"));
            }
            if let Some(ref e) = cert.spki.rsa_exponent {
                let mut e_hex = String::new();
                for &b in e {
                    e_hex.push_str(&format!("{b:02x}"));
                }
                let trimmed = e_hex.trim_start_matches('0');
                let exp_str = if trimmed.is_empty() {
                    "0x0".to_string()
                } else {
                    format!("0x{trimmed}")
                };
                fields.push(format!("\"exponent\":{}", json_escape(&exp_str)));
            }
        } else if cert.spki.alg_oid == "1.2.840.113549.1.1.10" {
            // RSA-PSS: Node puts SPKI DER in `pubkey` (OpenSSL 3 i2d_PUBKEY)
            fields.push(format!(
                "\"pubkeyBase64\":{}",
                json_escape(&base64_encode(cert.spki_raw))
            ));
            if let Some(bits) = cert.spki.rsa_bits {
                fields.push(format!("\"bits\":{bits}"));
            }
        } else if cert.spki.alg_oid == "1.2.840.10045.2.1" {
            fields.push(format!(
                "\"pubkeyBase64\":{}",
                json_escape(&base64_encode(&cert.spki.bitstring_bytes))
            ));
            if let Some(bits) = cert.spki.ec_bits {
                fields.push(format!("\"bits\":{bits}"));
            }
            if let Some(asn1) = cert.spki.ec_curve_asn1 {
                fields.push(format!("\"asn1Curve\":{}", json_escape(asn1)));
            }
            if let Some(nist) = cert.spki.ec_curve_nist {
                fields.push(format!("\"nistCurve\":{}", json_escape(nist)));
            }
        } else {
            fields.push(format!(
                "\"pubkeyBase64\":{}",
                json_escape(&base64_encode(cert.spki_raw))
            ));
        }
    }

    if let Some(ref oids) = cert.eku {
        let items: Vec<String> = oids.iter().map(|o| json_escape(o)).collect();
        fields.push(format!("\"ext_key_usage\":[{}]", items.join(",")));
    }

    fields.push(format!("\"ca\":{}", cert.is_ca));
    fields.push(format!("\"valid_from\":{}", json_escape(&cert.valid_from.openssl_str)));
    fields.push(format!("\"valid_to\":{}", json_escape(&cert.valid_to.openssl_str)));
    fields.push(format!("\"fingerprint\":{}", json_escape(&hex_colon(&sha1))));
    fields.push(format!("\"fingerprint256\":{}", json_escape(&hex_colon(&sha256))));
    fields.push(format!("\"fingerprint512\":{}", json_escape(&hex_colon(&sha512))));
    fields.push(format!("\"serialNumber\":{}", json_escape(&hex_upper(serial))));
    fields.push(format!("\"rawBase64\":{}", json_escape(&raw_b64)));

    Ok(format!("{{{}}}", fields.join(",")))
}

// ---------------------------------------------------------------------------
// Cryptographic verification using `ring`
// ---------------------------------------------------------------------------

fn parse_pss_hash_oid(params: &[u8]) -> Option<String> {
    // RSASSA-PSS-params ::= SEQUENCE { [0] hashAlgorithm AlgorithmIdentifier DEFAULT sha1 ... }
    let (0x30, _, mut content, _) = parse_tlv(params)? else {
        return None;
    };
    while !content.is_empty() {
        let (tag, _, inner, rest) = parse_tlv(content)?;
        content = rest;
        if tag == 0xA0 {
            let (0x30, _, alg_seq, _) = parse_tlv(inner)? else {
                return None;
            };
            let (0x06, _, oid_bytes, _) = parse_tlv(alg_seq)? else {
                return None;
            };
            return decode_oid(oid_bytes);
        }
    }
    Some("1.3.14.3.2.26".to_string()) // default SHA-1
}

/// Verify an X.509 certificate's signature against a signer's SPKI DER bytes.
pub(crate) fn verify_cert_signature_with_spki(cert_der: &[u8], spki_der: &[u8]) -> bool {
    let Ok(cert) = parse_cert_der(cert_der) else {
        return false;
    };
    let Some(spki) = parse_spki(spki_der) else {
        return false;
    };
    if !spki.valid {
        return false;
    }

    let alg: &'static dyn ring::signature::VerificationAlgorithm = match cert.sig_alg_oid.as_str() {
        "1.2.840.113549.1.1.5" => {
            if spki.alg_oid != "1.2.840.113549.1.1.1" {
                return false;
            }
            &ring::signature::RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY
        }
        "1.2.840.113549.1.1.11" => {
            if spki.alg_oid != "1.2.840.113549.1.1.1" {
                return false;
            }
            &ring::signature::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY
        }
        "1.2.840.113549.1.1.12" => {
            if spki.alg_oid != "1.2.840.113549.1.1.1" {
                return false;
            }
            &ring::signature::RSA_PKCS1_2048_8192_SHA384
        }
        "1.2.840.113549.1.1.13" => {
            if spki.alg_oid != "1.2.840.113549.1.1.1" {
                return false;
            }
            &ring::signature::RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY
        }
        "1.2.840.113549.1.1.10" => {
            if spki.alg_oid != "1.2.840.113549.1.1.1" && spki.alg_oid != "1.2.840.113549.1.1.10" {
                return false;
            }
            match parse_pss_hash_oid(cert.sig_alg_params).as_deref() {
                Some("2.16.840.1.101.3.4.2.1") => &ring::signature::RSA_PSS_2048_8192_SHA256,
                Some("2.16.840.1.101.3.4.2.2") => &ring::signature::RSA_PSS_2048_8192_SHA384,
                Some("2.16.840.1.101.3.4.2.3") => &ring::signature::RSA_PSS_2048_8192_SHA512,
                _ => return false,
            }
        }
        "1.2.840.10045.4.3.2" => {
            if spki.alg_oid != "1.2.840.10045.2.1" {
                return false;
            }
            match spki.param_oid.as_deref() {
                Some("1.2.840.10045.3.1.7") => &ring::signature::ECDSA_P256_SHA256_ASN1,
                Some("1.3.132.0.34") => &ring::signature::ECDSA_P384_SHA256_ASN1,
                _ => return false,
            }
        }
        "1.2.840.10045.4.3.3" => {
            if spki.alg_oid != "1.2.840.10045.2.1" {
                return false;
            }
            match spki.param_oid.as_deref() {
                Some("1.2.840.10045.3.1.7") => &ring::signature::ECDSA_P256_SHA384_ASN1,
                Some("1.3.132.0.34") => &ring::signature::ECDSA_P384_SHA384_ASN1,
                _ => return false,
            }
        }
        "1.3.101.112" => {
            if spki.alg_oid != "1.3.101.112" {
                return false;
            }
            &ring::signature::ED25519
        }
        _ => return false,
    };

    let pub_key = ring::signature::UnparsedPublicKey::new(alg, &spki.bitstring_bytes);
    pub_key.verify(cert.tbs_raw, cert.sig_value).is_ok()
}

/// Verify a TLS 1.2/1.3 handshake signature against a certificate (supports X.509 v1 certs!).
pub(crate) fn verify_tls_handshake_sig(
    cert_der: &[u8],
    scheme: rustls::SignatureScheme,
    message: &[u8],
    sig: &[u8],
) -> bool {
    let Ok(cert) = parse_cert_der(cert_der) else {
        return false;
    };
    if !cert.spki.valid {
        return false;
    }
    use rustls::SignatureScheme as S;
    let alg: &'static dyn ring::signature::VerificationAlgorithm = match scheme {
        S::RSA_PKCS1_SHA256 => &ring::signature::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
        S::RSA_PKCS1_SHA384 => &ring::signature::RSA_PKCS1_2048_8192_SHA384,
        S::RSA_PKCS1_SHA512 => &ring::signature::RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY,
        S::RSA_PKCS1_SHA1 => &ring::signature::RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
        S::RSA_PSS_SHA256 => &ring::signature::RSA_PSS_2048_8192_SHA256,
        S::RSA_PSS_SHA384 => &ring::signature::RSA_PSS_2048_8192_SHA384,
        S::RSA_PSS_SHA512 => &ring::signature::RSA_PSS_2048_8192_SHA512,
        S::ECDSA_NISTP256_SHA256 => &ring::signature::ECDSA_P256_SHA256_ASN1,
        S::ECDSA_NISTP384_SHA384 => &ring::signature::ECDSA_P384_SHA384_ASN1,
        S::ED25519 => &ring::signature::ED25519,
        _ => return false,
    };
    let pub_key = ring::signature::UnparsedPublicKey::new(alg, &cert.spki.bitstring_bytes);
    pub_key.verify(message, sig).is_ok()
}

/// Check if `issuer_der` issued `cert_der` (issuer DN matches subject DN, basic checks, and signature verifies).
pub(crate) fn check_issued(cert_der: &[u8], issuer_der: &[u8]) -> bool {
    let Ok(cert) = parse_cert_der(cert_der) else {
        return false;
    };
    let Ok(issuer) = parse_cert_der(issuer_der) else {
        return false;
    };
    if cert.issuer_raw != issuer.subject_raw {
        return false;
    }
    if !issuer.spki.valid {
        return false;
    }
    // OpenSSL X509_check_issued also requires issuer to be allowed to sign certs (CA or v1)
    if issuer.has_basic_constraints && !issuer.is_ca {
        return false;
    }
    verify_cert_signature_with_spki(cert_der, issuer.spki_raw)
}

/// Fallback X.509 chain verification (handles X.509 v1 certs & CAs that `webpki` rejects).
/// Returns `Ok(())` on success or `Err(node_error_code)` on failure.
pub(crate) fn verify_chain_fallback(
    end_entity: &[u8],
    intermediates: &[Vec<u8>],
    trust_anchors: &[Vec<u8>],
    now_secs: i64,
    server_hostname: Option<&str>,
) -> Result<(), &'static str> {
    let Ok(leaf) = parse_cert_der(end_entity) else {
        return Err("ERR_TLS_CERT_VALIDATION_FAILED");
    };
    let now_ms = now_secs * 1000;
    if let Some(nb) = leaf.valid_from.unix_ms
        && now_ms < nb
    {
        return Err("CERT_NOT_YET_VALID");
    }
    if let Some(na) = leaf.valid_to.unix_ms
        && now_ms > na
    {
        return Err("CERT_HAS_EXPIRED");
    }

    // Build chain up to a trust anchor (max depth 10).
    let mut current_der = end_entity;
    let mut trusted = false;
    for _depth in 0..10 {
        let Ok(cur) = parse_cert_der(current_der) else {
            return Err("ERR_TLS_CERT_VALIDATION_FAILED");
        };
        // Direct match to a trust anchor (exact DER match)
        if trust_anchors.iter().any(|ta| ta.as_slice() == current_der) {
            trusted = true;
            break;
        }
        // Signed by a trust anchor
        if let Some(anchor) = trust_anchors.iter().find(|ta| {
            let Ok(a) = parse_cert_der(ta) else { return false };
            if a.subject_raw != cur.issuer_raw {
                return false;
            }
            if let Some(nb) = a.valid_from.unix_ms
                && now_ms < nb
            {
                return false;
            }
            if let Some(na) = a.valid_to.unix_ms
                && now_ms > na
            {
                return false;
            }
            verify_cert_signature_with_spki(current_der, a.spki_raw)
        }) {
            let _ = anchor;
            trusted = true;
            break;
        }
        // Self-signed leaf/cert not in trust store
        if cur.issuer_raw == cur.subject_raw {
            return Err("DEPTH_ZERO_SELF_SIGNED_CERT");
        }
        // Follow an intermediate
        if let Some(inter) = intermediates.iter().find(|ic| {
            ic.as_slice() != current_der
                && parse_cert_der(ic)
                    .map(|c| c.subject_raw == cur.issuer_raw)
                    .unwrap_or(false)
                && verify_cert_signature_with_spki(
                    current_der,
                    parse_cert_der(ic).map(|c| c.spki_raw).unwrap_or(&[]),
                )
        }) {
            current_der = inter.as_slice();
            continue;
        }
        break;
    }

    if !trusted {
        return Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE");
    }

    if let Some(host) = server_hostname {
        if check_host_or_ip(&leaf, host).is_none() {
            return Err("ERR_TLS_CERT_ALTNAME_INVALID");
        }
    }

    Ok(())
}

fn check_host_or_ip(cert: &ParsedCert<'_>, target: &str) -> Option<String> {
    if let Ok(ip) = target.parse::<IpAddr>() {
        return check_ip_parsed(cert, ip);
    }
    check_host_parsed(cert, target, 0)
}

// ---------------------------------------------------------------------------
// Key parsing (Public / Private) and checkPrivateKey
// ---------------------------------------------------------------------------

/// Extract SPKI DER bytes from a PEM or DER public key (SPKI or PKCS#1 RSA PUBLIC KEY).
pub(crate) fn parse_public_key_to_spki(input: &[u8]) -> Result<(Vec<u8>, String), String> {
    let (label, der) = if let Some((l, d)) = decode_pem_block(input) {
        (l, d)
    } else {
        (String::new(), input.to_vec())
    };
    let spki_der = if label == "RSA PUBLIC KEY" {
        // Wrap PKCS#1 RSAPublicKey into SPKI
        let mut alg_id = Vec::new();
        alg_id.extend_from_slice(&[0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00]);
        let alg_seq = wrap_der_tlv(0x30, &alg_id);
        let mut bs = Vec::with_capacity(der.len() + 1);
        bs.push(0x00);
        bs.extend_from_slice(&der);
        let bs_tlv = wrap_der_tlv(0x03, &bs);
        let mut body = Vec::new();
        body.extend_from_slice(&alg_seq);
        body.extend_from_slice(&bs_tlv);
        wrap_der_tlv(0x30, &body)
    } else if label.contains("CERTIFICATE") {
        let cert = parse_cert_der(&der)?;
        cert.spki_raw.to_vec()
    } else {
        der
    };
    let info = parse_spki(&spki_der).ok_or("Invalid public key")?;
    if !info.valid {
        return Err("decode error: invalid public key".to_string());
    }
    let key_type = match info.alg_oid.as_str() {
        "1.2.840.113549.1.1.1" => "rsa",
        "1.2.840.113549.1.1.10" => "rsa-pss",
        "1.2.840.10045.2.1" => "ec",
        "1.3.101.112" => "ed25519",
        "1.3.101.113" => "ed448",
        "1.3.101.110" => "x25519",
        "1.3.101.111" => "x448",
        _ => "unknown",
    };
    let meta = format!("{{\"asymmetricKeyType\":{}}}", json_escape(key_type));
    Ok((spki_der, meta))
}

/// Parse a private key (PEM or DER: PKCS#1 RSA, SEC1 EC, PKCS#8 RSA/EC/Ed25519)
/// and derive its matching SPKI DER public key for `checkPrivateKey`.
pub(crate) fn parse_private_key_and_spki(input: &[u8]) -> Result<(Vec<u8>, Vec<u8>, String), String> {
    let (label, der) = if let Some((l, d)) = decode_pem_block(input) {
        (l, d)
    } else {
        (String::new(), input.to_vec())
    };

    if label == "RSA PRIVATE KEY" {
        let spki = rsa_pkcs1_priv_to_spki(&der)?;
        let pkcs8 = wrap_pkcs8_rsa(&der);
        return Ok((pkcs8, spki, "{\"asymmetricKeyType\":\"rsa\"}".to_string()));
    }

    if label == "EC PRIVATE KEY" {
        let (pkcs8, spki) = parse_ec_sec1(&der)?;
        return Ok((pkcs8, spki, "{\"asymmetricKeyType\":\"ec\"}".to_string()));
    }

    // Try PKCS#8 PrivateKeyInfo ::= SEQUENCE { version INTEGER, alg AlgorithmIdentifier, privateKey OCTET STRING }
    if let Ok((spki, key_type)) = pkcs8_priv_to_spki(&der) {
        let pkcs8 = match pkcs8_parts(&der) {
            Some((_, _, sec1)) if key_type == "ec" => wrap_pkcs8_ec(sec1, &spki)?,
            _ => der,
        };
        return Ok((
            pkcs8,
            spki,
            format!("{{\"asymmetricKeyType\":{}}}", json_escape(key_type)),
        ));
    }

    // Try bare PKCS#1 RSA private key DER
    if let Ok(spki) = rsa_pkcs1_priv_to_spki(&der) {
        let pkcs8 = wrap_pkcs8_rsa(&der);
        return Ok((pkcs8, spki, "{\"asymmetricKeyType\":\"rsa\"}".to_string()));
    }

    // Try bare SEC1 EC private key DER
    if let Ok((pkcs8, spki)) = parse_ec_sec1(&der) {
        return Ok((pkcs8, spki, "{\"asymmetricKeyType\":\"ec\"}".to_string()));
    }

    Err("Unsupported or invalid private key".to_string())
}

fn wrap_pkcs8_ec(sec1: &[u8], spki: &[u8]) -> Result<Vec<u8>, String> {
    let info = parse_spki(spki).ok_or("Invalid EC public key")?;
    let curve = info.param_oid.ok_or("Missing EC curve OID")?;
    let curve_tlv = encode_oid(&curve).ok_or("Invalid EC curve OID")?;
    let ver = wrap_der_tlv(0x02, &[0x00]);
    let mut alg_body = encode_oid("1.2.840.10045.2.1").ok_or("Invalid EC OID")?;
    alg_body.extend_from_slice(&curve_tlv);
    let alg = wrap_der_tlv(0x30, &alg_body);
    let oct = wrap_der_tlv(0x04, &sec1_without_curve(sec1).ok_or("Invalid EC private key")?);
    let mut body = Vec::new();
    body.extend_from_slice(&ver);
    body.extend_from_slice(&alg);
    body.extend_from_slice(&oct);
    Ok(wrap_der_tlv(0x30, &body))
}

fn bit_string(bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes.len() + 1);
    body.push(0x00);
    body.extend_from_slice(bytes);
    wrap_der_tlv(0x03, &body)
}

/// A new EC private key as PKCS#8, its SEC1 structure holding the public point.
pub(crate) fn ec_private_pkcs8(curve: Curve, scalar: &[u8]) -> Option<Vec<u8>> {
    let public = bit_string(&curve.public(scalar, PointForm::Uncompressed)?);
    let mut sec1 = wrap_der_tlv(0x02, &[0x01]);
    sec1.extend_from_slice(&wrap_der_tlv(0x04, scalar));
    sec1.extend_from_slice(&wrap_der_tlv(0xA1, &public));
    let mut algorithm = encode_oid("1.2.840.10045.2.1")?;
    algorithm.extend_from_slice(&encode_oid(curve.oid())?);
    let mut body = wrap_der_tlv(0x02, &[0x00]);
    body.extend_from_slice(&wrap_der_tlv(0x30, &algorithm));
    body.extend_from_slice(&wrap_der_tlv(0x04, &wrap_der_tlv(0x30, &sec1)));
    Some(wrap_der_tlv(0x30, &body))
}

pub(crate) fn x25519_private_pkcs8(scalar: &[u8]) -> Option<Vec<u8>> {
    let mut body = wrap_der_tlv(0x02, &[0x00]);
    body.extend_from_slice(&wrap_der_tlv(0x30, &encode_oid("1.3.101.110")?));
    body.extend_from_slice(&wrap_der_tlv(0x04, &wrap_der_tlv(0x04, scalar)));
    Some(wrap_der_tlv(0x30, &body))
}

/// A private key's algorithm OID, its curve's if it has one, and the key's octets.
fn pkcs8_parts(pkcs8: &[u8]) -> Option<(String, Option<String>, &[u8])> {
    let (0x30, _, seq, _) = parse_tlv(pkcs8)? else { return None };
    let (0x02, _, _, rest) = parse_tlv(seq)? else { return None };
    let (0x30, _, algorithm, rest) = parse_tlv(rest)? else { return None };
    let (0x06, _, oid, parameters) = parse_tlv(algorithm)? else { return None };
    let curve = parse_tlv(parameters).and_then(|(_, _, bytes, _)| decode_oid(bytes));
    let (0x04, _, octets, _) = parse_tlv(rest)? else { return None };
    Some((decode_oid(oid)?, curve, octets))
}

/// The curve and the private scalar of a PKCS#8 EC key.
pub(crate) fn ec_private_scalar(pkcs8: &[u8]) -> Option<(Curve, &[u8])> {
    let (oid, curve, sec1) = pkcs8_parts(pkcs8)?;
    if oid != "1.2.840.10045.2.1" {
        return None;
    }
    let curve = Curve::from_oid(&curve?)?;
    let (0x30, _, seq, _) = parse_tlv(sec1)? else { return None };
    let (0x02, _, _, rest) = parse_tlv(seq)? else { return None };
    let (0x04, _, scalar, _) = parse_tlv(rest)? else { return None };
    Some((curve, scalar))
}

/// The curve and the public point of an EC SPKI.
pub(crate) fn ec_public_point(spki: &[u8]) -> Option<(Curve, Vec<u8>)> {
    let info = parse_spki(spki)?;
    if info.alg_oid != "1.2.840.10045.2.1" {
        return None;
    }
    Some((Curve::from_oid(&info.param_oid?)?, info.bitstring_bytes))
}

/// ECDH and X25519: the secret of a PKCS#8 private key and an SPKI public key of one kind.
pub(crate) fn key_agreement(pkcs8: &[u8], spki: &[u8]) -> Option<Vec<u8>> {
    let (oid, _, octets) = pkcs8_parts(pkcs8)?;
    if oid == "1.3.101.110" {
        let (0x04, _, scalar, _) = parse_tlv(octets)? else { return None };
        let info = parse_spki(spki).filter(|info| info.alg_oid == oid)?;
        return crate::crypto_ec::x25519_shared(scalar, &info.bitstring_bytes).map(Vec::from);
    }
    let (curve, scalar) = ec_private_scalar(pkcs8)?;
    let (other, point) = ec_public_point(spki)?;
    if curve != other {
        return None;
    }
    curve.shared(scalar, &point)
}

/// Named curve of an EC SPKI, using the SEC/X9 name Node reports (`prime256v1`).
pub(crate) fn ec_curve_name(spki: &[u8]) -> Option<&'static str> {
    let info = parse_spki(spki)?;
    if info.alg_oid != "1.2.840.10045.2.1" {
        return None;
    }
    info.ec_curve_asn1
}

fn parse_ec_sec1(sec1: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    if let Ok(spki) = ec_sec1_priv_to_spki(sec1, None) {
        let pkcs8 = wrap_pkcs8_ec(sec1, &spki)?;
        return Ok((pkcs8, spki));
    }
    // Ring's SEC1 omits the curve. Accept the key when it loads on a curve we support.
    for (curve, alg) in [
        ("1.2.840.10045.3.1.7", &ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING),
        ("1.3.132.0.34", &ring::signature::ECDSA_P384_SHA384_ASN1_SIGNING),
    ] {
        let Some(curve_tlv) = encode_oid(curve) else { continue };
        let Ok(spki) = ec_sec1_priv_to_spki(sec1, Some(&curve_tlv)) else { continue };
        let Ok(pkcs8) = wrap_pkcs8_ec(sec1, &spki) else { continue };
        let rng = ring::rand::SystemRandom::new();
        if ring::signature::EcdsaKeyPair::from_pkcs8(alg, &pkcs8, &rng).is_ok() {
            return Ok((pkcs8, spki));
        }
    }
    Err("Invalid EC private key".to_string())
}

/// SEC1 `EC PRIVATE KEY` DER stored inside a PKCS#8 EC private key.
/// Ring omits the curve, so it is copied from the PKCS#8 algorithm identifier.
pub(crate) fn ec_pkcs8_to_sec1(pkcs8: &[u8]) -> Option<Vec<u8>> {
    let (0x30, _, seq, _) = parse_tlv(pkcs8)? else { return None };
    let (0x02, _, _, rest) = parse_tlv(seq)? else { return None };
    let (0x30, _, alg_content, rest) = parse_tlv(rest)? else { return None };
    let (0x06, _, oid_bytes, alg_params) = parse_tlv(alg_content)? else { return None };
    if decode_oid(oid_bytes)?.as_str() != "1.2.840.10045.2.1" {
        return None;
    }
    let (0x04, _, key_octets, _) = parse_tlv(rest)? else { return None };
    let (0x06, curve_tlv, _, _) = parse_tlv(alg_params)? else { return None };
    sec1_with_curve(key_octets, curve_tlv)
}

/// A SEC1 key as PKCS#8 holds it: the curve is named once, by the algorithm identifier.
fn sec1_without_curve(sec1: &[u8]) -> Option<Vec<u8>> {
    let (0x30, _, mut rest, _) = parse_tlv(sec1)? else { return None };
    let mut body = Vec::with_capacity(rest.len());
    while !rest.is_empty() {
        let (tag, tlv, _, next) = parse_tlv(rest)?;
        rest = next;
        if tag != 0xA0 {
            body.extend_from_slice(tlv);
        }
    }
    Some(wrap_der_tlv(0x30, &body))
}

fn sec1_with_curve(sec1: &[u8], curve_tlv: &[u8]) -> Option<Vec<u8>> {
    let (0x30, _, seq, _) = parse_tlv(sec1)? else { return None };
    let (0x02, ver_tlv, _, rest) = parse_tlv(seq)? else { return None };
    let (0x04, priv_tlv, _, mut rest) = parse_tlv(rest)? else { return None };
    let mut curve = None;
    let mut public = None;
    while !rest.is_empty() {
        let (tag, tlv, _, next) = parse_tlv(rest)?;
        rest = next;
        if tag == 0xA0 {
            curve = Some(tlv);
        } else if tag == 0xA1 {
            public = Some(tlv);
        }
    }
    if curve.is_some() {
        return Some(sec1.to_vec());
    }
    let mut body = Vec::new();
    body.extend_from_slice(ver_tlv);
    body.extend_from_slice(priv_tlv);
    body.extend_from_slice(&wrap_der_tlv(0xA0, curve_tlv));
    if let Some(public) = public {
        body.extend_from_slice(public);
    }
    Some(wrap_der_tlv(0x30, &body))
}

fn encode_oid(oid: &str) -> Option<Vec<u8>> {
    let mut parts = oid.split('.').map(|part| part.parse::<u64>().ok());
    let first = parts.next()??;
    let second = parts.next()??;
    let mut body = vec![(first * 40 + second) as u8];
    for part in parts {
        let mut value = part?;
        let mut stack = vec![(value & 0x7f) as u8];
        value >>= 7;
        while value > 0 {
            stack.push(((value & 0x7f) as u8) | 0x80);
            value >>= 7;
        }
        while let Some(byte) = stack.pop() {
            body.push(byte);
        }
    }
    Some(wrap_der_tlv(0x06, &body))
}

fn wrap_pkcs8_rsa(pkcs1: &[u8]) -> Vec<u8> {
    let ver = wrap_der_tlv(0x02, &[0x00]);
    let alg = wrap_der_tlv(
        0x30,
        &[0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00],
    );
    let oct = wrap_der_tlv(0x04, pkcs1);
    let mut body = Vec::new();
    body.extend_from_slice(&ver);
    body.extend_from_slice(&alg);
    body.extend_from_slice(&oct);
    wrap_der_tlv(0x30, &body)
}

fn rsa_pkcs1_priv_to_spki(pkcs1: &[u8]) -> Result<Vec<u8>, String> {
    // RSAPrivateKey ::= SEQUENCE { version, modulus, publicExponent, ... }
    let (0x30, _, seq, _) = parse_tlv(pkcs1).ok_or("Invalid RSA private key")? else {
        return Err("Invalid RSA private key".to_string());
    };
    let (0x02, _, _, rest) = parse_tlv(seq).ok_or("Invalid RSA version")? else {
        return Err("Invalid RSA version".to_string());
    };
    let (0x02, mod_tlv, _, rest) = parse_tlv(rest).ok_or("Invalid RSA modulus")? else {
        return Err("Invalid RSA modulus".to_string());
    };
    let (0x02, exp_tlv, _, _) = parse_tlv(rest).ok_or("Invalid RSA exponent")? else {
        return Err("Invalid RSA exponent".to_string());
    };
    let mut pub_seq_body = Vec::with_capacity(mod_tlv.len() + exp_tlv.len());
    pub_seq_body.extend_from_slice(mod_tlv);
    pub_seq_body.extend_from_slice(exp_tlv);
    let pub_seq = wrap_der_tlv(0x30, &pub_seq_body);
    let alg = wrap_der_tlv(
        0x30,
        &[0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00],
    );
    let mut bs = Vec::with_capacity(pub_seq.len() + 1);
    bs.push(0x00);
    bs.extend_from_slice(&pub_seq);
    let bs_tlv = wrap_der_tlv(0x03, &bs);
    let mut spki_body = Vec::new();
    spki_body.extend_from_slice(&alg);
    spki_body.extend_from_slice(&bs_tlv);
    Ok(wrap_der_tlv(0x30, &spki_body))
}

fn ec_sec1_priv_to_spki(sec1: &[u8], curve_tlv_override: Option<&[u8]>) -> Result<Vec<u8>, String> {
    // ECPrivateKey ::= SEQUENCE { version INTEGER(1), privateKey OCTET STRING, [0] params OPTIONAL, [1] publicKey BIT STRING OPTIONAL }
    let (0x30, _, seq, _) = parse_tlv(sec1).ok_or("Invalid EC private key")? else {
        return Err("Invalid EC private key".to_string());
    };
    let (0x02, _, _, rest) = parse_tlv(seq).ok_or("Invalid EC version")? else {
        return Err("Invalid EC version".to_string());
    };
    let (0x04, _, priv_bytes, mut rest) = parse_tlv(rest).ok_or("Invalid EC privateKey")? else {
        return Err("Invalid EC privateKey".to_string());
    };
    let mut curve_tlv: Option<&[u8]> = curve_tlv_override;
    let mut pub_bs_tlv: Option<&[u8]> = None;
    while !rest.is_empty() {
        let Some((tag, _, inner, next)) = parse_tlv(rest) else {
            break;
        };
        rest = next;
        if tag == 0xA0 && curve_tlv.is_none() {
            curve_tlv = Some(inner);
        } else if tag == 0xA1 {
            pub_bs_tlv = Some(inner);
        }
    }
    let curve = curve_tlv.ok_or("Missing EC curve OID")?;
    // A key may leave its public point out; it follows from the scalar.
    let derived;
    let pub_bs = match pub_bs_tlv {
        Some(tlv) => tlv,
        None => {
            let point = parse_tlv(curve)
                .and_then(|(_, _, oid, _)| Curve::from_oid(&decode_oid(oid)?))
                .and_then(|curve| curve.public(priv_bytes, PointForm::Uncompressed))
                .ok_or("Missing EC publicKey in private key")?;
            derived = bit_string(&point);
            &derived
        }
    };
    let mut alg_body = vec![0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
    alg_body.extend_from_slice(curve);
    let alg = wrap_der_tlv(0x30, &alg_body);
    let mut spki_body = Vec::new();
    spki_body.extend_from_slice(&alg);
    spki_body.extend_from_slice(pub_bs);
    Ok(wrap_der_tlv(0x30, &spki_body))
}

fn pkcs8_priv_to_spki(pkcs8: &[u8]) -> Result<(Vec<u8>, &'static str), String> {
    let (0x30, _, seq, _) = parse_tlv(pkcs8).ok_or("Invalid PKCS#8")? else {
        return Err("Invalid PKCS#8".to_string());
    };
    let (0x02, _, _, rest) = parse_tlv(seq).ok_or("Invalid PKCS#8 version")? else {
        return Err("Invalid PKCS#8 version".to_string());
    };
    let (0x30, alg_tlv, alg_content, rest) = parse_tlv(rest).ok_or("Invalid PKCS#8 alg")? else {
        return Err("Invalid PKCS#8 alg".to_string());
    };
    let (0x06, _, oid_bytes, alg_params) = parse_tlv(alg_content).ok_or("Invalid PKCS#8 OID")? else {
        return Err("Invalid PKCS#8 OID".to_string());
    };
    let oid = decode_oid(oid_bytes).ok_or("Invalid PKCS#8 OID")?;
    let (0x04, _, key_octets, _rest) = parse_tlv(rest).ok_or("Invalid PKCS#8 privateKey")? else {
        return Err("Invalid PKCS#8 privateKey".to_string());
    };

    match oid.as_str() {
        "1.2.840.113549.1.1.1" | "1.2.840.113549.1.1.10" => {
            let spki = rsa_pkcs1_priv_to_spki(key_octets)?;
            let kt = if oid == "1.2.840.113549.1.1.10" { "rsa-pss" } else { "rsa" };
            Ok((spki, kt))
        }
        "1.2.840.10045.2.1" => {
            let curve = if !alg_params.is_empty() { Some(alg_params) } else { None };
            Ok((ec_sec1_priv_to_spki(key_octets, curve)?, "ec"))
        }
        "1.3.101.110" => {
            let public = parse_tlv(key_octets)
                .and_then(|(_, _, scalar, _)| crate::crypto_ec::x25519_public(scalar))
                .ok_or("Invalid X25519 PKCS#8 key")?;
            let mut spki_body = alg_tlv.to_vec();
            spki_body.extend_from_slice(&bit_string(&public));
            Ok((wrap_der_tlv(0x30, &spki_body), "x25519"))
        }
        "1.3.101.112" => {
            use ring::signature::KeyPair;
            let kp = ring::signature::Ed25519KeyPair::from_pkcs8_maybe_unchecked(pkcs8)
                .map_err(|_| "Invalid Ed25519 PKCS#8 key".to_string())?;
            let pub_bytes = kp.public_key().as_ref();
            let mut bs = Vec::with_capacity(pub_bytes.len() + 1);
            bs.push(0x00);
            bs.extend_from_slice(pub_bytes);
            let bs_tlv = wrap_der_tlv(0x03, &bs);
            let mut spki_body = Vec::new();
            spki_body.extend_from_slice(alg_tlv);
            spki_body.extend_from_slice(&bs_tlv);
            Ok((wrap_der_tlv(0x30, &spki_body), "ed25519"))
        }
        _ => Err(format!("Unsupported PKCS#8 key OID: {oid}")),
    }
}

pub(crate) fn check_private_key(cert_der: &[u8], priv_spki_der: &[u8]) -> bool {
    let Ok(cert) = parse_cert_der(cert_der) else {
        return false;
    };
    let Some(priv_spki) = parse_spki(priv_spki_der) else {
        return false;
    };
    if !cert.spki.valid || !priv_spki.valid {
        return false;
    }
    // Compare normalized public key material (bitstring + key family)
    cert.spki.bitstring_bytes == priv_spki.bitstring_bytes
        && ((cert.spki.alg_oid == priv_spki.alg_oid)
            || (matches!(cert.spki.alg_oid.as_str(), "1.2.840.113549.1.1.1" | "1.2.840.113549.1.1.10")
                && matches!(priv_spki.alg_oid.as_str(), "1.2.840.113549.1.1.1" | "1.2.840.113549.1.1.10")))
}

// ---------------------------------------------------------------------------
// checkHost / checkEmail / checkIP (matching OpenSSL X509_check_* flags)
// ---------------------------------------------------------------------------

const X509_CHECK_FLAG_ALWAYS_CHECK_SUBJECT: u32 = 1 << 0;
const X509_CHECK_FLAG_NO_WILDCARDS: u32 = 1 << 1;
const X509_CHECK_FLAG_NO_PARTIAL_WILDCARDS: u32 = 1 << 2;
const X509_CHECK_FLAG_MULTI_LABEL_WILDCARDS: u32 = 1 << 3;
const X509_CHECK_FLAG_SINGLE_LABEL_SUBDOMAINS: u32 = 1 << 4;
const X509_CHECK_FLAG_NEVER_CHECK_SUBJECT: u32 = 1 << 5;

fn match_hostname_flags(host: &str, pattern: &str, flags: u32) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    let p = pattern.trim_end_matches('.').to_ascii_lowercase();
    if h.is_empty() || p.is_empty() {
        return false;
    }
    if h == p {
        return true;
    }
    // Single-label subdomain mode: pattern starts with '.' (e.g. ".example.com")
    if (flags & X509_CHECK_FLAG_SINGLE_LABEL_SUBDOMAINS) != 0 && p.starts_with('.') {
        if let Some(dot) = h.find('.') {
            return &h[dot..] == p;
        }
        return false;
    }
    if (flags & X509_CHECK_FLAG_NO_WILDCARDS) != 0 {
        return false;
    }
    // Wildcard matching in the leftmost label only (RFC 6125 / OpenSSL)
    let Some(star_pos) = p.find('*') else {
        return false;
    };
    // Multiple wildcards are disallowed
    if p[star_pos + 1..].contains('*') {
        return false;
    }
    // Must have at least 2 dots after leftmost label (e.g. *.example.com, not *.com)
    let Some(p_dot) = p.find('.') else {
        return false;
    };
    if star_pos > p_dot {
        // Wildcard not in leftmost label
        return false;
    }
    let p_rest = &p[p_dot + 1..];
    if !p_rest.contains('.') {
        return false;
    }
    let prefix = &p[..star_pos];
    let suffix_in_label = &p[star_pos + 1..p_dot];
    let is_partial = !prefix.is_empty() || !suffix_in_label.is_empty();
    if is_partial && (flags & X509_CHECK_FLAG_NO_PARTIAL_WILDCARDS) != 0 {
        return false;
    }
    // Disallow wildcards in IDNA A-labels ("xn--")
    if p[..p_dot].starts_with("xn--") {
        return false;
    }

    let suffix = &p[p_dot..]; // starts with '.'
    if !h.ends_with(suffix) {
        return false;
    }
    let matched_left = &h[..h.len() - suffix.len()];
    if matched_left.is_empty() {
        return false;
    }
    if (flags & X509_CHECK_FLAG_MULTI_LABEL_WILDCARDS) == 0 && matched_left.contains('.') {
        return false;
    }
    matched_left.starts_with(prefix)
        && matched_left.ends_with(suffix_in_label)
        && matched_left.len() >= prefix.len() + suffix_in_label.len()
}

fn check_host_parsed(cert: &ParsedCert<'_>, host: &str, flags: u32) -> Option<String> {
    let mut has_san_dns = false;
    if let SanParseResult::Present(ref entries) = cert.san {
        for e in entries {
            if let SanEntry::Dns(dns) = e {
                has_san_dns = true;
                if match_hostname_flags(host, dns, flags) {
                    return Some(dns.clone());
                }
            }
        }
    }
    let never = (flags & X509_CHECK_FLAG_NEVER_CHECK_SUBJECT) != 0;
    let always = (flags & X509_CHECK_FLAG_ALWAYS_CHECK_SUBJECT) != 0;
    if !never && (always || !has_san_dns) {
        for rdn in &cert.subject_rdns {
            for attr in rdn {
                if attr.key == "CN"
                    && let Some(ref cn) = attr.value
                    && match_hostname_flags(host, cn, flags)
                {
                    return Some(cn.clone());
                }
            }
        }
    }
    None
}

pub(crate) fn check_host(cert_der: &[u8], host: &str, flags: u32) -> Result<Option<String>, String> {
    if host.contains('\0') {
        return Err("ERR_INVALID_ARG_VALUE".to_string());
    }
    let cert = parse_cert_der(cert_der)?;
    Ok(check_host_parsed(&cert, host, flags))
}

fn match_email(email: &str, pattern: &str) -> bool {
    let Some((e_local, e_dom)) = email.split_once('@') else {
        return false;
    };
    let Some((p_local, p_dom)) = pattern.split_once('@') else {
        return false;
    };
    e_local == p_local && e_dom.eq_ignore_ascii_case(p_dom)
}

pub(crate) fn check_email(cert_der: &[u8], email: &str, flags: u32) -> Result<Option<String>, String> {
    if email.contains('\0') {
        return Err("ERR_INVALID_ARG_VALUE".to_string());
    }
    let cert = parse_cert_der(cert_der)?;
    let mut has_san_email = false;
    if let SanParseResult::Present(ref entries) = cert.san {
        for e in entries {
            if let SanEntry::Email(em) = e {
                has_san_email = true;
                if match_email(email, em) {
                    return Ok(Some(em.clone()));
                }
            }
        }
    }
    let never = (flags & X509_CHECK_FLAG_NEVER_CHECK_SUBJECT) != 0;
    let always = (flags & X509_CHECK_FLAG_ALWAYS_CHECK_SUBJECT) != 0;
    if !never && (always || !has_san_email) {
        for rdn in &cert.subject_rdns {
            for attr in rdn {
                if attr.key == "emailAddress"
                    && let Some(ref em) = attr.value
                    && match_email(email, em)
                {
                    return Ok(Some(em.clone()));
                }
            }
        }
    }
    Ok(None)
}

fn check_ip_parsed(cert: &ParsedCert<'_>, target: IpAddr) -> Option<String> {
    if let SanParseResult::Present(ref entries) = cert.san {
        for e in entries {
            if let SanEntry::Ip(ip) = e
                && *ip == target
            {
                return Some(ip.to_string());
            }
        }
    }
    None
}

pub(crate) fn check_ip(cert_der: &[u8], ip_str: &str) -> Result<Option<String>, String> {
    if ip_str.contains('\0') || ip_str.contains('%') || ip_str.starts_with('[') {
        return Err("ERR_INVALID_ARG_VALUE".to_string());
    }
    let Ok(target) = ip_str.parse::<IpAddr>() else {
        return Err("ERR_INVALID_ARG_VALUE".to_string());
    };
    let cert = parse_cert_der(cert_der)?;
    Ok(check_ip_parsed(&cert, target))
}
