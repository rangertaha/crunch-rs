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

    /// Asked before every candidate line, written or skipped by `-d`.
    /// Returning true stops generation with [`io::ErrorKind::Interrupted`],
    /// between two lines.
    fn stop_requested(&self) -> bool {
        false
    }
}

fn check_stop(sink: &dyn LineSink) -> io::Result<()> {
    if sink.stop_requested() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
    }
    Ok(())
}

/// Write `line` and its newline so that they reach `w`'s destination in the
/// same write: the buffer only ever passes whole lines on, and a file cut
/// short by an error ends on a line boundary.
fn write_whole_line<W: Write>(
    w: &mut io::BufWriter<W>,
    scratch: &mut Vec<u8>,
    line: &str,
) -> io::Result<()> {
    let len = line.len() + 1;
    if len <= w.capacity() {
        if w.capacity() - w.buffer().len() < len {
            w.flush()?;
        }
        w.write_all(line.as_bytes())?;
        return w.write_all(b"\n");
    }
    // Longer than the buffer: one direct write of the line and newline.
    scratch.clear();
    scratch.extend_from_slice(line.as_bytes());
    scratch.push(b'\n');
    w.write_all(scratch)
}

/// Single destination: stdout or one file, buffered.
pub struct SingleSink<W: Write> {
    w: io::BufWriter<W>,
    scratch: Vec<u8>,
}

impl<W: Write> SingleSink<W> {
    pub fn new(w: W) -> Self {
        Self::with_capacity(8 * 1024, w)
    }

    /// Buffer `capacity` bytes before writing to `w`.
    pub fn with_capacity(capacity: usize, w: W) -> Self {
        SingleSink {
            w: io::BufWriter::with_capacity(capacity, w),
            scratch: Vec::new(),
        }
    }
}

impl<W: Write> LineSink for SingleSink<W> {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        write_whole_line(&mut self.w, &mut self.scratch, line)
    }

    fn finish(&mut self) -> io::Result<()> {
        self.w.flush()
    }
}

/// Splits output into numbered files `<base>.001`, `<base>.002`, ... when a
/// per-file line count or byte size is exceeded. Numbers are zero-padded to
/// a fixed width (3 unless [`SplitSink::with_width`] says more) so the file
/// names sort in output order.
pub struct SplitSink {
    base: std::path::PathBuf,
    max_lines: Option<u64>,
    max_bytes: Option<u64>,
    width: usize,
    index: u64,
    lines: u64,
    bytes: u64,
    current: Option<io::BufWriter<std::fs::File>>,
    /// Name of the open file, for error messages.
    path: String,
    scratch: Vec<u8>,
}

impl SplitSink {
    pub fn new(
        base: impl AsRef<std::path::Path>,
        max_lines: Option<u64>,
        max_bytes: Option<u64>,
    ) -> Self {
        SplitSink {
            base: base.as_ref().to_path_buf(),
            max_lines,
            max_bytes,
            width: 3,
            index: 0,
            lines: 0,
            bytes: 0,
            current: None,
            path: String::new(),
            scratch: Vec::new(),
        }
    }

