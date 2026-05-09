// Benchmark: how many syscalls does each mtime-extraction method require?
//
// Usage:
//   zip-mtime create <path>               -- write a test zip with a known timestamp
//   zip-mtime fs     <path> [iterations]  -- stat(2) on the file
//   zip-mtime zip    <path> [iterations]  -- open + seek + read zip central directory
//   zip-mtime birth  <path> [iterations]  -- statx(2) creation/birth time (Linux ext4/btrfs)
//
// Typical workflow:
//   cargo build --release
//   ./target/release/zip-mtime create test.zip
//   strace -c ./target/release/zip-mtime fs    test.zip 1000
//   strace -c ./target/release/zip-mtime zip   test.zip 1000
//   strace -c ./target/release/zip-mtime birth test.zip 1000

use std::{
    env,
    fs::File,
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

// ---------------------------------------------------------------------------
// Method implementations
// ---------------------------------------------------------------------------

/// Fastest: single stat(2) / statx(2) syscall.
fn mtime_from_fs(path: &Path) -> SystemTime {
    path.metadata()
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::now())
}

/// Requires open(2) + multiple lseek/read calls to locate the zip central
/// directory, then parse the first entry's last_modified field.
fn mtime_from_zip_header(path: &Path) -> SystemTime {
    let file = File::open(path).expect("open zip");
    let mut archive = zip::ZipArchive::new(file).expect("parse zip");
    let entry = archive.by_index(0).expect("zip entry 0");
    let dt = entry.last_modified().expect("last_modified");
    let ot: time::OffsetDateTime = dt.try_into().expect("zip datetime to OffsetDateTime");
    let unix = ot.unix_timestamp();
    if unix >= 0 {
        SystemTime::UNIX_EPOCH + Duration::from_secs(unix as u64)
    } else {
        SystemTime::UNIX_EPOCH
    }
}

/// Birth/creation time via stat(2)/statx(2).  Not available on all Linux
/// filesystems (tmpfs, older ext4 without large_dir, etc.) – will panic if
/// the OS returns an error.
fn mtime_from_birth(path: &Path) -> SystemTime {
    path.metadata()
        .and_then(|m| m.created())
        .expect("birth time (created()) not supported on this filesystem")
}

// ---------------------------------------------------------------------------
// Test zip creation
// ---------------------------------------------------------------------------

fn create_test_zip(path: &Path) {
    let file = File::create(path).expect("create zip");
    let mut zip = zip::ZipWriter::new(BufWriter::new(file));

    // Fixed timestamp so the zip header contains a real date.
    let ts = time::OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
    let zip_dt: zip::DateTime = ts.try_into().expect("ts to zip DateTime");
    let options = zip::write::SimpleFileOptions::default()
        .last_modified_time(zip_dt)
        .compression_method(zip::CompressionMethod::Deflated);

    zip.start_file("manifest.json", options).expect("start_file");
    zip.write_all(b"{\"collection_time\": \"2023-11-14T22:13:20Z\"}")
        .expect("write");
    zip.finish().expect("finish zip");

    println!("Created {}", path.display());
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

fn main() {
    let args: Vec<String> = env::args().collect();
    let usage = format!(
        "Usage: {} <method> <zip-file> [iterations]\n\
         Methods: create | fs | zip | birth",
        args[0]
    );

    if args.len() < 3 {
        eprintln!("{usage}");
        std::process::exit(1);
    }

    let method = args[1].as_str();
    let path = PathBuf::from(&args[2]);
    let iterations: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);

    if method == "create" {
        create_test_zip(&path);
        return;
    }

    let t0 = Instant::now();
    let mut last = SystemTime::UNIX_EPOCH;

    for _ in 0..iterations {
        last = match method {
            "fs" => mtime_from_fs(&path),
            "zip" => mtime_from_zip_header(&path),
            "birth" => mtime_from_birth(&path),
            _ => {
                eprintln!("Unknown method: {method}\n{usage}");
                std::process::exit(1);
            }
        };
    }

    let elapsed = t0.elapsed();
    println!(
        "method={method}  iterations={iterations}  elapsed={:.3}ms  last={:?}",
        elapsed.as_secs_f64() * 1000.0,
        last
    );
}
