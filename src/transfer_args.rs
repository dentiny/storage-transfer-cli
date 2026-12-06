use std::time::Duration;

use clap::{Args, builder::RangedU64ValueParser};
use storage_transfer_lib::{
    ReadConfig, RetryConfig, TimeoutConfig, TransferConfig, TransferLimits,
};

#[derive(Args)]
pub(crate) struct TransferArgs {
    /// Maximum number of objects queued for copying.
    #[arg(long, default_value_t = TransferLimits::default().max_queued_objects())]
    max_queued_objects: usize,
    /// Maximum total concurrent HTTP requests across both endpoints.
    #[arg(long, default_value_t = TransferLimits::default().max_ongoing_http_requests())]
    max_ongoing_http_requests: usize,
    /// Maximum concurrent directory listing tasks.
    #[arg(long, default_value_t = TransferLimits::default().list_concurrency())]
    list_concurrency: usize,
    /// Maximum concurrent writes per object, capped by the HTTP request limit.
    #[arg(long, default_value_t = TransferLimits::default().write_concurrency())]
    write_concurrency: usize,
    /// Maximum number of write parts per object.
    #[arg(long, default_value_t = TransferLimits::default().max_parts().get())]
    max_parts: u64,
    /// List an S3 source without a delimiter, using one pagination chain.
    #[arg(long)]
    flat_s3_listing: bool,
    /// Read chunk size and minimum write part size in bytes.
    #[arg(
        long,
        value_name = "BYTES",
        value_parser = RangedU64ValueParser::<usize>::new().range(1..),
        default_value_t = TransferConfig::default().chunk_size,
    )]
    chunk_size: usize,
    /// Timeout per operation attempt, in milliseconds.
    #[arg(
        long,
        value_name = "MS",
        value_parser = clap::value_parser!(u64).range(1..),
        default_value_t = TimeoutConfig::default().operation.as_millis() as u64,
    )]
    operation_timeout_ms: u64,
    /// Timeout per I/O attempt, in milliseconds.
    #[arg(
        long,
        value_name = "MS",
        value_parser = clap::value_parser!(u64).range(1..),
        default_value_t = TimeoutConfig::default().io.as_millis() as u64,
    )]
    io_timeout_ms: u64,
    /// Additional attempts after the first failure. Zero disables retries.
    #[arg(long, default_value_t = RetryConfig::default().max_retries)]
    max_retries: usize,
    /// Initial retry backoff, in milliseconds.
    #[arg(
        long,
        value_name = "MS",
        value_parser = clap::value_parser!(u64).range(1..),
        default_value_t = RetryConfig::default().delay.as_millis() as u64,
    )]
    retry_delay_ms: u64,
    /// Maximum retry backoff before jitter, in milliseconds.
    #[arg(
        long,
        value_name = "MS",
        value_parser = clap::value_parser!(u64).range(1..),
        default_value_t = RetryConfig::default().max_delay.as_millis() as u64,
    )]
    retry_max_delay_ms: u64,
    /// Maximum concurrent chunk reads per object.
    #[arg(
        long,
        value_parser = RangedU64ValueParser::<usize>::new().range(1..),
        default_value_t = ReadConfig::default().concurrency,
    )]
    read_concurrency: usize,
    /// Extra completed read chunks buffered ahead per object.
    #[arg(long, default_value_t = ReadConfig::default().prefetch)]
    read_prefetch: usize,
}

impl TransferArgs {
    pub(crate) fn config(self) -> storage_transfer_lib::Result<TransferConfig> {
        let mut limits =
            TransferLimits::new(self.max_queued_objects, self.max_ongoing_http_requests)?
                .with_list_concurrency(self.list_concurrency)?
                .with_write_concurrency(self.write_concurrency)?
                .with_max_parts(self.max_parts)?;
        if self.flat_s3_listing {
            limits = limits.with_flat_s3_listing();
        }
        Ok(TransferConfig {
            limits,
            chunk_size: self.chunk_size,
            timeout: TimeoutConfig {
                operation: Duration::from_millis(self.operation_timeout_ms),
                io: Duration::from_millis(self.io_timeout_ms),
            },
            retry: RetryConfig {
                max_retries: self.max_retries,
                delay: Duration::from_millis(self.retry_delay_ms),
                max_delay: Duration::from_millis(self.retry_max_delay_ms),
            },
            read: ReadConfig {
                concurrency: self.read_concurrency,
                prefetch: self.read_prefetch,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::{Cli, Command};

    fn parse_config(options: &[&str]) -> TransferConfig {
        let args = ["storage-transfer-cli", "copy", "in", "out"]
            .into_iter()
            .chain(options.iter().copied());
        let Command::Copy(args) = Cli::try_parse_from(args).unwrap().command;
        args.transfer.config().unwrap()
    }

    #[test]
    fn uses_the_library_defaults() {
        assert_eq!(parse_config(&[]), TransferConfig::default());
    }

    #[test]
    fn maps_every_copy_flag_to_the_transfer_config() {
        let config = parse_config(&[
            "--max-queued-objects",
            "17",
            "--max-ongoing-http-requests",
            "11",
            "--list-concurrency",
            "4",
            "--write-concurrency",
            "2",
            "--max-parts",
            "1234",
            "--flat-s3-listing",
            "--chunk-size",
            "7340032",
            "--operation-timeout-ms",
            "23000",
            "--io-timeout-ms",
            "24000",
            "--max-retries",
            "0",
            "--retry-delay-ms",
            "700",
            "--retry-max-delay-ms",
            "9800",
            "--read-concurrency",
            "3",
            "--read-prefetch",
            "6",
        ]);
        assert_eq!(
            config,
            TransferConfig {
                limits: TransferLimits::new(17, 11)
                    .unwrap()
                    .with_list_concurrency(4)
                    .unwrap()
                    .with_write_concurrency(2)
                    .unwrap()
                    .with_max_parts(1234)
                    .unwrap()
                    .with_flat_s3_listing(),
                chunk_size: 7 * 1024 * 1024,
                timeout: TimeoutConfig {
                    operation: Duration::from_secs(23),
                    io: Duration::from_secs(24),
                },
                retry: RetryConfig {
                    max_retries: 0,
                    delay: Duration::from_millis(700),
                    max_delay: Duration::from_millis(9800),
                },
                read: ReadConfig {
                    concurrency: 3,
                    prefetch: 6
                },
            },
        );
    }
}
