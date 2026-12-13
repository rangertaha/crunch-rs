//! Streaming wordlist generation.

use std::io::{self, Write};

pub const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
pub const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const DIGITS: &str = "0123456789";
/// The symbols `^` stands for, in crunch's order (ending in a space).
pub const SYMBOLS: &str = "!@#$%^&*()-_+=~`[]{}|\\:;\"'<>,.?/ ";

/// Where generated lines are written. A sink may split output across several
/// files once a line or byte budget is reached.
pub trait LineSink {
    fn write_line(&mut self, line: &str) -> io::Result<()>;

    /// Flush buffered output so write errors are reported, not lost on drop.
    fn finish(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Flush what was written when a run stops early, leaving the output as
    /// it is for `-r` to continue (no renaming or compressing). Defaults to
    /// [`LineSink::finish`].
    fn suspend(&mut self) -> io::Result<()> {
        self.finish()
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

/// crunch's `-o START`: lines go to a working file named `START`, which is
/// renamed `<first line>-<last line>.txt` once it holds `max_lines` lines or
/// the next line would take it past `max_bytes` bytes, and at the end. A run
/// stopped early leaves its last part in `START`, to be continued with `-r`.
pub struct ChunkSink {
    work: std::path::PathBuf,
    max_lines: Option<u64>,
    max_bytes: Option<u64>,
    current: Option<io::BufWriter<std::fs::File>>,
    first: String,
    last: String,
    lines: u64,
    bytes: u64,
    on_close: Option<OnClose>,
    scratch: Vec<u8>,
}

type OnClose = Box<dyn FnMut(&std::path::Path) -> io::Result<()>>;

impl ChunkSink {
    /// `work` is the working file; finished parts go next to it.
    pub fn new(
        work: impl AsRef<std::path::Path>,
        max_lines: Option<u64>,
        max_bytes: Option<u64>,
    ) -> Self {
        ChunkSink {
            work: work.as_ref().to_path_buf(),
            max_lines,
            max_bytes,
            current: None,
            first: String::new(),
            last: String::new(),
            lines: 0,
            bytes: 0,
            on_close: None,
            scratch: Vec::new(),
        }
    }

    /// Call `f` with each finished part once it has its final name (to
    /// compress it, say).
    pub fn on_close(mut self, f: impl FnMut(&std::path::Path) -> io::Result<()> + 'static) -> Self {
        self.on_close = Some(Box::new(f));
        self
    }

    /// Carry on with a working file that already holds `lines` lines and
    /// `bytes` bytes, from `first` to `last`, opened for appending.
    pub fn resume(
        mut self,
        file: std::fs::File,
        first: String,
        last: String,
        lines: u64,
        bytes: u64,
    ) -> Self {
        self.current = Some(io::BufWriter::new(file));
        self.first = first;
        self.last = last;
        self.lines = lines;
        self.bytes = bytes;
        self
    }

    fn rollover_needed(&self, line_len: u64) -> bool {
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

    fn error(&self, what: &str, e: io::Error) -> io::Error {
        let shown = self.work.display();
        io::Error::new(e.kind(), format!("cannot {what} {shown}: {e}"))
    }

    /// Flush and rename the working file, then hand it to `on_close`.
    fn close_part(&mut self) -> io::Result<()> {
        let Some(mut w) = self.current.take() else {
            return Ok(());
        };
        w.flush().map_err(|e| self.error("write to", e))?;
        drop(w);
        let dest = self
            .work
            .with_file_name(chunk_name(&self.first, &self.last));
        std::fs::rename(&self.work, &dest).map_err(|e| {
            let (from, to) = (self.work.display(), dest.display());
            io::Error::new(e.kind(), format!("cannot rename {from} to {to}: {e}"))
        })?;
        match self.on_close.as_mut() {
            Some(f) => f(&dest),
            None => Ok(()),
        }
    }

    fn open_part(&mut self, first: &str) -> io::Result<()> {
        let file = std::fs::File::create(&self.work).map_err(|e| self.error("create", e))?;
        self.current = Some(io::BufWriter::new(file));
        self.first = first.to_string();
        self.lines = 0;
        self.bytes = 0;
        Ok(())
    }
}

/// The name crunch gives a finished `-o START` part: its first and last
/// lines joined by `-`, with `.txt`. A `/` in a line would make a path, so
/// it is written as `%2F`.
pub fn chunk_name(first: &str, last: &str) -> String {
    format!("{first}-{last}.txt").replace('/', "%2F")
}

impl LineSink for ChunkSink {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let len = line.len() as u64 + 1;
        if self.current.is_some() && self.rollover_needed(len) {
            self.close_part()?;
        }
        if self.current.is_none() {
            self.open_part(line)?;
        }
        let w = self.current.as_mut().expect("writer open");
        let result = write_whole_line(w, &mut self.scratch, line);
        result.map_err(|e| self.error("write to", e))?;
        self.last.clear();
        self.last.push_str(line);
        self.lines += 1;
        self.bytes += len;
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        self.close_part()
    }

    fn suspend(&mut self) -> io::Result<()> {
        match self.current.as_mut() {
            Some(w) => w.flush().map_err(|e| self.error("write to", e)),
            None => Ok(()),
        }
    }
}

/// The compressors crunch's `-z` runs on each finished output file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    Gzip,
    Bzip2,
    Lzma,
    SevenZip,
}

/// Compress `path` with the external program for `how`, run in the file's
/// own directory. gzip, bzip2 and lzma (xz) replace the file with `.gz`,
/// `.bz2` or `.lzma`; 7z writes `.7z` next to it and keeps the file, as with
/// crunch.
pub fn compress(path: &std::path::Path, how: Compression) -> io::Result<()> {
    use std::process::{Command, Stdio};
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => std::path::Path::new("."),
    };
    let name = path.file_name().unwrap_or(path.as_os_str());
    let mut cmd;
    match how {
        Compression::Gzip => {
            cmd = Command::new("gzip");
            cmd.args(["-f", "--"]).arg(name);
        }
        Compression::Bzip2 => {
            cmd = Command::new("bzip2");
            cmd.args(["-f", "--"]).arg(name);
        }
        Compression::Lzma => {
            cmd = Command::new("xz");
            cmd.args(["--format=lzma", "-f", "--"]).arg(name);
        }
        Compression::SevenZip => {
            let mut archive = name.to_os_string();
            archive.push(".7z");
            // 7z would add to an existing archive rather than replace it.
            match std::fs::remove_file(dir.join(&archive)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            cmd = Command::new("7z");
            cmd.args(["a", "-y", "-bd", "--"]).arg(archive).arg(name);
        }
    }
    let program = cmd.get_program().to_string_lossy().into_owned();
    let shown = path.display();
    let out = cmd
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| {
            let msg = format!("cannot run {program} to compress {shown}: {e}");
            io::Error::new(e.kind(), msg)
        })?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(io::Error::other(format!(
        "{program} could not compress {shown} ({}): {}",
        out.status,
        err.trim()
    )))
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

/// The placeholders of a `-t` pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// `@`
    Lower,
    /// `,`
    Upper,
    /// `%`
    Digit,
    /// `^`
    Symbol,
}

impl Class {
    /// The class a pattern character stands for, if it is a placeholder.
    pub fn of(c: char) -> Option<Class> {
        match c {
            '@' => Some(Class::Lower),
            ',' => Some(Class::Upper),
            '%' => Some(Class::Digit),
            '^' => Some(Class::Symbol),
            _ => None,
        }
    }

