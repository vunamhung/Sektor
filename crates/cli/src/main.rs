mod commands;
mod json_output;
mod output;
mod scan_sync;
mod table;

#[cfg(test)]
mod json_output_tests;
#[cfg(test)]
mod output_tests;

use std::io::Write as _;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use sektor_core::SizeUnit;

/// Fast disk space analyzer and developer bloat detector.
#[derive(Debug, Parser)]
#[command(
    name = "sektor-cli",
    version,
    about = "Fast disk space analyzer and developer bloat detector"
)]
pub(crate) struct Cli {
    /// Use binary size units (KiB/MiB/GiB, 1024-based) instead of decimal (KB/MB/GB).
    #[arg(long, global = true)]
    pub(crate) binary: bool,

    /// Emit structured JSON output.
    #[arg(long, global = true)]
    pub(crate) json: bool,

    #[command(subcommand)]
    pub(crate) command: Command,
}

impl Cli {
    pub(crate) const fn size_unit(&self) -> SizeUnit {
        if self.binary {
            SizeUnit::Binary
        } else {
            SizeUnit::Decimal
        }
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List mounted volumes, Full Disk Access status, and APFS local snapshots.
    Volumes,

    /// Scan a directory and report disk usage and top children.
    Scan {
        /// Directory path to scan.
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Maximum number of top children to display.
        #[arg(long, default_value_t = 20)]
        top: usize,

        /// Persist the scan snapshot to the shared SQLite database and binary index cache.
        #[arg(long)]
        save: bool,

        /// Reuse the cached binary index and incrementally patch changed directories.
        #[arg(short = 'i', long)]
        incremental: bool,
    },

    /// Detect reclaimable developer and AI storage bloat.
    Bloat {
        /// Directory path to scan for bloat.
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Maximum number of findings to display.
        #[arg(long, default_value_t = 30)]
        top: usize,
    },

    /// Compare the two most recent saved scan snapshots for a path.
    Diff {
        /// Directory path whose saved snapshots should be compared.
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Maximum number of directory deltas to display.
        #[arg(long, default_value_t = 25)]
        top: usize,
    },
}

fn main() {
    let cli = Cli::parse();
    let mut stdout = std::io::stdout().lock();
    if let Err(err) = commands::run(&cli, &mut stdout) {
        if err
            .root_cause()
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe)
        {
            return;
        }
        let _ = writeln!(std::io::stderr().lock(), "error: {err:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    if path == std::path::Path::new("/tmp")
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
    fn test_parse_rejects_unknown_subcommand() {
        let err = Cli::try_parse_from(["sektor-cli", "unknown"]);
        assert!(err.is_err());
    }
}
