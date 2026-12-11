//! numfmt — convert numbers to/from human-readable strings.
#![forbid(unsafe_code)]

/// Suffix letters for --to=si / --to=iec (iec-i appends 'i').
const SUFFIXES: [&str; 8] = ["K", "M", "G", "T", "P", "E", "Z", "Y"];

/// Ceiling of `v` to `decimals` decimal places (away from zero for negatives
/// handled by caller on the magnitude).
fn ceil_to(v: f64, decimals: i32) -> f64 {
    let m = 10f64.powi(decimals);
    (v * m).ceil() / m
}

/// Convert number string `s` to human-readable with suffix handling.
/// mode: "si" (1000), "iec" (1024), "iec-i" (1024 with -i suffix), "none".
///
/// GNU --to semantics: scale by powers of the base; print one decimal digit
/// when the scaled magnitude is below 10, otherwise an integer — always
/// rounding the displayed precision upward (ceiling); promote to the next
/// suffix when rounding reaches the base.
pub fn human(n: f64, mode: &str) -> String {
    if mode == "none" {
        return fmt_num(n);
    }
    let base = if mode == "si" { 1000.0 } else { 1024.0 };
    if n.abs() < base {
        return fmt_num(n);
    }
    let sign = if n < 0.0 { "-" } else { "" };
    let mut exp = 0usize;
    let mut v = n.abs();
    while v >= base && exp < SUFFIXES.len() {
        v /= base;
        exp += 1;
    }
    loop {
        // display precision: 1 decimal below 10, integer at/above 10
        let decimals = if v >= 10.0 { 0 } else { 1 };
        let r = ceil_to(v, decimals);
        if r >= base && exp < SUFFIXES.len() {
            exp += 1;
            v /= base;
            continue;
        }
        let suf = if mode == "iec-i" {
            format!("{}i", SUFFIXES[exp - 1])
        } else {
            SUFFIXES[exp - 1].to_string()
        };
        let out = if decimals == 0 {
            format!("{r:.0}")
        } else {
            format!("{r:.1}")
        };
        return format!("{sign}{out}{suf}");
    }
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