    /// The order crunch takes charsets in: `@`, `,`, `%`, `^`.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// The characters each placeholder stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Charsets(pub [Vec<char>; 4]);

impl Default for Charsets {
    fn default() -> Self {
        Charsets([LOWER, UPPER, DIGITS, SYMBOLS].map(|s| s.chars().collect()))
    }
}

impl Charsets {
    pub fn get(&self, class: Class) -> &[char] {
        &self.0[class.index()]
    }
}

/// The class of each position of a `-t` pattern, `None` for a literal. A
/// placeholder is literal where `literal` (crunch's `-l`) has the same
/// character at the same position.
pub fn pattern_classes(pattern: &str, literal: Option<&str>) -> Vec<Option<Class>> {
    let mut lit = literal.map(str::chars);
    pattern
        .chars()
        .map(|c| {
            let same = lit.as_mut().and_then(Iterator::next) == Some(c);
            Class::of(c).filter(|_| !same)
        })
        .collect()
}

/// Turn a `-t` pattern into per-position character sets. A literal becomes a
/// single-element set.
pub fn pattern_positions_in(
    pattern: &str,
    literal: Option<&str>,
    sets: &Charsets,
) -> Vec<Vec<char>> {
    pattern
        .chars()
        .zip(pattern_classes(pattern, literal))
        .map(|(c, class)| class.map_or_else(|| vec![c], |k| sets.get(k).to_vec()))
        .collect()
}

/// [`pattern_positions_in`] with the default charsets.
pub fn pattern_positions(pattern: &str) -> Vec<Vec<char>> {
    pattern_positions_in(pattern, None, &Charsets::default())
}

/// Like [`pattern_positions`], with `@` standing for `lower` instead of a-z.
pub fn pattern_positions_with(pattern: &str, lower: &[char]) -> Vec<Vec<char>> {
    let mut sets = Charsets::default();
    sets.0[0] = lower.to_vec();
    pattern_positions_in(pattern, None, &sets)
}

/// True when every run of identical characters in `s` is within its limit.
/// `limit(p)` is the limit at position `p` (`None` for no limit); a run may
/// be no longer than the smallest limit of the positions it covers, so a run
/// that crosses an unlimited position (a literal in a pattern, say) is still
/// held to the limits of the others.
fn runs_ok(s: &str, limit: impl Fn(usize) -> Option<usize>) -> bool {
    let mut run = 0usize;
    let mut least = usize::MAX;
    let mut prev = None;
    for (p, ch) in s.chars().enumerate() {
        let l = limit(p).unwrap_or(usize::MAX);
        if Some(ch) == prev {
            run += 1;
            least = least.min(l);
        } else {
            run = 1;
            least = l;
            prev = Some(ch);
        }
        if run > least {
            return false;
        }
    }
    true
}

/// The limit at position `p` of a per-position list; missing entries have
/// none.
fn limit_at(limits: &[Option<usize>], p: usize) -> Option<usize> {
    limits.get(p).copied().flatten()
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

/// `s` as charset indices; `what` names it in errors ("start", "end").
pub fn charset_indices(s: &str, set: &[char], what: &str) -> io::Result<Vec<usize>> {
    s.chars()
        .map(|c| {
            set.iter()
                .position(|&x| x == c)
                .ok_or_else(|| invalid(format!("{what} character {c:?} is not in the charset")))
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
    let idx = charset_indices(s, set, "start")?;
    if idx.len() < min || idx.len() > max {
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
            if runs_ok(&line, |_| max_dupes) {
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
    start
        .map(|s| pattern_indices(positions, s, "start"))
        .transpose()
}

/// `s` as indices into each pattern position's character set; `what` names
/// it in errors ("start", "end").
pub fn pattern_indices(positions: &[Vec<char>], s: &str, what: &str) -> io::Result<Vec<usize>> {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() != positions.len() {
        return Err(invalid(format!(
            "{what} string length {} does not match the pattern length {}",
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
                    "{what} character {c:?} does not match the pattern at position {}",
                    p + 1
                ))
            })
        })
        .collect()
}

/// True when every run of identical characters in `line` is within the
/// per-position `limits` (see [`generate_pattern`]).
pub fn within_limits(line: &str, limits: &[Option<usize>]) -> bool {
    runs_ok(line, |p| limit_at(limits, p))
}

/// Generate every string matching a `-t` pattern, optionally beginning at
/// `start`, which must itself match the pattern. `limits` holds the run limit
/// of each position (see [`runs_ok`]); missing entries have none.
pub fn generate_pattern(
    positions: &[Vec<char>],
    start: Option<&str>,
    limits: &[Option<usize>],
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
        if runs_ok(&s, |p| limit_at(limits, p)) {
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

/// Generate all permutations of the given words, concatenated, in crunch's
/// order: the words sorted bytewise, then every ordering of their positions
/// in lexicographic order. Equal words are not merged, so they give
/// repeated lines, as in crunch.
pub fn generate_permute(words: &[String], sink: &mut dyn LineSink) -> io::Result<()> {
    let n = words.len();
    if n == 0 {
        return Ok(());
    }
    let mut sorted: Vec<&str> = words.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let mut a: Vec<usize> = (0..n).collect();
    let mut line = String::new();
    loop {
        check_stop(sink)?;
        line.clear();
        line.extend(a.iter().map(|&i| sorted[i]));
        sink.write_line(&line)?;
        if !next_permutation(&mut a) {
            return Ok(());
        }
    }
}

/// Rearrange `a` into the next permutation in lexicographic order. Returns
/// false once `a` is the last one.
fn next_permutation(a: &mut [usize]) -> bool {
    let Some(i) = a.windows(2).rposition(|w| w[0] < w[1]) else {
        return false;
    };
    let j = a
        .iter()
        .rposition(|&x| x > a[i])
        .expect("a[i + 1] is larger");
    a.swap(i, j);
    a[i + 1..].reverse();
    true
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
/// per position, odometer order) that comes at or after `start` and whose
/// runs of identical characters are within `limits` (see [`runs_ok`]).
///
/// Works back from the last position, keeping for each state of the run in
/// progress (its character, its length and the smallest limit it has met)
/// the tally of all valid endings, so the cost is positions x characters x
/// run states rather than the number of strings.
fn tally_positions(
    positions: &[&[char]],
    start: Option<&[usize]>,
    limits: &[Option<usize>],
) -> Tally {
    let n = positions.len();
    if n == 0 {
        return Tally::default();
    }
    // A limit at or above the length never filters anything.
    let limit = |p: usize| limit_at(limits, p).filter(|&l| l < n);
    let mut least: Vec<usize> = (0..n).filter_map(limit).collect();
    least.sort_unstable();
    least.dedup();
    // Run lengths are tracked up to one past the largest limit; longer runs
    // only pass where there is no limit at all.
    let cap = least.last().map_or(1, |&l| l + 1);
    if (0..n).any(|p| limit(p).is_none()) {
        least.push(usize::MAX);
    }
    let lim = |p: usize| limit(p).unwrap_or(usize::MAX);
    let li = |l: usize| least.binary_search(&l).expect("known limit");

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

    // A run state: character, run length (up to `cap`), smallest limit.
    type Run = (usize, usize, usize);
    // The state after putting character `x` at `p`, or None if that breaks
    // a limit.
    let step = |prev: Option<Run>, x: usize, p: usize| -> Option<Run> {
        match prev {
            Some((c, r, l)) if c == x => {
                let l = least[l].min(lim(p));
                (r < l).then(|| (c, (r + 1).min(cap), li(l)))
            }
            _ => Some((x, 1, li(lim(p)))),
        }
    };
    let states = least.len();
    let key = |(c, r, l): Run| (c * cap + r - 1) * states + l;

    // The start string's prefixes: the run state, the text bytes so far, and
    // whether the prefix is still within the limits.
    #[derive(Clone, Copy)]
    struct Prefix {
        run: Option<Run>,
        bytes: u128,
        ok: bool,
    }
    let prefixes: Vec<Prefix> = match start {
        None => Vec::new(),
        Some(si) => {
            let mut out = Vec::with_capacity(n + 1);
            let mut cur = Prefix {
                run: None,
                bytes: 0,
                ok: true,
            };
            for (p, &i) in si.iter().enumerate() {
                out.push(cur);
                let x = positions[p][i];
                cur.run = step(cur.run, id(x), p);
                cur.ok &= cur.run.is_some();
                cur.bytes += x.len_utf8() as u128;
            }
            out.push(cur);
            out
        }
    };

    // next[key(run)]: endings for positions p+1.. after the run state `run`
    // at p. Past the last position there is exactly one, empty, ending.
    let width = chars.len() * cap * states;
    let mut next = vec![Tally { lines: 1, bytes: 0 }; width];
    let mut total = Tally::default();
    for p in (0..n).rev() {
        let pick =
            |run: Run, x: char, next: &[Tally]| next[key(run)].prefixed(x.len_utf8() as u128);
        // Endings starting at p when x starts a new run.
        let new_run =
            |x: char, next: &[Tally]| pick(step(None, id(x), p).expect("a new run"), x, next);
        let mut fresh = Tally::default();
        for &x in positions[p] {
            fresh.add(new_run(x, &next));
        }
        if let Some(si) = start {
            // Strings that keep the start's first p characters and put a
            // later character at p.
            let pre = prefixes[p];
            if pre.ok {
                for &x in &positions[p][si[p] + 1..] {
                    if let Some(run) = step(pre.run, id(x), p) {
                        total.add(pick(run, x, &next).prefixed(pre.bytes));
                    }
                }
            }
        } else if p == 0 {
            total = fresh;
        }
        if p == 0 {
            break;
        }
        // After a character that p does not offer, every x starts a new run.
        let mut cur = vec![fresh; width];
        for &x in positions[p] {
            let c = id(x);
            let without = fresh.sub(new_run(x, &next));
            for r in 1..=cap {
                for l in 0..states {
                    let mut t = without;
                    if let Some(run) = step(Some((c, r, l)), c, p) {
                        t.add(pick(run, x, &next));
                    }
                    cur[key((c, r, l))] = t;
                }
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

/// [`tally_positions`] from `start` up to and including `end`, which must
/// not come before `start`.
fn tally_between(
    positions: &[&[char]],
    start: Option<&[usize]>,
    end: Option<&[usize]>,
    limits: &[Option<usize>],
) -> Tally {
    let mut total = tally_positions(positions, start, limits);
    if let Some(end) = end {
        // Everything from `end` on, less `end` itself.
        total = total.sub(tally_positions(positions, Some(end), limits));
        let line: String = end
            .iter()
            .enumerate()
            .map(|(p, &i)| positions[p][i])
            .collect();
        if runs_ok(&line, |p| limit_at(limits, p)) {
            total.add(Tally {
                lines: 1,
                bytes: line.len() as u128,
            });
        }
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
/// `end`, the last line as charset indices, is `max` long and does not come
/// before `start`.
pub fn estimate_brute(
    set: &[char],
    min: usize,
    max: usize,
    start: Option<&[usize]>,
    end: Option<&[usize]>,
    max_dupes: Option<usize>,
) -> Estimate {
    let b = set.len() as u128;
    let set_bytes = set_bytes(set);
    let mut total = Tally::default();
    if b == 0 {
        return total.estimate();
    }
    // Length 0 is the empty line, when the start string does not skip it.
    if min == 0 && start.is_none_or(<[usize]>::is_empty) {
        total.add(Tally { lines: 1, bytes: 0 });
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
        total.add(Tally {
            lines: n,
            bytes: sum_len.saturating_mul(set_bytes),
        });
        return total.estimate();
    }
    let mut runs = RunCounts::new(b);
    for len in min.max(1)..=max {
        let from = match start {
            Some(si) if len < si.len() => continue,
            Some(si) if len == si.len() => Some(si),
            _ => None,
        };
        let to = end.filter(|e| e.len() == len);
        if from.is_some() || to.is_some() {
            let limits = vec![max_dupes; len];
            total.add(tally_between(&vec![set; len], from, to, &limits));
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

/// Lines and bytes of a `-t` job; `start` and `end` are from
/// [`pattern_start`], and `end` does not come before `start`. `limits` is as
/// for [`generate_pattern`].
pub fn estimate_pattern(
    positions: &[Vec<char>],
    start: Option<&[usize]>,
    end: Option<&[usize]>,
    limits: &[Option<usize>],
) -> Estimate {
    let sets: Vec<&[char]> = positions.iter().map(Vec::as_slice).collect();
    tally_between(&sets, start, end, limits).estimate()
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
        generate_pattern(&pos, None, &[], &mut c).unwrap();
        assert_eq!(c.0.len(), 10 * 26);
        assert_eq!(c.0[0], "0a");
        assert_eq!(c.0.last().unwrap(), "9z");
    }

    #[test]
    fn literal_mask_marks_matching_placeholders() {
        use Class::*;
        assert_eq!(
            pattern_classes("a@%", None),
            [None, Some(Lower), Some(Digit)]
        );
        assert_eq!(
            pattern_classes("a@%", Some("a@a")),
            [None, None, Some(Digit)]
        );
        assert_eq!(
            pattern_classes("a@%", Some("a%a")),
            [None, Some(Lower), Some(Digit)]
        );
        assert_eq!(pattern_classes(",^", Some(",^")), [None, None]);
        // A shorter mask leaves the rest as placeholders.
        assert_eq!(pattern_classes("@@", Some("@")), [None, Some(Lower)]);
        let pos = pattern_positions_in("@x", Some("@x"), &Charsets::default());
        assert_eq!(pos, [vec!['@'], vec!['x']]);
    }

    #[test]
    fn pattern_literals() {
        let pos = pattern_positions("pass%");
        let mut c = Collect(Vec::new());
        generate_pattern(&pos, None, &[], &mut c).unwrap();
        assert_eq!(c.0.len(), 10);
        assert_eq!(c.0[0], "pass0");
        assert_eq!(c.0[9], "pass9");
    }

    #[test]
    fn permute_three() {
        let words = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let mut c = Collect(Vec::new());
        generate_permute(&words, &mut c).unwrap();
        assert_eq!(c.0, vec!["abc", "acb", "bac", "bca", "cab", "cba"]);
    }

    #[test]
    fn permute_sorts_by_bytes_and_keeps_repeats() {
        // crunch's order: the items sorted bytewise, then every ordering of
        // their positions in turn, so equal items give repeated lines.
        let words: Vec<String> = ["dog", "Cat", "bird"].map(String::from).to_vec();
        let mut c = Collect(Vec::new());
        generate_permute(&words, &mut c).unwrap();
        assert_eq!(
            c.0,
            [
                "Catbirddog",
                "Catdogbird",
                "birdCatdog",
                "birddogCat",
                "dogCatbird",
                "dogbirdCat"
            ]
        );
        let chars: Vec<String> = ["a", "a", "b"].map(String::from).to_vec();
        let mut c = Collect(Vec::new());
        generate_permute(&chars, &mut c).unwrap();
        assert_eq!(c.0, ["aab", "aba", "aab", "aba", "baa", "baa"]);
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
        let e = estimate_brute(&['a', 'b'], 1, 2, None, None, None);
        assert_eq!(e.lines, 2 + 4);
        assert_eq!(e.bytes, 2 * 2 + 4 * 3);
    }

    #[test]
    fn estimate_multibyte_bytes() {
        let set: Vec<char> = "aé".chars().collect();
        let mut c = Collect(Vec::new());
        generate_brute(&set, 1, 3, None, None, &mut c).unwrap();
        let real: usize = c.0.iter().map(|l| l.len() + 1).sum();
        let e = estimate_brute(&set, 1, 3, None, None, None);
        assert_eq!(e.lines, c.0.len() as u128);
        assert_eq!(e.bytes, real as u128);

        let pos = pattern_positions("é%ü");
        let mut c = Collect(Vec::new());
        generate_pattern(&pos, None, &[], &mut c).unwrap();
        let real: usize = c.0.iter().map(|l| l.len() + 1).sum();
        assert_eq!(estimate_pattern(&pos, None, None, &[]).bytes, real as u128);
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
            for (min, max) in [(0, 2), (1, 1), (1, 3), (2, 4), (3, 3)] {
                let mut starts: Vec<Option<String>> = vec![None];
                let mut all = Collect(Vec::new());
                generate_brute(&set, min, max, None, None, &mut all).unwrap();
                starts.extend(all.0.into_iter().map(Some));
                for start in &starts {
                    for dupes in [None, Some(1), Some(2), Some(3)] {
                        let mut c = Collect(Vec::new());
                        generate_brute(&set, min, max, start.as_deref(), dupes, &mut c).unwrap();
                        let si = super::brute_start(&set, min, max, start.as_deref()).unwrap();
                        let e = estimate_brute(&set, min, max, si.as_deref(), None, dupes);
                        assert_eq!(e, tally_of(&c.0), "{set:?} {min} {max} {start:?} {dupes:?}");
                    }
                }
            }
        }
        for pattern in ["a@a", "@a@", "aa,", "é%é", "x"] {
            let pos = pattern_positions_with(pattern, &['a', 'b', 'é']);
            let mut all = Collect(Vec::new());
            generate_pattern(&pos, None, &[], &mut all).unwrap();
            let mut starts: Vec<Option<String>> = vec![None];
            starts.extend(all.0.into_iter().map(Some));
            for start in &starts {
                for dupes in [None, Some(1), Some(2)] {
                    let mut c = Collect(Vec::new());
                    let limits = vec![dupes; pos.len()];
                    generate_pattern(&pos, start.as_deref(), &limits, &mut c).unwrap();
                    let si = pattern_start(&pos, start.as_deref()).unwrap();
                    let e = estimate_pattern(&pos, si.as_deref(), None, &limits);
                    assert_eq!(e, tally_of(&c.0), "{pattern} {start:?} {dupes:?}");
                }
            }
        }
    }

    /// Every maximal run of equal characters is no longer than the smallest
    /// limit among the positions it covers. Written out separately from
    /// [`runs_ok`], which checks the same thing one character at a time.
    fn runs_within_limits(line: &str, limits: &[Option<usize>]) -> bool {
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let mut j = i;
            while j + 1 < chars.len() && chars[j + 1] == chars[i] {
                j += 1;
            }
            let least = (i..=j).filter_map(|p| limit_at(limits, p)).min();
            if least.is_some_and(|l| j - i + 1 > l) {
                return false;
            }
            i = j + 1;
        }
        true
    }

    /// Per-position limits, start and end strings over small patterns: the
    /// lines generated and the estimate both match a plain filter over all
    /// lines.
    #[test]
    fn per_position_limits_with_start_and_end() {
        let choices = [None, Some(1), Some(2)];
        for pattern in ["@@@", "@a@", "a@@a", "@%@", "@@"] {
            let pos = pattern_positions_with(pattern, &['a', 'b']);
            let n = pos.len();
            let mut all = Collect(Vec::new());
            generate_pattern(&pos, None, &[], &mut all).unwrap();
            for code in 0..3usize.pow(n as u32) {
                let limits: Vec<Option<usize>> = (0..n)
                    .map(|p| choices[code / 3usize.pow(p as u32) % 3])
                    .collect();
                let kept: Vec<&String> = all
                    .0
                    .iter()
                    .filter(|l| runs_within_limits(l, &limits))
                    .collect();
                let mut c = Collect(Vec::new());
                generate_pattern(&pos, None, &limits, &mut c).unwrap();
                assert_eq!(c.0.iter().collect::<Vec<_>>(), kept, "{pattern} {limits:?}");
                for (s, start) in all.0.iter().enumerate() {
                    for end in &all.0[s..] {
                        let want: Vec<String> = all.0[s..]
                            .iter()
                            .take_while(|l| l <= &end)
                            .filter(|l| runs_within_limits(l, &limits))
                            .cloned()
                            .collect();
                        let si = pattern_start(&pos, Some(start)).unwrap();
                        let ei = pattern_start(&pos, Some(end)).unwrap();
                        let e = estimate_pattern(&pos, si.as_deref(), ei.as_deref(), &limits);
                        assert_eq!(e, tally_of(&want), "{pattern} {limits:?} {start} {end}");
                    }
                }
            }
        }
    }

    #[test]
    fn brute_estimate_with_an_end_string() {
        let set = ['a', 'b', 'c'];
        let mut all = Collect(Vec::new());
        generate_brute(&set, 1, 3, None, None, &mut all).unwrap();
        for dupes in [None, Some(1), Some(2)] {
            for end in all.0.iter().filter(|l| l.len() == 3) {
                let want: Vec<String> = all
                    .0
                    .iter()
                    .take_while(|l| l.len() < 3 || l <= &end)
                    .filter(|l| runs_ok(l, |_| dupes))
                    .cloned()
                    .collect();
                let ei = super::brute_start(&set, 1, 3, Some(end)).unwrap();
                let e = estimate_brute(&set, 1, 3, None, ei.as_deref(), dupes);
                assert_eq!(e, tally_of(&want), "{end} {dupes:?}");
                // From a shorter start string.
                let from: Vec<String> = want.iter().skip_while(|l| *l != "ab").cloned().collect();
                let e = estimate_brute(&set, 1, 3, Some(&[0, 1]), ei.as_deref(), dupes);
                assert_eq!(e, tally_of(&from), "ab {end} {dupes:?}");
            }
        }
    }

    #[test]
    fn estimate_with_dupes_scales_to_long_lengths() {
        // Only abab... and baba... survive a limit of 1.
        let e = estimate_brute(&['a', 'b'], 1, 100_000, None, None, Some(1));
        assert_eq!(e.lines, 200_000);
        let e = estimate_brute(&['a', 'b'], 1, 100_000, Some(&[1, 0]), None, Some(1));
        assert_eq!(e.lines, 1 + 2 * 99_998);
    }

    #[test]
    fn symbols_placeholder() {
        let pos = pattern_positions("^");
        // crunch's own set and order, ending in a space.
        let all: String = pos[0].iter().collect();
        assert_eq!(all, "!@#$%^&*()-_+=~`[]{}|\\:;\"'<>,.?/ ");
        assert_eq!(estimate_pattern(&pos, None, None, &[]).lines, 33);
    }

    #[test]
    fn brute_zero_min_starts_with_an_empty_line() {
        // As in crunch, length 0 is the empty string.
        assert_eq!(run_brute("ab", 0, 1), ["", "a", "b"]);
        assert_eq!(
            estimate_brute(&['a', 'b'], 0, 1, None, None, None),
            Estimate { lines: 3, bytes: 5 }
        );
        assert_eq!(
            estimate_brute(&['a'], 0, 3, None, None, Some(2)),
            Estimate { lines: 3, bytes: 6 }
        );
        // An empty start string is the first line of such a run.
        let mut c = Collect(Vec::new());
        generate_brute(&['a', 'b'], 0, 1, Some(""), None, &mut c).unwrap();
        assert_eq!(c.0, ["", "a", "b"]);
        assert_eq!(
            estimate_brute(&['a', 'b'], 0, 1, Some(&[]), None, None),
            Estimate { lines: 3, bytes: 5 }
        );
        assert!(generate_brute(&['a', 'b'], 1, 1, Some(""), None, &mut c).is_err());
    }

    #[test]
    fn empty_inputs_produce_nothing() {
        let mut c = Collect(Vec::new());
        generate_pattern(&[], None, &[], &mut c).unwrap();
        generate_permute(&[], &mut c).unwrap();
        assert!(c.0.is_empty());
        let none = Estimate { lines: 0, bytes: 0 };
        assert_eq!(estimate_pattern(&[], None, None, &[]), none);
        assert_eq!(estimate_brute(&[], 1, 3, None, None, Some(1)), none);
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
            assert!(generate_pattern(&pos, None, &[], &mut FailAfter(ok)).is_err());
            assert!(generate_permute(&words, &mut FailAfter(ok)).is_err());
            assert!(generate_brute(&['a', 'b'], 1, 1, None, None, &mut FailAfter(ok)).is_err());
        }
        let pos = pattern_positions("%");
        let mut c = Collect(Vec::new());
        assert!(generate_pattern(&pos, Some("x"), &[], &mut c).is_err());
        assert!(c.0.is_empty());
    }

    /// A fresh, empty directory for one unit test.
    fn scratch_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("crunch-rs-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn suspended_parts_stay_in_start_and_resume() {
        let dir = scratch_dir("suspend");
        let work = dir.join("START");
        let mut sink = ChunkSink::new(&work, Some(3), None);
        for l in ["a", "b", "c", "d"] {
            sink.write_line(l).unwrap();
        }
        // Stopped early: the full part is renamed, the rest stays in START.
        sink.suspend().unwrap();
        drop(sink);
        assert_eq!(
            std::fs::read_to_string(dir.join("a-c.txt")).unwrap(),
            "a\nb\nc\n"
        );
        assert_eq!(std::fs::read_to_string(&work).unwrap(), "d\n");
        let file = std::fs::OpenOptions::new()
            .append(true)
            .open(&work)
            .unwrap();
        let mut sink =
            ChunkSink::new(&work, Some(3), None).resume(file, "d".into(), "d".into(), 1, 2);
        for l in ["e", "f", "g"] {
            sink.write_line(l).unwrap();
        }
        sink.finish().unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("d-f.txt")).unwrap(),
            "d\ne\nf\n"
        );
        assert_eq!(std::fs::read_to_string(dir.join("g-g.txt")).unwrap(), "g\n");
        assert!(!work.exists());
        // Nothing written: nothing to flush or rename.
        let mut sink = ChunkSink::new(&work, None, None);
        sink.suspend().unwrap();
        sink.finish().unwrap();
        assert!(!work.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn part_errors_name_the_file() {
        let dir = scratch_dir("part-errors");
        // The working file cannot be created.
        let missing = dir.join("no-such-dir").join("START");
        let err = ChunkSink::new(&missing, None, None)
            .write_line("a")
            .unwrap_err();
        assert!(
            err.to_string()
                .starts_with(&format!("cannot create {}", missing.display())),
            "{err}"
        );
        // The finished part cannot take its name: a directory is in the way.
        let work = dir.join("START");
        std::fs::create_dir_all(dir.join("a-a.txt").join("x")).unwrap();
        let mut sink = ChunkSink::new(&work, None, None);
        sink.write_line("a").unwrap();
        let err = sink.finish().unwrap_err();
        assert!(err.to_string().starts_with("cannot rename "), "{err}");
        assert_eq!(std::fs::read_to_string(&work).unwrap(), "a\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn part_write_errors_name_the_file() {
        let dir = scratch_dir("part-full");
        let work = dir.join("START");
        std::os::unix::fs::symlink("/dev/full", &work).unwrap();
        // A line longer than the buffer is written, and fails, at once.
        let err = ChunkSink::new(&work, None, None)
            .write_line(&"x".repeat(1 << 16))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        assert!(
            err.to_string()
                .starts_with(&format!("cannot write to {}", work.display()))
        );
        // A short one fails when the part is flushed.
        let mut sink = ChunkSink::new(&work, None, None);
        sink.write_line("a").unwrap();
        assert!(sink.suspend().is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_compression_is_an_error() {
        let has_gzip = std::process::Command::new("gzip")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !has_gzip {
            return;
        }
        let dir = scratch_dir("gzip-fails");
        let err = compress(&dir.join("missing.txt"), Compression::Gzip).unwrap_err();
        let msg = err.to_string();
        assert!(msg.starts_with("gzip could not compress "), "{msg}");
        assert!(msg.contains("missing.txt"), "{msg}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn suspend_defaults_to_finish() {
        struct Finished(bool);
        impl LineSink for Finished {
            fn write_line(&mut self, _line: &str) -> io::Result<()> {
                Ok(())
            }
            fn finish(&mut self) -> io::Result<()> {
                self.0 = true;
                Ok(())
            }
        }
        let mut sink = Finished(false);
        sink.suspend().unwrap();
        assert!(sink.0);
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
            (&|s| generate_pattern(&pos, None, &[], s), &["00", "01"]),
            (&|s| generate_permute(&words, s), &["abc", "acb"]),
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
    fn estimate_saturates_instead_of_overflowing() {
        let set: Vec<char> = LOWER.chars().collect();
        let e = estimate_brute(&set, 1, 60, None, None, Some(2));
        assert_eq!(
            e,
            Estimate {
                lines: u128::MAX,
                bytes: u128::MAX
            }
        );
        let e = estimate_brute(&set, 60, 60, Some(&[25; 60]), None, Some(60));
        assert_eq!(e.lines, 1);
        // The run-limited count from a start string saturates too.
        let start: Vec<usize> = (0..60).map(|i| i % 2).collect();
        let e = estimate_brute(&set, 60, 60, Some(&start), None, Some(2));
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
        let e = estimate_pattern(&pattern_positions("%@"), None, None, &[]);
        assert_eq!(e.lines, 260);
    }

    #[test]
    fn estimate_permute_counts() {
        let words = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        assert_eq!(estimate_permute(&words).lines, 6);
    }
}
