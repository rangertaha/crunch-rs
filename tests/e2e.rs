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

    // -o START: every part is complete, and the one being written stays
    // as START for -r.
    let dir = tmp("sigparts");
    fs::create_dir(&dir).unwrap();
    let work = dir.join("START");
    let status = interrupt(
        &[
            "1",
            "60",
            "ab",
            "-d",
            "1",
            "-c",
            "4",
            "-o",
            work.to_str().unwrap(),
        ],
        "-TERM",
    );
    assert_eq!(status.signal(), Some(15));
    assert_eq!(
        fs::read_to_string(dir.join("a-ba.txt")).unwrap(),
        "a\nb\nab\nba\n"
    );
    for entry in fs::read_dir(&dir).unwrap() {
        let part = fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(
            part.ends_with('\n') && part.lines().count() <= 4,
            "{part:?}"
        );
    }
    assert!(work.exists());
    fs::remove_dir_all(&dir).unwrap();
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
    assert_eq!(fs::read_to_string(&path).unwrap(), "a\n");
    fs::remove_file(&path).unwrap();

    // -o START in a directory whose name is not UTF-8.
    fs::create_dir(&path).unwrap();
    bin()
        .args(["1", "1", "ab", "-c", "1", "-o"])
        .arg(path.join("START"))
        .assert()
        .success();
    assert_eq!(fs::read_to_string(path.join("a-a.txt")).unwrap(), "a\n");
    assert_eq!(fs::read_to_string(path.join("b-b.txt")).unwrap(), "b\n");
    fs::remove_dir_all(&path).unwrap();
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

    // The disk is full for the -o START working file.
    let dir = tmp("full-parts");
    fs::create_dir(&dir).unwrap();
    let work = dir.join("START");
    std::os::unix::fs::symlink("/dev/full", &work).unwrap();
    let err = err_of(raw().args(["1", "3", "ab", "-c", "4", "-o"]).arg(&work));
    assert!(
        err.contains(&format!("cannot write to {}", work.display())),
        "{err}"
    );
    fs::remove_dir_all(&dir).unwrap();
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

#[test]
fn symbols_match_crunch() {
    // The set and order crunch 3.6 prints for `crunch 1 1 -t ^`.
    let out = stdout_of(&["1", "1", "-t", "^"]);
    let want: String = "!@#$%^&*()-_+=~`[]{}|\\:;\"'<>,.?/ "
        .chars()
        .map(|c| format!("{c}\n"))
        .collect();
    assert_eq!(out, want);
}

#[test]
fn permutations_come_in_crunch_order() {
    assert_eq!(
        stdout_of(&["4", "5", "-p", "dog", "cat", "bird"]),
        "birdcatdog\nbirddogcat\ncatbirddog\ncatdogbird\ndogbirdcat\ndogcatbird\n"
    );
    assert_eq!(
        stdout_of(&["1", "1", "-p", "cBa"]),
        "Bac\nBca\naBc\nacB\ncBa\ncaB\n"
    );
}

#[test]
fn zero_min_length_includes_the_empty_line() {
    assert_eq!(stdout_of(&["0", "1", "ab"]), "\na\nb\n");
    assert_eq!(
        stdout_of(&["0", "1", "ab", "--count"]),
        "lines: 3\nbytes: 5 (5 B)\n"
    );
}

/// Lines joined with newlines, each one ended.
fn lines(items: &[&str]) -> String {
    items.iter().map(|l| format!("{l}\n")).collect()
}

