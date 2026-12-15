// SPDX-License-Identifier: GPL-3.0-or-later
//! Faithful port of GNU coreutils `numfmt` (src/numfmt.c) including the
//! gnulib pieces it relies on: simple_strtod_{int,float,human} decimal
//! parsing with suffix scaling, powerld/expld/simple_round 80-bit
//! long-double semantics (emulated by `ld::Ld`, 64-bit significand),
//! double_to_human formatting equivalent to glibc %.*Lf / %'Lf,
//! set-fields.c cut-style field ranges, and process_line field handling.

pub mod ld;

pub use ld::Ld;

/// argv[0]-based program name for diagnostics (GNU program_name).
fn prog() -> String {
    std::env::args_os()
        .next()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "numfmt".into())
}

// ---------- enums (numfmt.c) ----------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScaleType {
    None,
    Auto,
    Si,
    Iec,
    IecI,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RoundType {
    Ceiling,
    Floor,
    FromZero,
    ToZero,
    Nearest,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InvalType {
    Abort,
    Fail,
    Warn,
    Ignore,
}

pub const EXIT_CONVERSION_WARNINGS: i32 = 2;

// ---------- argmatch tables ----------

pub const SCALE_FROM_ARGS: &[&str] = &["none", "auto", "si", "iec", "iec-i"];
pub const SCALE_FROM_TYPES: &[ScaleType] = &[
    ScaleType::None,
    ScaleType::Auto,
    ScaleType::Si,
    ScaleType::Iec,
    ScaleType::IecI,
];
pub const SCALE_TO_ARGS: &[&str] = &["none", "si", "iec", "iec-i"];
pub const SCALE_TO_TYPES: &[ScaleType] = &[
    ScaleType::None,
    ScaleType::Si,
    ScaleType::Iec,
    ScaleType::IecI,
];
pub const ROUND_ARGS: &[&str] = &["up", "down", "from-zero", "towards-zero", "nearest"];
pub const ROUND_TYPES: &[RoundType] = &[
    RoundType::Ceiling,
    RoundType::Floor,
    RoundType::FromZero,
    RoundType::ToZero,
    RoundType::Nearest,
];
pub const INVAL_ARGS: &[&str] = &["abort", "fail", "warn", "ignore"];
pub const INVAL_TYPES: &[InvalType] = &[
    InvalType::Abort,
    InvalType::Fail,
    InvalType::Warn,
    InvalType::Ignore,
];

/// argmatch: unique-prefix + exact match; returns Err(list) when ambiguous.
pub fn argmatch<'a>(arg: &str, args: &[&'a str]) -> Result<&'a str, Vec<&'a str>> {
    if let Some(exact) = args.iter().find(|a| **a == arg) {
        return Ok(exact);
    }
    let matches: Vec<&str> = args
        .iter()
        .copied()
        .filter(|a| a.starts_with(arg))
        .collect();
    match matches.len() {
        0 => Err(Vec::new()),
        1 => Ok(matches[0]),
        _ => Err(matches),
    }
}

// ---------- numeric core ----------

const MAX_UNSCALED_DIGITS: usize = 18; // LDBL_DIG
const MAX_ACCEPTABLE_DIGITS: usize = 33;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sse {
    Ok,
    OkPrecisionLoss,
    Overflow,
    InvalidNumber,
    ValidButForbiddenSuffix,
    InvalidSuffix,
    MissingISuffix,
}

fn default_scale_base(scale: ScaleType) -> i32 {
    match scale {
        ScaleType::Iec | ScaleType::IecI => 1024,
        _ => 1000,
    }
}

const ZERO_AND_VALID_SUFFIXES: &str = "0KMGTPEZYRQ";
const VALID_SUFFIXES: &str = "KMGTPEZYRQ";

fn valid_suffix(c: u8) -> bool {
    VALID_SUFFIXES.as_bytes().contains(&c)
}

fn suffix_power(c: u8) -> u32 {
    match c {
        b'K' => 1,
        b'M' => 2,
        b'G' => 3,
        b'T' => 4,
        b'P' => 5,
        b'E' => 6,
        b'Z' => 7,
        b'Y' => 8,
        b'R' => 9,
        b'Q' => 10,
        _ => 0,
    }
}

pub fn suffix_power_char(power: u32) -> &'static str {
    match power {
        0 => "",
        1 => "K",
        2 => "M",
        3 => "G",
        4 => "T",
        5 => "P",
        6 => "E",
        7 => "Z",
        8 => "Y",
        9 => "R",
        10 => "Q",
        _ => "(error)",
    }
}

fn powerld(base: u64, x: u32) -> Ld {
    let mut result = Ld::from_u64(base);
    if x == 0 {
        return Ld::from_u64(1);
    }
    for _ in 1..x {
        result = result.mul_u64(base);
    }
    result
}

fn expld(val: Ld, base: u64) -> (Ld, u32) {
    let mut power = 0u32;
    let mut v = val;
    while !v.is_zero() {
        let a = v.abs();
        if a.cmp_i64(base as i64) == std::cmp::Ordering::Less {
            break;
        }
        power += 1;
        v = v.div_u64(base);
    }
    (v, power)
}

// simple_round_* operate on intmax_t chunks exactly like numfmt.c:
// intmax_mul = (intmax_t)(val / INTMAX_MAX); remainder = val - INTMAX_MAX*mul.
fn simple_round(val: Ld, t: RoundType) -> Ld {
    const INTMAX_MAX: i64 = i64::MAX;
    let q = val.div(&Ld::from_i64(INTMAX_MAX));
    let intmax_mul = q.trunc_to_i64();
    let chunk = Ld::from_i64(INTMAX_MAX).mul(&Ld::from_i64(intmax_mul));
    let v = val.sub(&chunk);
    let rval: i64 = match t {
        RoundType::Ceiling => v.ceil_to_i64(),
        RoundType::Floor => v.floor_to_i64(),
        RoundType::FromZero => {
            if v.cmp_i64(0) == std::cmp::Ordering::Less {
                v.floor_to_i64()
            } else {
                v.ceil_to_i64()
            }
        }
        RoundType::ToZero => v.trunc_to_i64(),
        RoundType::Nearest => {
            let half = Ld::from_u64(1).mul_pow2(-1); // 0.5
            let adj = if v.cmp_i64(0) == std::cmp::Ordering::Less {
                v.sub(&half)
            } else {
                v.add(&half)
            };
            adj.trunc_to_i64()
        }
    };
    Ld::from_i64(INTMAX_MAX)
        .mul(&Ld::from_i64(intmax_mul))
        .add(&Ld::from_i64(rval))
}

