mod cli;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser};
use signal_hook::consts::{SIGINT, SIGTERM};

use cli::{Args, Cli};
use crunch_rs::{
    Charsets, ChunkSink, Class, Compression, Estimate, LineSink, SingleSink, brute_start,
    charset_indices, compress, estimate_brute, estimate_pattern, estimate_permute, generate_brute,
    generate_pattern, generate_permute, parse_size, pattern_classes, pattern_indices,
    pattern_positions_in, pattern_start, unique_chars, within_limits,
};

const BIN: &str = "crunch-rs";

fn main() -> Result<()> {
    let args = Args::parse();
    if args.merged.is_some() {
        bail!("-m is not supported: crunch merged it into -p, so use -p");
    }
    if args.man {
        return print(&man_page()?);
    }
    if let Some(shell) = args.completions {
        // Generated into memory: writing straight to stdout panics on errors.
        let mut script = Vec::new();
        clap_complete::generate(shell, &mut Cli::command(), BIN, &mut script);
        return print(&script);
    }
    let cli = args.cli;

    let max_bytes = match &cli.size {
        Some(s) => Some(parse_size(s).map_err(anyhow::Error::msg)?),
        None => None,
    };
    if cli.lines == Some(0) || max_bytes == Some(0) {
        bail!("-c and -b need a value above 0");
    }
    let target = Target::of(&cli);
    if max_bytes.is_some() && !matches!(target, Target::Parts(_)) {
        warn("-b only applies with -o START; ignored");
    }
    if cli.compress.is_some() && matches!(target, Target::Stdout) {
        warn("-z only applies with -o; ignored");
    }
    if cli.resume && cli.start.is_some() {
        bail!("-r cannot be used with -s: -r starts after the last line written");
    }
    if cli.resume && cli.count {
        bail!("--count cannot be used with -r");
    }
    let done = match &target {
        _ if !cli.resume => Progress::default(),
        Target::Stdout => bail!("-r needs -o: it continues the output file"),
        Target::File(path) | Target::Parts(path) => Progress::read(path)?,
    };
    let job = Job::new(&cli, done.last.as_deref())?;
    // -c stops the run after that many lines, unless it splits -o START.
    let limit = cli.lines.filter(|_| !matches!(target, Target::Parts(_)));

    if cli.count {
        let e = match limit {
            // The lines and bytes of the first `n` lines, counted as they
            // are generated.
            Some(n) => {
                let mut counter = Counter::default();
                job.run(&mut counter, Some(n), None)?;
                Estimate {
                    lines: counter.lines,
                    bytes: counter.bytes,
                }
            }
            None => job.estimate(),
        };
        return print(estimate_text(e).as_bytes());
    }

    let mut sink = build_sink(&cli, &target, max_bytes, &done)?;
    let signals = Signals::register().context("cannot set up signal handlers")?;
    let mut sink = Stoppable {
        inner: sink.as_mut(),
        signals: &signals,
    };
    // Lines already written count towards -c.
    let limit = limit.map(|n| n.saturating_sub(done.lines));
    if limit == Some(0) {
        return Ok(sink.finish()?);
    }
    match job
        .run(&mut sink, limit, done.last.as_deref())
        .and_then(|()| sink.finish())
    {
        // The reader went away (e.g. `| head`): stop quietly.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        // SIGINT or SIGTERM: generation stopped between two lines. Flush
        // what was generated, leaving it for -r, then die by the same
        // signal so the caller sees the usual status (130, 143).
        Err(e) if e.kind() == io::ErrorKind::Interrupted => {
            let sig = signals.caught().expect("stopped only on a signal");
            sink.suspend()?;
            signal_hook::low_level::emulate_default_handler(sig)?;
            std::process::exit(128 + sig);
        }
        Err(e) => Err(e.into()),
        Ok(()) => Ok(()),
    }
}

/// The man page: clap's sections, with COMPATIBILITY before VERSION.
fn man_page() -> io::Result<Vec<u8>> {
    let man = clap_mangen::Man::new(Cli::command());
    let mut page = Vec::new();
    man.render_title(&mut page)?;
    man.render_name_section(&mut page)?;
    man.render_synopsis_section(&mut page)?;
    man.render_description_section(&mut page)?;
    man.render_options_section(&mut page)?;
    page.extend_from_slice(b".SH COMPATIBILITY\n");
    for para in cli::COMPATIBILITY.split("\n\n") {
        // Escape backslashes, dashes (so options copy as typed), and dots
        // that would start a request.
        let text = para
            .replace('\\', "\\e")
            .replace('-', "\\-")
            .replace("\n.", "\n\\&.");
        page.extend_from_slice(format!(".PP\n{text}\n").as_bytes());
    }
    man.render_version_section(&mut page)?;
    Ok(page)
}