#[test]
fn charsets_for_each_placeholder() {
    // crunch's example 11: lowercase, + for the default uppercase, digits,
    // symbols.
    let out = stdout_of(&["3", "3", "abc", "+", "123", "!@#", "-t", "@%^"]);
    assert_eq!(out.lines().count(), 27);
    assert!(out.starts_with("a1!\na1@\na1#\na2!\n"));
    assert!(out.ends_with("c3!\nc3@\nc3#\n"));
    // + keeps the default lowercase, the second set is for `,`.
    let out = stdout_of(&["2", "2", "+", "XY", "-t", ",@"]);
    assert_eq!(out.lines().count(), 52);
    assert!(out.starts_with("Xa\nXb\n") && out.ends_with("Yy\nYz\n"));
    // Charset mode uses only the first.
    assert_eq!(
        stdout_of(&["2", "2", "ab", "cd"]),
        lines(&["aa", "ab", "ba", "bb"])
    );
    let (code, err) = failure_of(&["1", "1", "a", "b", "c", "d", "e"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("at most 4 charsets"), "{err}");
}

#[test]
fn dupe_limits_per_placeholder() {
    // Expected output from crunch 3.6 for the same arguments.
    assert_eq!(
        stdout_of(&["3", "3", "ab", "-d", "2@"]),
        lines(&["aab", "aba", "abb", "baa", "bab", "bba"])
    );
    assert_eq!(
        stdout_of(&["3", "3", "abc", "+", "01", "-t", "@%%", "-d", "1%"]),
        lines(&["a01", "a10", "b01", "b10", "c01", "c10"])
    );
    // The last limit given for a placeholder wins.
    assert_eq!(
        stdout_of(&["4", "4", "ab", "-d", "2@", "-d", "1"]),
        lines(&["abab", "baba"])
    );
    // A plain number limits only @ positions with -t.
    assert_eq!(
        stdout_of(&["4", "4", "ab", "+", "01", "-t", "@@%%", "-d", "1"]),
        lines(&[
            "ab00", "ab01", "ab10", "ab11", "ba00", "ba01", "ba10", "ba11"
        ])
    );
    // A run that crosses a literal is still limited.
    assert_eq!(
        stdout_of(&["3", "3", "ab", "-t", "@a@", "-d", "1"]),
        "bab\n"
    );
    for args in [
        &[
            "4", "4", "ab", "+", "01", "-t", "@@%%", "-d", "1%", "-d", "1",
        ][..],
        &["3", "3", "-t", "a@a", "-d", "1"],
    ] {
        assert_count_matches(args);
    }
}

#[test]
fn bad_dupe_limits_are_named() {
    for bad in ["x", "0", "2x", "@", "1@@"] {
        let (code, err) = failure_of(&["3", "3", "ab", "-d", bad]);
        assert_eq!(code, Some(1), "{bad}");
        assert!(err.contains("-d needs a number above 0"), "{bad}: {err}");
    }
    let (code, err) = failure_of(&["3", "3", "a1", "-d", "1%"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("-d N% only applies with -t"), "{err}");
}

/// A charset list in the format of crunch's charset.lst.
fn charset_list() -> PathBuf {
    let path = tmp("charset.lst");
    fs::write(
        &path,
        "# comment = [xyz]\n\nhex-lower = [0123456789abcdef]\nnumeric                       = [0123456789]\nsym-all \t = [!=[]{}]\nlalpha-sv = [abc\u{e5}\u{e4}\u{f6}]\nupper-ab = [AB]\n",
    )
    .unwrap();
    path
}

#[test]
fn charsets_from_a_list_file() {
    let list = charset_list();
    let f = list.to_str().unwrap();
    assert_eq!(
        stdout_of(&["1", "1", "-f", f, "hex-lower"]).lines().count(),
        16
    );
    // Brackets and = inside a set, and a tab before the =.
    assert_eq!(
        stdout_of(&["1", "1", "-f", f, "sym-all"]),
        lines(&["!", "=", "[", "]", "{", "}"])
    );
    assert_eq!(
        stdout_of(&["1", "1", "-f", f, "lalpha-sv"]),
        lines(&["a", "b", "c", "å", "ä", "ö"])
    );
    // Names fill @ , % ^ in order, + keeps a default; -f replaces CHARSET.
    assert_eq!(
        stdout_of(&["2", "2", "xy", "-f", f, "numeric", "upper-ab", "-t", "@,"]),
        lines(&[
            "0A", "0B", "1A", "1B", "2A", "2B", "3A", "3B", "4A", "4B", "5A", "5B", "6A", "6B",
            "7A", "7B", "8A", "8B", "9A", "9B"
        ])
    );
    assert_eq!(
        stdout_of(&["2", "2", "-f", f, "+", "upper-ab", "-t", ",,"]),
        lines(&["AA", "AB", "BA", "BB"])
    );
    let (code, err) = failure_of(&["1", "1", "-f", f, "nosuch"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("charset nosuch not found in"), "{err}");
    let (code, err) = failure_of(&["1", "1", "-f", "/nonexistent/charset.lst", "numeric"]);
    assert_eq!(code, Some(1));
    assert!(
        err.contains("cannot read /nonexistent/charset.lst"),
        "{err}"
    );
    fs::remove_file(list).unwrap();
}

#[test]
fn crunch_charset_list_when_installed() {
    let lst = "/usr/share/crunch/charset.lst";
    if !std::path::Path::new(lst).exists() {
        return;
    }
    let out = stdout_of(&["1", "1", "-f", lst, "mixalpha-numeric-all-space"]);
    assert_eq!(out.lines().count(), 95);
    assert!(out.starts_with("a\nb\n") && out.ends_with("/\n \n"));
}

#[test]
fn literal_placeholders() {
    // crunch's example 15: the @ is kept, the rest are placeholders.
    let out = stdout_of(&["7", "7", "-t", "p@ss,%^", "-l", "a@aaaaa"]);
    assert_eq!(out.lines().count(), 26 * 10 * 33);
    assert!(out.starts_with("p@ssA0!\np@ssA0@\n") && out.ends_with("p@ssZ9/\np@ssZ9 \n"));
    // Only a matching character marks a literal.
    assert_eq!(
        stdout_of(&["3", "3", "-t", "a@%", "-l", "aa%"])
            .lines()
            .count(),
        26
    );
    assert_eq!(
        stdout_of(&["3", "3", "-t", "a%%", "-l", "a@a"])
            .lines()
            .count(),
        100
    );
    assert_eq!(stdout_of(&["3", "3", "-t", "@@%", "-l", "@@%"]), "@@%\n");
    let (code, err) = failure_of(&["3", "3", "-t", "a@%", "-l", "a@"]);
    assert_eq!(code, Some(1));
    assert!(
        err.contains("-l must be as long as the pattern (3 characters), got 2"),
        "{err}"
    );
    let (code, err) = failure_of(&["3", "3", "ab", "-l", "aaa"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("-l needs -t"), "{err}");
}

#[test]
fn inverted_order() {
    // Expected output from crunch 3.6 for the same arguments.
    assert_eq!(
        stdout_of(&["2", "2", "abc", "-i"]),
        lines(&["aa", "ba", "ca", "ab", "bb", "cb", "ac", "bc", "cc"])
    );
    assert_eq!(
        stdout_of(&["1", "2", "ab", "-i"]),
        lines(&["a", "b", "aa", "ba", "ab", "bb"])
    );
    assert_eq!(
        stdout_of(&["2", "2", "abc", "-i", "-s", "ba"]),
        lines(&["ba", "ca", "ab", "bb", "cb", "ac", "bc", "cc"])
    );
    assert_eq!(
        stdout_of(&["2", "2", "abc", "-i", "-e", "ab"]),
        lines(&["aa", "ba", "ca", "ab"])
    );
    // With a pattern, the leftmost placeholder changes fastest.
    let out = stdout_of(&["0", "0", "-t", "@x%", "-i"]);
    assert!(
        out.starts_with("ax0\nbx0\n") && out.ends_with("yx9\nzx9\n"),
        "{out}"
    );
    for args in [
        &["2", "3", "abc", "-i", "-s", "ca", "-d", "1"][..],
        &[
            "0", "0", "-t", "@@%", "-i", "-s", "ba0", "-e", "ab9", "-d", "1",
        ],
    ] {
        assert_count_matches(args);
    }
}

#[test]
fn end_string() {
    // Expected output from crunch 3.6 for the same arguments.
    assert_eq!(
        stdout_of(&["2", "2", "abc", "-e", "bb"]),
        lines(&["aa", "ab", "ac", "ba", "bb"])
    );
    assert_eq!(
        stdout_of(&["2", "2", "abc", "-s", "ab", "-e", "bb"]),
        lines(&["ab", "ac", "ba", "bb"])
    );
    assert_eq!(stdout_of(&["2", "2", "abc", "-e", "ab", "-d", "1"]), "ab\n");
    let out = stdout_of(&["3", "3", "-t", "a@%", "-e", "ab3"]);
    assert_eq!(out.lines().count(), 14);
    assert!(out.ends_with("ab2\nab3\n"));
    // Shorter lengths come before the end string.
    assert_eq!(
        stdout_of(&["1", "2", "ab", "-e", "aa"]),
        lines(&["a", "b", "aa"])
    );
    for args in [
        &["1", "3", "abc", "-e", "bca", "-d", "2"][..],
        &["1", "3", "abc", "-s", "ab", "-e", "bca"],
        &["0", "0", "-t", "@%", "-s", "b5", "-e", "c2"],
    ] {
        assert_count_matches(args);
    }
}

#[test]
fn unreachable_end_strings_are_errors() {
    for (args, msg) in [
        (
            &["1", "3", "ab", "-e", "ab"][..],
            "must be the maximum length 3, got 2",
        ),
        (
            &["2", "2", "abc", "-e", "zz"],
            "end character 'z' is not in the charset",
        ),
        (
            &["2", "2", "abc", "-s", "bb", "-e", "ab"],
            "comes before the start string",
        ),
        (
            &["2", "2", "abc", "-e", "aa", "-d", "1"],
            "has a run longer than -d allows",
        ),
        (
            &["0", "0", "-t", "@%", "-e", "a"],
            "end string length 1 does not match the pattern length 2",
        ),
        (&["-p", "ab", "-e", "ba"], "-e does not apply to -p"),
        (&["-p", "ab", "-i"], "-i does not apply to -p"),
    ] {
        let (code, err) = failure_of(args);
        assert_eq!(code, Some(1), "{args:?}");
        assert!(err.contains(msg), "{args:?}: {err}");
    }
}

#[test]
fn permute_lines_of_a_file() {
    let words = tmp("words.txt");
    // Empty lines are skipped; the last line needs no newline.
    fs::write(&words, "dog\nCat\n\nbird").unwrap();
    let w = words.to_str().unwrap();
    // Expected output from crunch 3.6 for the same file.
    assert_eq!(
        stdout_of(&["1", "1", "-q", w]),
        lines(&[
            "Catbirddog",
            "Catdogbird",
            "birdCatdog",
            "birddogCat",
            "dogCatbird",
            "dogbirdCat"
        ])
    );
    assert_eq!(
        stdout_of(&["-q", w, "--count"]),
        "lines: 6\nbytes: 66 (66 B)\n"
    );
    let (code, err) = failure_of(&["-q", w, "-p", "a"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("-p and -q cannot be used together"), "{err}");
    let (code, err) = failure_of(&["-q", w, "-s", "x"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("-s does not apply to -p"), "{err}");
    fs::write(&words, "\n\n").unwrap();
    let (code, err) = failure_of(&["-q", w]);
    assert_eq!(code, Some(1));
    assert!(err.contains("nothing to permute"), "{err}");
    fs::remove_file(&words).unwrap();
    let (code, err) = failure_of(&["-q", w]);
    assert_eq!(code, Some(1));
    assert!(err.contains("cannot read"), "{err}");
}

/// A fresh, empty directory for one test.
fn fresh_dir(name: &str) -> PathBuf {
    let dir = tmp(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    dir
}

/// The files in `dir` and their contents, sorted by name.
fn files_in(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_str().unwrap().to_string();
            (name, fs::read_to_string(&p).unwrap_or_default())
        })
        .collect();
    out.sort();
    out
}

fn names(files: &[(String, String)]) -> Vec<&str> {
    files.iter().map(|(n, _)| n.as_str()).collect()
}

#[test]
fn start_parts_by_lines() {
    let dir = fresh_dir("parts-lines");
    let work = dir.join("START");
    let w = work.to_str().unwrap();
    // The names crunch 3.6 gives for the same arguments.
    bin()
        .args(["2", "2", "abc", "-c", "3", "-o", w])
        .assert()
        .success();
    let files = files_in(&dir);
    assert_eq!(names(&files), ["aa-ac.txt", "ba-bc.txt", "ca-cc.txt"]);
    assert_eq!(files[1].1, "ba\nbb\nbc\n");
    fs::remove_dir_all(&dir).unwrap();

    let dir = fresh_dir("parts-lines2");
    let w = dir.join("START");
    bin()
        .args(["1", "2", "ab", "-c", "4", "-o"])
        .arg(&w)
        .assert()
        .success();
    let files = files_in(&dir);
    assert_eq!(names(&files), ["a-ab.txt", "ba-bb.txt"]);
    assert_eq!(files[0].1, "a\nb\naa\nab\n");
    // Without -c or -b, one file.
    fs::remove_dir_all(&dir).unwrap();
    let dir = fresh_dir("parts-one");
    bin()
        .args(["2", "2", "ab", "-o"])
        .arg(dir.join("START"))
        .assert()
        .success();
    assert_eq!(
        files_in(&dir),
        [("aa-bb.txt".into(), lines(&["aa", "ab", "ba", "bb"]))]
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn start_parts_by_size() {
    let dir = fresh_dir("parts-size");
    let w = dir.join("START");
    // Lines are never cut, and a part never goes over the size.
    bin()
        .args(["-t", "a%", "-b", "9", "-o"])
        .arg(&w)
        .assert()
        .success();
    assert_eq!(
        files_in(&dir),
        [
            ("a0-a2.txt".into(), "a0\na1\na2\n".into()),
            ("a3-a5.txt".into(), "a3\na4\na5\n".into()),
            ("a6-a8.txt".into(), "a6\na7\na8\n".into()),
            ("a9-a9.txt".into(), "a9\n".into()),
        ]
    );
    fs::remove_dir_all(&dir).unwrap();

    // The same parts as crunch 3.6 when the size is a whole number of lines.
    let dir = fresh_dir("parts-kb");
    bin()
        .args(["4", "4", "abcdef", "-b", "1kb", "-o"])
        .arg(dir.join("START"))
        .assert()
        .success();
    let files = files_in(&dir);
    assert_eq!(
        names(&files),
        [
            "aaaa-afdb.txt",
            "afdc-bfad.txt",
            "bfae-cedf.txt",
            "ceea-debb.txt",
            "debc-eded.txt",
            "edee-fdbf.txt",
            "fdca-ffff.txt"
        ]
    );
    assert!(files[..6].iter().all(|(_, text)| text.len() == 1000));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn start_parts_hold_the_whole_output_in_order() {
    let dir = fresh_dir("parts-all");
    let all = stdout_of(&["1", "4", "abcdefghij"]);
    bin()
        .args(["1", "4", "abcdefghij", "-c", "1000", "-b", "3000", "-o"])
        .arg(dir.join("START"))
        .assert()
        .success();
    let mut files = files_in(&dir);
    assert!(files.len() > 5);
    // Each part is named after its first and last lines.
    for (name, text) in &files {
        let first = text.lines().next().unwrap();
        let last = text.lines().last().unwrap();
        assert_eq!(name, &format!("{first}-{last}.txt"));
        assert!(text.lines().count() <= 1000 && text.len() <= 3000);
    }
    files.sort_by_key(|(_, text)| all.find(text.as_str()).unwrap());
    let joined: String = files.into_iter().map(|(_, text)| text).collect();
    assert_eq!(joined, all);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn slashes_in_part_names_are_escaped() {
    let dir = fresh_dir("parts-slash");
    bin()
        .args(["1", "1", "a/", "-c", "1", "-o"])
        .arg(dir.join("START"))
        .assert()
        .success();
    assert_eq!(
        files_in(&dir),
        [
            ("%2F-%2F.txt".into(), "/\n".into()),
            ("a-a.txt".into(), "a\n".into())
        ]
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn line_limit_without_start() {
    // As in crunch, -c without -o START stops after that many lines.
    assert_eq!(
        stdout_of(&["2", "2", "abc", "-c", "3"]),
        lines(&["aa", "ab", "ac"])
    );
    assert_eq!(
        stdout_of(&["2", "2", "abc", "-s", "bb", "-c", "2"]),
        lines(&["bb", "bc"])
    );
    assert_eq!(stdout_of(&["1", "1", "ab", "-c", "5"]), lines(&["a", "b"]));
    assert_eq!(
        stdout_of(&["1", "2", "ab", "-c", "3", "--count"]),
        "lines: 3\nbytes: 7 (7 B)\n"
    );
    let path = tmp("limit.txt");
    bin()
        .args(["2", "2", "abc", "-c", "3", "-o"])
        .arg(&path)
        .assert()
        .success();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        lines(&["aa", "ab", "ac"])
    );
    fs::remove_file(&path).unwrap();
}

#[test]
fn options_that_need_start_or_o_warn() {
    let out = bin().args(["2", "2", "ab", "-b", "1kb"]).output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        lines(&["aa", "ab", "ba", "bb"])
    );
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains("warning: -b only applies with -o START; ignored"),
        "{err}"
    );
    let out = bin().args(["1", "1", "ab", "-z", "gzip"]).output().unwrap();
    assert!(out.status.success());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains("warning: -z only applies with -o; ignored"),
        "{err}"
    );
}

#[test]
fn resume_a_file() {
    let path = tmp("resume.txt");
    let p = path.to_str().unwrap();
    // A cut-off last line is dropped and written again.
    fs::write(&path, "aa\nab\na").unwrap();
    bin()
        .args(["2", "2", "abc", "-o", p, "-r"])
        .assert()
        .success();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        stdout_of(&["2", "2", "abc"])
    );
    // Nothing is left to do.
    bin()
        .args(["2", "2", "abc", "-o", p, "-r"])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 9);
    // -i: the last line is as printed.
    fs::write(&path, "aa\nba\n").unwrap();
    bin()
        .args(["2", "2", "abc", "-i", "-o", p, "-r"])
        .assert()
        .success();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        stdout_of(&["2", "2", "abc", "-i"])
    );
    // Lines already written count towards -c.
    fs::write(&path, "aa\nab\n").unwrap();
    bin()
        .args(["2", "2", "abc", "-c", "4", "-o", p, "-r"])
        .assert()
        .success();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        lines(&["aa", "ab", "ac", "ba"])
    );
    bin()
        .args(["2", "2", "abc", "-c", "3", "-o", p, "-r"])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 4);
    // An empty file starts from the beginning.
    fs::write(&path, "").unwrap();
    bin()
        .args(["1", "1", "ab", "-o", p, "-r"])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&path).unwrap(), "a\nb\n");
    fs::remove_file(&path).unwrap();
}

