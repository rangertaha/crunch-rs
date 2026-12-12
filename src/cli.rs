use clap::Parser;

/// Generate wordlists from character sets and patterns.
#[derive(Parser)]
#[command(name = "crunch-rs", version, about)]
pub struct Cli {
    /// Minimum length (required for charset mode).
    pub min: Option<usize>,

    /// Maximum length (required for charset mode).
    pub max: Option<usize>,

    /// Character set. Defaults to lowercase a-z.
    pub charset: Option<String>,

    /// Pattern: @ lowercase (or CHARSET), , uppercase, % digits, ^ symbols, other chars
    /// literal. MIN and MAX may be omitted or 0, otherwise they must match its length.
    #[arg(short = 't', long)]
    pub pattern: Option<String>,

    /// Write to a file instead of stdout.
    #[arg(short = 'o', long)]
    pub output: Option<std::path::PathBuf>,

    /// Start generating from this string.
    #[arg(short = 's', long)]
    pub start: Option<String>,

    /// Lines per file when splitting (requires -o).
    #[arg(short = 'c', long)]
    pub lines: Option<u64>,

    /// Size per file when splitting, e.g. 5mb or 5mib (requires -o).
    /// kb, mb, gb are powers of 1000; kib, mib, gib are powers of 1024.
    #[arg(short = 'b', long)]
    pub size: Option<String>,

    /// Limit runs of identical characters to this many.
    #[arg(short = 'd', long)]
    pub dupes: Option<usize>,

    /// Permute the given words or characters.
    #[arg(short = 'p', long, num_args = 1.., value_name = "WORD")]
    pub permute: Vec<String>,

    /// Print the line count and size estimate, then exit.
    #[arg(long)]
    pub count: bool,
}

/// What the binary parses: the documented options plus hidden packaging
/// flags. The man page and completions are rendered from [`Cli`] alone, so the
/// hidden flags never show up in them.
#[derive(Parser)]
#[command(name = "crunch-rs", version, about)]
pub struct Args {
    #[command(flatten)]
    pub cli: Cli,

    /// Print the man page and exit.
    #[arg(long, hide = true, exclusive = true)]
    pub man: bool,

    /// Print shell completions for SHELL and exit.
    #[arg(long, hide = true, exclusive = true, value_name = "SHELL")]
    pub completions: Option<clap_complete::Shell>,
}
