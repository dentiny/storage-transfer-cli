mod endpoint;

use std::error::Error;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use storage_transfer_lib::{TransferConfig, TransferEngine, TransferLimits, TransferProgress};

use endpoint::{Endpoint, S3Options, Side, validate_paths};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Recursively copy files while preserving their relative paths.
    Copy(CopyArgs),
}

#[derive(Args)]
struct CopyArgs {
    /// Source directory or s3://BUCKET[/PREFIX].
    source: Endpoint,
    /// Destination directory or s3://BUCKET[/PREFIX].
    destination: Endpoint,
    /// S3-compatible service URL for the source.
    #[arg(long)]
    source_endpoint: Option<String>,
    /// Signing region for the source S3 bucket.
    #[arg(long)]
    source_region: Option<String>,
    /// AWS shared-config profile for the source S3 bucket.
    #[arg(long)]
    source_profile: Option<String>,
    /// S3-compatible service URL for the destination.
    #[arg(long)]
    destination_endpoint: Option<String>,
    /// Signing region for the destination S3 bucket.
    #[arg(long)]
    destination_region: Option<String>,
    /// AWS shared-config profile for the destination S3 bucket.
    #[arg(long)]
    destination_profile: Option<String>,
    /// Write a JSONL report to a new file.
    #[arg(long, value_name = "FILE")]
    report: Option<PathBuf>,
    /// Verify existing destination metadata and skip eligible objects.
    #[arg(long)]
    resume: bool,
    /// Print progress to stderr once per second.
    #[arg(long)]
    progress: bool,
    /// Maximum queued objects waiting for copy workers.
    #[arg(long)]
    max_queued_objects: Option<usize>,
    /// Maximum concurrent HTTP requests across both endpoints.
    #[arg(long)]
    max_http_requests: Option<usize>,
    /// Maximum concurrent directory listing tasks.
    #[arg(long)]
    list_concurrency: Option<usize>,
    /// Use one delimiter-free listing for the S3 source.
    #[arg(long)]
    flat_s3_listing: bool,
    /// Transfer chunk size in bytes.
    #[arg(long, value_name = "BYTES")]
    chunk_size: Option<usize>,
    /// Maximum concurrent chunk reads per object.
    #[arg(long)]
    read_concurrency: Option<usize>,
    /// Extra chunks buffered ahead per object.
    #[arg(long)]
    read_prefetch: Option<usize>,
    /// Maximum concurrent writes per object.
    #[arg(long)]
    write_concurrency: Option<usize>,
}

impl CopyArgs {
    fn transfer_config(&self) -> Result<TransferConfig> {
        let mut config = TransferConfig::default();
        let defaults = config.limits;
        config.limits = TransferLimits::new(
            self.max_queued_objects
                .unwrap_or(defaults.max_queued_objects()),
            self.max_http_requests
                .unwrap_or(defaults.max_ongoing_http_requests()),
        )?
        .with_list_concurrency(self.list_concurrency.unwrap_or(defaults.list_concurrency()))?
        .with_write_concurrency(
            self.write_concurrency
                .unwrap_or(defaults.write_concurrency()),
        )?;
        if self.flat_s3_listing {
            if self.source.is_local() {
                return Err("--flat-s3-listing requires an S3 source".into());
            }
            config.limits = config.limits.with_flat_s3_listing();
        }
        config.chunk_size = self.chunk_size.unwrap_or(config.chunk_size);
        config.read.concurrency = self.read_concurrency.unwrap_or(config.read.concurrency);
        config.read.prefetch = self.read_prefetch.unwrap_or(config.read.prefetch);
        Ok(config)
    }

    async fn run(self) -> Result<()> {
        let config = self.transfer_config()?;
        let source_options = S3Options {
            endpoint: self.source_endpoint.as_deref(),
            region: self.source_region.as_deref(),
            profile: self.source_profile.as_deref(),
        };
        let destination_options = S3Options {
            endpoint: self.destination_endpoint.as_deref(),
            region: self.destination_region.as_deref(),
            profile: self.destination_profile.as_deref(),
        };
        let source = self.source.resolve(source_options, Side::Source)?;
        let destination = self
            .destination
            .resolve(destination_options, Side::Destination)?;
        let report = validate_paths(
            &source,
            &destination,
            source_options,
            destination_options,
            self.report.as_deref(),
        )?;

        if !source.is_local() || !destination.is_local() {
            opendal::install_default();
        }
        let source_operator = source.operator(source_options)?;
        let destination_operator = destination.operator(destination_options)?;
        let mut engine = if source.is_local() {
            TransferEngine::new_local(source_operator, destination_operator, config)?
        } else {
            TransferEngine::new(source_operator, destination_operator, config)?
        };
        if self.resume {
            engine = engine.with_verify_existing()?;
        }
        let summary = run_transfer(&mut engine, report.as_deref(), self.progress).await?;
        writeln!(
            io::stdout().lock(),
            "Copied {} objects ({} bytes)",
            summary.copied_objects,
            summary.copied_bytes,
        )?;
        Ok(())
    }
}

async fn run_transfer(
    engine: &mut TransferEngine,
    report: Option<&Path>,
    show_progress: bool,
) -> storage_transfer_lib::Result<TransferProgress> {
    let progress = engine.subscribe();
    let transfer = async {
        match report {
            Some(path) => engine.run_with_report(path).await,
            None => engine.run().await,
        }
    };
    if !show_progress {
        return transfer.await;
    }

    tokio::pin!(transfer);
    let period = Duration::from_secs(1);
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            result = &mut transfer => return result,
            _ = ticks.tick() => {
                let current = *progress.borrow();
                eprintln!(
                    "Listed {} objects, read {} bytes, copied {} objects ({} bytes)",
                    current.listed_objects, current.read_bytes,
                    current.copied_objects, current.copied_bytes,
                );
            }
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let Command::Copy(args) = Cli::parse().command;
    match args.run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
