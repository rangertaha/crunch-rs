use std::env;
use std::fs;
use std::path::PathBuf;

use clap::CommandFactory;
use clap_complete::generate_to;
use clap_complete::shells::{Bash, Fish, Zsh};

include!("src/cli.rs");

const BIN: &str = "crunch-rs";

fn main() {
    println!("cargo:rerun-if-changed=src/cli.rs");
    let dist = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("target/dist");
    fs::create_dir_all(&dist).unwrap();

    let mut cmd = Cli::command();
    cmd.set_bin_name(BIN);

    let mut page = Vec::new();
    clap_mangen::Man::new(cmd.clone())
        .render(&mut page)
        .unwrap();
    fs::write(dist.join(format!("{BIN}.1")), page).unwrap();

    generate_to(Bash, &mut cmd, BIN, &dist).unwrap();
    generate_to(Zsh, &mut cmd, BIN, &dist).unwrap();
    generate_to(Fish, &mut cmd, BIN, &dist).unwrap();
}