#[test]
fn resume_start_parts() {
    let dir = fresh_dir("resume-parts");
    let work = dir.join("START");
    fs::write(&work, "aa\nab\n").unwrap();
    bin()
        .args(["2", "2", "abc", "-c", "4", "-r", "-o"])
        .arg(&work)
        .assert()
        .success();
    // The lines already in START count towards its -c.
    assert_eq!(
        files_in(&dir),
        [
            ("aa-ba.txt".into(), lines(&["aa", "ab", "ac", "ba"])),
            ("bb-cb.txt".into(), lines(&["bb", "bc", "ca", "cb"])),
            ("cc-cc.txt".into(), "cc\n".into()),
        ]
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn resume_errors() {
    let path = tmp("resume-bad.txt");
    let p = path.to_str().unwrap();
    for (args, msg) in [
        (&["1", "1", "ab", "-r"][..], "-r needs -o"),
        (
            &["1", "1", "ab", "-r", "-o", p, "-s", "a"],
            "-r cannot be used with -s",
        ),
        (
            &["1", "1", "ab", "-r", "-o", p, "--count"],
            "--count cannot be used with -r",
        ),
        (&["1", "1", "ab", "-r", "-o", p], "cannot resume from"),
    ] {
        let (code, err) = failure_of(args);
        assert_eq!(code, Some(1), "{args:?}");
        assert!(err.contains(msg), "{args:?}: {err}");
    }
    // The last line must belong to the run.
    fs::write(&path, "zz\n").unwrap();
    let (code, err) = failure_of(&["2", "2", "abc", "-r", "-o", p]);
    assert_eq!(code, Some(1));
    assert!(
        err.contains("start character 'z' is not in the charset"),
        "{err}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "zz\n");
    fs::remove_file(&path).unwrap();
}

fn have(program: &str) -> bool {
    std::process::Command::new(program)
        .arg("--help")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok()
}

/// Decompress `path` to text with `program -dc`.
fn unpack(program: &str, path: &std::path::Path) -> String {
    let out = std::process::Command::new(program)
        .arg("-dc")
        .arg(path)
        .output()
        .unwrap();
    assert!(out.status.success(), "{program} -dc {}", path.display());
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn compressed_output() {
    for (format, program, ext) in [
        ("gzip", "gzip", "gz"),
        ("bzip2", "bzip2", "bz2"),
        ("lzma", "xz", "lzma"),
    ] {
        if !have(program) {
            continue;
        }
        let dir = fresh_dir(&format!("z-{format}"));
        // A single -o file, replaced by its compressed form.
        let out = dir.join("out.txt");
        bin()
            .args(["2", "2", "ab", "-z", format, "-o"])
            .arg(&out)
            .assert()
            .success();
        assert!(!out.exists());
        let packed = dir.join(format!("out.txt.{ext}"));
        assert_eq!(unpack(program, &packed), lines(&["aa", "ab", "ba", "bb"]));
        fs::remove_file(packed).unwrap();
        // -o START: every part, under its final name.
        bin()
            .args(["2", "2", "ab", "-c", "2", "-z", format, "-o"])
            .arg(dir.join("START"))
            .assert()
            .success();
        let files = files_in(&dir);
        assert_eq!(
            names(&files),
            [format!("aa-ab.txt.{ext}"), format!("ba-bb.txt.{ext}")]
        );
        assert_eq!(
            unpack(program, &dir.join(format!("ba-bb.txt.{ext}"))),
            "ba\nbb\n"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn seven_zip_keeps_the_file() {
    if !have("7z") {
        return;
    }
    let dir = fresh_dir("z-7z");
    bin()
        .args(["2", "2", "ab", "-c", "2", "-z", "7z", "-o"])
        .arg(dir.join("START"))
        .assert()
        .success();
    let files = files_in(&dir);
    assert_eq!(
        names(&files),
        ["aa-ab.txt", "aa-ab.txt.7z", "ba-bb.txt", "ba-bb.txt.7z"]
    );
    let out = std::process::Command::new("7z")
        .args(["x", "-so"])
        .arg(dir.join("ba-bb.txt.7z"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "ba\nbb\n");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn missing_compressor_is_named() {
    let dir = fresh_dir("z-missing");
    let out = bin()
        .env("PATH", "/nonexistent")
        .args(["1", "1", "ab", "-z", "gzip", "-o"])
        .arg(dir.join("out.txt"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("cannot run gzip to compress"), "{err}");
    // The file itself is complete.
    assert_eq!(fs::read_to_string(dir.join("out.txt")).unwrap(), "a\nb\n");
    let (code, err) = failure_of(&["1", "1", "ab", "-z", "zip", "-o", "x"]);
    assert_eq!(code, Some(2));
    assert!(
        err.contains("invalid value 'zip' for '--compress <FORMAT>'"),
        "{err}"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn crunch_only_flags() {
    // -u and --stdout change nothing.
    assert_eq!(stdout_of(&["1", "1", "ab", "-u"]), "a\nb\n");
    assert_eq!(stdout_of(&["1", "1", "ab", "--stdout"]), "a\nb\n");
    let out = bin().args(["1", "1", "ab", "-u"]).output().unwrap();
    assert!(out.stderr.is_empty(), "no preamble on stderr");
    for args in [&["1", "1", "-m", "abc"][..], &["1", "1", "-m"]] {
        let (code, err) = failure_of(args);
        assert_eq!(code, Some(1));
        assert!(
            err.contains("-m is not supported: crunch merged it into -p, so use -p"),
            "{err}"
        );
    }
    // Hidden from the option lists, explained under compatibility.
    let help = stdout_of(&["--help"]);
    assert!(!help.contains("--stdout\n") && !help.contains("  -u"));
    assert!(help.contains("Compatibility with crunch:"), "{help}");
    let man = stdout_of(&["--man"]);
    assert!(man.contains(".SH COMPATIBILITY\n"), "{man}");
    assert!(
        man.contains("\\-u and \\-\\-stdout are accepted and do nothing"),
        "{man}"
    );
    assert!(man.find(".SH COMPATIBILITY").unwrap() < man.find(".SH VERSION").unwrap());
}

/// Debian's autopkgtest for crunch (debian/tests/control): `crunch 4 4`,
/// which must exit 0 (stderr allowed). The output is every four-letter
/// lowercase string in order, byte for byte what crunch 3.6 prints.
#[test]
fn debian_autopkgtest_crunch_4_4() {
    let out = bin().args(["4", "4"]).output().unwrap();
    assert!(out.status.success());
    let letters = b'a'..=b'z';
    let mut want = Vec::with_capacity(456_976 * 5);
    for a in letters.clone() {
        for b in letters.clone() {
            for c in letters.clone() {
                for d in letters.clone() {
                    want.extend_from_slice(&[a, b, c, d, b'\n']);
                }
            }
        }
    }
    assert_eq!(out.stdout.len(), 2_284_880);
    assert!(out.stdout == want, "output differs from crunch 4 4");
}

#[test]
fn compressing_a_file_in_the_current_directory() {
    if !have("gzip") {
        return;
    }
    let dir = fresh_dir("z-cwd");
    bin()
        .current_dir(&dir)
        .args(["1", "1", "ab", "-z", "gzip", "-o", "out.txt"])
        .assert()
        .success();
    assert_eq!(unpack("gzip", &dir.join("out.txt.gz")), "a\nb\n");
    bin()
        .current_dir(&dir)
        .args(["1", "1", "ab", "-c", "1", "-z", "gzip", "-o", "START"])
        .assert()
        .success();
    assert_eq!(unpack("gzip", &dir.join("b-b.txt.gz")), "b\n");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unreachable_pattern_end_strings_are_errors() {
    let (code, err) = failure_of(&["0", "0", "-t", "@%", "-s", "b5", "-e", "a1"]);
    assert_eq!(code, Some(1));
    assert!(
        err.contains("the end string \"a1\" comes before the start string"),
        "{err}"
    );
    let (code, err) = failure_of(&["0", "0", "-t", "@@", "-d", "1", "-e", "aa"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("has a run longer than -d allows"), "{err}");
}
