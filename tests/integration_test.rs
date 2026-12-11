use sigmaos_numfmt::{human, parse};

#[test]
fn si_scales_by_thousands() {
    assert_eq!(human(1500.0, "si"), "1.5K");
    assert_eq!(human(999.0, "si"), "999");
    assert_eq!(human(1_500_000.0, "si"), "1.5M");
}

#[test]
fn iec_scales_by_1024() {
    assert_eq!(human(2048.0, "iec"), "2.0K");
    assert_eq!(human(1536.0, "iec"), "1.5K");
    assert_eq!(human(10.0 * 1024.0, "iec"), "10K");
}

#[test]
fn iec_i_appends_i_suffix() {
    assert_eq!(human(2048.0, "iec-i"), "2.0Ki");
    assert_eq!(human(2.0 * 1024.0 * 1024.0, "iec-i"), "2.0Mi");
}

#[test]
fn rounds_up_at_display_precision() {
    assert_eq!(human(1023.0, "iec"), "1023");
    assert_eq!(human(1024.0, "iec"), "1.0K");
    assert_eq!(human(1048575.0, "iec"), "1.0M");
}

#[test]
fn none_mode_passthrough() {
    assert_eq!(human(42.0, "none"), "42");
    assert_eq!(human(4.5, "none"), "4.5");
}

#[test]
fn parse_recognizes_suffixes() {
    assert_eq!(parse("1.5K"), Some(1500.0));
    assert_eq!(parse("2Ki"), Some(2048.0));
    assert_eq!(parse("42"), Some(42.0));
    assert_eq!(parse(""), None);
}
