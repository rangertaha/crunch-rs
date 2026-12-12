// Opt-in black-box comparison with the original crunch.
// Ignored by default; run with: cargo test --test compare -- --ignored
// Skipped when the original crunch is not installed. Never reads its source.

use assert_cmd::cargo::cargo_bin;
use std::process::Command;

fn orig_available() -> bool {
    Command::new("crunch")
        .arg("--help")
        .output()
        .map(|o| o.status.success() || !o.stdout.is_empty() || !o.stderr.is_empty())
        .unwrap_or(false)
}

fn run(prog: &std::ffi::OsStr, args: &[&str]) -> String {
    let out = Command::new(prog).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
#[ignore]
fn matches_original() {
    if !orig_available() {
        eprintln!("original crunch not installed, skipping");
        return;
    }
    let rs = cargo_bin("crunch-rs");
    let cases: &[&[&str]] = &[
        &["1", "3", "ab"],
        &["2", "2", "abc"],
        &["3", "3", "-t", "@@%"],
        &["5", "5", "-t", "pass%"],
        &["3", "3", "xyz", "-t", "@@%"],
    ];
    for args in cases {
        let a = run("crunch".as_ref(), args);
        let b = run(rs.as_os_str(), args);
        assert_eq!(a, b, "output differs for {args:?}");
    }
}
