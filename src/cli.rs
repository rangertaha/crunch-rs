use clap::{Parser, ValueEnum};

/// Formats for -z.
#[derive(Clone, Copy, ValueEnum)]
pub enum Compress {
    Gzip,
    Bzip2,
    Lzma,
    #[value(name = "7z")]
    SevenZip,
}

impl From<Compress> for crunch_rs::Compression {
    fn from(c: Compress) -> Self {
        match c {
            Compress::Gzip => Self::Gzip,
            Compress::Bzip2 => Self::Bzip2,
            Compress::Lzma => Self::Lzma,
            Compress::SevenZip => Self::SevenZip,
        }
    }
}

/// How crunch-rs relates to crunch, for --help and the man page.
macro_rules! compatibility {
    () => {
        "crunch-rs takes crunch's command line: the same options, charset order,
-o START file names and output, so scripts written for crunch work with it.

-u and --stdout are accepted and do nothing. -m, which crunch merged into
-p, is not supported: use -p.

There is no size preamble on stderr and no pause before starting: use
--count to see the size first. -b parts never go over the size, -c parts
hold exactly N lines, and options may come in any order. An unknown option
is an error rather than being ignored."
    };
}

pub const COMPATIBILITY: &str = compatibility!();

/// Generate wordlists from character sets and patterns.
#[derive(Parser)]
#[command(
    name = "crunch-rs",
    version,
    about,
    after_long_help = concat!("Compatibility with crunch:\n\n", compatibility!())
)]
pub struct Cli {
    /// Minimum length (required for charset mode).
    pub min: Option<usize>,

    /// Maximum length (required for charset mode).
    pub max: Option<usize>,

    /// Character sets for @, `,`, % and ^ in that order (lowercase, uppercase,
    /// digits, symbols); + keeps a default. Charset mode uses the first,
    /// lowercase a-z by default.
    #[arg(value_name = "CHARSET")]
    pub charsets: Vec<String>,

    /// Pattern: @ lowercase, , uppercase, % digits, ^ symbols (or the given
    /// CHARSETs), other chars literal. MIN and MAX may be omitted or 0,
    /// otherwise they must match its length.
    #[arg(short = 't', long)]
    pub pattern: Option<String>,

    /// With -t, the placeholders to take literally: those where this string
    /// has the same character as the pattern (e.g. -t p@ss% -l a@aaa).
    #[arg(short = 'l', long, value_name = "LITERALS")]
    pub literal: Option<String>,

    /// Take the charsets from a charset list file such as crunch's
    /// charset.lst ("name = [chars]" lines), by name, in the same order as
    /// CHARSET (@ , % ^; + for a default). Replaces CHARSET.
    #[arg(
        short = 'f',
        long = "charset-file",
        num_args = 2..=5,
        value_names = ["FILE", "NAME"],
        value_parser = clap::value_parser!(std::ffi::OsString)
    )]
    pub charset_file: Vec<std::ffi::OsString>,

    /// Write to a file instead of stdout. With -o START (or DIR/START) the
    /// output goes to files named after their first and last lines, such as
    /// aaa-gvf.txt, split by -c or -b; the part being written is START.
    #[arg(short = 'o', long)]
    pub output: Option<std::path::PathBuf>,

    /// Start generating from this string.
    #[arg(short = 's', long)]
    pub start: Option<String>,

    /// Stop after this line, which must be MAX long in charset mode.
    #[arg(short = 'e', long, value_name = "STRING")]
    pub end: Option<String>,

    /// Invert the order so the leftmost character changes fastest: aa, ba,
    /// ca, ab, ... instead of aa, ab, ac, ba, ... (-s and -e are given as
    /// printed).
    #[arg(short = 'i', long)]
    pub invert: bool,

    /// Lines per file with -o START; otherwise stop after this many lines.
    #[arg(short = 'c', long)]
    pub lines: Option<u64>,

    /// Size per file with -o START, e.g. 5mb or 5mib: kb, mb, gb are powers
    /// of 1000; kib, mib, gib are powers of 1024.
    #[arg(short = 'b', long)]
    pub size: Option<String>,

    /// Compress each file written with -o once it is complete, with the
    /// external gzip, bzip2, xz (for lzma) or 7z program.
    #[arg(short = 'z', long, value_name = "FORMAT")]
    pub compress: Option<Compress>,

    /// Resume a run that was stopped: continue the -o file (or START) after
    /// its last line. Give the same options as the first time, without -s.
    #[arg(short = 'r', long)]
    pub resume: bool,

    /// Limit runs of identical characters to N. With -t, N@ (or plain N),
    /// N, N% and N^ limit the runs at each kind of placeholder; repeatable.
    #[arg(short = 'd', long, value_name = "N[@,%^]")]
    pub dupes: Vec<String>,

    /// Permute the given words or characters.
    #[arg(short = 'p', long, num_args = 1.., value_name = "WORD")]
    pub permute: Vec<String>,

    /// Permute the lines of a file, like -p with each line as a word (empty
    /// lines are skipped).
    #[arg(short = 'q', long = "permute-file", value_name = "FILE")]
    pub permute_file: Option<std::path::PathBuf>,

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

    /// crunch's -u (no progress display): accepted, does nothing.
    #[arg(short = 'u', hide = true)]
    pub no_progress: bool,

    /// Used in crunch's examples (`crunch 10 10 12345 --stdout | ...`):
    /// accepted, does nothing.
    #[arg(long = "stdout", hide = true)]
    pub stdout: bool,

    /// crunch's old -m, merged into -p there: rejected with a hint.
    #[arg(short = 'm', hide = true, num_args = 0.., allow_hyphen_values = true)]
    pub merged: Option<Vec<String>>,
}
