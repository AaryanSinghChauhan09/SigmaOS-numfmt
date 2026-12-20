// SPDX-License-Identifier: GPL-3.0-or-later
//! CLI for the SigmaOS `numfmt` port — faithful to GNU coreutils numfmt:
//! getopt_long("d:z") with permutation, argmatch options, --header[=N],
//! stdin/argv line processing, and GNU 9.4 help/version/diagnostics.

use sigmaos_numfmt::*;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::process::ExitCode;

// longopts enum values (CHAR_MAX+1..)
const FROM_OPTION: i32 = 256;
const FROM_UNIT_OPTION: i32 = 257;
const TO_OPTION: i32 = 258;
const TO_UNIT_OPTION: i32 = 259;
const ROUND_OPTION: i32 = 260;
const SUFFIX_OPTION: i32 = 261;
const GROUPING_OPTION: i32 = 262;
const PADDING_OPTION: i32 = 263;
const FIELD_OPTION: i32 = 264;
const DEBUG_OPTION: i32 = 265;
const DEV_DEBUG_OPTION: i32 = 266; // "---debug"
const HEADER_OPTION: i32 = 267;
const FORMAT_OPTION: i32 = 268;
const INVALID_OPTION: i32 = 269;
const HELP_OPT: i32 = 270;
const VERSION_OPT: i32 = 271;

struct LongOpt {
    name: &'static str,
    has_arg: ArgKind,
    val: i32,
}

#[derive(Clone, Copy, PartialEq)]
enum ArgKind {
    None,
    Required,
    Optional,
}

const LONGOPTS: &[LongOpt] = &[
    LongOpt {
        name: "from",
        has_arg: ArgKind::Required,
        val: FROM_OPTION,
    },
    LongOpt {
        name: "from-unit",
        has_arg: ArgKind::Required,
        val: FROM_UNIT_OPTION,
    },
    LongOpt {
        name: "to",
        has_arg: ArgKind::Required,
        val: TO_OPTION,
    },
    LongOpt {
        name: "to-unit",
        has_arg: ArgKind::Required,
        val: TO_UNIT_OPTION,
    },
    LongOpt {
        name: "round",
        has_arg: ArgKind::Required,
        val: ROUND_OPTION,
    },
    LongOpt {
        name: "padding",
        has_arg: ArgKind::Required,
        val: PADDING_OPTION,
    },
    LongOpt {
        name: "suffix",
        has_arg: ArgKind::Required,
        val: SUFFIX_OPTION,
    },
    LongOpt {
        name: "grouping",
        has_arg: ArgKind::None,
        val: GROUPING_OPTION,
    },
    LongOpt {
        name: "delimiter",
        has_arg: ArgKind::Required,
        val: 'd' as i32,
    },
    LongOpt {
        name: "field",
        has_arg: ArgKind::Required,
        val: FIELD_OPTION,
    },
    LongOpt {
        name: "debug",
        has_arg: ArgKind::None,
        val: DEBUG_OPTION,
    },
    LongOpt {
        name: "-debug",
        has_arg: ArgKind::None,
        val: DEV_DEBUG_OPTION,
    },
    LongOpt {
        name: "header",
        has_arg: ArgKind::Optional,
        val: HEADER_OPTION,
    },
    LongOpt {
        name: "format",
        has_arg: ArgKind::Required,
        val: FORMAT_OPTION,
    },
    LongOpt {
        name: "invalid",
        has_arg: ArgKind::Required,
        val: INVALID_OPTION,
    },
    LongOpt {
        name: "zero-terminated",
        has_arg: ArgKind::None,
        val: 'z' as i32,
    },
    LongOpt {
        name: "help",
        has_arg: ArgKind::None,
        val: HELP_OPT,
    },
    LongOpt {
        name: "version",
        has_arg: ArgKind::None,
        val: VERSION_OPT,
    },
];

