// End-to-end tests: run the built binary on real inputs and check exact output.

use assert_cmd::Command;
use std::fs;
use std::path::PathBuf;

fn bin() -> Command {
    Command::cargo_bin("crunch-rs").unwrap()
}

fn tmp(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("crunch-rs-e2e-{}-{}", std::process::id(), name));
    p
}

#[test]
fn brute_range_stdout() {
    let out = bin().args(["1", "2", "ab"]).output().unwrap();
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "a\nb\naa\nab\nba\nbb\n"
    );
}

#[test]
fn pattern_stdout() {
    let out = bin().args(["0", "0", "-t", "pw%"]).output().unwrap();
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "pw0\npw1\npw2\npw3\npw4\npw5\npw6\npw7\npw8\npw9\n"
    );
}

#[test]
fn permute_stdout() {
    let out = bin().args(["-p", "cat", "dog"]).output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "catdog\ndogcat\n");
}

#[test]
fn start_string() {
    let out = bin().args(["2", "2", "ab", "-s", "ba"]).output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "ba\nbb\n");
}

#[test]
fn dupes_limit() {
    let out = bin().args(["2", "2", "ab", "-d", "1"]).output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "ab\nba\n");
}

#[test]
fn count_only() {
    let out = bin().args(["1", "2", "ab", "--count"]).output().unwrap();
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "lines: 6\nbytes: 16 (16 B)\n"
    );
}

#[test]
fn output_file() {
    let path = tmp("out.txt");
    bin()
        .args(["1", "1", "ab", "-o"])
        .arg(&path)
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&path).unwrap(), "a\nb\n");
    fs::remove_file(&path).ok();
}

#[test]
fn split_by_lines() {
    let base = tmp("split");
    bin()
        .args(["1", "2", "ab", "-c", "2", "-o"])
        .arg(&base)
        .assert()
        .success();
    // 6 lines, 2 per file -> 3 files
    let f1 = format!("{}.001", base.display());
    let f2 = format!("{}.002", base.display());
    let f3 = format!("{}.003", base.display());
    assert_eq!(fs::read_to_string(&f1).unwrap(), "a\nb\n");
    assert_eq!(fs::read_to_string(&f2).unwrap(), "aa\nab\n");
    assert_eq!(fs::read_to_string(&f3).unwrap(), "ba\nbb\n");
    fs::remove_file(&f1).ok();
    fs::remove_file(&f2).ok();
    fs::remove_file(&f3).ok();
}

#[test]
fn split_requires_output() {
    bin().args(["1", "2", "ab", "-c", "2"]).assert().failure();
}

#[test]
fn broken_pipe_exits_quietly() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command as StdCommand, Stdio};
    let mut child = StdCommand::new(assert_cmd::cargo::cargo_bin("crunch-rs"))
        .args(["1", "6", "abcdef"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut first)
        .unwrap();
    assert_eq!(first, "a\n");
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "status: {:?}", out.status);
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[cfg(target_os = "linux")]
#[test]
fn write_error_fails() {
    bin()
        .args(["1", "1", "ab", "-o", "/dev/full"])
        .assert()
        .failure();
    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let status = std::process::Command::new(assert_cmd::cargo::cargo_bin("crunch-rs"))
        .args(["1", "1", "ab"])
        .stdout(full)
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(!status.success());
    for args in [
        &["--man"][..],
        &["--completions", "bash"][..],
        &["1", "1", "ab", "--count"][..],
    ] {
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let status = std::process::Command::new(assert_cmd::cargo::cargo_bin("crunch-rs"))
            .args(args)
            .stdout(full)
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(1), "{args:?}");
    }
}

#[test]
fn duplicate_charset_chars() {
    let out = bin().args(["2", "2", "aba"]).output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "aa\nab\nba\nbb\n");
    let out = bin().args(["2", "2", "aba", "--count"]).output().unwrap();
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .starts_with("lines: 4\n")
    );
}