fn warn(msg: &str) {
    eprintln!("{BIN}: warning: {msg}");
}

/// Where the lines go.
enum Target {
    Stdout,
    File(PathBuf),
    /// crunch's -o START: parts named after their first and last lines,
    /// written through this working file.
    Parts(PathBuf),
}

impl Target {
    fn of(cli: &Cli) -> Target {
        match &cli.output {
            None => Target::Stdout,
            Some(p) if p.file_name() == Some("START".as_ref()) => Target::Parts(p.clone()),
            Some(p) => Target::File(p.clone()),
        }
    }
}

/// What an output file being resumed already holds: whole lines only.
#[derive(Default)]
struct Progress {
    first: Option<String>,
    last: Option<String>,
    lines: u64,
    bytes: u64,
}

impl Progress {
    /// Read the lines of `path`, dropping a cut-off last line from the file.
    fn read(path: &Path) -> Result<Progress> {
        use std::io::BufRead;
        let shown = path.display();
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("cannot resume from {shown}"))?;
        let mut reader = io::BufReader::new(&file);
        let mut done = Progress::default();
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = reader
                .read_until(b'\n', &mut buf)
                .with_context(|| format!("cannot read {shown}"))?;
            if n == 0 || buf.last() != Some(&b'\n') {
                break;
            }
            buf.pop();
            let line = String::from_utf8(std::mem::take(&mut buf))
                .with_context(|| format!("cannot resume from {shown}: not UTF-8"))?;
            done.first.get_or_insert_with(|| line.clone());
            done.lines += 1;
            done.bytes += n as u64;
            done.last = Some(line);
        }
        file.set_len(done.bytes)
            .with_context(|| format!("cannot resume from {shown}"))?;
        Ok(done)
    }
}

/// Counts lines and bytes instead of writing them.
#[derive(Default)]
struct Counter {
    lines: u128,
    bytes: u128,
}

impl LineSink for Counter {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.lines += 1;
        self.bytes += line.len() as u128 + 1;
        Ok(())
    }
}

/// SIGINT and SIGTERM, caught so a run stops on a line boundary with its
/// output flushed. A second signal of the same kind ends the program at once.
struct Signals {
    /// The number of the signal caught, 0 before any.
    caught: Arc<AtomicUsize>,
}

impl Signals {
    fn register() -> io::Result<Self> {
        let caught = Arc::new(AtomicUsize::new(0));
        // A signal ignored on entry (`cmd &` in a script ignores SIGINT)
        // stays ignored.
        let sigs: Vec<i32> = [SIGINT, SIGTERM]
            .into_iter()
            .filter(|&s| !ignored(s))
            .collect();
        for &sig in &sigs {
            let seen = Arc::new(AtomicBool::new(false));
            signal_hook::flag::register_conditional_default(sig, Arc::clone(&seen))?;
            signal_hook::flag::register(sig, seen)?;
            signal_hook::flag::register_usize(sig, Arc::clone(&caught), sig as usize)?;
        }
        Self::watchdog(&sigs, Arc::clone(&caught))?;
        Ok(Signals { caught })
    }

    /// A write blocked on a reader that has stalled would keep the run from
    /// ever reaching the next line. If it has not ended a moment after the
    /// signal, end it the default way.
    #[cfg(unix)]
    fn watchdog(sigs: &[i32], caught: Arc<AtomicUsize>) -> io::Result<()> {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        let (mut rx, tx) = UnixStream::pair()?;
        for &sig in sigs {
            signal_hook::low_level::pipe::register(sig, tx.try_clone()?)?;
        }
        std::thread::spawn(move || {
            if rx.read(&mut [0]).is_ok_and(|n| n > 0) {
                std::thread::sleep(std::time::Duration::from_secs(2));
                let sig = caught.load(Ordering::Relaxed) as i32;
                let _ = signal_hook::low_level::emulate_default_handler(sig);
                std::process::exit(128 + sig);
            }
        });
        Ok(())
    }

