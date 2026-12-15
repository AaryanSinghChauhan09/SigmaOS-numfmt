use sigmaos_numfmt::{
    include_field, parse_format_string, process_line, set_fields, unit_to_umax, FormatSpec,
    InvalType, ProcessOpts, RoundType, ScaleType,
};
use std::io::Write;

fn opts() -> ProcessOpts {
    ProcessOpts {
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
        user_precision: None,
        auto_padding: false,
        fields: None,
        delimiter: i32::MAX,
        dev_debug: false,
        debug: false,
        format: None,
    }
}

fn run_line(o: &mut ProcessOpts, input: &str) -> (String, bool) {
    let mut out: Vec<u8> = Vec::new();
    let mut line = input.as_bytes().to_vec();
    let newline = line.last() == Some(&b'\n');
    if newline {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    }
    let valid = process_line(&line, newline, o, 0, b'\n', &mut out);
    let _ = out.flush();
    (String::from_utf8_lossy(&out).into_owned(), valid)
}

#[test]
fn arrange_scale_to_si() {
    let mut o = opts();
    o.scale_to = ScaleType::Si;
    let (out, valid) = run_line(&mut o, "1500\n");
    assert!(valid);
    assert_eq!(out, "1.5K\n");
}

#[test]
fn act_scale_to_iec() {
    let mut o = opts();
    o.scale_to = ScaleType::Iec;
    let (out, _) = run_line(&mut o, "2048\n");
    assert_eq!(out, "2.0K\n");
}

#[test]
fn assert_iec_i_appends_i() {
    let mut o = opts();
    o.scale_to = ScaleType::IecI;
    let (out, _) = run_line(&mut o, "2048\n");
    assert_eq!(out, "2.0Ki\n");
}

#[test]
fn none_mode_passthrough() {
    let mut o = opts();
    let (out, _) = run_line(&mut o, "42\n");
    assert_eq!(out, "42\n");
}

#[test]
fn from_iec_parses_suffix() {
    let mut o = opts();
    o.scale_from = ScaleType::Iec;
    let (out, _) = run_line(&mut o, "2K\n");
    assert_eq!(out, "2048\n");
}

#[test]
fn invalid_input_is_invalid_number() {
    let mut o = opts();
    o.inval_style = InvalType::Ignore;
    let (out, valid) = run_line(&mut o, "abc\n");
    assert!(!valid);
    assert_eq!(out, "abc\n");
}

#[test]
fn fields_select_columns() {
    let f = set_fields("2").expect("fields parse");
    let mut o = opts();
    o.fields = Some(f);
    o.scale_to = ScaleType::Si;
    let (out, _) = run_line(&mut o, "a 1500 c\n");
    assert_eq!(out, "a 1.5K c\n");
}

#[test]
fn include_field_range() {
    let f = set_fields("1-2").expect("fields parse");
    assert!(include_field(Some(&f), 1));
    assert!(include_field(Some(&f), 2));
    assert!(!include_field(Some(&f), 3));
}

#[test]
fn unit_to_umax_parses_suffixes() {
    assert_eq!(unit_to_umax("1K"), Ok(1000));
    assert_eq!(unit_to_umax("1Ki"), Ok(1024));
    assert_eq!(unit_to_umax("2M"), Ok(2_000_000));
    assert_eq!(unit_to_umax("512"), Ok(512));
}

#[test]
fn format_string_extracts_padding() {
    let spec = parse_format_string("%10.2f").expect("format parses");
    assert_eq!(spec.padding_width, 10);
    assert_eq!(spec.user_precision, Some(2));
}

#[test]
fn format_string_rejects_bad_directive() {
    assert!(parse_format_string("%10d").is_err());
    assert!(parse_format_string("%f %f").is_err());
    assert!(parse_format_string("no directive").is_err());
}

#[test]
fn format_prefix_suffix_wrap() {
    let mut o = opts();
    o.format = Some(FormatSpec {
        prefix: "[".to_string(),
        suffix: "]".to_string(),
        grouping: false,
        padding_width: 0,
        padding_left: false,
        zero_padding_width: 0,
        user_precision: None,
    });
    let (out, _) = run_line(&mut o, "42\n");
    assert_eq!(out, "[42]\n");
}
