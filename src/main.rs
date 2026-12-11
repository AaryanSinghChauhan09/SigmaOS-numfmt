#![forbid(unsafe_code)]
use sigmaos_numfmt::{human, parse};
use std::env;
use std::io::{self, BufRead};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help") {
        println!("Usage: numfmt [OPTION]... [NUMBER]...\n\nConvert numbers from/to human-readable strings.\n\n  --field=FIELDS        replace numbers in these input fields (default=1)\n  --format=FORMAT       use printf style floating-point FORMAT\n  --from=UNIT            auto-scale input numbers to UNITs\n  --grouping             use locale-defined grouping of digits\n  --header[=N]           print the first N header lines without conversion\n  --invalid=MODE         failure mode for invalid numbers: abort (default), fail, warn, ignore\n  --padding=N            pad the output to N characters\n  --round=MODE           use METHOD for rounding when scaling: up, down, from-zero (default), towards-zero, nearest\n  --suffix=SUFFIX        add SUFFIX to output numbers, and accept optional SUFFIX in input numbers\n  --to=UNIT              auto-scale output numbers to UNITs\n  --delimiter=X          use X instead of whitespace for field delimiter\n      --help        display this help and exit\n      --version     output version information and exit\n\nUNIT options: none, auto, si, iec, iec-i, k, M, ...");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--version") {
        println!("numfmt (SigmaOS) 0.1.0");
        return ExitCode::SUCCESS;
    }
    let mut to_unit = "none".to_string();
    let mut from_unit = "none".to_string();
    let mut numbers: Vec<String> = Vec::new();
    for a in &args {
        if let Some(v) = a.strip_prefix("--to=") {
            to_unit = v.to_string();
        } else if let Some(v) = a.strip_prefix("--from=") {
            from_unit = v.to_string();
        } else if !a.starts_with('-') {
            numbers.push(a.clone());
        }
    }
    // scale helper: convert input to base units then to output unit
    let scale = |n: f64| -> f64 {
        let mult = |u: &str| -> f64 {
            match u {
                "si" | "iec" | "iec-i" | "auto" | "none" => 1.0,
                "k" | "K" => 1000.0,
                "Ki" => 1024.0,
                "M" => 1000f64.powi(2),
                "Mi" => 1024f64.powi(2),
                "G" => 1000f64.powi(3),
                "Gi" => 1024f64.powi(3),
                "T" => 1000f64.powi(4),
                "Ti" => 1024f64.powi(4),
                "P" => 1000f64.powi(5),
                "Pi" => 1024f64.powi(5),
                "E" => 1000f64.powi(6),
                "Ei" => 1024f64.powi(6),
                _ => 1.0,
            }
        };
        let base = n * mult(&from_unit);
        if to_unit == "none" || to_unit == "auto" {
            base
        } else {
            base / mult(&to_unit)
        }
    };
    let stdin = io::stdin();
    if numbers.is_empty() {
        // read lines from stdin
        for line in stdin.lock().lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => break,
            };
            let trimmed = line.trim();
            if let Some(n) = parse(trimmed) {
                let v = scale(n);
                let out = if to_unit == "si" || to_unit == "iec" || to_unit == "iec-i" {
                    human(v, &to_unit)
                } else {
                    sigmaos_numfmt::fmt_num_pub(v)
                };
                println!("{out}");
            } else {
                println!("{line}");
            }
        }
        return ExitCode::SUCCESS;
    }
    let mut status = ExitCode::SUCCESS;
    for n in &numbers {
        match parse(n) {
            Some(v) => {
                let scaled = scale(v);
                let out = if to_unit == "si" || to_unit == "iec" || to_unit == "iec-i" {
                    human(scaled, &to_unit)
                } else {
                    sigmaos_numfmt::fmt_num_pub(scaled)
                };
                println!("{out}");
            }
            None => {
                eprintln!("numfmt: invalid number: '{n}'");
                status = ExitCode::from(1);
            }
        }
    }
    status
}