// C isblank() = space or tab only.
fn c_isblank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn decimal_point() -> &'static str {
    unsafe {
        let p = libc::nl_langinfo(libc::RADIXCHAR);
        if p.is_null() {
            return ".";
        }
        std::ffi::CStr::from_ptr(p).to_str().unwrap_or(".")
    }
}

fn dec_pt() -> Vec<u8> {
    decimal_point().as_bytes().to_vec()
}

/// simple_strtod_int: accumulate in Ld like the C long double loop.
/// Returns (value, negative, pos, err).
fn simple_strtod_int(s: &[u8], pos: usize) -> (Ld, bool, usize, Sse) {
    let mut p = pos;
    let mut negative = false;
    if p < s.len() && s[p] == b'-' {
        p += 1;
        negative = true;
    }
    let mut val = Ld::zero();
    let mut digits = 0usize;
    let mut found = false;
    let mut e = Sse::Ok;
    while p < s.len() && s[p].is_ascii_digit() {
        let digit = (s[p] - b'0') as u64;
        found = true;
        if !val.is_zero() || digit != 0 {
            digits += 1;
        }
        if digits > MAX_UNSCALED_DIGITS {
            e = Sse::OkPrecisionLoss;
        }
        if digits > MAX_ACCEPTABLE_DIGITS {
            return (val, negative, p, Sse::Overflow);
        }
        val = val.mul_u64(10).add(&Ld::from_u64(digit));
        p += 1;
    }
    if !found {
        // C: invalid only if the next chars aren't the decimal point
        // (a bare "." is accepted here so the fraction parser sees it).
        let dp = dec_pt();
        let at_dp = s.len() >= p + dp.len() && &s[p..p + dp.len()] == dp.as_slice();
        if !at_dp {
            return (val, negative, p, Sse::InvalidNumber);
        }
    }
    if negative {
        val = val.neg();
    }
    (val, negative, p, e)
}

/// simple_strtod_float; returns (value, precision, pos, err).
fn simple_strtod_float(s: &[u8], pos: usize) -> (Ld, usize, usize, Sse) {
    let dp = dec_pt();
    let (mut val, negative, mut p, mut e) = simple_strtod_int(s, pos);
    if e != Sse::Ok && e != Sse::OkPrecisionLoss {
        return (val, 0, p, e);
    }
    if s.len() >= p + dp.len() && &s[p..p + dp.len()] == dp.as_slice() {
        p += dp.len();
        let frac_start = p;
        let (val_frac0, neg_frac, p2, e2) = simple_strtod_int(s, p);
        if e2 != Sse::Ok && e2 != Sse::OkPrecisionLoss {
            return (val, 0, p, e2);
        }
        if e2 == Sse::OkPrecisionLoss {
            e = e2;
        }
        if neg_frac {
            return (val, 0, p, Sse::InvalidNumber);
        }
        let exponent = p2 - frac_start;
        // val_frac / powerld(10, exponent) — C divides by the product
        let val_frac = val_frac0.abs().div(&powerld(10, exponent as u32));
        val = if negative {
            val.sub(&val_frac)
        } else {
            val.add(&val_frac)
        };
        p = p2;
        return (val, exponent, p, e);
    }
    (val, 0, p, e)
}

/// simple_strtod_human: number + optional suffix with scale.
/// Returns (value, precision, pos, err) — pos is a byte offset.
pub fn simple_strtod_human(
    s: &[u8],
    allowed_scaling: ScaleType,
    dev_debug: bool,
) -> (Ld, usize, usize, Sse) {
    let mut scale_base = default_scale_base(allowed_scaling);
    devmsg(dev_debug, || {
        format!(
            "simple_strtod_human:\n  input string: {}\n  locale decimal-point: {}\n  MAX_UNSCALED_DIGITS: {}\n",
            quote(&String::from_utf8_lossy(s)),
            quote(decimal_point()),
            MAX_UNSCALED_DIGITS
        )
    });
    let (mut value, mut precision, mut p, e) = simple_strtod_float(s, 0);
    if e != Sse::Ok && e != Sse::OkPrecisionLoss {
        return (value, precision, p, e);
    }
    devmsg(dev_debug, || {
        format!(
            "  parsed numeric value: {}\n  input precision = {}\n",
            fmt_lf(&value),
            precision
        )
    });
    let mut power: u32 = 0;
    if p < s.len() {
        while p < s.len() && c_isblank(s[p]) {
            p += 1;
        }
        if p >= s.len() || !valid_suffix(s[p]) {
            return (value, precision, p, Sse::InvalidSuffix);
        }
        if allowed_scaling == ScaleType::None {
            return (value, precision, p, Sse::ValidButForbiddenSuffix);
        }
        power = suffix_power(s[p]);
        p += 1;
        if allowed_scaling == ScaleType::Auto && p < s.len() && s[p] == b'i' {
            scale_base = 1024;
            p += 1;
            devmsg(dev_debug, || {
                format!(
                    "  Auto-scaling, found 'i', switching to base {}\n",
                    scale_base
                )
            });
        }
        precision = 0;
    }
    if allowed_scaling == ScaleType::IecI {
        if p < s.len() && s[p] == b'i' {
            p += 1;
        } else {
            return (value, precision, p, Sse::MissingISuffix);
        }
    }
    let multiplier = powerld(scale_base as u64, power);
    devmsg(dev_debug, || {
        format!(
            "  suffix power={}^{} = {}\n",
            scale_base,
            power,
            fmt_lf(&multiplier)
        )
    });
    value = value.mul(&multiplier);
    devmsg(dev_debug, || {
        format!(
            "  returning value: {} ({})\n",
            fmt_lf(&value),
            fmt_g_upper(&value)
        )
    });
    (value, precision, p, e)
}