    #[cfg(not(unix))]
    fn watchdog(_sigs: &[i32], _caught: Arc<AtomicUsize>) -> io::Result<()> {
        Ok(())
    }

    fn caught(&self) -> Option<i32> {
        match self.caught.load(Ordering::Relaxed) {
            0 => None,
            sig => Some(sig as i32),
        }
    }
}

/// True when `sig` was set to be ignored before the program started.
#[cfg(unix)]
fn ignored(sig: i32) -> bool {
    // SAFETY: a null new action only reads the current one into `old`.
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(sig, std::ptr::null(), &mut old) == 0 && old.sa_sigaction == libc::SIG_IGN
    }
}

#[cfg(not(unix))]
fn ignored(_sig: i32) -> bool {
    false
}

/// A sink whose write errors say where the output was going. (Split files
/// name themselves.)
struct Named<S>(S, String);

impl<S: LineSink> Named<S> {
    fn error(&self, e: io::Error) -> io::Error {
        io::Error::new(e.kind(), format!("cannot write to {}: {e}", self.1))
    }
}

impl<S: LineSink> LineSink for Named<S> {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.0.write_line(line).map_err(|e| self.error(e))
    }

    fn finish(&mut self) -> io::Result<()> {
        self.0.finish().map_err(|e| self.error(e))
    }

    fn suspend(&mut self) -> io::Result<()> {
        self.0.suspend().map_err(|e| self.error(e))
    }
}

/// A file that is compressed once it is complete (-z without START).
struct Compressed<S> {
    inner: S,
    path: PathBuf,
    how: Compression,
}

impl<S: LineSink> LineSink for Compressed<S> {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.inner.write_line(line)
    }

    fn finish(&mut self) -> io::Result<()> {
        self.inner.finish()?;
        compress(&self.path, self.how)
    }

    fn suspend(&mut self) -> io::Result<()> {
        self.inner.suspend()
    }
}

/// Passes lines on to `inner` and asks generation to stop once a signal
/// has been caught.
struct Stoppable<'a> {
    inner: &'a mut dyn LineSink,
    signals: &'a Signals,
}

impl LineSink for Stoppable<'_> {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.inner.write_line(line)
    }

    fn finish(&mut self) -> io::Result<()> {
        self.inner.finish()
    }

    fn suspend(&mut self) -> io::Result<()> {
        self.inner.suspend()
    }

    fn stop_requested(&self) -> bool {
        self.signals.caught().is_some()
    }
}

/// What to generate, checked before anything is printed or a file is
/// created.
enum Mode {
    Brute {
        set: Vec<char>,
        min: usize,
        max: usize,
        dupes: Option<usize>,
    },
    Pattern {
        positions: Vec<Vec<char>>,
        limits: Vec<Option<usize>>,
    },
    Permute(Vec<String>),
}

/// A job is generated in "inner" order: with -i, every line is the reverse
/// of the line printed, and the pattern, start and end are reversed too.
struct Job {
    mode: Mode,
    /// The start string (inner order) and its indices, for the estimate.
    start: Option<String>,
    start_idx: Option<Vec<usize>>,
    /// The last line as printed, and as inner indices for the estimate.
    end: Option<String>,
    end_idx: Option<Vec<usize>>,
    invert: bool,
}

