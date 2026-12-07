//! The command-line interface: reads the arguments, runs the analysis and reports
//! the cycles found.
//!
//! Exit codes: 0 when there are no cycles, 1 when there are, 2 on errors.

mod args;
mod output;
mod report;

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;

use crate::lang::Project;
use crate::{analyze, cycles, scanner};

use args::Cli;

pub fn run() -> ExitCode {
    let cli = Cli::parse();

    let canonical = |path: &Path| {
        path.canonicalize()
            .map_err(|err| eprintln!("error: {}: {err}", path.display()))
    };

    let mut selected: BTreeSet<PathBuf> = BTreeSet::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for path in &cli.paths {
        let Ok(path) = canonical(path) else {
            return ExitCode::from(2);
        };
        if path.is_dir() {
            selected.extend(scanner::scan(&path));
            dirs.push(path);
        } else {
            selected.insert(path);
        }
    }

    let root = match &cli.root {
        Some(root) => match canonical(root) {
            Ok(root) if root.is_dir() => root,
            Ok(root) => {
                eprintln!("error: --root {}: not a directory", root.display());
                return ExitCode::from(2);
            }
            Err(()) => return ExitCode::from(2),
        },
        None if cli.paths.len() == 1 && dirs.len() == 1 => dirs[0].clone(),
        None => match std::env::current_dir().and_then(|d| d.canonicalize()) {
            Ok(dir) => dir,
            Err(err) => {
                eprintln!("error: current directory: {err}");
                return ExitCode::from(2);
            }
        },
    };

    // Imports resolve against every project file, so selecting a subset doesn't
    // break resolution (e.g. Rust `crate::` paths through unselected modules).
    let mut project_files: HashSet<PathBuf> = scanner::scan(&root).into_iter().collect();
    project_files.extend(selected.iter().cloned());
    let project = Project::new(root.clone(), project_files);

    let selected_files: Vec<PathBuf> = selected.into_iter().collect();
    let sources = analyze::analyze(&selected_files, &project);
    let graph = analyze::graph(&sources);

    if cli.list {
        output::print_listing(&sources, &selected_files, &root, cli.verbose);
    }

    let reports = report::reports(&cycles::find_cycles(&graph), &root);

    if cli.json.as_deref() == Some(Path::new("-")) {
        println!("{}", output::reports_json(&reports));
    } else if let Some(json_path) = &cli.json {
        if let Err(err) = output::save_json(&reports, json_path) {
            eprintln!("error: could not write {}: {err}", json_path.display());
            return ExitCode::from(2);
        }
        output::print_saved(&reports, json_path);
    } else {
        output::print_reports(&reports, sources.len());
    }

    if reports.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