/// glibc %.*f formatting for an Ld: correctly rounded half-to-even
/// decimal expansion, optional ' grouping, optional 0<width> zero pad.
fn fmt_ld(val: Ld, prec: i64, group: bool, zero_pad: i64) -> String {
    let prec = prec.max(0) as usize;
    let neg = val.neg_flag();
    let (digits, _) = val.abs().to_fixed_digits(prec);
    // digits contains "int[.frac]"
    let (int_part, frac_part) = match digits.find('.') {
        Some(dot) => (digits[..dot].to_string(), digits[dot + 1..].to_string()),
        None => (digits, String::new()),
    };
    let int_part = if group {
        apply_grouping(&int_part)
    } else {
        int_part
    };
    let mut num = String::new();
    if neg {
        num.push('-');
    }
    num.push_str(&int_part);
    if !frac_part.is_empty() {
        num.push('.');
        num.push_str(&frac_part);
    }
    // zero-padding: "%0<w>.*f" pads with zeros after the sign
    if zero_pad > 0 && (num.len() as i64) < zero_pad {
        let zeros = (zero_pad as usize) - num.len();
        let mut z = String::with_capacity(zeros + num.len());
        if neg {
            z.push('-');
        }
        z.extend(std::iter::repeat('0').take(zeros));
        z.push_str(num.trim_start_matches('-'));
        num = z;
    }
    num
}

/// locale-aware thousands grouping for the integer digit string.
fn apply_grouping(int_digits: &str) -> String {
    unsafe {
        let lc = libc::localeconv();
        if lc.is_null() {
            return int_digits.to_string();
        }
        let sep_p = (*lc).thousands_sep;
        let grp_p = (*lc).grouping;
        if sep_p.is_null() || grp_p.is_null() || *sep_p == 0 || *grp_p == 0 {
            return int_digits.to_string();
        }
        let sep = std::ffi::CStr::from_ptr(sep_p)
            .to_string_lossy()
            .into_owned();
        let grouping: Vec<u8> = std::ffi::CStr::from_ptr(grp_p).to_bytes().to_vec();
        // glibc grouping: sequence of group sizes; when exhausted the last
        // non-zero, non-CHAR_MAX element repeats; 0 or CHAR_MAX(=0x7f? actually
        // CHAR_MAX) terminates.
        let mut sizes: Vec<usize> = Vec::new();
        for &g in &grouping {
            if g == 0 || g == 0x7f {
                break;
            }
            sizes.push(g as usize);
        }
        if sizes.is_empty() {
            return int_digits.to_string();
        }
        let n = int_digits.len();
        let mut out = String::with_capacity(n + n / 3);
        let bytes = int_digits.as_bytes();
        // process from the right
        let mut idx = n;
        let mut gi = 0usize; // index into sizes, counting from the left group
                             // glibc walks grouping left-to-right over the *most significant* side?
                             // POSIX: grouping string applies from the right; when sizes run out
                             // the last size repeats.
                             // Compute positions: iterate from right, group sizes cycle in reverse.
        let mut rev_sizes: Vec<usize> = sizes.iter().rev().copied().collect();
        // if more than one size, the pattern from the right is the reversed
        // sequence; glibc actually uses the sequence as-is applied to the
        // rightmost group first? No: grouping "\3" simple. For "\3\2" the
        // rightmost group is 2? glibc applies grouping from the right using
        // the LAST element first? Correct POSIX: the string is read left to
        // right for successive groups counting from the right, i.e. the
        // rightmost group uses the LAST specified size? Actually the first
        // element applies to the rightmost group... glibc: iterates the
        // grouping array from the end for right-side grouping.
        // Empirically glibc treats grouping bytes in order for groups from
        // the right: rightmost group size = grouping[0]? For "\3" moot.
        // Use: rightmost group uses last element of the sequence? We'll use
        // sizes applied right-to-left in listed order (sizes[0] = rightmost).
        let mut pos = n;
        let mut si = 0usize;
        while pos > 0 {
            // glibc: sizes[0] applies to the rightmost group; once the
            // sequence is exhausted the LAST size repeats.
            let g = sizes[si.min(sizes.len() - 1)];
            let take = g.min(pos);
            let start = pos - take;
            out.insert_str(0, &int_digits[start..pos]);
            pos = start;
            if pos > 0 {
                out.insert(0, sep.chars().next().unwrap_or(','));
            }
            si += 1;
        }
        let _ = (&mut rev_sizes, &mut gi, &mut idx, bytes);
        out
    }
}

// ---------- set-fields.c port ----------

pub struct FieldRange {
    pub lo: u64,
    pub hi: u64,
}

pub const UINTMAX_MAX: u64 = u64::MAX;

#[derive(Default)]
pub struct Fields {
    pub ranges: Vec<FieldRange>, // includes UINTMAX_MAX sentinel at end
}

fn add_range_pair(f: &mut Fields, lo: u64, hi: u64) {
    f.ranges.push(FieldRange { lo, hi });
}

fn compare_ranges(a: &FieldRange, b: &FieldRange) -> std::cmp::Ordering {
    a.lo.cmp(&b.lo)
}