#[test]
fn permute_single_word_chars() {
    let out = bin().args(["-p", "abc"]).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    lines.sort();
    assert_eq!(lines, ["abc", "acb", "bac", "bca", "cab", "cba"]);
    let out = bin().args(["-p", "abc", "--count"]).output().unwrap();
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .starts_with("lines: 6\n")
    );
}

#[test]
fn pattern_start_string() {
    let out = bin().args(["-t", "x%", "-s", "x7"]).output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "x7\nx8\nx9\n");
    bin().args(["-t", "x%", "-s", "y7"]).assert().failure();
    bin().args(["-t", "x%", "-s", "x"]).assert().failure();
}

#[test]
fn permute_rejects_start_string() {
    bin().args(["-p", "a", "b", "-s", "ba"]).assert().failure();
}

#[test]
fn count_overflow_is_marked() {
    let out = bin()
        .args(["1", "40", "abcdefghijklmnopqrstuvwxyz0123456789", "--count"])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("lines: more than "), "{text}");
    assert!(text.contains("bytes: more than "), "{text}");
}

#[test]
fn empty_pattern_rejected() {
    bin().args(["-t", ""]).assert().failure();
    bin().args(["-t", "", "--count"]).assert().failure();
}

#[test]
fn empty_permute_rejected() {
    bin().args(["-p", ""]).assert().failure();
    bin().args(["-p", "", "--count"]).assert().failure();
}

#[test]
fn zero_limits_rejected() {
    let base = tmp("zero");
    for flag in ["-c", "-b"] {
        bin()
            .args(["1", "1", "ab", flag, "0", "-o"])
            .arg(&base)
            .assert()
            .failure();
    }
    assert!(!PathBuf::from(format!("{}.001", base.display())).exists());
    bin().args(["2", "2", "ab", "-d", "0"]).assert().failure();
}

#[test]
fn output_error_names_the_file() {
    for extra in [&[][..], &["-c", "1"][..]] {
        let out = bin()
            .args(["1", "1", "ab", "-o", "/nonexistent-dir/out"])
            .args(extra)
            .output()
            .unwrap();
        assert!(!out.status.success());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains("/nonexistent-dir/out"), "{err}");
    }
}

fn stdout_of(args: &[&str]) -> String {
    let out = bin().args(args).output().unwrap();
    assert!(out.status.success(), "{args:?} failed");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn man_page_flag() {
    let man = stdout_of(&["--man"]);
    assert!(man.contains(".TH crunch-rs 1"), "{man}");
    assert!(man.contains("count"));
    assert!(!man.contains("completions") && !man.contains("\\-\\-man"));
}

#[test]
fn completions_flag() {
    for shell in ["bash", "zsh", "fish"] {
        let text = stdout_of(&["--completions", shell]);
        assert!(text.contains("crunch-rs"), "{shell}");
        assert!(text.contains("count"), "{shell}");
        assert!(
            !text.contains("completions") && !text.contains("-man"),
            "{shell}: {text}"
        );
    }
}

#[test]
fn packaging_flags_hidden_from_help() {
    let help = stdout_of(&["--help"]);
    assert!(!help.contains("--man") && !help.contains("--completions"));
}

#[test]
fn packaging_flags_are_exclusive() {
    bin().args(["1", "1", "ab", "--man"]).assert().failure();
    bin()
        .args(["--completions", "bash", "--count"])
        .assert()
        .failure();
}

#[test]
fn invalid_input_keeps_existing_output() {
    let path = tmp("keep.txt");
    for args in [
        &["1", "1", "ab", "-s", "zz"][..],
        &["1", "1", ""][..],
        &["-t", "x%", "-s", "y1"][..],
    ] {
        fs::write(&path, "keep\n").unwrap();
        bin().args(args).arg("-o").arg(&path).assert().failure();
        assert_eq!(fs::read_to_string(&path).unwrap(), "keep\n", "{args:?}");
    }
    fs::remove_file(&path).ok();
}

#[test]
fn count_rejects_invalid_input() {
    bin().args(["1", "2", "", "--count"]).assert().failure();
    bin()
        .args(["1", "1", "ab", "-s", "zz", "--count"])
        .assert()
        .failure();
    bin()
        .args(["-t", "x%", "-s", "y1", "--count"])
        .assert()
        .failure();
}

#[test]
fn pattern_uses_given_charset_for_lowercase() {
    let out = stdout_of(&["2", "2", "xy", "-t", "@%"]);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 20);
    assert_eq!(lines[0], "x0");
    assert_eq!(lines[19], "y9");
    assert!(stdout_of(&["2", "2", "xy", "-t", "@%", "--count"]).starts_with("lines: 20\n"));
    // Duplicate characters in the charset do not repeat lines.
    assert_eq!(stdout_of(&["1", "1", "xx", "-t", "@"]), "x\n");
}

