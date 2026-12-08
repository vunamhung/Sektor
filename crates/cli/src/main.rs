mod analysis_commands;
mod analysis_output;
mod commands;
mod json_output;
mod output;
mod scan_sync;
mod table;

#[cfg(test)]
mod analysis_output_tests;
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

    /// List the largest locally-resident files under a directory.
    Largest {
        /// Directory path to scan.
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Minimum file size in megabytes (decimal MB).
        #[arg(long, default_value_t = 50)]
        min_mb: u64,

        /// Maximum number of files to display.
        #[arg(long, default_value_t = 25)]
        top: usize,

        /// Reuse the cached binary index and incrementally patch changed directories.
        #[arg(short = 'i', long)]
        incremental: bool,
    },

    /// Find content-identical duplicate file groups under a directory.
    Dupes {
        /// Directory path to scan.
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Minimum file size in megabytes (decimal MB).
        #[arg(long, default_value_t = 1)]
        min_mb: u64,

        /// Maximum number of duplicate groups to display.
        #[arg(long, default_value_t = 25)]
        top: usize,

        /// Reuse the cached binary index and incrementally patch changed directories.
        #[arg(short = 'i', long)]
        incremental: bool,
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
#[path = "main_tests.rs"]
mod tests;
