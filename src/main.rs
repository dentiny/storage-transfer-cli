mod transfer_args;

use std::error::Error;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use opendal::{Operator, OperatorUri};
use storage_transfer_lib::TransferEngine;

use transfer_args::TransferArgs;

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
    Copy {
        /// Source path or OpenDAL URI.
        source: String,
        /// Destination path or OpenDAL URI.
        destination: String,
        /// Write a JSONL report to a new file.
        #[arg(long)]
        report: Option<PathBuf>,
        /// Skip existing destination files after checking metadata.
        ///
        /// Fail on a metadata mismatch. If either file has no ETag, skip the
        /// destination file without comparing metadata.
        #[arg(long)]
        skip_existing: bool,
        #[command(flatten, next_help_heading = "Transfer settings")]
        transfer: TransferArgs,
    },
}

fn location(value: &str) -> Result<OperatorUri> {
    if value.contains("://") && !Path::new(value).is_absolute() && !value.starts_with("./") {
        Ok(OperatorUri::new(value, [])?)
    } else {
        let absolute = std::path::absolute(value)?;
        let root = absolute
            .into_os_string()
            .into_string()
            .map_err(|_| "directory path must be UTF-8")?;
        Ok(OperatorUri::new("fs", [("root".into(), root)])?)
    }
}

fn filesystem_root(uri: &OperatorUri) -> Result<Option<PathBuf>> {
    if !matches!(uri.scheme(), "fs" | "file") {
        return Ok(None);
    }
    if uri.name().is_some_and(|host| host != "localhost") {
        return Err("a filesystem URI must refer to this machine".into());
    }
    let root = uri
        .option("root")
        .map(PathBuf::from)
        .or_else(|| uri.root().map(|path| Path::new("/").join(path)))
        .ok_or("a filesystem URI requires a directory path")?;
    Ok(Some(std::path::absolute(root)?))
}

// Resolve links in existing ancestors without creating a missing destination.
fn resolve_path(path: &Path) -> std::io::Result<PathBuf> {
    match path.canonicalize() {
        Ok(path) => Ok(path),
        Err(error)
            if error.kind() == ErrorKind::NotFound
                && path
                    .symlink_metadata()
                    .is_err_and(|error| error.kind() == ErrorKind::NotFound) =>
        {
            let (parent, name) = path.parent().zip(path.file_name()).ok_or(error)?;
            Ok(resolve_path(parent)?.join(name))
        }
        Err(error) => Err(error),
    }
}

async fn copy(
    source: &str,
    destination: &str,
    report: Option<&Path>,
    skip_existing: bool,
    transfer: TransferArgs,
) -> Result<()> {
    let config = transfer.config()?;
    let source = location(source)?;
    let destination = location(destination)?;
    let source_root = filesystem_root(&source)?
        .map(|root| {
            let resolved = root
                .canonicalize()
                .map_err(|error| format!("source directory '{}': {error}", root.display()))?;
            if !resolved.is_dir() {
                return Err(format!(
                    "source '{}' is not a directory",
                    resolved.display()
                ));
            }
            Ok(resolved)
        })
        .transpose()?;
    let destination_root = filesystem_root(&destination)?
        .as_deref()
        .map(resolve_path)
        .transpose()?;
    if let Some(root) = &destination_root
        && root.metadata().is_ok_and(|metadata| !metadata.is_dir())
    {
        return Err(format!("destination '{}' is not a directory", root.display()).into());
    }
    if let (Some(source), Some(destination)) = (&source_root, &destination_root)
        && (source.starts_with(destination) || destination.starts_with(source))
    {
        return Err("source and destination directories must not overlap".into());
    }
    if source == destination {
        return Err("source and destination must be different locations".into());
    }
    if let Some(report) = report {
        let report = resolve_path(&std::path::absolute(report)?)?;
        if source_root
            .iter()
            .chain(&destination_root)
            .any(|root| report.starts_with(root))
        {
            return Err("the report must be outside the source and destination directories".into());
        }
    }

    opendal::install_default();
    let source = Operator::from_uri(source).map_err(|error| format!("source: {error}"))?;
    let destination =
        Operator::from_uri(destination).map_err(|error| format!("destination: {error}"))?;
    let mut engine = if source_root.is_some() {
        TransferEngine::new_local(source, destination, config)?
    } else {
        TransferEngine::new(source, destination, config)?
    };
    if skip_existing {
        engine = engine.with_verify_existing()?;
    }
    let summary = match report {
        Some(path) => engine.run_with_report(path).await?,
        None => engine.run().await?,
    };
    println!(
        "Copied {} objects ({} bytes)",
        summary.copied_objects, summary.copied_bytes
    );
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let Command::Copy {
        source,
        destination,
        report,
        skip_existing,
        transfer,
    } = Cli::parse().command;
    match copy(
        &source,
        &destination,
        report.as_deref(),
        skip_existing,
        transfer,
    )
    .await
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