impl Job {
    /// `resume` is the last line already written, for -r.
    fn new(cli: &Cli, resume: Option<&str>) -> Result<Job> {
        let limits = DupeLimits::parse(&cli.dupes)?;
        if cli.charsets.len() > 4 {
            bail!(
                "at most 4 charsets (for @ , % ^), got {}: quote a charset that has spaces",
                cli.charsets.len()
            );
        }
        if !cli.permute.is_empty() || cli.permute_file.is_some() {
            let items = permute_items(cli)?;
            if items.is_empty() {
                bail!("nothing to permute");
            }
            if cli.start.is_some() {
                bail!("-s does not apply to -p");
            }
            if !cli.dupes.is_empty() {
                bail!("-d does not apply to -p");
            }
            if cli.pattern.is_some() {
                bail!("-t and -p cannot be used together");
            }
            if cli.end.is_some() {
                bail!("-e does not apply to -p");
            }
            if cli.invert {
                bail!("-i does not apply to -p");
            }
            return Ok(Job {
                mode: Mode::Permute(items),
                start: None,
                start_idx: None,
                end: None,
                end_idx: None,
                invert: false,
            });
        }
        let sets = charsets(cli)?;
        let inner = |s: &str| {
            if cli.invert {
                s.chars().rev().collect()
            } else {
                s.to_string()
            }
        };
        let start = cli.start.as_deref().or(resume).map(inner);
        let end = cli.end.as_deref().map(inner);
        let job = |mode, start_idx, end_idx| Job {
            mode,
            start: start.clone(),
            start_idx,
            end: cli.end.clone(),
            end_idx,
            invert: cli.invert,
        };
        if cli.literal.is_some() && cli.pattern.is_none() {
            bail!("-l needs -t");
        }
        if let Some(p) = &cli.pattern {
            if p.is_empty() {
                bail!("pattern is empty");
            }
            check_pattern_range(cli, p)?;
            let literal = cli.literal.as_deref();
            if let Some(l) = literal
                && l.chars().count() != p.chars().count()
            {
                bail!(
                    "-l must be as long as the pattern ({} characters), got {}",
                    p.chars().count(),
                    l.chars().count()
                );
            }
            let classes = pattern_classes(p, literal);
            let mut positions = pattern_positions_in(p, literal, &sets);
            let mut limits: Vec<Option<usize>> = classes
                .iter()
                .map(|c| c.and_then(|c| limits.0[c.index()]))
                .collect();
            if cli.invert {
                positions.reverse();
                limits.reverse();
            }
            let start_idx = pattern_start(&positions, start.as_deref())?;
            let end_idx = end
                .as_deref()
                .map(|e| pattern_indices(&positions, e, "end"))
                .transpose()?;
            if let Some(e) = &end_idx {
                check_end(
                    &start_idx,
                    e,
                    end.as_deref(),
                    within_limits(end.as_deref().unwrap_or_default(), &limits),
                )?;
            }
            return Ok(job(Mode::Pattern { positions, limits }, start_idx, end_idx));
        }
        let (min, max) = require_range(cli)?;
        if let Some(i) = (1..4).find(|&i| limits.0[i].is_some()) {
            bail!(
                "-d N{} only applies with -t; use -d N to limit runs in charset mode",
                ['@', ',', '%', '^'][i]
            );
        }
        let set = sets.0[0].clone();
        let dupes = limits.0[0];
        let start_idx = brute_start(&set, min, max, start.as_deref())?;
        let end_idx = match end.as_deref() {
            Some(e) if e.chars().count() != max => {
                bail!(
                    "the end string must be the maximum length {max}, got {}",
                    e.chars().count()
                )
            }
            Some(e) => Some(charset_indices(e, &set, "end")?),
            None => None,
        };
        if let Some(e) = &end_idx {
            // Shorter lines come first.
            let start_idx = start_idx.as_ref().filter(|s| s.len() == max).cloned();
            let ok = within_limits(end.as_deref().unwrap_or_default(), &vec![dupes; max]);
            check_end(&start_idx, e, end.as_deref(), ok)?;
        }
        Ok(job(
            Mode::Brute {
                set,
                min,
                max,
                dupes,
            },
            start_idx,
            end_idx,
        ))
    }

    fn estimate(&self) -> Estimate {
        let start = self.start_idx.as_deref();
        let end = self.end_idx.as_deref();
        match &self.mode {
            Mode::Brute {
                set,
                min,
                max,
                dupes,
            } => estimate_brute(set, *min, *max, start, end, *dupes),
            Mode::Pattern { positions, limits } => estimate_pattern(positions, start, end, limits),
            Mode::Permute(items) => estimate_permute(items),
        }
    }

    /// Generate into `sink`, stopping after `limit` lines if given. `skip`
    /// is a line already written (-r): left out if it comes first.
    fn run(
        &self,
        sink: &mut dyn LineSink,
        limit: Option<u64>,
        skip: Option<&str>,
    ) -> io::Result<()> {
        let start = self.start.as_deref();
        let mut sink = Control {
            inner: sink,
            invert: self.invert,
            end: self.end.as_deref(),
            limit,
            skip,
            done: false,
            line: String::new(),
        };
        let sink = &mut sink;
        let result = match &self.mode {
            Mode::Brute {
                set,
                min,
                max,
                dupes,
            } => generate_brute(set, *min, *max, start, *dupes, sink),
            Mode::Pattern { positions, limits } => generate_pattern(positions, start, limits, sink),
            Mode::Permute(items) => generate_permute(items, sink),
        };
        match result {
            // Stopped at the end string or -c, not by a signal.
            Err(e) if e.kind() == io::ErrorKind::Interrupted && sink.done => Ok(()),
            r => r,
        }
    }
}