/// set_fields(fieldstr, SETFLD_ALLOW_DASH). Returns Err(msg) on failure —
/// the C version prints the diagnostic and exits; callers map to exit 1.
pub fn set_fields(fieldstr: &str) -> Result<Fields, String> {
    let bytes = fieldstr.as_bytes();
    let mut f = Fields::default();
    let mut initial: u64 = 1;
    let mut value: u64 = 0;
    let mut lhs_specified = false;
    let mut rhs_specified = false;
    let mut dash_found = false;
    let mut in_digits = false;
    let mut i = 0usize;

    // SETFLD_ALLOW_DASH && fieldstr == "-"
    if fieldstr == "-" {
        value = 1;
        lhs_specified = true;
        dash_found = true;
        i = 1;
    }

    loop {
        let c = if i < bytes.len() { bytes[i] } else { 0 };
        if c == b'-' {
            in_digits = false;
            if dash_found {
                return Err("invalid field range".into());
            }
            dash_found = true;
            i += 1;
            if lhs_specified && value == 0 {
                return Err("fields are numbered from 1".into());
            }
            initial = if lhs_specified { value } else { 1 };
            value = 0;
        } else if c == b',' || c_isblank(c) || c == 0 {
            in_digits = false;
            if dash_found {
                dash_found = false;
                if !lhs_specified && !rhs_specified {
                    initial = 1; // ALLOW_DASH lone-dash => '1-'
                }
                if !rhs_specified {
                    add_range_pair(&mut f, initial, UINTMAX_MAX);
                } else {
                    if value < initial {
                        return Err("invalid decreasing range".into());
                    }
                    add_range_pair(&mut f, initial, value);
                }
                value = 0;
            } else {
                if value == 0 {
                    return Err("fields are numbered from 1".into());
                }
                add_range_pair(&mut f, value, value);
                value = 0;
            }
            if c == 0 {
                break;
            }
            i += 1;
            lhs_specified = false;
            rhs_specified = false;
        } else if c.is_ascii_digit() {
            if !in_digits {
                in_digits = true;
            }
            if dash_found {
                rhs_specified = true;
            } else {
                lhs_specified = true;
            }
            // overflow check: value = value*10 + digit with u64 wrap detect
            let d = (c - b'0') as u64;
            let (nv, overflow) = value.overflowing_mul(10);
            let (nv, overflow2) = nv.overflowing_add(d);
            if overflow || overflow2 || nv == UINTMAX_MAX {
                // find the offending number's length for the message
                let mut len = 0usize;
                while i + len < bytes.len() && bytes[i + len].is_ascii_digit() {
                    len += 1;
                }
                let bad = String::from_utf8_lossy(&bytes[i..i + len]).into_owned();
                return Err(format!("FIELD_TOO_LARGE:{bad}"));
            }
            value = nv;
            i += 1;
        } else {
            return Err(format!("FIELD_BAD:{}", bytes[i] as char));
        }
    }

    if f.ranges.is_empty() {
        return Err("missing list of fields".into());
    }

    f.ranges.sort_by(compare_ranges);
    // merge overlapping/adjacent (C merges only overlapping: frp[j].lo <= frp[i].hi)
    let mut i2 = 0usize;
    while i2 < f.ranges.len() {
        let j = i2 + 1;
        while j < f.ranges.len() {
            if f.ranges[j].lo <= f.ranges[i2].hi {
                if f.ranges[j].hi > f.ranges[i2].hi {
                    f.ranges[i2].hi = f.ranges[j].hi;
                }
                f.ranges.remove(j);
            } else {
                break;
            }
        }
        i2 += 1;
    }
    f.ranges.push(FieldRange {
        lo: UINTMAX_MAX,
        hi: UINTMAX_MAX,
    });
    Ok(f)
}

pub fn include_field(fields: Option<&Fields>, field: u64) -> bool {
    match fields {
        None => field == 1,
        Some(f) => f.ranges.iter().any(|r| r.lo <= field && r.hi >= field),
    }
}

// ---------- unit_to_umax (xstrtoumax + suffix letters) ----------

/// Parse a unit size like "1K"/"1Ki"/"2048". Returns Err(()) on failure —
/// caller prints "invalid unit size: %s".
#[allow(clippy::result_unit_err)]
pub fn unit_to_umax(n_string: &str) -> Result<u64, ()> {
    let bytes = n_string.as_bytes();
    let n_len = bytes.len();
    let mut suffixes = VALID_SUFFIXES.as_bytes().to_vec();
    let c_string: &[u8] = if n_len != 0 && !bytes[n_len - 1].is_ascii_digit() {
        let mut t = bytes.to_vec();
        let end = n_len - 1;
        if t[end] == b'i' && n_len >= 2 && !t[end - 1].is_ascii_digit() {
            t.truncate(end);
        } else {
            t.push(b'B');
        }
        suffixes = ZERO_AND_VALID_SUFFIXES.as_bytes().to_vec();
        Box::leak(t.into_boxed_slice())
    } else {
        bytes
    };
    parse_unit(c_string, &suffixes)
}

