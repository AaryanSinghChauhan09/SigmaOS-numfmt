# SigmaOS-numfmt

`SigmaOS-numfmt` is a byte-faithful Rust port of the `numfmt(1)` command
from GNU coreutils 9.4: it converts numbers between plain and
human-readable representations with full scale/precision/rounding
fidelity.

## What it does

`numfmt [OPTION]... [NUMBER]...` reads numbers from arguments or stdin
and prints them converted according to the requested scaling.

Supported surface:

- **Scaling** — `--from`/`--to` = `none|auto|si|iec|iec-i` with full
  `powerld`/`expld` semantics; `--from-unit`/`--to-unit` via gnulib
  `xstrtoumax` suffix rules (`1K`=1000, `1Ki`=1024).
- **Numeric core** — GNU performs all arithmetic in 80-bit `long
  double`; this port emulates it exactly with a software `Ld` type
  (64-bit significand, binary exponent, exact rational arithmetic via
  `num-bigint`), including `simple_round` ceiling/floor/from-zero/
  to-zero/nearest and the 18/33-digit precision-loss/overflow rules.
- **Parsing** — `simple_strtod_{int,float,human}` port: locale decimal
  point, suffix letters `KMGTPEZYRQ`, auto `Ki`-style base-1024
  detection, blank skipping, precision tracking.
- **Output** — `--format` printf-subset (`%[0]['][N][.N]f`),
  `--padding`/auto-padding (incl. multibyte-aware width), `--grouping`
  via locale `thousands_sep`/`grouping`, zero-padding, `--suffix`.
- **Input handling** — `--field` ranges, `-d` delimiter,
  `--header[=N]`, `-z` NUL-terminated lines, `--invalid=
  abort|fail|warn|ignore` exit-status matrix (0/1/2), `--debug` and
  `---debug` devmsg traces identical to GNU.
- **CLI** — getopt_long emulation (unique prefixes, permutation,
  `---`), argmatch synonyms/ambiguity diagnostics, GNU 9.4
  `--help`/`--version` text, argv[0]-verbatim diagnostics.

## Build & test

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## Fidelity

Differential contract: stdout/stderr bytes and exit codes are
byte-identical to GNU `numfmt` 9.4. Verified across ~2400 cases —
option matrix, suffix/precision/rounding zoo, field/delimiter/header/
`-z` handling, locales, `---debug` traces, and extreme `--format`
widths up to 2 GiB of padding.

## License

GPL-3.0-or-later — see [LICENSE](../LICENSE).