/// The words to permute: from -p (a single argument permutes its
/// characters) or the non-empty lines of the -q file.
fn permute_items(cli: &Cli) -> Result<Vec<String>> {
    if let Some(path) = &cli.permute_file {
        if !cli.permute.is_empty() {
            bail!("-p and -q cannot be used together");
        }
        let shown = path.display();
        let text = std::fs::read(path).with_context(|| format!("cannot read {shown}"))?;
        let text = String::from_utf8(text).with_context(|| format!("{shown} is not UTF-8"))?;
        return Ok(text
            .lines()
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect());
    }
    Ok(match cli.permute.as_slice() {
        [one] => one.chars().map(String::from).collect(),
        many => many.to_vec(),
    })
}

/// Check that an end string can be reached: not before the start, and not
/// itself left out by -d (crunch would never stop).
fn check_end(
    start: &Option<Vec<usize>>,
    end: &[usize],
    shown: Option<&str>,
    within: bool,
) -> Result<()> {
    let shown = shown.unwrap_or_default();
    if start.as_ref().is_some_and(|s| s.as_slice() > end) {
        bail!("the end string {shown:?} comes before the start string");
    }
    if !within {
        bail!("the end string {shown:?} has a run longer than -d allows, so it is never generated");
    }
    Ok(())
}

/// Turns generated lines into printed ones (reversed for -i), leaves out a
/// line already written (-r), and stops after the end string or `limit`
/// lines (-c).
struct Control<'a> {
    inner: &'a mut dyn LineSink,
    invert: bool,
    end: Option<&'a str>,
    limit: Option<u64>,
    skip: Option<&'a str>,
    /// The end string or the line limit has been reached.
    done: bool,
    line: String,
}

impl LineSink for Control<'_> {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let line = if self.invert {
            self.line.clear();
            self.line.extend(line.chars().rev());
            self.line.as_str()
        } else {
            line
        };
        if self.skip.take() != Some(line) {
            self.inner.write_line(line)?;
            if let Some(n) = self.limit.as_mut() {
                *n -= 1;
                self.done |= *n == 0;
            }
        }
        self.done |= self.end == Some(line);
        Ok(())
    }

    // Not finished here: the caller finishes the sink it passed in.

    fn stop_requested(&self) -> bool {
        self.done || self.inner.stop_requested()
    }
}

/// Run limits from -d, by placeholder (`@` `,` `%` `^`). A plain number is
/// the `@` limit, which in charset mode applies to every character.
struct DupeLimits([Option<usize>; 4]);

impl DupeLimits {
    fn parse(values: &[String]) -> Result<DupeLimits> {
        let mut limits = [None; 4];
        for v in values {
            let (num, class) = match v.char_indices().last() {
                Some((i, c)) if Class::of(c).is_some() => (&v[..i], Class::of(c)),
                _ => (v.as_str(), None),
            };
            let n: usize = num.parse().ok().filter(|&n| n > 0).with_context(|| {
                format!(
                    "-d needs a number above 0, optionally followed by one of @ , % ^ (got {v:?})"
                )
            })?;
            limits[class.unwrap_or(Class::Lower).index()] = Some(n);
        }
        Ok(DupeLimits(limits))
    }
}

/// The charsets for @ , % ^: the given ones (from -f, or else on the command
/// line), with + (or a missing one) keeping the default.
fn charsets(cli: &Cli) -> Result<Charsets> {
    let given: Vec<String> = match cli.charset_file.split_first() {
        Some((file, names)) => named_charsets(Path::new(file), names)?,
        None => cli.charsets.clone(),
    };
    let mut sets = Charsets::default();
    for (slot, given) in sets.0.iter_mut().zip(&given) {
        if given != "+" {
            *slot = unique_chars(given);
        }
    }
    Ok(sets)
}

