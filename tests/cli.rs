use std::fs;
use std::path::Path;
use std::process::Command;

const SMALL: &str = "def small_NAME(queue, seen):
    head = queue.pop(seen.first)
    head.visit(queue.depth, seen.count)
    queue.append(head.next, seen.count)
    return head
";

const BIG: &str = "def big_NAME(rows, limit):
    total = 0
    for row in rows:
        if row.price > limit:
            total += row.price * row.count
        else:
            total += row.price
    report(total, limit)
    return total
";

fn clon(dir: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_clon"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (
        output.status.code(),
        text(output.stdout),
        text(output.stderr),
    )
}

fn fixture(name: &str) -> std::path::PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let code = [
        SMALL.replace("NAME", "one"),
        SMALL.replace("NAME", "two"),
        BIG.replace("NAME", "one"),
        BIG.replace("NAME", "two"),
    ];
    fs::write(dir.join("a.py"), code.join("\n")).unwrap();
    fs::write(dir.join("notes.txt"), SMALL.repeat(2)).unwrap();
    dir
}

/// Locations of each report line, without the distance and size fields.
fn locations(stdout: &str) -> Vec<&str> {
    stdout
        .lines()
        .map(|line| line.split(" distance=").next().unwrap())
        .collect()
}

const SMALL_PAIR: &str = "./a.py:1-5 ./a.py:7-11";
const BIG_PAIR: &str = "./a.py:13-21 ./a.py:23-31";

#[test]
fn reports_pairs_by_location_then_by_size_on_request() {
    let dir = fixture("sorting");
    let (code, stdout, stderr) = clon(&dir, &["."]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(locations(&stdout), [SMALL_PAIR, BIG_PAIR]);
    assert!(stderr.contains("2 clone pairs in 1 files"), "{stderr}");

    let (_, stdout, _) = clon(&dir, &[".", "--sort", "size"]);
    assert_eq!(locations(&stdout), [BIG_PAIR, SMALL_PAIR]);
}

#[test]
fn unparsable_file_fails_the_run_but_not_the_report() {
    let dir = fixture("broken");
    fs::write(dir.join("broken.py"), "def f(:\n").unwrap();
    let (code, stdout, stderr) = clon(&dir, &["."]);
    assert_eq!(code, Some(1));
    assert!(
        stderr.contains("./broken.py: not valid python syntax"),
        "{stderr}"
    );
    assert_eq!(locations(&stdout), [SMALL_PAIR, BIG_PAIR]);
}

#[test]
fn pairs_follow_path_order_whatever_the_order_given() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("path_order");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.py"), BIG.replace("NAME", "one")).unwrap();
    fs::write(dir.join("z.py"), BIG.replace("NAME", "two")).unwrap();
    let (_, stdout, stderr) = clon(&dir, &["z.py", "a.py"]);
    assert_eq!(locations(&stdout), ["a.py:1-9 z.py:1-9"], "{stderr}");
}

#[test]
fn walk_error_names_its_own_path_only() {
    let dir = fixture("walk_error");
    let (code, stdout, stderr) = clon(&dir, &[".", "absent"]);
    assert_eq!(code, Some(1));
    assert!(stderr.contains("clon: absent: IO error"), "{stderr}");
    assert_eq!(locations(&stdout), [SMALL_PAIR, BIG_PAIR]);
}

#[test]
fn exclude_skips_matching_files_and_directories() {
    let dir = fixture("exclude");
    fs::create_dir_all(dir.join("gen/deep")).unwrap();
    fs::copy(dir.join("a.py"), dir.join("gen/deep/b.py")).unwrap();
    fs::copy(dir.join("a.py"), dir.join("c_pb2.py")).unwrap();
    let (code, stdout, stderr) = clon(&dir, &[".", "--exclude", "gen", "--exclude", "*_pb2.py"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(locations(&stdout), [SMALL_PAIR, BIG_PAIR]);
    assert!(stderr.contains("in 1 files"), "{stderr}");
}

#[test]
fn exclude_applies_to_paths_given_on_the_command_line() {
    let dir = fixture("exclude_named");
    fs::write(dir.join("bad.py"), "def f(:\n").unwrap();
    fs::create_dir_all(dir.join("gen")).unwrap();
    fs::write(dir.join("gen/bad.py"), "def f(:\n").unwrap();
    let args = [
        "a.py",
        "bad.py",
        "gen",
        "--exclude",
        "bad.py",
        "--exclude",
        "gen",
    ];
    let (code, stdout, stderr) = clon(&dir, &args);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        locations(&stdout),
        ["a.py:1-5 a.py:7-11", "a.py:13-21 a.py:23-31"]
    );
    let (code, stdout, stderr) = clon(&dir, &["bad.py", "--exclude", "*.py"]);
    assert_eq!((code, stdout.as_str()), (Some(0), ""), "{stderr}");
    let (code, stdout, stderr) = clon(&dir, &["gen/bad.py", "--exclude", "gen"]);
    assert_eq!((code, stdout.as_str()), (Some(0), ""), "{stderr}");
}

#[test]
fn a_file_reached_through_overlapping_paths_is_scanned_once() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("overlap");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/m.py"), BIG.replace("NAME", "one")).unwrap();
    for args in [
        &[".", "sub"][..],
        &["sub/m.py", "sub/m.py"][..],
        &["sub/m.py", "./sub"][..],
    ] {
        let (code, stdout, stderr) = clon(&dir, args);
        assert_eq!((code, stdout.as_str()), (Some(0), ""), "{args:?}: {stderr}");
        assert!(
            stderr.contains("0 clone pairs in 1 files"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn repeated_threshold_option_takes_the_last_value() {
    let dir = fixture("threshold_repeated");
    let (code, stdout, stderr) = clon(
        &dir,
        &[".", "--size-threshold", "1000", "--size-threshold", "1"],
    );
    assert_eq!(code, Some(0), "{stderr}");
    assert!(!stdout.is_empty());
    let (_, stdout, _) = clon(
        &dir,
        &[".", "--size-threshold", "1", "--size-threshold", "1000"],
    );
    assert_eq!(stdout, "");
}

#[test]
fn invalid_exclude_pattern_is_a_usage_error() {
    let dir = fixture("exclude_invalid");
    let (code, stdout, stderr) = clon(&dir, &[".", "--exclude", "a[.py"]);
    assert_eq!(code, Some(2));
    assert_eq!(stdout, "");
    assert!(stderr.contains("clon: --exclude a[.py:"), "{stderr}");
}

#[test]
fn writes_the_report_files() {
    let dir = fixture("reports");
    let (code, _, stderr) = clon(
        &dir,
        &[".", "--cpd-output", "out.xml", "--html", "out.html"],
    );
    assert_eq!(code, Some(0), "{stderr}");
    let xml = fs::read_to_string(dir.join("out.xml")).unwrap();
    assert_eq!(xml.matches("<duplication ").count(), 2);
    assert!(xml.contains("<file line=\"13\" path=\"./a.py\"/>"));
    let html = fs::read_to_string(dir.join("out.html")).unwrap();
    assert!(html.contains("<h1>2 clone pairs</h1>"));
    assert!(html.contains(">small_one</mark>") && html.contains(">small_two</mark>"));
}

#[test]
fn dump_prints_statement_trees() {
    let dir = fixture("dump");
    let (code, stdout, _) = clon(&dir, &[".", "--dump"]);
    assert_eq!(code, Some(0));
    assert!(
        stdout.contains("./a.py:5: return_statement return(identifier(head))"),
        "{stdout}"
    );
}
