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
#[command(version, args_override_self = true)]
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
    /// Skip files and directories that match this gitignore-style pattern; repeatable
    #[arg(long, value_name = "PATTERN")]
    exclude: Vec<String>,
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
    let mut failed = false;
    let mut fail = |message: String| {
        eprintln!("clon: {message}");
        failed = true;
    };
    // An override that starts with `!` excludes; with no other kind, the rest stays in.
    let mut excludes = ignore::overrides::OverrideBuilder::new(".");
    for pattern in &args.exclude {
        if let Err(error) = excludes.add(&format!("!{pattern}")) {
            eprintln!("clon: --exclude {pattern}: {error}");
            return ExitCode::from(2);
        }
    }
    let excludes = match excludes.build() {
        Ok(excludes) => excludes,
        Err(error) => {
            eprintln!("clon: --exclude: {error}");
            return ExitCode::from(2);
        }
    };
    // The walker filters what it finds below a path, not the paths given.
    let roots: Vec<_> = args
        .paths
        .iter()
        .filter(|path| {
            let inside_excluded_dir = path
                .ancestors()
                .skip(1)
                .filter(|dir| !dir.as_os_str().is_empty())
                .any(|dir| excludes.matched(dir, true).is_ignore());
            !inside_excluded_dir && !excludes.matched(path, path.is_dir()).is_ignore()
        })
        .collect();
    let mut found = Vec::new();
    if let Some((first, rest)) = roots.split_first() {
        let mut walk = ignore::WalkBuilder::new(first);
        for path in rest {
            walk.add(path);
        }
        walk.overrides(excludes);
        for entry in walk.build() {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    fail(error.to_string());
                    continue;
                }
            };
            let path = entry.into_path();
            if let Some(spec) = lang::for_path(&path).filter(|_| path.is_file()) {
                found.push((path, spec));
            }
        }
    }
    // File numbers order the report, so they must follow the path, not the walk.
    found.sort_by(|a, b| a.0.cmp(&b.0));
    // Overlapping paths reach one file twice; it must not pair with itself.
    let mut seen = std::collections::HashSet::new();
    found.retain(|(path, _)| seen.insert(path.canonicalize().unwrap_or_else(|_| path.clone())));
    for (path, spec) in found {
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| sources.add_file(&mut forest, spec, path.clone(), text));
        if let Err(error) = parsed {
            fail(format!("{}: {error}", path.display()));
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
    pairs.sort_by_key(|pair| (sources.lines(&pair.a), sources.lines(&pair.b)));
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
        fail(format!("{}: {error}", path.display()));
    }
    if let Some(path) = &args.html
        && let Err(error) = std::fs::write(path, report::html(&forest, &sources, &pairs))
    {
        fail(format!("{}: {error}", path.display()));
    }
    ExitCode::from(failed as u8)
}
