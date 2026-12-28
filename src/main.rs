mod antiunify;
mod cluster;
mod detect;
mod lang;
mod report;
mod tree;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

/// Finds duplicate code by anti-unification of syntax trees.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Files or directories to scan
    #[arg(required = true)]
    paths: Vec<PathBuf>,
    #[command(flatten)]
    thresholds: detect::Thresholds,
    /// Write a side-by-side HTML report to this file
    #[arg(long)]
    html: Option<PathBuf>,
    /// Write a PMD CPD XML report to this file
    #[arg(long)]
    cpd_output: Option<PathBuf>,
    /// Order of the report
    #[arg(long, value_enum, default_value_t = Sort::Location)]
    sort: Sort,
    /// Print the statement trees and stop
    #[arg(long)]
    dump: bool,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Sort {
    /// By file and line
    Location,
    /// Largest first
    Size,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let (mut forest, mut sources) = (tree::Forest::default(), lang::Sources::default());
    let mut walk = ignore::WalkBuilder::new(&args.paths[0]);
    for path in &args.paths[1..] {
        walk.add(path);
    }
    let mut failed = false;
    let mut fail = |path: &std::path::Path, error: String| {
        eprintln!("clon: {}: {error}", path.display());
        failed = true;
    };
    for entry in walk.build() {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                fail(&args.paths[0], error.to_string());
                continue;
            }
        };
        let path = entry.into_path();
        let Some(spec) = lang::for_path(&path).filter(|_| path.is_file()) else {
            continue;
        };
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| sources.add_file(&mut forest, spec, path.clone(), text));
        if let Err(error) = parsed {
            fail(&path, error);
        }
    }

    if args.dump {
        for stmt in &sources.stmts {
            let path = sources.files[stmt.file as usize].0.display();
            println!("{path}:{}: {}", stmt.lines.0, forest.show(stmt.node));
        }
        return ExitCode::from(failed as u8);
    }

    let mut pairs = detect::detect(&mut forest, &sources, &args.thresholds);
    if let Sort::Size = args.sort {
        pairs.sort_by_key(|pair| std::cmp::Reverse(pair.size));
    }
    print!("{}", report::text(&sources, &pairs));
    eprintln!(
        "clon: {} clone pairs in {} files",
        pairs.len(),
        sources.files.len()
    );
    if let Some(path) = &args.cpd_output
        && let Err(error) = std::fs::write(path, report::cpd(&forest, &sources, &pairs))
    {
        fail(path, error.to_string());
    }
    if let Some(path) = &args.html
        && let Err(error) = std::fs::write(path, report::html(&mut forest, &sources, &pairs))
    {
        fail(path, error.to_string());
    }
    ExitCode::from(failed as u8)
}