const DELIMITER_DEFAULT: i32 = i32::MAX;

struct Cli {
    scale_from: ScaleType,
    scale_to: ScaleType,
    round: RoundType,
    inval_style: InvalType,
    suffix: Option<String>,
    from_unit_size: u64,
    to_unit_size: u64,
    grouping: i32,
    padding_width: i64,
    padding_left: bool,
    zero_padding_width: i64,
    format_str: Option<String>,
    fields: Option<Fields>,
    delimiter: i32,
    header: u64,
    debug: bool,
    dev_debug: bool,
    line_delim: u8,
    operands: Vec<OsString>,
}

fn prog() -> String {
    std::env::args_os()
        .next()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "numfmt".into())
}

fn usage(status: i32) -> ! {
    if status != 0 {
        eprintln!("Try '{} --help' for more information.", prog());
    } else {
        print!("{}", help_text());
    }
    std::process::exit(status);
}

fn opt_error(msg: &str) -> ! {
    eprintln!("{}: {msg}", prog());
    usage(1);
}

/// error(EXIT_FAILURE)-style diagnostic: no "Try --help" line.
fn fatal_error(msg: &str) -> ! {
    eprintln!("{}: {msg}", prog());
    std::process::exit(1);
}

/// argmatch failure: invalid/ambiguous + valid-args list, exit 1.
fn argmatch_fatal(opt: &str, arg: &str, args: &[&str]) -> ! {
    eprintln!("{}: invalid argument {} for ‘{}’", prog(), quote(arg), opt);
    eprintln!("Valid arguments are:");
    for a in args {
        eprintln!("  - {}", quote(a));
    }
    eprintln!("Try '{} --help' for more information.", prog());
    std::process::exit(1);
}

fn argmatch_opt<T: Copy>(arg: &str, opt: &str, args: &[&str], types: &[T]) -> T {
    match argmatch(arg, args) {
        Ok(m) => {
            let idx = args.iter().position(|a| *a == m).unwrap();
            types[idx]
        }
        Err(list) => {
            if list.is_empty() {
                argmatch_fatal(opt, arg, args);
            } else {
                eprintln!(
                    "{}: ambiguous argument {} for ‘{}’",
                    prog(),
                    quote(arg),
                    opt
                );
                eprintln!("Valid arguments are:");
                for a in args {
                    eprintln!("  - {}", quote(a));
                }
                eprintln!("Try '{} --help' for more information.", prog());
                std::process::exit(1);
            }
        }
    }
}

