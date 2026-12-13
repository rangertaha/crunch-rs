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

/// Standard output of `prog`, run in the temp directory: crunch writes files
/// in the current directory for some options.
fn run(prog: &std::ffi::OsStr, args: &[&str]) -> String {
    let out = Command::new(prog)
        .args(args)
        .current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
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
        // Debian's autopkgtest.
        &["4", "4"],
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

mod differential {
    use super::{orig_available, run};
    use assert_cmd::cargo::cargo_bin;
    use proptest::prelude::*;

    /// Run the original under `timeout`, since some inputs make it hang. It
    /// also pauses about 3 seconds per run, so keep the case count low.
    fn run_orig(args: &[String]) -> String {
        let mut full = vec!["5".to_string(), "crunch".to_string()];
        full.extend_from_slice(args);
        let refs: Vec<&str> = full.iter().map(String::as_str).collect();
        run("timeout".as_ref(), &refs)
    }

    fn case() -> impl Strategy<Value = Vec<String>> {
        let set = proptest::collection::btree_set(
            prop::sample::select(vec!['a', 'b', 'c', '1', 'x']),
            1..4,
        )
        .prop_map(|s| s.into_iter().collect::<String>());
        let brute = (set.clone(), 1usize..4, 0usize..2).prop_map(|(set, min, extra)| {
            vec![min.to_string(), (min + extra).min(3).to_string(), set]
        });
        let pattern = (
            set,
            proptest::collection::vec(prop::sample::select(vec!['@', '%', ',', 'q']), 1..4),
        )
            .prop_map(|(set, p)| {
                let p: String = p.into_iter().collect();
                let n = p.len().to_string();
                vec![n.clone(), n, set, "-t".into(), p]
            });
        (
            prop_oneof![brute, pattern],
            proptest::option::of(1usize..3),
            any::<prop::sample::Index>(),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(|(mut args, dupes, pick, resume, invert)| {
                if let Some(d) = dupes {
                    args.extend(["-d".into(), d.to_string()]);
                }
                if invert {
                    args.push("-i".into());
                }
                if resume {
                    // Resume from a line of the full output, chosen later.
                    args.push(format!("@start:{}", pick.index(1 << 16)));
                }
                args
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(16))]

        #[test]
        #[ignore]
        fn matches_original_on_generated_inputs(mut args in case()) {
            if !orig_available() {
                return Ok(());
            }
            let rs = cargo_bin("crunch-rs");
            if let Some(last) = args.last().cloned()
                && let Some(n) = last.strip_prefix("@start:")
            {
                args.pop();
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                let all = run(rs.as_os_str(), &refs);
                // The original only accepts a start string of the minimum
                // length; crunch-rs also allows longer ones.
                let min: usize = args[0].parse().unwrap();
                let lines: Vec<&str> = all.lines().filter(|l| l.chars().count() == min).collect();
                if lines.is_empty() {
                    return Ok(());
                }
                let start = lines[n.parse::<usize>().unwrap() % lines.len()].to_string();
                args.extend(["-s".into(), start]);
            }
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            prop_assert_eq!(run_orig(&args), run(rs.as_os_str(), &refs), "{:?}", args);
        }
    }
}