/// Look up charsets by name in a charset list file: `name = [chars]` lines,
/// with `#` comments. + stays + (the default).
fn named_charsets(file: &Path, names: &[OsString]) -> Result<Vec<String>> {
    let shown = file.display();
    let text = std::fs::read(file).with_context(|| format!("cannot read {shown}"))?;
    let text = String::from_utf8(text).with_context(|| format!("{shown} is not UTF-8"))?;
    let mut table = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some((name, value)) = line.split_once('=')
            && let Some(chars) = value
                .trim()
                .strip_prefix('[')
                .and_then(|v| v.strip_suffix(']'))
        {
            table.push((name.trim(), chars));
        }
    }
    names
        .iter()
        .map(|name| {
            let name = name.to_str().context("charset names must be UTF-8")?;
            if name == "+" {
                return Ok(name.to_string());
            }
            table
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, chars)| chars.to_string())
                .with_context(|| format!("charset {name} not found in {shown}"))
        })
        .collect()
}

/// With -t the length comes from the pattern. Min and max may be left out or
/// given as 0, otherwise they must match it.
fn check_pattern_range(cli: &Cli, pattern: &str) -> Result<()> {
    let len = pattern.chars().count();
    let given = [cli.min, cli.max];
    if given.iter().flatten().all(|&n| n == 0) || given.iter().flatten().all(|&n| n == len) {
        return Ok(());
    }
    bail!(
        "min and max must match the pattern length {len} (or be 0), got {} and {}",
        cli.min.map_or("none".into(), |n| n.to_string()),
        cli.max.map_or("none".into(), |n| n.to_string())
    );
}

fn require_range(cli: &Cli) -> Result<(usize, usize)> {
    match (cli.min, cli.max) {
        (Some(min), Some(max)) if min <= max && max >= 1 => Ok((min, max)),
        (Some(_), Some(_)) => bail!("min must be <= max and max >= 1"),
        _ => bail!("charset mode needs both min and max length"),
    }
}

fn build_sink(
    cli: &Cli,
    target: &Target,
    max_bytes: Option<u64>,
    done: &Progress,
) -> Result<Box<dyn LineSink>> {
    let how = cli.compress.map(Compression::from);
    // A resumed file is appended to, past its last whole line.
    let open = |path: &Path| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true);
        if cli.resume {
            options.append(true);
        } else {
            options.create(true).truncate(true);
        }
        options
            .open(path)
            .with_context(|| format!("cannot create {}", path.display()))
    };
    Ok(match target {
        Target::Stdout => Box::new(Named(SingleSink::new(io::stdout()), "stdout".into())),
        Target::File(path) => {
            let sink = Named(SingleSink::new(open(path)?), path.display().to_string());
            match how {
                Some(how) => Box::new(Compressed {
                    inner: sink,
                    path: path.clone(),
                    how,
                }),
                None => Box::new(sink),
            }
        }
        Target::Parts(work) => {
            let mut sink = ChunkSink::new(work, cli.lines, max_bytes);
            if let Some(how) = how {
                sink = sink.on_close(move |part| compress(part, how));
            }
            if let (Some(first), Some(last)) = (&done.first, &done.last) {
                let file = open(work)?;
                sink = sink.resume(file, first.clone(), last.clone(), done.lines, done.bytes);
            }
            Box::new(sink)
        }
    })
}

fn estimate_text(e: Estimate) -> String {
    format!(
        "lines: {}\nbytes: {} ({})\n",
        exact_or_more(e.lines),
        exact_or_more(e.bytes),
        human_bytes(e.bytes)
    )
}

/// Write to stdout, reporting errors other than a closed pipe.
fn print(bytes: &[u8]) -> Result<()> {
    let mut out = io::stdout().lock();
    match out.write_all(bytes).and_then(|()| out.flush()) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        r => Ok(r.context("cannot write to stdout")?),
    }
}

/// Estimates saturate at u128::MAX; say so instead of printing it as exact.
fn exact_or_more(n: u128) -> String {
    if n == u128::MAX {
        format!("more than {n}")
    } else {
        n.to_string()
    }
}

/// Powers of 1000, the same units -b reads for kb, mb and gb.
fn human_bytes(n: u128) -> String {
    const UNITS: [&str; 9] = ["B", "KB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} {}", UNITS[0])
    } else {
        format!("{v:.2} {}", UNITS[u])
    }
}
