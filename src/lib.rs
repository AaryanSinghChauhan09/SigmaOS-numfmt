//! numfmt — convert numbers to/from human-readable strings.
#![forbid(unsafe_code)]

/// Convert number string `s` to human-readable with suffix handling.
/// mode: "si" (1000), "iec" (1024), "iec-i" (1024 with -i suffix), "none".
pub fn human(n: f64, mode: &str) -> String {
    if mode == "none" {
        return fmt_num(n);
    }
    let base = if mode == "si" { 1000.0 } else { 1024.0 };
    if n.abs() < base {
        return fmt_num(n);
    }
    let suffixes_si = ["k", "M", "G", "T", "P", "E", "Z", "Y"];
    let suffixes_iec = ["K", "M", "G", "T", "P", "E", "Z", "Y"];
    let mut exp = 0usize;
    let mut v = n.abs();
    while v >= base && exp < suffixes_si.len() {
        v /= base;
        exp += 1;
    }
    let suf = if mode == "iec-i" {
        format!("{}i", suffixes_iec[exp - 1])
    } else if mode == "iec" {
        suffixes_iec[exp - 1].to_string()
    } else {
        suffixes_si[exp - 1].to_string()
    };
    let signed = if n < 0.0 { -1.0 } else { 1.0 };
    let val = v * signed;
    format!("{}{suf}", trim_num(val))
}

/// Parse human-readable string to number.
pub fn parse(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    // find suffix position
    let bytes = s.as_bytes();
    let mut end = bytes.len();
    while end > 0 && (bytes[end - 1].is_ascii_alphabetic() || bytes[end - 1] == b'i') {
        end -= 1;
    }
    let num_part = &s[..end];
    let suf = &s[end..];
    let base: f64 = match suf {
        "" => return num_part.parse().ok(),
        "k" | "K" => 1000.0,
        "M" => 1000.0f64.powi(2),
        "G" => 1000.0f64.powi(3),
        "T" => 1000.0f64.powi(4),
        "P" => 1000.0f64.powi(5),
        "E" => 1000.0f64.powi(6),
        "Ki" => 1024.0,
        "Mi" => 1024.0f64.powi(2),
        "Gi" => 1024.0f64.powi(3),
        "Ti" => 1024.0f64.powi(4),
        "Pi" => 1024.0f64.powi(5),
        "Ei" => 1024.0f64.powi(6),
        _ => return num_part.parse().ok(),
    };
    num_part.parse::<f64>().ok().map(|n| n * base)
}

fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        trim_num(n).to_string()
    }
}

fn trim_num(n: f64) -> String {
    let s = format!("{n:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

/// Public number formatter.
pub fn fmt_num_pub(n: f64) -> String {
    fmt_num(n)
}
