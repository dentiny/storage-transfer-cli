# storage-transfer-cli

Copy directory trees between local filesystems and S3-compatible buckets.
`copy` preserves relative paths and delegates streaming, retries, and create-only
writes to [storage-transfer-lib](https://github.com/dentiny/storage-transfer-lib).

## Install

Requires Rust 1.91 or later. From this checkout, run:

```sh
cargo install --locked --path .
```

## Copy files

```sh
storage-transfer-cli copy ./input ./output --report transfer.jsonl
storage-transfer-cli copy ./input s3://example-bucket/backups/ --destination-region us-west-2
storage-transfer-cli copy s3://example-bucket/backups/ ./restored --source-region us-west-2
storage-transfer-cli copy s3://source-bucket/data/ s3://destination-bucket/archive/ \
  --source-region us-west-2 --destination-region us-east-1 \
  --source-profile reader --destination-profile writer --progress
```

The last example maps `data/nested/file.txt` to `archive/nested/file.txt`. An S3
location without a prefix selects the bucket root. Prefixes are directory
prefixes and are passed literally. A local source directory and any S3 buckets
must already exist. A missing local destination is created automatically.

For S3, OpenDAL loads credentials from its default AWS provider chain. Use the
standard AWS credential environment variables, including `AWS_SESSION_TOKEN`
when applicable, or shared AWS profiles. Explicit profile flags select the shared
profile per side. If you need separate profile credentials, unset AWS credential
environment variables so the environment provider does not take precedence. Set
region flags or set `AWS_REGION` or `AWS_DEFAULT_REGION` for both sides.

For an S3-compatible service such as OCI Object Storage, pass its S3 URL with
`--source-endpoint` and/or `--destination-endpoint`, and set the region for each
bucket. For OCI, configure an OCI Customer Secret Key through AWS credentials.
The source credentials need list and read access. The destination credentials
need write access, including multipart operations, plus metadata read access if
you enable `--resume`.

## Transfer behavior

- Keep the source unchanged during the entire run. Choose non-overlapping roots,
  including when two S3 endpoint URLs refer to the same underlying bucket.
  A local source may contain links within its root, provided they do not form
  directory cycles.
- Existing destination files and objects are never overwritten. `--resume` uses
  the library's metadata checks and skips an existing object if either side
  lacks an ETag, as is typical for local files. Use a fresh destination if the
  existing files are untrusted or may be partial.
- `--report FILE` creates a JSONL audit report with per-object outcomes and a
  final status. Use a new path outside the source and destination directories for
  each run.
- A successful run prints the copied-object and byte totals. `--progress` also
  prints periodic counters to stderr. A failed run exits nonzero and completed
  copies remain in place. Empty directories and local permissions, ownership,
  and timestamps are not preserved.

Run `storage-transfer-cli copy --help` for all options, including queue, HTTP,
listing, chunk-size, and per-object concurrency controls.