fn parse_args(args: &[OsString]) -> Cli {
    let mut c = Cli {
        scale_from: ScaleType::None,
        scale_to: ScaleType::None,
        round: RoundType::FromZero,
        inval_style: InvalType::Abort,
        suffix: None,
        from_unit_size: 1,
        to_unit_size: 1,
        grouping: 0,
        padding_width: 0,
        padding_left: false,
        zero_padding_width: 0,
        format_str: None,
        fields: None,
        delimiter: DELIMITER_DEFAULT,
        header: 0,
        debug: false,
        dev_debug: false,
        line_delim: b'\n',
        operands: Vec::new(),
    };

    let mut i = 0usize;
    let mut end_opts = false;
    while i < args.len() {
        let arg = args[i].to_string_lossy().into_owned();
        if end_opts || !arg.starts_with('-') || arg == "-" {
            c.operands.push(args[i].clone());
            i += 1;
            continue;
        }
        if arg == "--" {
            end_opts = true;
            i += 1;
            continue;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, eq_val) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (long, None),
            };
            let matches: Vec<&LongOpt> = LONGOPTS
                .iter()
                .filter(|lo| lo.name.starts_with(name))
                .collect();
            let lo = if matches.len() == 1 {
                matches[0]
            } else if matches.is_empty() {
                opt_error(&format!("unrecognized option '--{long}'"));
            } else if let Some(exact) = matches.iter().find(|lo| lo.name == name) {
                exact
            } else if matches
                .iter()
                .all(|m| m.val == matches[0].val && m.has_arg == matches[0].has_arg)
            {
                matches[0]
            } else {
                let list = matches
                    .iter()
                    .map(|lo| format!("'--{}'", lo.name))
                    .collect::<Vec<_>>()
                    .join(" ");
                let tok = match &eq_val {
                    Some(v) => format!("--{name}={v}"),
                    None => format!("--{name}"),
                };
                opt_error(&format!(
                    "option '{tok}' is ambiguous; possibilities: {list}"
                ));
            };
            // argument handling
            let mut optarg: Option<String> = eq_val;
            match lo.has_arg {
                ArgKind::None => {
                    if optarg.is_some() {
                        opt_error(&format!("option '--{}' doesn't allow an argument", lo.name));
                    }
                }
                ArgKind::Required => {
                    if optarg.is_none() {
                        i += 1;
                        if i >= args.len() {
                            opt_error(&format!("option '--{}' requires an argument", lo.name));
                        }
                        optarg = Some(args[i].to_string_lossy().into_owned());
                    }
                }
                ArgKind::Optional => {
                    // only via '='
                }
            }
            apply_long(&mut c, lo.val, optarg.as_deref(), lo.name);
            i += 1;
            continue;
        }
        // short options
        let chars: Vec<char> = arg[1..].chars().collect();
        let mut j = 0usize;
        while j < chars.len() {
            let ch = chars[j];
            match ch {
                'd' | 'z' => {
                    if ch == 'd' {
                        // attached arg or next argv
                        let val = if j + 1 < chars.len() {
                            chars[j + 1..].iter().collect::<String>()
                        } else {
                            i += 1;
                            if i >= args.len() {
                                opt_error("option requires an argument -- 'd'");
                            }
                            args[i].to_string_lossy().into_owned()
                        };
                        apply_short_d(&mut c, &val);
                        break;
                    } else {
                        c.line_delim = 0;
                    }
                }
                _ => opt_error(&format!("invalid option -- '{ch}'")),
            }
            j += 1;
        }
        i += 1;
    }
    c
}

fn apply_short_d(c: &mut Cli, val: &str) {
    let b = val.as_bytes();
    if b.len() > 1 {
        fatal_error("the delimiter must be a single character");
    }
    c.delimiter = if b.is_empty() { 0 } else { b[0] as i32 };
}

fn apply_long(c: &mut Cli, val: i32, arg: Option<&str>, name: &str) {
    match val {
        HELP_OPT => {
            print!("{}", help_text());
            std::process::exit(0);
        }
        VERSION_OPT => {
            print!("{VERSION}");
            std::process::exit(0);
        }
        FROM_OPTION => {
            c.scale_from = argmatch_opt(arg.unwrap(), "--from", SCALE_FROM_ARGS, SCALE_FROM_TYPES);
        }
        FROM_UNIT_OPTION => {
            c.from_unit_size = unit_or_die(arg.unwrap());
        }
        TO_OPTION => {
            c.scale_to = argmatch_opt(arg.unwrap(), "--to", SCALE_TO_ARGS, SCALE_TO_TYPES);
        }
        TO_UNIT_OPTION => {
            c.to_unit_size = unit_or_die(arg.unwrap());
        }
        ROUND_OPTION => {
            c.round = argmatch_opt(arg.unwrap(), "--round", ROUND_ARGS, ROUND_TYPES);
        }
        SUFFIX_OPTION => c.suffix = Some(arg.unwrap().to_string()),
        GROUPING_OPTION => c.grouping = 1,
        PADDING_OPTION => {
            let v = arg.unwrap();
            match xstrtol_simple(v) {
                Some(n) if n != 0 => {
                    if n < 0 {
                        c.padding_left = true;
                        c.padding_width = -n;
                    } else {
                        c.padding_width = n;
                    }
                }
                _ => fatal_error(&format!("invalid padding value {}", quote(v))),
            }
        }
        FIELD_OPTION => {
            if c.fields.is_some() {
                fatal_error("multiple field specifications");
            }
            match set_fields(arg.unwrap()) {
                Ok(f) => c.fields = Some(f),
                Err(msg) => field_error(&msg),
            }
        }
        DEBUG_OPTION => c.debug = true,
        DEV_DEBUG_OPTION => {
            c.dev_debug = true;
            c.debug = true;
        }
        HEADER_OPTION => match arg {
            Some(v) => match xstrtoumax_simple(v) {
                Some(n) if n != 0 => c.header = n,
                _ => fatal_error(&format!("invalid header value {}", quote(v))),
            },
            None => c.header = 1,
        },
        FORMAT_OPTION => c.format_str = Some(arg.unwrap().to_string()),
        INVALID_OPTION => {
            c.inval_style = argmatch_opt(arg.unwrap(), "--invalid", INVAL_ARGS, INVAL_TYPES);
        }
        v if v == 'd' as i32 => apply_short_d(c, arg.unwrap()),
        v if v == 'z' as i32 => c.line_delim = 0,
        _ => unreachable!(),
    }
    let _ = name;
}

