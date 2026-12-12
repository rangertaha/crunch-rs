mod cli;

use std::io::{self, Write};

use anyhow::{Result, bail};
use clap::Parser;

use cli::Cli;
use crunch_rs::{
    Estimate, LineSink, SingleSink, SplitSink, estimate_brute, estimate_pattern, estimate_permute,
    generate_brute, generate_pattern, generate_permute, parse_size, pattern_positions,
};

fn main() -> Result<()> {
    let cli = Cli::parse();

    let max_bytes = match &cli.size {
        Some(s) => Some(parse_size(s).map_err(anyhow::Error::msg)?),
        None => None,
    };
    let splitting = cli.lines.is_some() || max_bytes.is_some();
    if splitting && cli.output.is_none() {
        bail!("splitting with -c/-b requires -o");
    }

    // Decide the mode and its estimate.
    let estimate = if !cli.permute.is_empty() {
        estimate_permute(&cli.permute)
    } else if let Some(p) = &cli.pattern {
        estimate_pattern(&pattern_positions(p))
    } else {
        let (min, max) = require_range(&cli)?;
        let set_size = charset(&cli).chars().count();
        estimate_brute(set_size, min, max)
    };

    if cli.count {
        print_estimate(estimate);
        return Ok(());
    }

    let mut sink = build_sink(&cli, max_bytes)?;
    run(&cli, sink.as_mut())?;
    Ok(())
}

fn charset(cli: &Cli) -> String {
    cli.charset
        .clone()
        .unwrap_or_else(|| crunch_rs::LOWER.to_string())
}

fn require_range(cli: &Cli) -> Result<(usize, usize)> {
    match (cli.min, cli.max) {
        (Some(min), Some(max)) if min <= max && max >= 1 => Ok((min, max)),
        (Some(_), Some(_)) => bail!("min must be <= max and max >= 1"),
        _ => bail!("charset mode needs both min and max length"),
    }
}

fn build_sink(cli: &Cli, max_bytes: Option<u64>) -> Result<Box<dyn LineSink>> {
    if cli.lines.is_some() || max_bytes.is_some() {
        let base = cli.output.as_ref().expect("checked earlier");
        return Ok(Box::new(SplitSink::new(base, cli.lines, max_bytes)));
    }
    match &cli.output {
        Some(path) => {
            let f = std::fs::File::create(path)?;
            Ok(Box::new(SingleSink::new(io::BufWriter::new(f))))
        }
        None => Ok(Box::new(SingleSink::new(io::BufWriter::new(io::stdout())))),
    }
}

fn run(cli: &Cli, sink: &mut dyn LineSink) -> Result<()> {
    if !cli.permute.is_empty() {
        generate_permute(&cli.permute, sink).map_err(anyhow::Error::msg)?;
    } else if let Some(p) = &cli.pattern {
        let positions = pattern_positions(p);
        generate_pattern(&positions, cli.dupes, sink).map_err(anyhow::Error::msg)?;
    } else {
        let (min, max) = require_range(cli)?;
        let set: Vec<char> = charset(cli).chars().collect();
        generate_brute(&set, min, max, cli.start.as_deref(), cli.dupes, sink)
            .map_err(anyhow::Error::msg)?;
    }
    Ok(())
}

fn print_estimate(e: Estimate) {
    let mut out = io::stdout();
    let _ = writeln!(out, "lines: {}", e.lines);
    let _ = writeln!(out, "bytes: {} ({})", e.bytes, human_bytes(e.bytes));
}

fn human_bytes(n: u128) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} {}", UNITS[0])
    } else {
        format!("{v:.2} {}", UNITS[u])
    }
}
