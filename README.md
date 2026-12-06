# storage-transfer-cli

Recursively copy files between storage locations using
[storage-transfer-lib](https://github.com/dentiny/storage-transfer-lib).
The CLI takes paths or OpenDAL URIs. This build includes the filesystem and
S3-compatible backends.

## Install

With Rust 1.91 or later, run `cargo install --locked --path .` from this checkout.

## Copy

```sh
storage-transfer-cli copy ./input ./backup --report transfer.jsonl
storage-transfer-cli copy ./input 's3://example-bucket/archive/?region=us-west-2&profile=writer'
storage-transfer-cli copy 's3://example-bucket/archive/?region=us-west-2&profile=reader' ./restore
```

Set backend options in each URI's query string. For example, set `endpoint` to
an S3-compatible service URL. Quote the URI and percent-encode reserved
characters in paths or option values. Credentials can come from the backend's
standard environment variables or profiles.

Use existing sources and buckets. A missing destination directory is created
automatically. Keep the source unchanged and choose non-overlapping roots,
including when different URI options or endpoint aliases address the same storage.
Local source links can point within the source root and must be acyclic.

Writes are create-only. `--skip-existing` checks metadata before skipping an
existing destination file and fails on a mismatch. If either side has no ETag,
it skips the existing file without comparing metadata. `--report` creates a
JSONL audit file at a new path outside both trees. Failed runs exit nonzero
and leave completed copies in place.

## Transfer settings

Run `storage-transfer-cli copy --help` for the full list of transfer settings
and their library defaults. Chunk sizes are in bytes. Timeouts and retry delays
are in milliseconds.

```sh
storage-transfer-cli copy ./input ./backup \
  --max-ongoing-http-requests 32 --read-concurrency 4 --io-timeout-ms 60000
```