fn field_error(msg: &str) {
    if let Some(rest) = msg.strip_prefix("FIELD_TOO_LARGE:") {
        eprintln!("{}: field number {} is too large", prog(), quote(rest));
    } else if let Some(ch) = msg.strip_prefix("FIELD_BAD:") {
        eprintln!(
            "{}: invalid field value {}",
            prog(),
            quote(&ch.to_string()[..])
        );
    } else {
        eprintln!("{}: {}", prog(), msg);
    }
    usage(1);
}

/// xstrtol base-10 for --padding: digits only (no suffixes allowed ""),
/// leading whitespace skipped by strtol, ERANGE on overflow.
fn xstrtol_simple(s: &str) -> Option<i64> {
    let t = s.trim_start_matches(|c: char| c.is_whitespace());
    if t.is_empty() {
        return None;
    }
    // strtol accepts +/-, digits, stops at first non-digit; xstrtol with ""
    // suffixes requires full consumption.
    let (sign, rest) = match t.strip_prefix('-') {
        Some(r) => (-1i128, r),
        None => (1i128, t.strip_prefix('+').unwrap_or(t)),
    };
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i128 = rest.parse().ok()?;
    let v = sign * n;
    if v > i64::MAX as i128 || v < i64::MIN as i128 {
        return None;
    }
    Some(v as i64)
}

