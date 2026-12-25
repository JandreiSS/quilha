//! Where the bytes come from: the GLB chunk, `data:` URIs and relative files.

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

use crate::error::{Fail, malformed, short, unsupported};

/// Limit for the model file and for everything it pulls in.
pub(crate) const MAX_BYTES: u64 = 1 << 30;

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Reads a regular file of at most `limit` bytes.
pub(crate) fn read_file(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    // Checked before opening: devices and pipes would block or never end.
    if !std::fs::metadata(path)?.is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("the file is too large to load"));
    }
    Ok(bytes)
}

/// Resolves URIs, counting the bytes loaded so that repeating one is bounded.
pub(crate) struct Resolver<'a> {
    base: Option<&'a Path>,
    left: u64,
}

impl<'a> Resolver<'a> {
    pub(crate) fn new(base: Option<&'a Path>) -> Self {
        Self {
            base,
            left: MAX_BYTES,
        }
    }

    pub(crate) fn load(&mut self, uri: &str) -> Result<Vec<u8>, Fail> {
        let bytes = if let Some(data) = uri.strip_prefix("data:") {
            decode_data(data)?
        } else {
            self.load_file(uri)?
        };
        self.left = self
            .left
            .checked_sub(bytes.len() as u64)
            .ok_or_else(|| unsupported("the model loads more than 1 GiB; split it"))?;
        Ok(bytes)
    }

    fn load_file(&self, uri: &str) -> Result<Vec<u8>, Fail> {
        let decoded = relative_path(uri)?;
        let base = self.base.ok_or_else(|| {
            unsupported(
                "the model refers to external files but was parsed from memory without a base \
                 folder; pass one to parse_gltf or use load_gltf",
            )
        })?;
        let path = base.join(&*decoded);
        read_file(&path, self.left).map_err(|cause| Fail::read(&path, cause))
    }
}

/// The path that the URI of an external file stands for, relative to the folder
/// of the model.
fn relative_path(uri: &str) -> Result<Cow<'_, str>, Fail> {
    let decoded = percent_encoding::percent_decode_str(uri)
        .decode_utf8()
        .map_err(|_| malformed("a URI is not UTF-8 after percent decoding"))?;
    // A colon means a scheme (http:, file:), a drive or a stream.
    if decoded.contains(':') || decoded.starts_with(['/', '\\']) {
        return Err(unsupported(format!(
            "URI `{}` is not a relative path; put the file next to the model and refer to it \
             by a relative path",
            short(&decoded)
        )));
    }
    Ok(decoded)
}

/// The file that loading `uri` opens, or `None` for data embedded in it.
pub(crate) fn external_file(base: &Path, uri: &str) -> Result<Option<PathBuf>, Fail> {
    if uri.starts_with("data:") {
        return Ok(None);
    }
    Ok(Some(base.join(&*relative_path(uri)?)))
}

fn decode_data(data: &str) -> Result<Vec<u8>, Fail> {
    let (header, payload) = data
        .split_once(',')
        .ok_or_else(|| malformed("a data URI has no `,`"))?;
    if !header.ends_with(";base64") {
        return Err(unsupported(
            "a data URI is not base64; export with base64 or separate files",
        ));
    }
    BASE64
        .decode(payload)
        .map_err(|_| malformed("a data URI has invalid base64"))
}
