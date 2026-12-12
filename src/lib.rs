//! Streaming wordlist generation.

use std::io::{self, Write};

pub const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
pub const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const DIGITS: &str = "0123456789";
pub const SYMBOLS: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

/// Where generated lines are written. A sink may split output across several
/// files once a line or byte budget is reached.
pub trait LineSink {
    fn write_line(&mut self, line: &str) -> io::Result<()>;

    /// Flush buffered output so write errors are reported, not lost on drop.
    fn finish(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Single destination: stdout or one file.
pub struct SingleSink<W: Write> {
    w: W,
}

impl<W: Write> SingleSink<W> {
    pub fn new(w: W) -> Self {
        SingleSink { w }
    }
}

impl<W: Write> LineSink for SingleSink<W> {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.w.write_all(line.as_bytes())?;
        self.w.write_all(b"\n")
    }

    fn finish(&mut self) -> io::Result<()> {
        self.w.flush()
    }
}

/// Splits output into numbered files `<base>.001`, `<base>.002`, ... when a
/// per-file line count or byte size is exceeded.
pub struct SplitSink {
    base: String,
    max_lines: Option<u64>,
    max_bytes: Option<u64>,
    index: u32,
    lines: u64,
    bytes: u64,
    current: Option<io::BufWriter<std::fs::File>>,
}

impl SplitSink {
    pub fn new(base: &str, max_lines: Option<u64>, max_bytes: Option<u64>) -> Self {
        SplitSink {
            base: base.to_string(),
            max_lines,
            max_bytes,
            index: 0,
            lines: 0,
            bytes: 0,
            current: None,
        }
    }

    fn rollover_needed(&self, line_len: u64) -> bool {
        if self.current.is_none() {
            return true;
        }
        if let Some(m) = self.max_lines
            && self.lines >= m
        {
            return true;
        }
        if let Some(m) = self.max_bytes
            && self.bytes + line_len > m
            && self.lines > 0
        {
            return true;
        }
        false
    }

    fn open_next(&mut self) -> io::Result<()> {
        self.finish()?;
        self.index += 1;
        let path = format!("{}.{:03}", self.base, self.index);
        let file = std::fs::File::create(&path)
            .map_err(|e| io::Error::new(e.kind(), format!("cannot create {path}: {e}")))?;
        self.current = Some(io::BufWriter::new(file));
        self.lines = 0;
        self.bytes = 0;
        Ok(())
    }
}

impl LineSink for SplitSink {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let len = line.len() as u64 + 1;
        if self.rollover_needed(len) {
            self.open_next()?;
        }
        let w = self.current.as_mut().expect("writer open");
        w.write_all(line.as_bytes())?;
        w.write_all(b"\n")?;
        self.lines += 1;
        self.bytes += len;
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        match self.current.as_mut() {
            Some(w) => w.flush(),
            None => Ok(()),
        }
    }
}

/// Parse a size like `5mb`, `100kib`, `2gb` or a plain byte count into bytes.
/// kb, mb and gb are powers of 1000; kib, mib and gib are powers of 1024.
pub fn parse_size(s: &str) -> Result<u64, String> {
    const UNITS: [(&str, u64); 7] = [
        ("kib", 1 << 10),
        ("mib", 1 << 20),
        ("gib", 1 << 30),
        ("kb", 1_000),
        ("mb", 1_000_000),
        ("gb", 1_000_000_000),
        ("b", 1),
    ];
    let s = s.trim().to_lowercase();
    let (num, mult) = UNITS
        .iter()
        .find_map(|&(suffix, mult)| s.strip_suffix(suffix).map(|n| (n, mult)))
        .unwrap_or((s.as_str(), 1));
    num.trim()
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(mult))
        .ok_or_else(|| format!("invalid size: {s}"))
}

