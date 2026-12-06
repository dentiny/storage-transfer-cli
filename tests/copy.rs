use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn copy(source: &Path, destination: &Path, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_storage-transfer-cli"))
        .arg("copy")
        .arg(source)
        .arg(destination)
        .args(options)
        .output()
        .unwrap()
}

fn assert_succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn copies_nested_files_and_writes_a_report() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source with spaces");
    let destination = directory.path().join("new/destination");
    let report = directory.path().join("audit.jsonl");
    fs::create_dir_all(source.join("nested")).unwrap();
    fs::write(source.join("nested/data.txt"), "hello").unwrap();
    fs::write(source.join("empty"), "").unwrap();

    let result = copy(
        &source,
        &destination,
        &[
            "--report",
            report.to_str().unwrap(),
            "--list-concurrency",
            "2",
        ],
    );
    assert_succeeded(&result);
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        "Copied 2 objects (5 bytes)\n"
    );
    assert_eq!(
        fs::read(destination.join("nested/data.txt")).unwrap(),
        b"hello"
    );
    assert_eq!(fs::read(destination.join("empty")).unwrap(), b"");
    let records = fs::read_to_string(&report).unwrap();
    assert!(records.contains("\"path\":\"nested/data.txt\""));
    assert!(
        records
            .lines()
            .last()
            .unwrap()
            .contains("\"type\":\"finished\"")
    );
    let other_destination = directory.path().join("other");
    let existing_report = copy(
        &source,
        &other_destination,
        &["--report", report.to_str().unwrap()],
    );
    assert!(!existing_report.status.success());
    assert_eq!(fs::read_to_string(&report).unwrap(), records);
    assert!(!other_destination.join("empty").exists());
}

#[test]
fn preserves_existing_files_and_supports_resume() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source");
    let destination = directory.path().join("destination");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&destination).unwrap();
    fs::write(source.join("object"), "new").unwrap();
    fs::write(destination.join("object"), "original").unwrap();

    assert!(!copy(&source, &destination, &[]).status.success());
    assert_eq!(fs::read(destination.join("object")).unwrap(), b"original");
    let result = copy(&source, &destination, &["--resume"]);
    assert_succeeded(&result);
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        "Copied 0 objects (0 bytes)\n"
    );
    assert_eq!(fs::read(destination.join("object")).unwrap(), b"original");
}

#[test]
fn rejects_overlap_and_missing_sources_before_copying() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source");
    let destination = source.join("new/destination");
    fs::create_dir(&source).unwrap();

    let overlap = copy(&source, &destination, &[]);
    assert!(!overlap.status.success());
    assert!(String::from_utf8_lossy(&overlap.stderr).contains("directories must not overlap"));
    assert!(!source.join("new").exists());

    let report = source.join("report.jsonl");
    let output = directory.path().join("output");
    let report_inside_source = copy(&source, &output, &["--report", report.to_str().unwrap()]);
    assert!(!report_inside_source.status.success());
    assert!(
        String::from_utf8_lossy(&report_inside_source.stderr).contains("report must be outside")
    );
    assert!(!report.exists());
    assert!(!output.exists());

    let missing_source = copy(&directory.path().join("missing"), &output, &[]);
    assert!(!missing_source.status.success());
    assert!(String::from_utf8_lossy(&missing_source.stderr).contains("source directory"));
    assert!(!output.exists());
}

#[test]
fn validates_s3_locations_without_contacting_a_service() {
    let invalid = copy(Path::new("s3:///missing"), Path::new("out"), &[]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("requires a bucket name"));

    let overlap = copy(
        Path::new("s3://bucket/input/"),
        Path::new("s3://bucket/input/nested"),
        &[
            "--source-endpoint",
            "https://s3.test/",
            "--destination-endpoint",
            "https://s3.test",
        ],
    );
    assert!(!overlap.status.success());
    assert!(String::from_utf8_lossy(&overlap.stderr).contains("S3 prefixes must not overlap"));
}
