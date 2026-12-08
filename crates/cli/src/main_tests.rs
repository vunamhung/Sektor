use std::path::{Path, PathBuf};

use clap::Parser as _;
use sektor_core::SizeUnit;

use super::{Cli, Command};

#[test]
fn test_parse_volumes_defaults_and_global_flags() {
    let cli = Cli::try_parse_from(["sektor-cli", "volumes"]).expect("parse volumes");
    assert!(!cli.binary);
    assert!(!cli.json);
    assert_eq!(cli.size_unit(), SizeUnit::Decimal);
    assert!(matches!(cli.command, Command::Volumes));

    let after = Cli::try_parse_from(["sektor-cli", "volumes", "--binary", "--json"])
        .expect("parse trailing global flags");
    assert!(after.binary);
    assert!(after.json);
    assert_eq!(after.size_unit(), SizeUnit::Binary);
}

#[test]
fn test_parse_scan_defaults_and_options() {
    let default_cli = Cli::try_parse_from(["sektor-cli", "scan"]).expect("parse scan");
    match default_cli.command {
        Command::Scan {
            path,
            top,
            save,
            incremental,
        } => {
            assert_eq!(path, PathBuf::from("."));
            assert_eq!(top, 20);
            assert!(!save);
            assert!(!incremental);
        }
        other => panic!("expected scan command, got {other:?}"),
    }

    let custom = Cli::try_parse_from([
        "sektor-cli",
        "--binary",
        "scan",
        "/tmp/project",
        "--top",
        "5",
        "--save",
        "--json",
    ])
    .expect("parse custom scan");
    assert!(custom.binary);
    assert!(custom.json);
    match custom.command {
        Command::Scan {
            path,
            top,
            save,
            incremental,
        } => {
            assert_eq!(path, PathBuf::from("/tmp/project"));
            assert_eq!(top, 5);
            assert!(save);
            assert!(!incremental);
        }
        other => panic!("expected scan command, got {other:?}"),
    }
}

#[test]
fn test_parse_scan_incremental_long_and_short_flags() {
    for flag in ["--incremental", "-i"] {
        let cli = Cli::try_parse_from(["sektor-cli", "scan", "/tmp", flag])
            .expect("parse incremental scan");
        assert!(matches!(
            cli.command,
            Command::Scan { ref path, top: 20, save: false, incremental: true }
                if path == Path::new("/tmp")
        ));
    }
}

#[test]
fn test_parse_bloat_defaults_and_top() {
    let cli = Cli::try_parse_from(["sektor-cli", "bloat", "/Users/dev", "--top", "10"])
        .expect("parse bloat");
    match cli.command {
        Command::Bloat { path, top } => {
            assert_eq!(path, PathBuf::from("/Users/dev"));
            assert_eq!(top, 10);
        }
        other => panic!("expected bloat command, got {other:?}"),
    }

    let defaults = Cli::try_parse_from(["sektor-cli", "bloat"]).expect("parse bloat defaults");
    match defaults.command {
        Command::Bloat { path, top } => {
            assert_eq!(path, PathBuf::from("."));
            assert_eq!(top, 30);
        }
        other => panic!("expected bloat command, got {other:?}"),
    }
}

#[test]
fn test_parse_diff_defaults_and_top() {
    let defaults = Cli::try_parse_from(["sektor-cli", "diff"]).expect("parse diff defaults");
    match defaults.command {
        Command::Diff { path, top } => {
            assert_eq!(path, PathBuf::from("."));
            assert_eq!(top, 25);
        }
        other => panic!("expected diff command, got {other:?}"),
    }

    let custom = Cli::try_parse_from(["sektor-cli", "--json", "diff", "/var", "--top", "12"])
        .expect("parse custom diff");
    assert!(custom.json);
    match custom.command {
        Command::Diff { path, top } => {
            assert_eq!(path, PathBuf::from("/var"));
            assert_eq!(top, 12);
        }
        other => panic!("expected diff command, got {other:?}"),
    }
}

#[test]
fn test_parse_largest_defaults_and_options() {
    let defaults = Cli::try_parse_from(["sektor-cli", "largest"]).expect("parse largest defaults");
    assert!(matches!(
        defaults.command,
        Command::Largest { ref path, min_mb: 50, top: 25, incremental: false }
            if path == Path::new(".")
    ));

    for flag in ["--incremental", "-i"] {
        let custom = Cli::try_parse_from([
            "sektor-cli",
            "--binary",
            "largest",
            "/tmp/media",
            "--min-mb",
            "10",
            "--top",
            "8",
            flag,
            "--json",
        ])
        .expect("parse custom largest");
        assert!(custom.binary);
        assert!(custom.json);
        assert!(matches!(
            custom.command,
            Command::Largest { ref path, min_mb: 10, top: 8, incremental: true }
                if path == Path::new("/tmp/media")
        ));
    }
}

#[test]
fn test_parse_dupes_defaults_and_options() {
    let defaults = Cli::try_parse_from(["sektor-cli", "dupes"]).expect("parse dupes defaults");
    assert!(matches!(
        defaults.command,
        Command::Dupes { ref path, min_mb: 1, top: 25, incremental: false }
            if path == Path::new(".")
    ));

    for flag in ["--incremental", "-i"] {
        let custom = Cli::try_parse_from([
            "sektor-cli",
            "--json",
            "dupes",
            "/tmp/archive",
            "--min-mb",
            "5",
            "--top",
            "15",
            flag,
            "--binary",
        ])
        .expect("parse custom dupes");
        assert!(custom.binary);
        assert!(custom.json);
        assert!(matches!(
            custom.command,
            Command::Dupes { ref path, min_mb: 5, top: 15, incremental: true }
                if path == Path::new("/tmp/archive")
        ));
    }
}

#[test]
fn test_parse_rejects_unknown_subcommand() {
    let err = Cli::try_parse_from(["sektor-cli", "unknown"]);
    assert!(err.is_err());
}