/// The distinct characters of a charset, in first-seen order. A repeated
/// character would otherwise produce repeated lines.
pub fn unique_chars(s: &str) -> Vec<char> {
    let mut out: Vec<char> = Vec::new();
    for c in s.chars() {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// Build the set of characters for one pattern placeholder.
fn class_for(c: char, lower: &[char]) -> Option<Vec<char>> {
    match c {
        '@' => Some(lower.to_vec()),
        ',' => Some(UPPER.chars().collect()),
        '%' => Some(DIGITS.chars().collect()),
        '^' => Some(SYMBOLS.chars().collect()),
        _ => None,
    }
}

/// Turn a `-t` pattern into per-position character sets. A literal character
/// becomes a single-element set.
pub fn pattern_positions(pattern: &str) -> Vec<Vec<char>> {
    pattern_positions_with(pattern, &LOWER.chars().collect::<Vec<_>>())
}

/// Like [`pattern_positions`], with `@` standing for `lower` instead of a-z.
pub fn pattern_positions_with(pattern: &str, lower: &[char]) -> Vec<Vec<char>> {
    pattern
        .chars()
        .map(|c| class_for(c, lower).unwrap_or_else(|| vec![c]))
        .collect()
}

/// True when `s` has no run of identical characters longer than `max`.
fn dupes_ok(s: &str, max: Option<usize>) -> bool {
    let Some(max) = max else {
        return true;
    };
    let mut run = 0usize;
    let mut prev = None;
    for ch in s.chars() {
        if Some(ch) == prev {
            run += 1;
            if run > max {
                return false;
            }
        } else {
            run = 1;
            prev = Some(ch);
        }
    }
    true
}

/// Advance an odometer of indices over a set of the given size. Returns false
/// when it wraps back to all zeros (generation complete).
fn increment(idx: &mut [usize], base: usize) -> bool {
    for i in (0..idx.len()).rev() {
        idx[i] += 1;
        if idx[i] < base {
            return true;
        }
        idx[i] = 0;
    }
    false
}

fn invalid(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

fn start_indices(start: &str, set: &[char]) -> io::Result<Vec<usize>> {
    start
        .chars()
        .map(|c| {
            set.iter()
                .position(|&x| x == c)
                .ok_or_else(|| invalid(format!("start character {c:?} is not in the charset")))
        })
        .collect()
}

/// Check a brute-force job before anything is written: the charset must not
/// be empty and the start string must be reachable. Returns the start string
/// as charset indices.
pub fn brute_start(
    set: &[char],
    min: usize,
    max: usize,
    start: Option<&str>,
) -> io::Result<Option<Vec<usize>>> {
    if set.is_empty() {
        return Err(invalid("charset is empty".into()));
    }
    let Some(s) = start else {
        return Ok(None);
    };
    let idx = start_indices(s, set)?;
    if idx.len() < min.max(1) || idx.len() > max {
        return Err(invalid(format!(
            "start string length {} is outside the length range {min}..={max}",
            idx.len()
        )));
    }
    Ok(Some(idx))
}

/// Brute-force generation of every string of length `min..=max` over `set`.
pub fn generate_brute(
    set: &[char],
    min: usize,
    max: usize,
    start: Option<&str>,
    max_dupes: Option<usize>,
    sink: &mut dyn LineSink,
) -> io::Result<()> {
    let start_idx = brute_start(set, min, max, start)?;
    for len in min..=max {
        if len == 0 {
            continue;
        }
        // Skip lengths shorter than the start string.
        let mut idx = vec![0usize; len];
        if let Some(si) = &start_idx {
            if len < si.len() {
                continue;
            }
            if len == si.len() {
                idx.clone_from(si);
            }
        }
        loop {
            let s: String = idx.iter().map(|&i| set[i]).collect();
            if dupes_ok(&s, max_dupes) {
                sink.write_line(&s)?;
            }
            if !increment(&mut idx, set.len()) {
                break;
            }
        }
    }
    Ok(())
}

/// Check that no pattern position is empty and that `start` matches the
/// pattern. Returns `start` as indices into each position's character set.
pub fn pattern_start(
    positions: &[Vec<char>],
    start: Option<&str>,
) -> io::Result<Option<Vec<usize>>> {
    if positions.iter().any(Vec::is_empty) {
        return Err(invalid("charset is empty".into()));
    }
    let Some(s) = start else {
        return Ok(None);
    };
    let chars: Vec<char> = s.chars().collect();
    if chars.len() != positions.len() {
        return Err(invalid(format!(
            "start string length {} does not match the pattern length {}",
            chars.len(),
            positions.len()
        )));
    }
    chars
        .iter()
        .enumerate()
        .map(|(p, c)| {
            positions[p].iter().position(|x| x == c).ok_or_else(|| {
                invalid(format!(
                    "start character {c:?} does not match the pattern at position {}",
                    p + 1
                ))
            })
        })
        .collect::<io::Result<Vec<usize>>>()
        .map(Some)
}

/// Generate every string matching a `-t` pattern, optionally beginning at
/// `start`, which must itself match the pattern.
pub fn generate_pattern(
    positions: &[Vec<char>],
    start: Option<&str>,
    max_dupes: Option<usize>,
    sink: &mut dyn LineSink,
) -> io::Result<()> {
    if positions.is_empty() {
        return Ok(());
    }
    let mut idx = pattern_start(positions, start)?.unwrap_or_else(|| vec![0usize; positions.len()]);
    loop {
        let s: String = idx
            .iter()
            .enumerate()
            .map(|(p, &i)| positions[p][i])
            .collect();
        if dupes_ok(&s, max_dupes) {
            sink.write_line(&s)?;
        }
        let mut carry = true;
        for p in (0..positions.len()).rev() {
            idx[p] += 1;
            if idx[p] < positions[p].len() {
                carry = false;
                break;
            }
            idx[p] = 0;
        }
        if carry {
            break;
        }
    }
    Ok(())
}

/// Generate all permutations of the given words, concatenated.
pub fn generate_permute(words: &[String], sink: &mut dyn LineSink) -> io::Result<()> {
    let n = words.len();
    if n == 0 {
        return Ok(());
    }
    // Heap's algorithm, emitting each permutation as it is formed.
    let mut a: Vec<usize> = (0..n).collect();
    let mut c = vec![0usize; n];
    emit_perm(&a, words, sink)?;
    let mut i = 0;
    while i < n {
        if c[i] < i {
            if i % 2 == 0 {
                a.swap(0, i);
            } else {
                a.swap(c[i], i);
            }
            emit_perm(&a, words, sink)?;
            c[i] += 1;
            i = 0;
        } else {
            c[i] = 0;
            i += 1;
        }
    }
    Ok(())
}

fn emit_perm(a: &[usize], words: &[String], sink: &mut dyn LineSink) -> io::Result<()> {
    let s: String = a.iter().map(|&i| words[i].as_str()).collect();
    sink.write_line(&s)
}

/// Number of lines and total bytes a job would produce. Values saturate for
/// very large runs. Estimates ignore `-d` filtering and `-s` offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Estimate {
    pub lines: u128,
    pub bytes: u128,
}

/// UTF-8 bytes taken by all characters of a set together.
fn set_bytes(set: &[char]) -> u128 {
    set.iter().map(|c| c.len_utf8() as u128).sum()
}

pub fn estimate_brute(set: &[char], min: usize, max: usize) -> Estimate {
    let b = set.len() as u128;
    let set_bytes = set_bytes(set);
    let mut lines: u128 = 0;
    let mut bytes: u128 = 0;
    for len in min..=max {
        if len == 0 {
            continue;
        }
        // Each position holds every character b^(len-1) times.
        let mut per_char: u128 = 1;
        for _ in 1..len {
            per_char = per_char.saturating_mul(b);
        }
        let count = per_char.saturating_mul(b);
        let text = per_char
            .saturating_mul(set_bytes)
            .saturating_mul(len as u128);
        lines = lines.saturating_add(count);
        bytes = bytes.saturating_add(count).saturating_add(text);
    }
    Estimate { lines, bytes }
}

pub fn estimate_pattern(positions: &[Vec<char>]) -> Estimate {
    let mut count: u128 = 1;
    for p in positions {
        count = count.saturating_mul(p.len() as u128);
    }
    let mut bytes = count;
    for (i, p) in positions.iter().enumerate() {
        // Every character of position i appears once per combination of the
        // other positions.
        let mut others: u128 = 1;
        for (j, q) in positions.iter().enumerate() {
            if i != j {
                others = others.saturating_mul(q.len() as u128);
            }
        }
        bytes = bytes.saturating_add(others.saturating_mul(set_bytes(p)));
    }
    Estimate {
        lines: count,
        bytes,
    }
}

pub fn estimate_permute(words: &[String]) -> Estimate {
    let mut fact: u128 = 1;
    for i in 1..=words.len() as u128 {
        fact = fact.saturating_mul(i);
    }
    let per: u128 = words.iter().map(|w| w.len() as u128).sum::<u128>() + 1;
    Estimate {
        lines: fact,
        bytes: fact.saturating_mul(per),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Collect(Vec<String>);
    impl LineSink for Collect {
        fn write_line(&mut self, line: &str) -> io::Result<()> {
            self.0.push(line.to_string());
            Ok(())
        }
    }

    fn run_brute(set: &str, min: usize, max: usize) -> Vec<String> {
        let chars: Vec<char> = set.chars().collect();
        let mut c = Collect(Vec::new());
        generate_brute(&chars, min, max, None, None, &mut c).unwrap();
        c.0
    }

    #[test]
    fn brute_length_two() {
        let out = run_brute("ab", 2, 2);
        assert_eq!(out, vec!["aa", "ab", "ba", "bb"]);
    }

    #[test]
    fn brute_range() {
        let out = run_brute("ab", 1, 2);
        assert_eq!(out, vec!["a", "b", "aa", "ab", "ba", "bb"]);
    }

    #[test]
    fn brute_start() {
        let chars: Vec<char> = "ab".chars().collect();
        let mut c = Collect(Vec::new());
        generate_brute(&chars, 2, 2, Some("ba"), None, &mut c).unwrap();
        assert_eq!(c.0, vec!["ba", "bb"]);
    }

    #[test]
    fn unique_chars_keeps_order() {
        assert_eq!(unique_chars("abcab"), vec!['a', 'b', 'c']);
        assert_eq!(unique_chars("ééa"), vec!['é', 'a']);
    }

    #[test]
    fn brute_start_must_be_reachable() {
        let chars: Vec<char> = "ab".chars().collect();
        let mut c = Collect(Vec::new());
        // Longer than max: nothing would ever be generated.
        assert!(generate_brute(&chars, 2, 2, Some("abc"), None, &mut c).is_err());
        // Shorter than min: the start would be silently ignored.
        assert!(generate_brute(&chars, 3, 3, Some("ab"), None, &mut c).is_err());
        // Characters outside the charset, at a length that is never reached.
        assert!(generate_brute(&chars, 3, 3, Some("zz"), None, &mut c).is_err());
        assert!(c.0.is_empty());
    }

    #[test]
    fn dupes_limit() {
        let chars: Vec<char> = "ab".chars().collect();
        let mut c = Collect(Vec::new());
        generate_brute(&chars, 2, 2, None, Some(1), &mut c).unwrap();
        assert_eq!(c.0, vec!["ab", "ba"]);
    }

    #[test]
    fn pattern_mixed() {
        let pos = pattern_positions("%@");
        let mut c = Collect(Vec::new());
        generate_pattern(&pos, None, None, &mut c).unwrap();
        assert_eq!(c.0.len(), 10 * 26);
        assert_eq!(c.0[0], "0a");
        assert_eq!(c.0.last().unwrap(), "9z");
    }

    #[test]
    fn pattern_literals() {
        let pos = pattern_positions("pass%");
        let mut c = Collect(Vec::new());
        generate_pattern(&pos, None, None, &mut c).unwrap();
        assert_eq!(c.0.len(), 10);
        assert_eq!(c.0[0], "pass0");
        assert_eq!(c.0[9], "pass9");
    }

    #[test]
    fn permute_three() {
        let words = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let mut c = Collect(Vec::new());
        generate_permute(&words, &mut c).unwrap();
        assert_eq!(c.0.len(), 6);
        let mut sorted = c.0.clone();
        sorted.sort();
        assert_eq!(sorted, vec!["abc", "acb", "bac", "bca", "cab", "cba"]);
    }

    #[test]
    fn size_parsing() {
        assert_eq!(parse_size("500").unwrap(), 500);
        assert_eq!(parse_size("1kb").unwrap(), 1000);
        assert_eq!(parse_size("2mb").unwrap(), 2_000_000);
        assert_eq!(parse_size("3GB").unwrap(), 3_000_000_000);
        assert_eq!(parse_size("1kib").unwrap(), 1024);
        assert_eq!(parse_size("2MiB").unwrap(), 2 * 1024 * 1024);
        assert_eq!(parse_size("3gib").unwrap(), 3 * 1024 * 1024 * 1024);
        assert!(parse_size("huge").is_err());
    }

    #[test]
    fn size_overflow_is_an_error() {
        assert!(parse_size("99999999999999gb").is_err());
    }

    #[test]
    fn estimate_brute_counts() {
        let e = estimate_brute(&['a', 'b'], 1, 2);
        assert_eq!(e.lines, 2 + 4);
        assert_eq!(e.bytes, 2 * 2 + 4 * 3);
    }

    #[test]
    fn estimate_multibyte_bytes() {
        let set: Vec<char> = "aé".chars().collect();
        let mut c = Collect(Vec::new());
        generate_brute(&set, 1, 3, None, None, &mut c).unwrap();
        let real: usize = c.0.iter().map(|l| l.len() + 1).sum();
        let e = estimate_brute(&set, 1, 3);
        assert_eq!(e.lines, c.0.len() as u128);
        assert_eq!(e.bytes, real as u128);

        let pos = pattern_positions("é%ü");
        let mut c = Collect(Vec::new());
        generate_pattern(&pos, None, None, &mut c).unwrap();
        let real: usize = c.0.iter().map(|l| l.len() + 1).sum();
        assert_eq!(estimate_pattern(&pos).bytes, real as u128);
    }

    #[test]
    fn estimate_pattern_counts() {
        let e = estimate_pattern(&pattern_positions("%@"));
        assert_eq!(e.lines, 260);
    }

    #[test]
    fn estimate_permute_counts() {
        let words = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        assert_eq!(estimate_permute(&words).lines, 6);
    }
}