/// xstrtoumax base-10 for --header: digits only, no suffixes.
fn xstrtoumax_simple(s: &str) -> Option<u64> {
    let t = s.trim_start();
    let t = t.strip_prefix('+').unwrap_or(t);
    if t.is_empty() || t.starts_with('-') || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

fn unit_or_die(s: &str) -> u64 {
    match unit_to_umax(s) {
        Ok(n) => n,
        Err(()) => fatal_error(&format!("invalid unit size: {}", quote(s))),
    }
}

fn help_text() -> String {
    with_translation_note_string(format!(
        concat!(
            "Usage: {} [OPTION]... [NUMBER]...\n",
            "Reformat NUMBER(s), or the numbers from standard input if none are specified.\n",
            "\n",
            "Mandatory arguments to long options are mandatory for short options too.\n",
            "      --debug          print warnings about invalid input\n",
            "  -d, --delimiter=X    use X instead of whitespace for field delimiter\n",
            "      --field=FIELDS   replace the numbers in these input fields (default=1);\n",
            "                         see FIELDS below\n",
            "      --format=FORMAT  use printf style floating-point FORMAT;\n",
            "                         see FORMAT below for details\n",
            "      --from=UNIT      auto-scale input numbers to UNITs; default is 'none';\n",
            "                         see UNIT below\n",
            "      --from-unit=N    specify the input unit size (instead of the default 1)\n",
            "      --grouping       use locale-defined grouping of digits, e.g. 1,000,000\n",
            "                         (which means it has no effect in the C/POSIX locale)\n",
            "      --header[=N]     print (without converting) the first N header lines;\n",
            "                         N defaults to 1 if not specified\n",
            "      --invalid=MODE   failure mode for invalid numbers: MODE can be:\n",
            "                         abort (default), fail, warn, ignore\n",
            "      --padding=N      pad the output to N characters; positive N will\n",
            "                         right-align; negative N will left-align;\n",
            "                         padding is ignored if the output is wider than N;\n",
            "                         the default is to automatically pad if a whitespace\n",
            "                         is found\n",
            "      --round=METHOD   use METHOD for rounding when scaling; METHOD can be:\n",
            "                         up, down, from-zero (default), towards-zero, nearest\n",
            "      --suffix=SUFFIX  add SUFFIX to output numbers, and accept optional\n",
            "                         SUFFIX in input numbers\n",
            "      --to=UNIT        auto-scale output numbers to UNITs; see UNIT below\n",
            "      --to-unit=N      the output unit size (instead of the default 1)\n",
            "  -z, --zero-terminated    line delimiter is NUL, not newline\n",
            "      --help        display this help and exit\n",
            "      --version     output version information and exit\n",
            "\n",
            "UNIT options:\n",
            "  none       no auto-scaling is done; suffixes will trigger an error\n",
            "  auto       accept optional single/two letter suffix:\n",
            "               1K = 1000,\n",
            "               1Ki = 1024,\n",
            "               1M = 1000000,\n",
            "               1Mi = 1048576,\n",
            "  si         accept optional single letter suffix:\n",
            "               1K = 1000,\n",
            "               1M = 1000000,\n",
            "               ...\n",
            "  iec        accept optional single letter suffix:\n",
            "               1K = 1024,\n",
            "               1M = 1048576,\n",
            "               ...\n",
            "  iec-i      accept optional two-letter suffix:\n",
            "               1Ki = 1024,\n",
            "               1Mi = 1048576,\n",
            "               ...\n",
            "\n",
            "FIELDS supports cut(1) style field ranges:\n",
            "  N    N'th field, counted from 1\n",
            "  N-   from N'th field, to end of line\n",
            "  N-M  from N'th to M'th field (inclusive)\n",
            "  -M   from first to M'th field (inclusive)\n",
            "  -    all fields\n",
            "Multiple fields/ranges can be separated with commas\n",
            "\n",
            "FORMAT must be suitable for printing one floating-point argument '%f'.\n",
            "Optional quote (%'f) will enable --grouping (if supported by current locale).\n",
            "Optional width value (%10f) will pad output. Optional zero (%010f) width\n",
            "will zero pad the number. Optional negative values (%-10f) will left align.\n",
            "Optional precision (%.1f) will override the input determined precision.\n",
            "\n",
            "Exit status is 0 if all input numbers were successfully converted.\n",
            "By default, {} will stop at the first conversion error with exit status 2.\n",
            "With --invalid='fail' a warning is printed for each conversion error\n",
            "and the exit status is 2.  With --invalid='warn' each conversion error is\n",
            "diagnosed, but the exit status is 0.  With --invalid='ignore' conversion\n",
            "errors are not diagnosed and the exit status is 0.\n",
            "\n",
            "Examples:\n",
            "  $ {} --to=si 1000\n",
            "            -> \"1.0K\"\n",
            "  $ {} --to=iec 2048\n",
            "           -> \"2.0K\"\n",
            "  $ {} --to=iec-i 4096\n",
            "           -> \"4.0Ki\"\n",
            "  $ echo 1K | {} --from=si\n",
            "           -> \"1000\"\n",
            "  $ echo 1K | {} --from=iec\n",
            "           -> \"1024\"\n",
            "  $ df -B1 | {} --header --field 2-4 --to=si\n",
            "  $ ls -l  | {} --header --field 5 --to=iec\n",
            "  $ ls -lh | {} --header --field 5 --from=iec --padding=10\n",
            "  $ ls -lh | {} --header --field 5 --from=iec --format %10f\n",
            "\n",
            "GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n",
            "Full documentation <https://www.gnu.org/software/coreutils/numfmt>\n",
            "or available locally via: info '(coreutils) numfmt invocation'\n",
        ),
        prog(),
        prog(),
        prog(),
        prog(),
        prog(),
        prog(),
        prog(),
        prog(),
        prog(),
        prog(),
        prog()
    ))
}

/// emit_ancillary_info translation-bugs note placement.
fn with_translation_note_string(mut s: String) -> String {
    if !sigmaos_numfmt::lc_messages_is_en() {
        if let Some(i) = s.find("\nFull documentation") {
            let tail = s.split_off(i + 1);
            s.push_str("Report any translation bugs to <https://translationproject.org/team/>\n");
            s.push_str(&tail);
        }
    }
    s
}

const VERSION: &str = "numfmt (GNU coreutils) 9.4\n\
Copyright (C) 2023 Free Software Foundation, Inc.\n\
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
This is free software: you are free to change and redistribute it.\n\
There is NO WARRANTY, to the extent permitted by law.\n\
\n\
Written by Assaf Gordon.\n";

/// Direct fd-1 writer (bypasses Rust's line-buffered Stdout).
struct FdOut;

impl Write for FdOut {
    fn write(&mut self, mut buf: &[u8]) -> std::io::Result<usize> {
        let mut done = 0usize;
        while !buf.is_empty() {
            // SAFETY: fd 1 is always open in this CLI; buf is valid for len.
            let n = unsafe { libc::write(1, buf.as_ptr().cast(), buf.len()) };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            done += n as usize;
            buf = &buf[n as usize..];
        }
        Ok(done)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn main() -> ExitCode {
    unsafe {
        libc::setlocale(libc::LC_ALL, c"".as_ptr());
    }
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let cli = parse_args(&args);

    // post-parse checks (main() order)
    let mut format_spec: Option<FormatSpec> = None;
    if cli.format_str.is_some() && cli.grouping != 0 {
        fatal_error("--grouping cannot be combined with --format");
    }
    if cli.debug {
        // locale_ok always true after setlocale("") unless it failed;
        // approximate: skip check
        let noop = cli.scale_from == ScaleType::None
            && cli.scale_to == ScaleType::None
            && cli.grouping == 0
            && cli.padding_width == 0
            && cli.format_str.is_none();
        if noop {
            eprintln!("{}: no conversion option specified", prog());
        }
    }
    if let Some(f) = &cli.format_str {
        match parse_format_string(f) {
            Ok(spec) => format_spec = Some(spec),
            Err(msg) => fatal_error(&msg),
        }
    }
    if cli.grouping != 0 {
        if cli.scale_to != ScaleType::None {
            fatal_error("grouping cannot be combined with --to");
        }
        if cli.debug {
            // THOUSEP empty check
            let empty = unsafe {
                let p = libc::nl_langinfo(libc::THOUSEP);
                p.is_null() || *p == 0
            };
            if empty {
                eprintln!("{}: grouping has no effect in this locale", prog());
            }
        }
    }

    // merge format spec into process opts
    let mut o = ProcessOpts {
        scale_from: cli.scale_from,
        scale_to: cli.scale_to,
        round: cli.round,
        inval_style: cli.inval_style,
        suffix: cli.suffix.clone(),
        from_unit_size: cli.from_unit_size,
        to_unit_size: cli.to_unit_size,
        grouping: if format_spec.as_ref().map(|f| f.grouping).unwrap_or(false) {
            1
        } else {
            cli.grouping
        },
        padding_width: if let Some(f) = &format_spec {
            if f.padding_width != 0 {
                f.padding_width
            } else {
                cli.padding_width
            }
        } else {
            cli.padding_width
        },
        padding_left: cli.padding_left
            || format_spec
                .as_ref()
                .map(|f| f.padding_left)
                .unwrap_or(false),
        zero_padding_width: format_spec
            .as_ref()
            .map(|f| f.zero_padding_width)
            .unwrap_or(cli.zero_padding_width),
        user_precision: format_spec.as_ref().and_then(|f| f.user_precision),
        auto_padding: cli.padding_width == 0
            && format_spec.as_ref().map(|f| f.padding_width).unwrap_or(0) == 0
            && cli.delimiter == DELIMITER_DEFAULT,
        fields: cli.fields,
        delimiter: if cli.delimiter == DELIMITER_DEFAULT {
            DELIMITER_DEFAULT
        } else {
            cli.delimiter
        },
        dev_debug: cli.dev_debug,
        debug: cli.debug,
        format: format_spec.clone(),
    };
    let _ = &mut o.format;

    let conv_exit_code = if cli.inval_style != InvalType::Abort {
        0
    } else {
        EXIT_CONVERSION_WARNINGS
    };

    let mut valid_numbers = true;
    // GNU uses fully-buffered stdio on pipes; Rust's StdoutLock is
    // line-buffered and would buffer an entire giant padded line.
    // Write straight to fd 1 through a plain BufWriter instead.
    let mut out = std::io::BufWriter::with_capacity(1 << 16, FdOut);

    if !cli.operands.is_empty() {
        if cli.debug && cli.header != 0 {
            eprintln!("{}: --header ignored with command-line input", prog());
        }
        for op in &cli.operands {
            let line = op.to_string_lossy().as_bytes().to_vec();
            let v = process_line(
                &line,
                true,
                &mut o,
                conv_exit_code,
                cli.line_delim,
                &mut out,
            );
            valid_numbers &= v;
        }
    } else {
        // stdin: getdelim loop with header skip
        let mut input = Vec::new();
        std::io::stdin().read_to_end(&mut input).unwrap();
        let mut idx = 0usize;
        // header lines
        let mut header = cli.header;
        while header > 0 {
            match find_delim(&input, idx, cli.line_delim) {
                Some(end) => {
                    out.write_all(&input[idx..=end]).unwrap();
                    idx = end + 1;
                    header -= 1;
                }
                None => {
                    if idx < input.len() {
                        out.write_all(&input[idx..]).unwrap();
                    }
                    idx = input.len();
                    break;
                }
            }
        }
        while idx < input.len() {
            match find_delim(&input, idx, cli.line_delim) {
                Some(end) => {
                    let line = &input[idx..end]; // excludes delim
                    let v =
                        process_line(line, true, &mut o, conv_exit_code, cli.line_delim, &mut out);
                    valid_numbers &= v;
                    idx = end + 1;
                }
                None => {
                    let line = &input[idx..];
                    let v = process_line(
                        line,
                        false,
                        &mut o,
                        conv_exit_code,
                        cli.line_delim,
                        &mut out,
                    );
                    valid_numbers &= v;
                    idx = input.len();
                }
            }
        }
    }
    out.flush().unwrap();

    if cli.debug && !valid_numbers {
        eprintln!("{}: failed to convert some of the input numbers", prog());
    }
    let exit_status = if !valid_numbers
        && cli.inval_style != InvalType::Warn
        && cli.inval_style != InvalType::Ignore
    {
        EXIT_CONVERSION_WARNINGS
    } else {
        0
    };
    ExitCode::from(exit_status as u8)
}

fn find_delim(data: &[u8], from: usize, delim: u8) -> Option<usize> {
    data[from..]
        .iter()
        .position(|&b| b == delim)
        .map(|p| from + p)
}