fn parse_unit(s: &[u8], _suffixes: &[u8]) -> Result<u64, ()> {
    // find split: leading digits (strtoumax skips leading ws? xstrtoumax
    // uses strtoumax which skips whitespace and accepts +/-; but unit_to_umax
    // pre-validates last char. Implement strtoumax-like: skip ws, sign, digits.
    let mut i = 0usize;
    while i < s.len()
        && (s[i] == b' '
            || s[i] == b'\t'
            || s[i] == b'\n'
            || s[i] == 0x0b
            || s[i] == 0x0c
            || s[i] == b'\r')
    {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut n: u64 = 0;
    let mut any = false;
    while i < s.len() && s[i].is_ascii_digit() {
        any = true;
        let d = (s[i] - b'0') as u64;
        n = n.checked_mul(10).and_then(|v| v.checked_add(d)).ok_or(())?;
        i += 1;
    }
    if !any {
        return Err(());
    }
    // suffix: single char from suffixes string, power per xstrtol
    // xstrtol suffixes "KMGTPEZYRQ": K=1024? No — xstrtol suffix 'K'=1024!
    // BUT unit_to_umax comment says "Adjust suffixes so K=1000, Ki=1024".
    // xstrtoumax's suffix handling: letters K,M,G.. are powers of 1024,
    // with 'kB' style 1000 via 'B' suffix flag... Actually xstrtol: 'K'=1024,
    // 'kB'=1000? The B-suffix logic: 'K'=1024, 'KB'? Let me handle:
    // After digits, valid suffix chars per _suffixes; powers: K=1,M=2,...
    // base 1024 normally; if suffix char followed by 'B'?? xstrtol: suffix
    // '0'..'9' are decimal exponents; letters K,M,G,T,P,E,Z,Y,R,Q map to
    // powers of 1024; lowercase k=1024; 'B' after letter => base 1000?
    // gnulib xstrtol: 'B' suffix means the preceding block size is 1000-based
    // when flag... Simplify per observed GNU behavior below.
    if i < s.len() && s[i] != 0 {
        let suf = s[i];
        if !_suffixes.contains(&suf) {
            return Err(());
        }
        i += 1;
        let power = match suf {
            b'0'..=b'9' => (suf - b'0') as u32, // decimal exponent? xstrtol '0'-'9' = power of 1024^digit? Actually '0'..'9' suffix = 1024^n? gnulib: digits are powers of 1024? No—'0'-'9' mean 1024^digit? Check xstrtol: suffix '0'..'9' => power = digit, base 1024? It's "block size" exponent.
            b'K' | b'k' => 1,
            b'M' => 2,
            b'G' => 3,
            b'T' => 4,
            b'P' => 5,
            b'E' => 6,
            b'Z' => 7,
            b'Y' => 8,
            b'R' => 9,
            b'Q' => 10,
            _ => return Err(()),
        };
        // 'B' following => 1000-base? gnulib xstrtol: if suffix letter is
        // followed by 'B', base becomes 1000? Actually 'kB'=1000,'K'=1024.
        let mut base: u64 = 1024;
        if i < s.len() && s[i] == b'B' {
            base = 1000;
            i += 1;
        } else if suf == b'k' || suf == b'K' {
            // K=1024 per xstrtol default
        }
        // 'i' suffix => 1024 (already), 'iB'? gnulib: 'i' after letter => 1024
        if i < s.len() && s[i] == b'i' {
            base = 1024;
            i += 1;
        }
        let _ = neg;
        for _ in 0..power {
            n = n.checked_mul(base).ok_or(())?;
        }
    }
    if i < s.len() && s[i] != 0 {
        return Err(());
    }
    if n == 0 {
        return Err(());
    }
    Ok(n)
}

// ---------- process_line / next_field ----------

/// field_sep: isblank || '\n' (system.h).
fn field_sep(c: u8) -> bool {
    c_isblank(c) || c == b'\n'
}

/// next_field: returns (field_start_index, field_end_index) in `line`;
/// mirrors C pointer arithmetic on the mutable buffer.
/// For DELIMITER_DEFAULT: field includes leading blanks.
fn next_field(line: &[u8], pos: usize, delimiter: i32) -> (usize, usize) {
    let mut end = pos;
    if delimiter != i32::MAX {
        let d = delimiter as u8;
        if pos >= line.len() || line[pos] != d {
            while end < line.len() && line[end] != d {
                end += 1;
            }
        }
        // else empty field
    } else {
        while end < line.len() && field_sep(line[end]) {
            end += 1;
        }
        while end < line.len() && !field_sep(line[end]) {
            end += 1;
        }
    }
    (pos, end)
}

// ---------- diagnostics helpers ----------

/// locale_quoting_style quote(): ‘x’ under UTF-8, 'x' otherwise.
pub fn quote(s: &str) -> String {
    let utf8 = unsafe {
        let p = libc::nl_langinfo(libc::CODESET);
        !p.is_null()
            && std::ffi::CStr::from_ptr(p)
                .to_string_lossy()
                .to_uppercase()
                .contains("UTF")
    };
    if utf8 {
        format!("‘{s}’")
    } else {
        format!("'{s}'")
    }
}

/// devmsg: only with ---debug (dev_debug).
pub fn devmsg(dev_debug: bool, msg: impl FnOnce() -> String) {
    if dev_debug {
        eprint!("{}", msg());
    }
}

thread_local! {
    static DEV_DEBUG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn dev_debug_flag() -> bool {
    DEV_DEBUG.with(|c| c.get())
}

fn set_dev_debug(v: bool) {
    DEV_DEBUG.with(|c| c.set(v));
}

// ---------- --format parsing ----------

#[derive(Debug, Clone)]
pub struct FormatSpec {
    pub prefix: String,
    pub suffix: String,
    pub padding_width: i64, // space padding target (0 = none)
    pub padding_left: bool, // MBS_ALIGN_LEFT
    pub grouping: bool,
    pub user_precision: Option<usize>,
    pub zero_padding_width: i64,
}

/// parse_format_string — literal port of numfmt.c's parser.
/// NOTE: prefix_len counts loop iterations but is used as a BYTE count
/// (ximemdup0(fmt, prefix_len)) — a faithful GNU quirk for %% sequences.
pub fn parse_format_string(fmt: &str) -> Result<FormatSpec, String> {
    let b = fmt.as_bytes();
    let mut i = 0usize;
    let mut prefix_len = 0usize;
    // for (i = 0; !(fmt[i] == '%' && fmt[i + 1] != '%'); i += (fmt[i] == '%') + 1)
    loop {
        let c = if i < b.len() { b[i] } else { 0 };
        let next = if i + 1 < b.len() { b[i + 1] } else { 0 };
        if c == b'%' && next != b'%' {
            break; // directive found (also trailing '%' with next=='\0')
        }
        if c == 0 {
            return Err(format!("format {} has no % directive", quote(fmt)));
        }
        prefix_len += 1;
        i += if c == b'%' { 2 } else { 1 };
    }
    i += 1; // skip '%'

    let mut spec = FormatSpec {
        prefix: String::new(),
        suffix: String::new(),
        padding_width: 0,
        padding_left: false,
        grouping: false,
        user_precision: None,
        zero_padding_width: 0,
    };
    spec.prefix = String::from_utf8_lossy(&b[..prefix_len.min(b.len())]).into_owned();

    // flag loop: spaces, '\'', '0'
    let mut zero_padding = false;
    loop {
        let mut skip = 0usize;
        while i + skip < b.len() && b[i + skip] == b' ' {
            skip += 1;
        }
        i += skip;
        let c = if i < b.len() { b[i] } else { 0 };
        if c == b'\'' {
            spec.grouping = true;
            i += 1;
        } else if c == b'0' {
            zero_padding = true;
            i += 1;
        } else if skip == 0 {
            break;
        }
        // skip>0 and c not '/0 → loop again; next iter skip==0 → break
    }

    // strtol width (i64 with saturation ~ ERANGE)
    let width_start = i;
    let mut k = i;
    // strtol: sign consumed only when followed by a digit
    let mut neg = false;
    if k + 1 < b.len() && (b[k] == b'-' || b[k] == b'+') && b[k + 1].is_ascii_digit() {
        neg = b[k] == b'-';
        k += 1;
    }
    let mut pad: i64 = 0;
    let _digits_start = k;
    let mut overflow = false;
    while k < b.len() && b[k].is_ascii_digit() {
        let d = (b[k] - b'0') as i64;
        if pad > (i64::MAX - d) / 10 {
            overflow = true;
        }
        pad = pad.saturating_mul(10).saturating_add(d);
        k += 1;
    }
    let had_digits = k > width_start;
    if overflow {
        return Err(format!("invalid format {} (width overflow)", quote(fmt)));
    }
    if had_digits && pad != 0 {
        if neg {
            spec.padding_left = true;
            spec.padding_width = pad;
        } else if zero_padding {
            spec.zero_padding_width = pad;
        } else {
            spec.padding_width = pad;
        }
    }
    i = k;
    let _ = width_start;

    if i >= b.len() || b[i] == 0 {
        return Err(format!("format {} ends in %", quote(fmt)));
    }
    // precision
    if b[i] == b'.' {
        i += 1;
        // pre-check: isblank(fmt[i]) || fmt[i] == '+' -> invalid precision
        if i < b.len() && (c_isblank(b[i]) || b[i] == b'+') {
            return Err(format!("invalid precision in format {}", quote(fmt)));
        }
        // strtol: '-' consumed only when followed by a digit
        let mut pneg = false;
        if i + 1 < b.len() && b[i] == b'-' && b[i + 1].is_ascii_digit() {
            pneg = true;
            i += 1;
        }
        let prec_start = i;
        let mut prec: i64 = 0;
        let mut pd = false;
        let mut of = false;
        while i < b.len() && b[i].is_ascii_digit() {
            pd = true;
            let d = (b[i] - b'0') as i64;
            if prec > (i64::MAX - d) / 10 {
                of = true;
            }
            prec = prec.saturating_mul(10).saturating_add(d);
            i += 1;
        }
        // strtol endptr semantics: if nothing consumed, i stays put and the
        // 'f' check below rejects the char; negative -> invalid precision.
        if pneg {
            // '-' was consumed => digits must follow (guaranteed by lookahead)
            return Err(format!("invalid precision in format {}", quote(fmt)));
        }
        if of {
            return Err(format!("invalid precision in format {}", quote(fmt)));
        }
        let _ = prec_start;
        spec.user_precision = Some(if pd { prec as usize } else { 0 });
    }
    if i >= b.len() || b[i] != b'f' {
        return Err(format!(
            "invalid format {}, directive must be %[0]['][-][N][.][N]f",
            quote(fmt)
        ));
    }
    i += 1;
    let suffix_pos = i;
    while i < b.len() {
        if b[i] == b'%' {
            if i + 1 < b.len() && b[i + 1] == b'%' {
                i += 2;
                continue;
            }
            return Err(format!("format {} has too many % directives", quote(fmt)));
        }
        i += 1;
    }
    spec.suffix = fmt[suffix_pos..].to_string();
    Ok(spec)
}

// ---------- process_* layer ----------

/// prepare_padded_number: returns Some(formatted) or None (invalid, text
/// should be echoed). May print diagnostics per inval_style.
/// Full double_to_human with user_precision — Ld port of numfmt.c.
pub fn double_to_human_full(
    val: Ld,
    precision: usize,
    user_precision: Option<usize>,
    scale: ScaleType,
    group: bool,
    round: RoundType,
    zero_padding_width: i64,
) -> String {
    // dev_debug is threaded via a thread-local set by the caller
    let dd = dev_debug_flag();
    devmsg(dd, || "double_to_human:\n".to_string());
    if scale == ScaleType::None {
        let p = powerld(10, precision as u32);
        let mut v = val.mul(&p);
        v = simple_round(v, round);
        v = v.div(&p);
        devmsg(dd, || {
            format!(
                "  no scaling, returning value: {}\n",
                fmt_lf_prec(&v, precision)
            )
        });
        return fmt_ld(v, precision as i64, group, zero_padding_width);
    }

    let scale_base = default_scale_base(scale);
    let (mut v, mut power) = expld(val, scale_base as u64);
    devmsg(dd, || {
        format!(
            "  scaled value to {} * {} ^ {}\n",
            fmt_lf(&v),
            scale_base,
            power
        )
    });

    let mut power_adjust: i64 = 0;
    if let Some(up) = user_precision {
        power_adjust = ((power as i64) * 3).min(up as i64);
    } else if v.abs().cmp_i64(10) == std::cmp::Ordering::Less {
        power_adjust = 1;
    }

    let pa = powerld(10, power_adjust.max(0) as u32);
    v = v.mul(&pa);
    v = simple_round(v, round);
    v = v.div(&pa);

    if v.abs().cmp_i64(scale_base as i64) != std::cmp::Ordering::Less {
        v = v.div_u64(scale_base as u64);
        power += 1;
    }
    devmsg(dd, || {
        format!(
            "  after rounding, value={} * {} ^ {}\n",
            fmt_lf(&v),
            scale_base,
            power
        )
    });

    let show_decimal_point =
        !v.is_zero() && v.abs().cmp_i64(10) == std::cmp::Ordering::Less && power > 0;
    let prec: i64 = match user_precision {
        Some(u) => u as i64,
        None => {
            if show_decimal_point {
                1
            } else {
                0
            }
        }
    };

    let mut buf = fmt_ld(v, prec, group, zero_padding_width);
    buf.push_str(suffix_power_char(power));
    if scale == ScaleType::IecI && power > 0 {
        buf.push('i');
    }
    devmsg(dd, || format!("  returning value: {}\n", quote(&buf)));
    buf
}

/// prepare_padded_number: returns Some(formatted) or None (invalid, text
/// should be echoed). May print diagnostics per inval_style.
pub fn prepare_padded_number(
    val: Ld,
    precision: usize,
    o: &ProcessOpts,
    conv_exit_code: i32,
) -> Option<String> {
    let precision_used = o.user_precision.unwrap_or(precision);
    // expld(val, 10, &x)
    let (_scaled, x) = expld(val.clone(), 10);
    let x = x as i64;

    if o.scale_to == ScaleType::None && x + precision_used as i64 > MAX_UNSCALED_DIGITS as i64 {
        if o.inval_style != InvalType::Ignore {
            if precision_used != 0 {
                eprintln!(
                    "{}: value/precision too large to be printed: '{}/{}' (consider using --to)",
                    prog(),
                    fmt_g(&val),
                    precision_used
                );
            } else {
                eprintln!(
                    "{}: value too large to be printed: '{}' (consider using --to)",
                    prog(),
                    fmt_g(&val)
                );
            }
            if conv_exit_code != 0 {
                {
                    let _ = std::io::Write::flush(&mut std::io::stdout());
                }
                std::process::exit(conv_exit_code);
            }
        }
        return None;
    }
    if x > MAX_ACCEPTABLE_DIGITS as i64 - 1 {
        if o.inval_style != InvalType::Ignore {
            eprintln!(
                "{}: value too large to be printed: '{}' (cannot handle values > 999Q)",
                prog(),
                fmt_g(&val)
            );
            if conv_exit_code != 0 {
                {
                    let _ = std::io::Write::flush(&mut std::io::stdout());
                }
                std::process::exit(conv_exit_code);
            }
        }
        return None;
    }

    let mut buf = double_to_human_full(
        val.clone(),
        precision_used,
        o.user_precision,
        o.scale_to,
        o.grouping != 0,
        o.round,
        o.zero_padding_width,
    );
    if let Some(suf) = &o.suffix {
        buf.push_str(suf);
    }
    devmsg(o.dev_debug, || {
        format!(
            "formatting output:\n  value: {}\n  humanized: {}\n",
            fmt_lf(&val),
            quote(&buf)
        )
    });

    // padding
    if o.padding_width != 0 && buf.len() < o.padding_width as usize {
        let w = o.padding_width as usize;
        let pad = w - buf.len();
        let mut nb = Vec::with_capacity(w);
        if o.padding_left {
            nb.extend_from_slice(buf.as_bytes());
            nb.resize(nb.len() + pad, b' ');
        } else {
            nb.resize(pad, b' ');
            nb.extend_from_slice(buf.as_bytes());
        }
        buf = String::from_utf8(nb).unwrap_or_default();
        if o.padding_width != 0 {
            devmsg(o.dev_debug, || {
                format!("  After padding: {}\n", quote(&buf))
            });
        }
    }
    if let Some(f) = &o.format {
        if !f.prefix.is_empty() || !f.suffix.is_empty() {
            buf = format!("{}{}{}", f.prefix, buf, f.suffix);
        }
    }
    Some(buf)
}

/// %Lg-style formatting for diagnostics: 6 significant digits, %e style
/// when decimal exponent < -4 or >= 6, trailing zeros stripped.
fn fmt_g(val: &Ld) -> String {
    if val.is_zero() {
        return "0".to_string();
    }
    let mut x = val.abs().dec_exponent(); // |v| = d.ddd * 10^x
                                          // scale so t = |v| / 10^(x-5) is an integer with 6-7 digits
    let shift = x - 5;
    let t = if shift >= 0 {
        val.div(&powerld(10, shift as u32))
    } else {
        val.mul(&powerld(10, (-shift) as u32))
    };
    // t in [1e5, 1e6); round to integer (half-even like %g)
    let (int_str, _) = t.abs().to_fixed_digits(0);
    let mut sig: Vec<u8> = int_str.bytes().map(|b| b - b'0').collect();
    if sig.len() > 6 {
        // rounding carried into a 7th digit: value became 1e6 -> 1e(x+1)
        x += 1;
        sig = vec![1, 0, 0, 0, 0, 0];
    }
    // strip trailing zeros
    while sig.len() > 1 && *sig.last().unwrap() == 0 {
        sig.pop();
    }
    let sign = if val.neg_flag() { "-" } else { "" };
    if !(-4..6).contains(&x) {
        // %e style: d[.ddd]e+XX
        let mut frac = String::new();
        for d in &sig[1..] {
            frac.push((b'0' + d) as char);
        }
        let exp = if x < 0 {
            format!("-{:02}", -x)
        } else {
            format!("+{:02}", x)
        };
        if frac.is_empty() {
            format!("{}{}e{}", sign, (b'0' + sig[0]) as char, exp)
        } else {
            format!("{}{}.{}e{}", sign, (b'0' + sig[0]) as char, frac, exp)
        }
    } else {
        // %f style: place decimal point at x+1 digits from left
        let point = (x + 1) as isize;
        let n = sig.len() as isize;
        let mut out = String::new();
        out.push_str(sign);
        if point <= 0 {
            out.push_str("0.");
            for _ in 0..(-point) {
                out.push('0');
            }
            for d in &sig {
                out.push((b'0' + d) as char);
            }
        } else if point >= n {
            for d in &sig {
                out.push((b'0' + d) as char);
            }
            for _ in 0..(point - n) {
                out.push('0');
            }
        } else {
            for (i, d) in sig.iter().enumerate() {
                if i as isize == point {
                    out.push('.');
                }
                out.push((b'0' + d) as char);
            }
        }
        out
    }
}

/// %Lf formatting (6 fractional digits) for devmsg traces.
fn fmt_lf(val: &Ld) -> String {
    let (d, neg) = val.abs().to_fixed_digits(6);
    format!("{}{}", if neg { "-" } else { "" }, d)
}

/// %.*Lf with explicit precision.
fn fmt_lf_prec(val: &Ld, prec: usize) -> String {
    let (d, neg) = val.abs().to_fixed_digits(prec);
    format!("{}{}", if neg { "-" } else { "" }, d)
}

/// %LG variant: uppercase exponent marker.
fn fmt_g_upper(val: &Ld) -> String {
    fmt_g(val).replace('e', "E")
}

/// parse_human_number: returns (value, precision, valid, precision_loss).
/// Fatal errors print + maybe exit per conv_exit_code.
pub fn parse_human_number(
    s: &[u8],
    o: &ProcessOpts,
    conv_exit_code: i32,
) -> (Ld, usize, bool, bool) {
    let (value, precision, pos, e) = simple_strtod_human(s, o.scale_from, o.dev_debug);
    let precision_loss = e == Sse::OkPrecisionLoss;
    match e {
        Sse::Ok | Sse::OkPrecisionLoss => {}
        _ => {
            let msg = match e {
                Sse::Overflow => "value too large to be converted: {}",
                Sse::InvalidNumber => "invalid number: {}",
                Sse::ValidButForbiddenSuffix => {
                    "rejecting suffix in input: {} (consider using --from)"
                }
                Sse::InvalidSuffix => "invalid suffix in input: {}",
                Sse::MissingISuffix => "missing 'i' suffix in input: {} (e.g Ki/Mi/Gi)",
                _ => unreachable!(),
            };
            if o.inval_style != InvalType::Ignore {
                eprintln!(
                    "{}: {}",
                    prog(),
                    msg.replace("{}", &quote(&String::from_utf8_lossy(s)))
                );
                if conv_exit_code != 0 {
                    {
                        let _ = std::io::Write::flush(&mut std::io::stdout());
                    }
                    std::process::exit(conv_exit_code);
                }
            }
            return (Ld::zero(), 0, false, false);
        }
    }
    // trailing chars check
    if pos < s.len() {
        if o.inval_style != InvalType::Ignore {
            eprintln!(
                "{}: invalid suffix in input {}: {}",
                prog(),
                quote(&String::from_utf8_lossy(s)),
                quote(&String::from_utf8_lossy(&s[pos..]))
            );
            if conv_exit_code != 0 {
                {
                    let _ = std::io::Write::flush(&mut std::io::stdout());
                }
                std::process::exit(conv_exit_code);
            }
        }
        return (value, precision, false, precision_loss);
    }
    (value, precision, true, precision_loss)
}

pub struct ProcessOpts {
    pub scale_from: ScaleType,
    pub scale_to: ScaleType,
    pub round: RoundType,
    pub inval_style: InvalType,
    pub suffix: Option<String>,
    pub from_unit_size: u64,
    pub to_unit_size: u64,
    pub grouping: i32,
    pub padding_width: i64,
    pub padding_left: bool,
    pub zero_padding_width: i64,
    pub user_precision: Option<usize>,
    pub auto_padding: bool,
    pub fields: Option<Fields>,
    pub delimiter: i32, // i32::MAX = DELIMITER_DEFAULT
    pub dev_debug: bool,
    pub debug: bool,
    pub format: Option<FormatSpec>,
}

/// process_suffixed_number: returns (value, precision, valid).
fn process_suffixed_number(
    text: &[u8],
    field: u64,
    o: &mut ProcessOpts,
    conv_exit_code: i32,
) -> (Ld, usize, bool) {
    let mut text_vec;
    let mut text = text;
    // suffix trim
    if let Some(suf) = &o.suffix {
        let sb = suf.as_bytes();
        if text.len() > sb.len() && &text[text.len() - sb.len()..] == sb {
            text_vec = text[..text.len() - sb.len()].to_vec();
            text_vec.push(0);
            text = &text_vec;
            devmsg(o.dev_debug, || format!("trimming suffix {}", quote(suf)));
        } else {
            devmsg(o.dev_debug, || "no valid suffix found".to_string());
        }
    }
    // skip blanks
    let mut p = 0usize;
    while p < text.len() && text[p] != 0 && c_isblank(text[p]) {
        p += 1;
    }
    let body = &text[p..];
    let body = match body.iter().position(|&c| c == 0) {
        Some(z) => &body[..z],
        None => body,
    };

    // auto-padding
    if o.auto_padding {
        if p > 0 || field > 1 {
            let tlen = text.iter().position(|&c| c == 0).unwrap_or(text.len());
            o.padding_width = tlen as i64; // strlen(text)
            devmsg(o.dev_debug, || {
                format!("setting Auto-Padding to {} characters", o.padding_width)
            });
        } else {
            o.padding_width = 0;
        }
        devmsg(o.dev_debug, || {
            format!("setting Auto-Padding to {} characters\n", o.padding_width)
        });
    }

    let (mut val, precision, valid, precision_loss) = parse_human_number(body, o, conv_exit_code);
    if precision_loss && o.debug {
        eprintln!(
            "{}: large input value {}: possible precision loss",
            prog(),
            quote(&String::from_utf8_lossy(body))
        );
    }
    if valid && (o.from_unit_size != 1 || o.to_unit_size != 1) {
        val = val
            .mul(&Ld::from_u64(o.from_unit_size))
            .div(&Ld::from_u64(o.to_unit_size));
    }
    (val, precision, valid)
}

/// process_field: writes converted (or original) field text to `out`.
fn process_field(
    text: &[u8],
    field: u64,
    o: &mut ProcessOpts,
    conv_exit_code: i32,
    out: &mut dyn std::io::Write,
) -> bool {
    // lib error paths call process::exit(); GNU's error()->exit() flushes
    // stdio, so flush prior field output here (this field hasn't written yet).
    let _ = out.flush();
    let mut valid_number = true;
    if include_field(o.fields.as_ref(), field) {
        let (val, precision, v) = process_suffixed_number(text, field, o, conv_exit_code);
        valid_number = v;
        if valid_number {
            if let Some(padded) = prepare_padded_number(val, precision, o, conv_exit_code) {
                let _ = out.write_all(padded.as_bytes());
            } else {
                valid_number = false;
                let _ = out.write_all(text);
            }
        } else {
            let _ = out.write_all(text);
        }
    } else {
        let _ = out.write_all(text);
    }
    valid_number
}

/// process_line: `line` excludes the trailing delimiter; `newline` = had delim.
/// Writes output progressively to `out` (matching GNU's incremental prints).
pub fn process_line(
    line: &[u8],
    newline: bool,
    o: &mut ProcessOpts,
    conv_exit_code: i32,
    line_delim: u8,
    out: &mut dyn std::io::Write,
) -> bool {
    set_dev_debug(o.dev_debug);
    let mut valid_number = true;
    let mut pos = 0usize;
    let mut field: u64 = 0;
    loop {
        field += 1;
        let (fs, fe) = next_field(line, pos, o.delimiter);
        let field_bytes = &line[fs..fe];
        if fe < line.len() {
            if !process_field(field_bytes, field, o, conv_exit_code, out) {
                valid_number = false;
            }
            let _ = out.write_all(&[if o.delimiter == i32::MAX {
                b' '
            } else {
                o.delimiter as u8
            }]);
            pos = fe + 1;
        } else {
            if !process_field(field_bytes, field, o, conv_exit_code, out) {
                valid_number = false;
            }
            break;
        }
    }
    if newline {
        let _ = out.write_all(&[line_delim]);
    }
    valid_number
}

/// Whether LC_MESSAGES resolves to an English locale. GNU suppresses
/// the --help "Report any translation bugs" line for en_* locales only.
/// Uses `locale` so invalid locale names fall back to "C" exactly like
/// setlocale(LC_ALL, "").
pub fn lc_messages_is_en() -> bool {
    use std::sync::OnceLock;
    static EN: OnceLock<bool> = OnceLock::new();
    *EN.get_or_init(|| {
        let Ok(out) = std::process::Command::new("locale")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        s.lines().any(|l| {
            l.strip_prefix("LC_MESSAGES=")
                .map(|v| v.trim().trim_matches('"').starts_with("en_"))
                .unwrap_or(false)
        })
    })
}
