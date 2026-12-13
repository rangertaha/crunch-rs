mod cli;

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser};
use signal_hook::consts::{SIGINT, SIGTERM};

use cli::{Args, Cli};
use crunch_rs::{
    Estimate, LineSink, SingleSink, SplitSink, brute_start, estimate_brute, estimate_pattern,
    estimate_permute, generate_brute, generate_pattern, generate_permute, max_split_files,
    parse_size, pattern_positions_with, pattern_start, unique_chars,
};

const BIN: &str = "crunch-rs";

fn main() -> Result<()> {
    let args = Args::parse();
    if args.man {
        let mut page = Vec::new();
        clap_mangen::Man::new(Cli::command()).render(&mut page)?;
        return print(&page);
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
    if cli.dupes == Some(0) {
        bail!("-d needs a value above 0");
    }
    let splitting = cli.lines.is_some() || max_bytes.is_some();
    if splitting && cli.output.is_none() {
        bail!("splitting with -c/-b requires -o");
    }
    if cli.permute.len() == 1 && cli.permute[0].is_empty() {
        bail!("nothing to permute");
    }
    if cli.pattern.as_deref() == Some("") {
        bail!("pattern is empty");
    }
    if !cli.permute.is_empty() {
        if cli.start.is_some() {
            bail!("-s does not apply to -p");
        }
        if cli.dupes.is_some() {
            bail!("-d does not apply to -p");
        }
        if cli.pattern.is_some() {
            bail!("-t and -p cannot be used together");
        }
    }

    // Decide the mode and check its input before anything is printed or a
    // file is created. Also find the longest line in bytes, newline included.
    // The estimate is only worked out when it is used: for a long range it
    // can take a while.
    let need_estimate = cli.count || splitting;
    let (estimate, longest) = if !cli.permute.is_empty() {
        let items = permute_items(&cli);
        let longest = items.iter().map(String::len).sum::<usize>() + 1;
        (need_estimate.then(|| estimate_permute(&items)), longest)
    } else if let Some(p) = &cli.pattern {
        check_pattern_range(&cli, p)?;
        let positions = positions(&cli, p);
        let start = pattern_start(&positions, cli.start.as_deref())?;
        let longest = positions.iter().map(|set| max_char_len(set)).sum::<usize>() + 1;
        (
            need_estimate.then(|| estimate_pattern(&positions, start.as_deref(), cli.dupes)),
            longest,
        )
    } else {
        let (min, max) = require_range(&cli)?;
        let set = charset(&cli);
        let start = brute_start(&set, min, max, cli.start.as_deref())?;
        (
            need_estimate.then(|| estimate_brute(&set, min, max, start.as_deref(), cli.dupes)),
            max.saturating_mul(max_char_len(&set)).saturating_add(1),
        )
    };

    if let Some(e) = estimate.filter(|_| cli.count) {
        return print(estimate_text(e).as_bytes());
    }

    // Checked above in charset mode; the other modes do not use a range.
    let (min, max) = require_range(&cli).unwrap_or((0, 0));
    let files = estimate.map_or(0, |e| {
        max_split_files(e.lines, e.bytes, longest as u128, cli.lines, max_bytes)
    });
    let mut sink = build_sink(&cli, max_bytes, files.to_string().len())?;
    let signals = Signals::register().context("cannot set up signal handlers")?;
    let mut sink = Stoppable {
        inner: sink.as_mut(),
        signals: &signals,
    };
    match run(&cli, min, max, &mut sink).and_then(|()| sink.finish()) {
        // The reader went away (e.g. `| head`): stop quietly.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        // SIGINT or SIGTERM: generation stopped between two lines. Flush
        // what was generated, then die by the same signal so the caller
        // sees the usual status (130, 143).
        Err(e) if e.kind() == io::ErrorKind::Interrupted => {
            let sig = signals.caught().expect("stopped only on a signal");
            sink.finish()?;
            signal_hook::low_level::emulate_default_handler(sig)?;
            std::process::exit(128 + sig);
        }
        Err(e) => Err(e.into()),
        Ok(()) => Ok(()),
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

    fn stop_requested(&self) -> bool {
        self.signals.caught().is_some()
    }
}

fn charset(cli: &Cli) -> Vec<char> {
    unique_chars(cli.charset.as_deref().unwrap_or(crunch_rs::LOWER))
}

/// Pattern positions; a given charset stands in for a-z at `@`.
fn positions(cli: &Cli, pattern: &str) -> Vec<Vec<char>> {
    pattern_positions_with(pattern, &charset(cli))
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

/// A single `-p` argument permutes its characters; several permute the words.
fn permute_items(cli: &Cli) -> Vec<String> {
    match cli.permute.as_slice() {
        [one] => one.chars().map(String::from).collect(),
        many => many.to_vec(),
    }
}

fn require_range(cli: &Cli) -> Result<(usize, usize)> {
    match (cli.min, cli.max) {
        (Some(min), Some(max)) if min <= max && max >= 1 => Ok((min, max)),
        (Some(_), Some(_)) => bail!("min must be <= max and max >= 1"),
        _ => bail!("charset mode needs both min and max length"),
    }
}

fn max_char_len(set: &[char]) -> usize {
    set.iter().map(|c| c.len_utf8()).max().unwrap_or(0)
}

/// `digits` is the width of the largest split file number.
fn build_sink(cli: &Cli, max_bytes: Option<u64>, digits: usize) -> Result<Box<dyn LineSink>> {
    if cli.lines.is_some() || max_bytes.is_some() {
        let base = cli.output.as_ref().expect("checked earlier");
        let sink = SplitSink::new(base, cli.lines, max_bytes).with_width(digits);
        return Ok(Box::new(sink));
    }
    match &cli.output {
        Some(path) => {
            let f = std::fs::File::create(path)
                .with_context(|| format!("cannot create {}", path.display()))?;
            let name = path.display().to_string();
            Ok(Box::new(Named(SingleSink::new(f), name)))
        }
        None => Ok(Box::new(Named(
            SingleSink::new(io::stdout()),
            "stdout".into(),
        ))),
    }
}

fn run(cli: &Cli, min: usize, max: usize, sink: &mut dyn LineSink) -> io::Result<()> {
    if !cli.permute.is_empty() {
        generate_permute(&permute_items(cli), sink)
    } else if let Some(p) = &cli.pattern {
        let positions = positions(cli, p);
        generate_pattern(&positions, cli.start.as_deref(), cli.dupes, sink)
    } else {
        let set = charset(cli);
        generate_brute(&set, min, max, cli.start.as_deref(), cli.dupes, sink)
    }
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
