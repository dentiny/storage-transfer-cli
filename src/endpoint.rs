use std::env;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use opendal::Operator;
use opendal::services::{Fs, S3};

use crate::Result;

#[derive(Clone)]
pub(crate) enum Endpoint {
    Local(PathBuf),
    S3 { bucket: String, prefix: String },
}

impl FromStr for Endpoint {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        if let Some(s3) = value.strip_prefix("s3://") {
            let (bucket, prefix) = s3.split_once('/').unwrap_or((s3, ""));
            if bucket.is_empty() {
                return Err("an S3 location requires a bucket name".into());
            }
            if matches!(bucket, "." | "..")
                || !bucket
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
            {
                return Err("invalid S3 bucket name".into());
            }
            let prefix = prefix.strip_suffix('/').unwrap_or(prefix);
            if (!prefix.is_empty()
                && (prefix.trim() != prefix
                    || prefix
                        .split('/')
                        .any(|part| matches!(part, "" | "." | ".."))))
                || s3.ends_with("//")
            {
                return Err("an S3 prefix must contain non-empty components other than '.' or '..' and have no surrounding whitespace".into());
            }
            return Ok(Self::S3 {
                bucket: bucket.into(),
                prefix: prefix.into(),
            });
        }
        let path = Path::new(value);
        if value.is_empty() {
            return Err("a local directory path cannot be empty".into());
        }
        if value.contains("://") && !path.is_absolute() && !value.starts_with("./") {
            return Err("expected a local directory path or s3://BUCKET[/PREFIX]".into());
        }
        Ok(Self::Local(path.into()))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct S3Options<'a> {
    pub(crate) endpoint: Option<&'a str>,
    pub(crate) region: Option<&'a str>,
    pub(crate) profile: Option<&'a str>,
}

impl S3Options<'_> {
    fn effective_endpoint(self) -> Option<String> {
        self.endpoint
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                ["AWS_ENDPOINT_URL", "AWS_ENDPOINT", "AWS_S3_ENDPOINT"]
                    .into_iter()
                    .find_map(|name| env::var(name).ok())
            })
            .map(|value| {
                value
                    .strip_prefix("https://")
                    .unwrap_or(&value)
                    .trim_end_matches('/')
                    .to_owned()
            })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Side {
    Source,
    Destination,
}

impl Endpoint {
    pub(crate) fn is_local(&self) -> bool {
        matches!(self, Self::Local(_))
    }

    pub(crate) fn resolve(self, options: S3Options<'_>, side: Side) -> Result<Self> {
        let Self::Local(path) = self else {
            return Ok(self);
        };
        let label = match side {
            Side::Source => "source",
            Side::Destination => "destination",
        };
        if options.endpoint.is_some() || options.region.is_some() || options.profile.is_some() {
            return Err(format!(
                "{label} endpoint, region, and profile options require an S3 location"
            )
            .into());
        }
        let directory = if matches!(side, Side::Source) {
            path.canonicalize()
                .map_err(|error| format!("source directory '{}': {error}", path.display()))?
        } else {
            resolve_path(&path)?
        };
        match directory.metadata() {
            Ok(metadata) if metadata.is_dir() => {}
            Err(error)
                if matches!(side, Side::Destination) && error.kind() == ErrorKind::NotFound => {}
            Ok(_) => {
                return Err(format!("{label} '{}' is not a directory", directory.display()).into());
            }
            Err(error) => {
                return Err(format!("{label} directory '{}': {error}", directory.display()).into());
            }
        }
        Ok(Self::Local(directory))
    }

    pub(crate) fn operator(&self, options: S3Options<'_>) -> Result<Operator> {
        match self {
            Self::Local(path) => {
                let root = path
                    .to_str()
                    .ok_or("local directory path must be valid UTF-8")?;
                Ok(Operator::new(Fs::default().root(root))?)
            }
            Self::S3 { bucket, prefix } => {
                let mut builder = S3::default().bucket(bucket).root(prefix);
                if let Some(endpoint) = options.endpoint {
                    builder = builder.endpoint(endpoint);
                }
                if let Some(region) = options.region {
                    builder = builder.region(region);
                }
                if let Some(profile) = options.profile {
                    builder = builder.profile(profile);
                }
                Ok(Operator::new(builder)?)
            }
        }
    }
}

pub(crate) fn validate_paths(
    source: &Endpoint,
    destination: &Endpoint,
    source_options: S3Options<'_>,
    destination_options: S3Options<'_>,
    report: Option<&Path>,
) -> Result<Option<PathBuf>> {
    match (source, destination) {
        (Endpoint::Local(source), Endpoint::Local(destination))
            if source.starts_with(destination) || destination.starts_with(source) =>
        {
            return Err("source and destination directories must not overlap".into());
        }
        (
            Endpoint::S3 {
                bucket: source_bucket,
                prefix: source_prefix,
            },
            Endpoint::S3 {
                bucket: destination_bucket,
                prefix: destination_prefix,
            },
        ) if source_bucket == destination_bucket
            && source_options.effective_endpoint() == destination_options.effective_endpoint()
            && prefixes_overlap(source_prefix, destination_prefix) =>
        {
            return Err(
                "source and destination S3 prefixes must not overlap in the same bucket".into(),
            );
        }
        _ => {}
    }

    let Some(report) = report else {
        return Ok(None);
    };
    let report = resolve_path(report)?;
    for endpoint in [source, destination] {
        if let Endpoint::Local(root) = endpoint
            && report.starts_with(root)
        {
            return Err("the report must be outside the source and destination directories".into());
        }
    }
    Ok(Some(report))
}

fn prefixes_overlap(left: &str, right: &str) -> bool {
    fn contains(root: &str, prefix: &str) -> bool {
        root.is_empty()
            || root == prefix
            || prefix
                .strip_prefix(root)
                .is_some_and(|suffix| suffix.starts_with('/'))
    }
    contains(left, right) || contains(right, left)
}

// Canonicalize existing components, including symlinks, before comparing roots.
// OpenDAL creates the missing destination components after validation.
fn resolve_path(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut missing = Vec::new();
    let mut existing = absolute.as_path();
    loop {
        match existing.canonicalize() {
            Ok(mut resolved) => {
                resolved.extend(missing.into_iter().rev());
                return Ok(resolved);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                match existing.symlink_metadata() {
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    _ => return Err(format!("path '{}': {error}", path.display()).into()),
                }
                let name = existing
                    .file_name()
                    .ok_or_else(|| format!("cannot resolve '{}': {error}", path.display()))?;
                missing.push(name);
                existing = existing
                    .parent()
                    .expect("a path with a file name has a parent");
            }
            Err(error) => return Err(format!("path '{}': {error}", path.display()).into()),
        }
    }
}