    /// Pad file numbers to at least `digits` digits.
    pub fn with_width(mut self, digits: usize) -> Self {
        self.width = self.width.max(digits);
        self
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

    fn write_error(&self, e: io::Error) -> io::Error {
        io::Error::new(e.kind(), format!("cannot write to {}: {e}", self.path))
    }

    fn open_next(&mut self) -> io::Result<()> {
        self.finish()?;
        self.index += 1;
        let mut path = self.base.clone().into_os_string();
        path.push(format!(".{:0w$}", self.index, w = self.width));
        let file = std::fs::File::create(&path).map_err(|e| {
            let shown = std::path::Path::new(&path).display();
            io::Error::new(e.kind(), format!("cannot create {shown}: {e}"))
        })?;
        self.current = Some(io::BufWriter::new(file));
        self.path = std::path::Path::new(&path).display().to_string();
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
        write_whole_line(w, &mut self.scratch, line).map_err(|e| self.write_error(e))?;
        self.lines += 1;
        self.bytes += len;
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        match self.current.as_mut() {
            Some(w) => w.flush().map_err(|e| self.write_error(e)),
            None => Ok(()),
        }
    }
}

/// The most files a split can produce for a job of `lines` lines and `bytes`
/// bytes whose longest line (with its newline) is `longest` bytes.
pub fn max_split_files(
    lines: u128,
    bytes: u128,
    longest: u128,
    max_lines: Option<u64>,
    max_bytes: Option<u64>,
) -> u128 {
    // A file is closed after max_lines lines, or when the next line would
    // take it past max_bytes, by then holding more than max_bytes - longest.
    let by_lines = max_lines.map(|m| lines / u128::from(m));
    let by_bytes = max_bytes.map(|m| bytes / (u128::from(m) + 1).saturating_sub(longest).max(1));
    let closed = by_lines.unwrap_or(0).saturating_add(by_bytes.unwrap_or(0));
    closed.saturating_add(1).min(lines)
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
    // The shortest line must be addressable at all.
    let first = min.max(1);
    if first > isize::MAX as usize / std::mem::size_of::<usize>() {
        return Err(invalid(format!("length {first} is too long to generate")));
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
    let widest = set.iter().map(|c| c.len_utf8()).max().unwrap_or(1);
    let mut line = String::new();
    for len in min..=max {
        if len == 0 {
            continue;
        }
        // A single character repeats len times: nothing longer can pass -d.
        if set.len() == 1 && max_dupes.is_some_and(|d| d < len) {
            break;
        }
        // Skip lengths shorter than the start string.
        if start_idx.as_ref().is_some_and(|si| len < si.len()) {
            continue;
        }
        // Reserve up front so a length that cannot fit in memory is an
        // error rather than an abort.
        let too_long = |_| invalid(format!("length {len} is too long to generate"));
        let mut idx = Vec::new();
        idx.try_reserve_exact(len).map_err(too_long)?;
        line.try_reserve(len.saturating_mul(widest))
            .map_err(too_long)?;
        match &start_idx {
            Some(si) if len == si.len() => idx.extend_from_slice(si),
            _ => idx.resize(len, 0),
        }
        loop {
            check_stop(sink)?;
            line.clear();
            line.extend(idx.iter().map(|&i| set[i]));
            if dupes_ok(&line, max_dupes) {
                sink.write_line(&line)?;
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
        check_stop(sink)?;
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
    check_stop(sink)?;
    let s: String = a.iter().map(|&i| words[i].as_str()).collect();
    sink.write_line(&s)
}

/// Number of lines and total bytes a job would produce, after `-s` and `-d`.
/// Values saturate for very large runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Estimate {
    pub lines: u128,
    pub bytes: u128,
}

/// UTF-8 bytes taken by all characters of a set together.
fn set_bytes(set: &[char]) -> u128 {
    set.iter().map(|c| c.len_utf8() as u128).sum()
}

/// Lines and text bytes (without newlines) of a set of strings.
#[derive(Clone, Copy, Default)]
struct Tally {
    lines: u128,
    bytes: u128,
}

impl Tally {
    fn add(&mut self, o: Tally) {
        self.lines = self.lines.saturating_add(o.lines);
        self.bytes = self.bytes.saturating_add(o.bytes);
    }

    /// The same strings with `prefix_bytes` more text in front of each.
    fn prefixed(self, prefix_bytes: u128) -> Tally {
        Tally {
            lines: self.lines,
            bytes: self
                .bytes
                .saturating_add(self.lines.saturating_mul(prefix_bytes)),
        }
    }

    fn sub(self, o: Tally) -> Tally {
        // A saturated total stays saturated rather than shrinking.
        let sub = |a: u128, b: u128| if a == u128::MAX { a } else { a - b };
        Tally {
            lines: sub(self.lines, o.lines),
            bytes: sub(self.bytes, o.bytes),
        }
    }

    fn estimate(self) -> Estimate {
        Estimate {
            lines: self.lines,
            bytes: self.bytes.saturating_add(self.lines),
        }
    }
}

/// Lines and text bytes of every string over `positions` (one character set
/// per position, odometer order) that comes at or after `start` and has no
/// run of identical characters longer than `max_dupes`.
///
/// Works back from the last position, keeping for each "previous character
/// and its run length" the tally of all valid endings, so the cost is
/// positions x characters x run limit rather than the number of strings.
fn tally_positions(
    positions: &[&[char]],
    start: Option<&[usize]>,
    max_dupes: Option<usize>,
) -> Tally {
    let n = positions.len();
    if n == 0 {
        return Tally::default();
    }
    // A limit at or above the length never filters anything; without one,
    // runs need not be tracked at all.
    let limited = max_dupes.is_some_and(|d| d < n);
    let d = if limited {
        max_dupes.unwrap_or(1).max(1)
    } else {
        1
    };
    let slot = |run: usize| if limited { run } else { 1 };
    let mut chars: Vec<char> = Vec::new();
    for set in positions {
        for &c in set.iter() {
            if !chars.contains(&c) {
                chars.push(c);
            }
        }
    }
    chars.sort_unstable();
    let id = |c: char| chars.binary_search(&c).expect("known character");

    // The start string's prefixes: last character, its run, the text bytes
    // so far, and whether the prefix is still within the run limit.
    struct Prefix {
        last: usize,
        run: usize,
        bytes: u128,
        ok: bool,
    }
    let prefixes: Vec<Prefix> = match start {
        None => Vec::new(),
        Some(si) => {
            let mut out = Vec::with_capacity(n + 1);
            let mut cur = Prefix {
                last: usize::MAX,
                run: 0,
                bytes: 0,
                ok: true,
            };
            for (p, &i) in si.iter().enumerate() {
                out.push(Prefix { ..cur });
                let c = id(positions[p][i]);
                cur.run = if c == cur.last { cur.run + 1 } else { 1 };
                cur.last = c;
                cur.bytes += positions[p][i].len_utf8() as u128;
                cur.ok &= slot(cur.run) <= d;
            }
            out.push(cur);
            out
        }
    };

    // next[c * d + (r - 1)]: endings for positions p+1.. after character c
    // with run r. Past the last position there is exactly one, empty, ending.
    let width = chars.len() * d;
    let mut next = vec![Tally { lines: 1, bytes: 0 }; width];
    let mut total = Tally::default();
    for p in (0..n).rev() {
        // Endings starting at p when the previous character is not repeated.
        let pick = |x: char, run: usize, next: &[Tally]| {
            next[id(x) * d + run - 1].prefixed(x.len_utf8() as u128)
        };
        let mut fresh = Tally::default();
        for &x in positions[p] {
            fresh.add(pick(x, 1, &next));
        }
        if let Some(si) = start {
            // Strings that keep the start's first p characters and put a
            // later character at p.
            let pre = &prefixes[p];
            if pre.ok {
                for &x in &positions[p][si[p] + 1..] {
                    let run = if id(x) == pre.last { pre.run + 1 } else { 1 };
                    if slot(run) <= d {
                        total.add(pick(x, slot(run), &next).prefixed(pre.bytes));
                    }
                }
            }
        } else if p == 0 {
            total = fresh;
        }
        if p == 0 {
            break;
        }
        let mut cur = vec![fresh; width];
        // Without a limit every ending is allowed after any character.
        for &x in positions[p].iter().filter(|_| limited) {
            let c = id(x);
            for r in 1..=d {
                let mut t = fresh.sub(pick(x, 1, &next));
                if r < d {
                    t.add(pick(x, r + 1, &next));
                }
                cur[c * d + r - 1] = t;
            }
        }
        next = cur;
    }
    if let Some(last) = prefixes.last()
        && last.ok
    {
        total.add(Tally {
            lines: 1,
            bytes: last.bytes,
        });
    }
    total
}

/// `b` to the power `e`, saturating at u128::MAX without looping `e` times.
fn saturating_pow(b: u128, e: usize) -> u128 {
    match u32::try_from(e) {
        Ok(e) => b.saturating_pow(e),
        Err(_) if b <= 1 => b,
        Err(_) => u128::MAX,
    }
}

/// Strings over `b` interchangeable characters, by length, counted by the
/// length of their final run. Grown one length at a time, so a whole
/// `min..=max` range costs lengths x run limit.
struct RunCounts {
    b: u128,
    len: usize,
    /// ends[r - 1]: strings of length `len` whose last run is r long.
    ends: Vec<u128>,
}

impl RunCounts {
    fn new(b: u128) -> Self {
        RunCounts {
            b,
            len: 0,
            ends: Vec::new(),
        }
    }

    /// Strings of length `len` with no run longer than `d`. Lengths must be
    /// asked for in increasing order with the same `d`.
    fn tally(&mut self, len: usize, d: usize, set_bytes: u128) -> Tally {
        while self.len < len {
            if self.len > 0 && self.ends.iter().all(|&x| x == u128::MAX) {
                // Saturated: longer strings only stay saturated.
                self.len = len;
                break;
            }
            if self.len == 0 {
                self.ends = vec![0; d];
                self.ends[0] = self.b;
            } else {
                let all = self.ends.iter().fold(0u128, |a, &x| a.saturating_add(x));
                self.ends.rotate_right(1);
                self.ends[0] = all.saturating_mul(self.b.saturating_sub(1));
            }
            self.len += 1;
        }
        let lines = self.ends.iter().fold(0u128, |a, &x| a.saturating_add(x));
        // Every character is equally common at every position, so each
        // appears lines / b times per position.
        let bytes = (lines / self.b)
            .saturating_mul(set_bytes)
            .saturating_mul(len as u128);
        Tally { lines, bytes }
    }
}

/// Lines and bytes of a brute-force job; `start` is from [`brute_start`].
pub fn estimate_brute(
    set: &[char],
    min: usize,
    max: usize,
    start: Option<&[usize]>,
    max_dupes: Option<usize>,
) -> Estimate {
    let b = set.len() as u128;
    let set_bytes = set_bytes(set);
    let mut total = Tally::default();
    if b == 0 {
        return total.estimate();
    }
    if b == 1 {
        // One string per length, up to the run limit. Summed directly, as
        // the range can be too long to walk.
        let lo = min.max(1).max(start.map_or(0, <[usize]>::len)) as u128;
        let hi = max_dupes.map_or(max, |d| max.min(d)) as u128;
        if lo > hi {
            return total.estimate();
        }
        let n = hi - lo + 1;
        // n * (lo + hi) / 2, halving whichever factor is even.
        let sum_len = if n.is_multiple_of(2) {
            (n / 2).saturating_mul(lo + hi)
        } else {
            n.saturating_mul((lo + hi) / 2)
        };
        return Tally {
            lines: n,
            bytes: sum_len.saturating_mul(set_bytes),
        }
        .estimate();
    }
    let mut runs = RunCounts::new(b);
    for len in min.max(1)..=max {
        let from = match start {
            Some(si) if len < si.len() => continue,
            Some(si) if len == si.len() => Some(si),
            _ => None,
        };
        if from.is_some() {
            total.add(tally_positions(&vec![set; len], from, max_dupes));
            continue;
        }
        if let Some(d) = max_dupes.filter(|&d| d < len) {
            total.add(runs.tally(len, d, set_bytes));
            continue;
        }
        // Each position holds every character b^(len-1) times.
        let per_char = saturating_pow(b, len - 1);
        total.add(Tally {
            lines: per_char.saturating_mul(b),
            bytes: per_char
                .saturating_mul(set_bytes)
                .saturating_mul(len as u128),
        });
        if total.lines == u128::MAX && total.bytes == u128::MAX {
            break;
        }
    }
    total.estimate()
}

/// Lines and bytes of a `-t` job; `start` is from [`pattern_start`].
pub fn estimate_pattern(
    positions: &[Vec<char>],
    start: Option<&[usize]>,
    max_dupes: Option<usize>,
) -> Estimate {
    let sets: Vec<&[char]> = positions.iter().map(Vec::as_slice).collect();
    tally_positions(&sets, start, max_dupes).estimate()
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
        let e = estimate_brute(&['a', 'b'], 1, 2, None, None);
        assert_eq!(e.lines, 2 + 4);
        assert_eq!(e.bytes, 2 * 2 + 4 * 3);
    }

    #[test]
    fn estimate_multibyte_bytes() {
        let set: Vec<char> = "aé".chars().collect();
        let mut c = Collect(Vec::new());
        generate_brute(&set, 1, 3, None, None, &mut c).unwrap();
        let real: usize = c.0.iter().map(|l| l.len() + 1).sum();
        let e = estimate_brute(&set, 1, 3, None, None);
        assert_eq!(e.lines, c.0.len() as u128);
        assert_eq!(e.bytes, real as u128);

        let pos = pattern_positions("é%ü");
        let mut c = Collect(Vec::new());
        generate_pattern(&pos, None, None, &mut c).unwrap();
        let real: usize = c.0.iter().map(|l| l.len() + 1).sum();
        assert_eq!(estimate_pattern(&pos, None, None).bytes, real as u128);
    }

    fn tally_of(lines: &[String]) -> Estimate {
        Estimate {
            lines: lines.len() as u128,
            bytes: lines.iter().map(|l| l.len() as u128 + 1).sum(),
        }
    }

    /// Every start string and run limit over small inputs: the estimate must
    /// match what is generated.
    #[test]
    fn estimate_matches_output_with_start_and_dupes() {
        for set in ["a", "ab", "aé€"] {
            let set: Vec<char> = set.chars().collect();
            for (min, max) in [(1, 1), (1, 3), (2, 4), (3, 3)] {
                let mut starts: Vec<Option<String>> = vec![None];
                let mut all = Collect(Vec::new());
                generate_brute(&set, min, max, None, None, &mut all).unwrap();
                starts.extend(all.0.into_iter().map(Some));
                for start in &starts {
                    for dupes in [None, Some(1), Some(2), Some(3)] {
                        let mut c = Collect(Vec::new());
                        generate_brute(&set, min, max, start.as_deref(), dupes, &mut c).unwrap();
                        let si = super::brute_start(&set, min, max, start.as_deref()).unwrap();
                        let e = estimate_brute(&set, min, max, si.as_deref(), dupes);
                        assert_eq!(e, tally_of(&c.0), "{set:?} {min} {max} {start:?} {dupes:?}");
                    }
                }
            }
        }
        for pattern in ["a@a", "@a@", "aa,", "é%é", "x"] {
            let pos = pattern_positions_with(pattern, &['a', 'b', 'é']);
            let mut all = Collect(Vec::new());
            generate_pattern(&pos, None, None, &mut all).unwrap();
            let mut starts: Vec<Option<String>> = vec![None];
            starts.extend(all.0.into_iter().map(Some));
            for start in &starts {
                for dupes in [None, Some(1), Some(2)] {
                    let mut c = Collect(Vec::new());
                    generate_pattern(&pos, start.as_deref(), dupes, &mut c).unwrap();
                    let si = pattern_start(&pos, start.as_deref()).unwrap();
                    let e = estimate_pattern(&pos, si.as_deref(), dupes);
                    assert_eq!(e, tally_of(&c.0), "{pattern} {start:?} {dupes:?}");
                }
            }
        }
    }

    #[test]
    fn estimate_with_dupes_scales_to_long_lengths() {
        // Only abab... and baba... survive a limit of 1.
        let e = estimate_brute(&['a', 'b'], 1, 100_000, None, Some(1));
        assert_eq!(e.lines, 200_000);
        let e = estimate_brute(&['a', 'b'], 1, 100_000, Some(&[1, 0]), Some(1));
        assert_eq!(e.lines, 1 + 2 * 99_998);
    }

    #[test]
    fn symbols_placeholder() {
        let pos = pattern_positions("^");
        assert_eq!(pos[0].len(), SYMBOLS.len());
        assert_eq!(pos[0].first(), Some(&'!'));
        assert_eq!(pos[0].last(), Some(&'~'));
        assert_eq!(estimate_pattern(&pos, None, None).lines, 32);
    }

    #[test]
    fn brute_zero_min_is_the_same_as_one() {
        assert_eq!(run_brute("ab", 0, 2), run_brute("ab", 1, 2));
        assert_eq!(
            estimate_brute(&['a', 'b'], 0, 2, None, None),
            estimate_brute(&['a', 'b'], 1, 2, None, None)
        );
    }

    #[test]
    fn empty_inputs_produce_nothing() {
        let mut c = Collect(Vec::new());
        generate_pattern(&[], None, None, &mut c).unwrap();
        generate_permute(&[], &mut c).unwrap();
        assert!(c.0.is_empty());
        let none = Estimate { lines: 0, bytes: 0 };
        assert_eq!(estimate_pattern(&[], None, None), none);
        assert_eq!(estimate_brute(&[], 1, 3, None, Some(1)), none);
        assert!(generate_brute(&[], 1, 1, None, None, &mut c).is_err());
        assert!(pattern_start(&[vec![]], None).is_err());
    }

    /// A sink whose writes fail after `ok` lines.
    struct FailAfter(usize);
    impl LineSink for FailAfter {
        fn write_line(&mut self, _line: &str) -> io::Result<()> {
            if self.0 == 0 {
                return Err(io::Error::other("disk full"));
            }
            self.0 -= 1;
            Ok(())
        }
    }

    #[test]
    fn write_errors_stop_generation() {
        let words = vec!["a".to_string(), "b".to_string()];
        for ok in [0, 1] {
            let pos = pattern_positions("%");
            assert!(generate_pattern(&pos, None, None, &mut FailAfter(ok)).is_err());
            assert!(generate_permute(&words, &mut FailAfter(ok)).is_err());
            assert!(generate_brute(&['a', 'b'], 1, 1, None, None, &mut FailAfter(ok)).is_err());
        }
        let pos = pattern_positions("%");
        let mut c = Collect(Vec::new());
        assert!(generate_pattern(&pos, Some("x"), None, &mut c).is_err());
        assert!(c.0.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn split_sink_reports_write_errors() {
        let base = std::env::temp_dir().join(format!("crunch-rs-unit-{}-full", std::process::id()));
        let base = base.to_str().unwrap().to_string();
        let first = format!("{base}.001");
        std::os::unix::fs::symlink("/dev/full", &first).unwrap();
        // The buffered line only fails when the first file is closed, either
        // on rollover or at the end.
        let mut sink = SplitSink::new(&base, Some(1), None);
        sink.write_line("a").unwrap();
        let err = sink.write_line("b").unwrap_err();
        let _ = std::fs::remove_file(format!("{base}.002"));
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        let mut sink = SplitSink::new(&base, Some(5), None);
        sink.write_line("a").unwrap();
        assert!(sink.finish().is_err());
        // A line bigger than the buffer fails on the write itself.
        let mut sink = SplitSink::new(&base, None, Some(1 << 20));
        assert!(sink.write_line(&"x".repeat(1 << 16)).is_err());
        std::fs::remove_file(&first).unwrap();
    }

    #[test]
    fn lengths_beyond_memory_are_errors() {
        let mut c = Collect(Vec::new());
        let limit = isize::MAX as usize / std::mem::size_of::<usize>();
        // Too long to address: rejected before generating anything.
        let err = generate_brute(&['a'], limit + 1, limit + 1, None, None, &mut c).unwrap_err();
        assert!(err.to_string().contains("too long"), "{err}");
        // Addressable, but no machine has that much memory.
        let err = generate_brute(&['a'], limit, limit, None, None, &mut c).unwrap_err();
        assert!(err.to_string().contains("too long"), "{err}");
        assert!(c.0.is_empty());
    }

    #[test]
    fn saturating_pow_handles_huge_exponents() {
        assert_eq!(saturating_pow(3, 4), 81);
        assert_eq!(saturating_pow(5, 0), 1);
        assert_eq!(saturating_pow(2, 200), u128::MAX);
        assert_eq!(saturating_pow(1, usize::MAX), 1);
        assert_eq!(saturating_pow(0, usize::MAX), 0);
        assert_eq!(saturating_pow(2, usize::MAX), u128::MAX);
    }

    /// Records the size of every write that reaches it.
    struct Chunks(std::rc::Rc<std::cell::RefCell<Vec<Vec<u8>>>>);
    impl Write for Chunks {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().push(buf.to_vec());
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn buffered_writes_end_on_whole_lines() {
        // What reaches the file when a run is killed is whatever the buffer
        // has written so far: it must never stop inside a line.
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut sink = SingleSink::with_capacity(16, Chunks(seen.clone()));
        for line in [
            "x".repeat(16),
            "y".repeat(3),
            "z".repeat(20),
            "w".repeat(15),
        ] {
            sink.write_line(&line).unwrap();
        }
        sink.finish().unwrap();
        let seen = seen.borrow();
        assert!(seen.iter().all(|c| c.ends_with(b"\n")), "{seen:?}");
        let all: Vec<u8> = seen.concat();
        assert_eq!(all.iter().filter(|&&b| b == b'\n').count(), 4);
    }

    /// A writer that is always out of space.
    struct Full;
    impl Write for Full {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        }
    }

    #[test]
    fn single_sink_reports_write_errors() {
        // Short lines fail once the buffer has to be emptied; a line longer
        // than the buffer fails straight away.
        let mut sink = SingleSink::with_capacity(4, Full);
        sink.write_line("ab").unwrap();
        let err = sink.write_line("cd").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        let mut sink = SingleSink::with_capacity(4, Full);
        assert!(sink.write_line("abcdef").is_err());
        let mut sink = SingleSink::with_capacity(4, Full);
        sink.write_line("a").unwrap();
        assert!(sink.finish().is_err());
        // Nothing buffered: the destination's own flush error still counts.
        assert!(SingleSink::with_capacity(4, Full).finish().is_err());
    }

    /// Asks to stop once it holds `limit` lines.
    struct StopAfter(Vec<String>, usize);
    impl LineSink for StopAfter {
        fn write_line(&mut self, line: &str) -> io::Result<()> {
            self.0.push(line.to_string());
            Ok(())
        }
        fn stop_requested(&self) -> bool {
            self.0.len() >= self.1
        }
    }

    #[test]
    fn stop_requests_end_generation_between_lines() {
        let words: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let pos = pattern_positions("%%");
        type Run<'a> = &'a dyn Fn(&mut StopAfter) -> io::Result<()>;
        let runs: [(Run, &[&str]); 3] = [
            (
                &|s| generate_brute(&['a', 'b'], 1, 3, None, None, s),
                &["a", "b"],
            ),
            (&|s| generate_pattern(&pos, None, None, s), &["00", "01"]),
            (&|s| generate_permute(&words, s), &["abc", "bac"]),
        ];
        for (run, want) in runs {
            let mut sink = StopAfter(Vec::new(), 2);
            let err = run(&mut sink).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::Interrupted);
            assert_eq!(sink.0, want);
        }
        // Lines skipped by -d still check: `ab -d 1` writes only two lines
        // per length, so a stop must not wait for the next written one.
        let mut sink = StopAfter(Vec::new(), 4);
        let err = generate_brute(&['a', 'b'], 1, 200, None, Some(1), &mut sink).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert_eq!(sink.0, ["a", "b", "ab", "ba"]);
    }

    #[test]
    fn default_finish_succeeds() {
        assert!(Collect(Vec::new()).finish().is_ok());
    }

    #[test]
    fn pattern_start_errors_name_the_problem() {
        let pos = pattern_positions("a%");
        let err = pattern_start(&pos, Some("a")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("length 1"), "{err}");
        let err = pattern_start(&pos, Some("ax")).unwrap_err();
        assert!(err.to_string().contains("position 2"), "{err}");
        assert_eq!(pattern_start(&pos, Some("a7")).unwrap(), Some(vec![0, 7]));
    }

    #[test]
    fn size_parsing_edge_cases() {
        assert_eq!(parse_size(" 5 MB ").unwrap(), 5_000_000);
        assert_eq!(parse_size("7b").unwrap(), 7);
        for bad in ["", "kb", "-1", "1.5mb", "5tb"] {
            assert!(parse_size(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn split_file_bounds() {
        // Upper bounds for 10 lines of 3 bytes split by 4 lines and/or 9
        // bytes (the real counts are 3, 4 and 4).
        assert_eq!(max_split_files(10, 30, 3, Some(4), None), 3);
        assert_eq!(max_split_files(10, 30, 3, None, Some(9)), 5);
        assert_eq!(max_split_files(10, 30, 3, Some(4), Some(9)), 7);
        // Lines longer than the size limit: one line per file at most.
        assert_eq!(max_split_files(10, 30, 3, None, Some(1)), 10);
        assert_eq!(max_split_files(0, 0, 1, Some(1), None), 0);
        assert_eq!(
            max_split_files(u128::MAX, u128::MAX, 2, Some(1), Some(1)),
            u128::MAX
        );
    }

    #[test]
    fn estimate_saturates_instead_of_overflowing() {
        let set: Vec<char> = LOWER.chars().collect();
        let e = estimate_brute(&set, 1, 60, None, Some(2));
        assert_eq!(
            e,
            Estimate {
                lines: u128::MAX,
                bytes: u128::MAX
            }
        );
        let e = estimate_brute(&set, 60, 60, Some(&[25; 60]), Some(60));
        assert_eq!(e.lines, 1);
        // The run-limited count from a start string saturates too.
        let start: Vec<usize> = (0..60).map(|i| i % 2).collect();
        let e = estimate_brute(&set, 60, 60, Some(&start), Some(2));
        assert_eq!(
            e,
            Estimate {
                lines: u128::MAX,
                bytes: u128::MAX
            }
        );
        let e = estimate_permute(&vec!["ab".to_string(); 40]);
        assert_eq!(e.lines, u128::MAX);
    }

    #[test]
    fn estimate_pattern_counts() {
        let e = estimate_pattern(&pattern_positions("%@"), None, None);
        assert_eq!(e.lines, 260);
    }

    #[test]
    fn estimate_permute_counts() {
        let words = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        assert_eq!(estimate_permute(&words).lines, 6);
    }
}
