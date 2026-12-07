//! Command-line arguments.

use std::path::PathBuf;

use clap::Parser;

/// Find circular dependencies in a project
#[derive(Parser, Debug)]
#[command(version, about)]
pub struct Cli {
    /// Files and/or directories to analyze. Directories are scanned recursively
    /// (respecting `.gitignore`); files are always analyzed, even if ignored.
    /// Only imports between these files are considered.
    #[arg(required = true, num_args = 1..)]
    pub paths: Vec<PathBuf>,

    /// Project root, used to resolve imports (`tsconfig.json` paths, Python
    /// packages, Rust `crate::`) and to print relative paths. Defaults to the
    /// directory when a single directory is given, else the current directory
    #[arg(long, value_name = "DIR")]
    pub root: Option<PathBuf>,

    /// Also list every file with its imports and exports
    #[arg(short, long)]
    pub list: bool,

    /// Save the cycles as JSON (an array of `{ files, reason }` objects).
    /// Defaults to `circular-deps.json` in the current folder; pass
    /// `--json=<FILE>` to choose another path and name, or `--json=-` to print it
    #[arg(
        long,
        value_name = "FILE",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = DEFAULT_JSON_FILE
    )]
    pub json: Option<PathBuf>,

    /// With --list, also show files whose type is not supported
    #[arg(short, long)]
    pub verbose: bool,
}

/// Written by `--json` when no file is given, relative to the current working directory.
pub const DEFAULT_JSON_FILE: &str = "circular-deps.json";