#[test]
fn pattern_length_must_match_min_max() {
    bin().args(["2", "4", "-t", "@%"]).assert().failure();
    bin().args(["3", "3", "-t", "@%"]).assert().failure();
    bin()
        .args(["3", "3", "-t", "@%", "--count"])
        .assert()
        .failure();
    // 0 0 and matching lengths are accepted, as is leaving them out.
    assert_eq!(stdout_of(&["0", "0", "-t", "a%"]).lines().count(), 10);
    assert_eq!(stdout_of(&["2", "2", "-t", "a%"]).lines().count(), 10);
    assert_eq!(stdout_of(&["-t", "é%"]).lines().count(), 10);
    assert_eq!(stdout_of(&["2", "2", "-t", "é%"]).lines().count(), 10);
}

#[test]
fn pattern_with_empty_charset_fails_cleanly() {
    let out = bin().args(["1", "1", "", "-t", "@"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("charset is empty"));
    // The charset only replaces @, so other placeholders still work.
    assert_eq!(stdout_of(&["1", "1", "", "-t", "%"]).lines().count(), 10);
}

/// `--count` must agree with the lines and bytes actually written.
fn assert_count_matches(args: &[&str]) {
    let out = stdout_of(args);
    let mut with_count = args.to_vec();
    with_count.push("--count");
    let count = stdout_of(&with_count);
    let expected = format!("lines: {}\nbytes: {} ", out.lines().count(), out.len());
    assert!(
        count.starts_with(&expected),
        "{args:?}: {count} vs {expected}"
    );
}

#[test]
fn count_matches_output_with_start_and_dupes() {
    for args in [
        &["1", "2", "ab", "-s", "b"][..],
        &["2", "2", "ab", "-d", "1"][..],
        &["1", "3", "ab", "-s", "b", "-d", "1"][..],
        &["1", "4", "aé€", "-s", "€a", "-d", "2"][..],
        &["2", "3", "abc", "-s", "cc", "-d", "1"][..],
        &["-t", "x%", "-s", "x7"][..],
        &["-t", "@@", "-d", "1"][..],
        &["-t", "a@a", "-d", "1"][..],
        &["-t", "a@@é", "-d", "2", "-s", "ayzé"][..],
        &["3", "3", "aé", "-t", "@a@", "-d", "1", "-s", "éaa"][..],
    ] {
        assert_count_matches(args);
    }
}

#[test]
fn count_size_uses_the_same_units_as_b() {
    // 10*2 + 100*3 + 1000*4 bytes; -b reads kb as 1000 bytes.
    let text = stdout_of(&["1", "3", "abcdefghij", "--count"]);
    assert_eq!(text, "lines: 1110\nbytes: 4320 (4.32 KB)\n");
    let text = stdout_of(&["1", "6", "abcdefghij", "--count"]);
    assert!(text.ends_with("(7.65 MB)\n"), "{text}");
}

#[test]
fn permute_rejects_options_it_cannot_apply() {
    for extra in [&["-d", "1"][..], &["-t", "@"][..]] {
        let out = bin().args(["-p", "a", "b"]).args(extra).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{extra:?}");
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn split_names_sort_in_output_order() {
    let dir = tmp("many");
    fs::create_dir_all(&dir).unwrap();
    let base = dir.join("part");
    let all = stdout_of(&["1", "4", "abcdefghij"]);
    for split in [
        &["-c", "10"][..],
        &["-b", "50"][..],
        &["-c", "10", "-b", "50"][..],
    ] {
        bin()
            .args(["1", "4", "abcdefghij", "-o"])
            .arg(&base)
            .args(split)
            .assert()
            .success();
        let mut names: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert!(names.len() > 999, "{split:?}: {}", names.len());
        names.sort();
        let joined: String = names
            .iter()
            .map(|p| fs::read_to_string(p).unwrap())
            .collect();
        assert_eq!(joined, all, "{split:?}");
        for p in names {
            fs::remove_file(p).unwrap();
        }
    }
    fs::remove_dir(&dir).ok();
    // Small runs keep three digits.
    let base = tmp("few");
    bin()
        .args(["1", "1", "ab", "-c", "1", "-o"])
        .arg(&base)
        .assert()
        .success();
    for n in ["001", "002"] {
        let p = format!("{}.{n}", base.display());
        assert!(fs::remove_file(&p).is_ok(), "{p}");
    }
}

/// Exit code and stderr of a run that is expected to fail.
fn failure_of(args: &[&str]) -> (Option<i32>, String) {
    let out = bin().args(args).output().unwrap();
    assert!(out.stdout.is_empty(), "{args:?} wrote to stdout");
    (out.status.code(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn bad_ranges_exit_with_1() {
    for args in [&["3", "1", "ab"][..], &["0", "0", "ab"][..]] {
        let (code, err) = failure_of(args);
        assert_eq!(code, Some(1), "{args:?}");
        assert!(err.contains("min must be <= max"), "{err}");
    }
    for args in [&[][..], &["2"][..]] {
        let (code, err) = failure_of(args);
        assert_eq!(code, Some(1), "{args:?}");
        assert!(err.contains("needs both min and max"), "{err}");
    }
}

#[test]
fn usage_errors_exit_with_2() {
    for args in [
        &["x", "2", "ab"][..],
        &["1", "2", "ab", "--bogus"][..],
        &["1", "2", "ab", "-c", "many", "-o", "x"][..],
        &["--completions", "tcsh"][..],
    ] {
        let (code, err) = failure_of(args);
        assert_eq!(code, Some(2), "{args:?}");
        assert!(err.contains("error:"), "{err}");
    }
}

#[test]
fn bad_size_and_option_errors() {
    let (code, err) = failure_of(&["1", "1", "ab", "-b", "5tb", "-o", "x"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("invalid size: 5tb"), "{err}");
    let (code, err) = failure_of(&["1", "1", "ab", "-c", "0", "-o", "x"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("-c and -b need a value above 0"), "{err}");
    let (_, err) = failure_of(&["-p", "a", "-s", "a"]);
    assert!(err.contains("-s does not apply to -p"), "{err}");
    let (_, err) = failure_of(&["3", "3", "-t", "@%"]);
    assert!(err.contains("pattern length 2"), "{err}");
}

#[test]
fn version_flag() {
    let text = stdout_of(&["--version"]);
    assert_eq!(text, format!("crunch-rs {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn split_by_size_keeps_lines_whole() {
    let base = tmp("bysize");
    bin()
        .args(["-t", "a%", "-b", "9", "-o"])
        .arg(&base)
        .assert()
        .success();
    let parts: Vec<String> = ["001", "002", "003", "004"]
        .iter()
        .map(|n| fs::read_to_string(format!("{}.{n}", base.display())).unwrap())
        .collect();
    assert_eq!(
        parts,
        ["a0\na1\na2\n", "a3\na4\na5\n", "a6\na7\na8\n", "a9\n"]
    );
    assert!(!PathBuf::from(format!("{}.005", base.display())).exists());
    for n in ["001", "002", "003", "004"] {
        fs::remove_file(format!("{}.{n}", base.display())).ok();
    }
}

#[test]
fn closed_stdout_is_not_an_error_for_count_and_man() {
    use std::process::{Command as StdCommand, Stdio};
    for args in [&["--man"][..], &["1", "2", "ab", "--count"][..]] {
        let mut child = StdCommand::new(assert_cmd::cargo::cargo_bin("crunch-rs"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Close the reading end before (or while) the program writes.
        drop(child.stdout.take());
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{args:?}: {:?}", out.status);
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{args:?}");
    }
}

#[test]
fn count_for_huge_lengths_is_quick() {
    for args in [
        &["99999999999", "99999999999", "--count"][..],
        &["99999999999", "99999999999", "abc", "-d", "2", "--count"][..],
    ] {
        let out = bin()
            .args(args)
            .timeout(std::time::Duration::from_secs(10))
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {:?}", out.status);
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with("lines: more than "), "{args:?}: {text}");
    }
}

#[test]
fn single_character_charset_with_huge_max() {
    let max = usize::MAX.to_string();
    let quick = std::time::Duration::from_secs(10);
    let out = bin()
        .args(["1", &max, "a", "-d", "3"])
        .timeout(quick)
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.status);
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "a\naa\naaa\n");
    let out = bin()
        .args(["2", &max, "é", "--count"])
        .timeout(quick)
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    // Lengths 2..=usize::MAX of a 2-byte character, each with a newline:
    // (2^64 - 2) lines and 2^128 - 4 bytes, just below the u128 limit.
    assert!(
        text.starts_with(&format!(
            "lines: {}\nbytes: {} ",
            usize::MAX - 1,
            u128::MAX - 3
        )),
        "{text}"
    );
    let out = bin()
        .args(["1", &max, "a", "-d", "2", "-s", "aa", "--count"])
        .timeout(quick)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "lines: 1\nbytes: 3 (3 B)\n"
    );
}

#[test]
fn impossible_line_length_is_an_error_not_a_panic() {
    let max = usize::MAX.to_string();
    let out = bin().args([&max, &max, "ab"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{:?}", out.status);
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("too long"), "{err}");
    let path = tmp("toolong.txt");
    fs::write(&path, "keep\n").unwrap();
    bin()
        .args([&max, &max, "ab", "-o"])
        .arg(&path)
        .assert()
        .code(1);
    assert_eq!(fs::read_to_string(&path).unwrap(), "keep\n");
    fs::remove_file(&path).ok();
}

/// Start a run, let it get going, then send `signal`. With `ab -d 1` it
/// writes a few lines quickly and then spends a long time on lines it skips.
#[cfg(unix)]
fn interrupt(args: &[&str], signal: &str) -> std::process::ExitStatus {
    use std::process::{Command as StdCommand, Stdio};
    let mut child = StdCommand::new(assert_cmd::cargo::cargo_bin("crunch-rs"))
        .args(args)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let killed = StdCommand::new("kill")
        .args([signal, &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    child.wait().unwrap()
}

#[cfg(unix)]
#[test]
fn signals_flush_whole_lines_and_exit_by_signal() {
    use std::os::unix::process::ExitStatusExt;
    let out = tmp("sig.txt");
    let path = out.to_str().unwrap();
    for (signal, number) in [("-INT", 2), ("-TERM", 15)] {
        let status = interrupt(&["1", "60", "ab", "-d", "1", "-o", path], signal);
        assert_eq!(status.signal(), Some(number), "{signal}");
        let text = fs::read_to_string(&out).unwrap();
        assert!(
            text.starts_with("a\nb\nab\nba\naba\nbab\n"),
            "{signal}: {text:?}"
        );
        assert!(text.ends_with('\n'), "{signal}");
    }
    fs::remove_file(&out).unwrap();

    // Split files: every file written so far is complete.
    let base = tmp("sigsplit");
    let base_s = base.to_str().unwrap();
    let status = interrupt(
        &["1", "60", "ab", "-d", "1", "-c", "4", "-o", base_s],
        "-TERM",
    );
    assert_eq!(status.signal(), Some(15));
    let mut joined = String::new();
    for n in 1.. {
        let Ok(part) = fs::read_to_string(format!("{base_s}.{n:03}")) else {
            break;
        };
        assert!(part.ends_with('\n') && part.lines().count() <= 4);
        joined.push_str(&part);
        fs::remove_file(format!("{base_s}.{n:03}")).unwrap();
    }
    assert!(joined.starts_with("a\nb\nab\nba\naba\nbab\n"), "{joined:?}");
}

#[cfg(unix)]
#[test]
fn output_paths_need_not_be_utf8() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let mut name = tmp("raw-").into_os_string().into_vec();
    name.extend_from_slice(b"\xff");
    let path = PathBuf::from(OsString::from_vec(name));
    bin()
        .args(["1", "1", "ab", "-o"])
        .arg(&path)
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&path).unwrap(), "a\nb\n");
    fs::remove_file(&path).unwrap();

    bin()
        .args(["1", "1", "ab", "-c", "1", "-o"])
        .arg(&path)
        .assert()
        .success();
    for (n, want) in [("001", "a\n"), ("002", "b\n")] {
        let mut part = path.clone().into_os_string();
        part.push(format!(".{n}"));
        assert_eq!(fs::read_to_string(&part).unwrap(), want);
        fs::remove_file(&part).unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn disk_full_errors_name_the_file() {
    let raw = || std::process::Command::new(assert_cmd::cargo::cargo_bin("crunch-rs"));
    let err_of = |cmd: &mut std::process::Command| {
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        String::from_utf8(out.stderr).unwrap()
    };
    let err = err_of(raw().args(["1", "1", "ab", "-o", "/dev/full"]));
    assert!(err.contains("cannot write to /dev/full"), "{err}");

    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let err = err_of(raw().args(["1", "1", "ab"]).stdout(full));
    assert!(err.contains("cannot write to stdout"), "{err}");

    // The disk fills up while the second split file is being written.
    let base = tmp("full-split");
    let second = format!("{}.002", base.display());
    std::os::unix::fs::symlink("/dev/full", &second).unwrap();
    let err = err_of(raw().args(["1", "3", "ab", "-c", "4", "-o"]).arg(&base));
    fs::remove_file(&second).unwrap();
    let first = format!("{}.001", base.display());
    assert_eq!(fs::read_to_string(&first).unwrap(), "a\nb\naa\nab\n");
    fs::remove_file(&first).unwrap();
    assert!(err.contains(&format!("cannot write to {second}")), "{err}");
}

#[cfg(unix)]
#[test]
fn signal_ends_a_run_blocked_on_a_stalled_reader() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command as StdCommand, Stdio};
    use std::time::{Duration, Instant};
    // Nobody reads the pipe: once it is full, every write blocks.
    let mut child = StdCommand::new(assert_cmd::cargo::cargo_bin("crunch-rs"))
        .args(["1", "8", "abcdefgh"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let pid = child.id().to_string();
    assert!(
        StdCommand::new("kill")
            .args(["-TERM", &pid])
            .status()
            .unwrap()
            .success()
    );
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if start.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            panic!("still running 10 s after SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.signal(), Some(15));
}

#[cfg(unix)]
#[test]
fn a_signal_ignored_on_entry_stays_ignored() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command as StdCommand, Stdio};
    use std::time::Duration;
    let out = tmp("ignored-int.txt");
    // As for `cmd &` in a script: SIGINT is ignored before the program starts.
    let mut child = StdCommand::new("sh")
        .arg("-c")
        .arg("trap '' INT; exec \"$0\" 1 60 ab -d 1 -o \"$1\"")
        .arg(assert_cmd::cargo::cargo_bin("crunch-rs"))
        .arg(&out)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let pid = child.id().to_string();
    let send = |sig: &str| StdCommand::new("kill").args([sig, &pid]).status().unwrap();
    assert!(send("-INT").success());
    std::thread::sleep(Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none(), "SIGINT ended the run");
    assert!(send("-TERM").success());
    assert_eq!(child.wait().unwrap().signal(), Some(15));
    let text = fs::read_to_string(&out).unwrap();
    assert!(text.starts_with("a\nb\nab\nba\n") && text.ends_with('\n'));
    fs::remove_file(&out).unwrap();
}
