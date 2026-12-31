use std::path::Path;

/// Why a model could not be loaded. `file` is the model being loaded.
#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    /// The model or one of the files it refers to is missing or unreadable.
    #[error(
        "{file}: cannot read `{path}`: {cause}. Check that the file exists, is readable and was \
         copied together with the model"
    )]
    Read {
        file: String,
        path: String,
        #[source]
        cause: std::io::Error,
    },
    #[error("{file}: not a valid model: {reason}. Export it again as glTF 2.0 or FBX")]
    Malformed { file: String, reason: String },
    /// Valid glTF that uses something not implemented here.
    #[error("{file}: not supported: {reason}")]
    Unsupported { file: String, reason: String },
    #[error("{file}: bad texture: {reason}. Save the texture as PNG or JPEG and export again")]
    Image { file: String, reason: String },
    /// The map of bones beside a model or a clip.
    #[error("{file}: bad map of bones: {reason}")]
    BadBones { file: String, reason: String },
    /// The image of a sprite is missing or unreadable.
    #[error("{file}: cannot read the image: {cause}. Check that the file exists and is readable")]
    ImageRead {
        file: String,
        #[source]
        cause: std::io::Error,
    },
    #[error("{file}: bad image: {reason}. Save it again as a PNG of up to 8192 pixels a side")]
    BadImage { file: String, reason: String },
}

/// An [`AssetError`] that does not know its model file yet.
pub(crate) enum Fail {
    Read(String, std::io::Error),
    Malformed(String),
    Unsupported(String),
    Image(String),
}

impl Fail {
    pub(crate) fn read(path: &Path, cause: std::io::Error) -> Self {
        Self::Read(path.display().to_string(), cause)
    }

    pub(crate) fn in_file(self, file: String) -> AssetError {
        match self {
            Self::Read(path, cause) => AssetError::Read { file, path, cause },
            Self::Malformed(reason) => AssetError::Malformed {
                file,
                reason: short(&reason),
            },
            Self::Unsupported(reason) => AssetError::Unsupported {
                file,
                reason: short(&reason),
            },
            Self::Image(reason) => AssetError::Image {
                file,
                reason: short(&reason),
            },
        }
    }
}

/// Text that comes from the file may be huge (a data URI, for instance).
pub(crate) fn short(text: &str) -> String {
    const MAX: usize = 300;
    match text.char_indices().nth(MAX) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

pub(crate) fn malformed(reason: impl Into<String>) -> Fail {
    Fail::Malformed(reason.into())
}

pub(crate) fn unsupported(reason: impl Into<String>) -> Fail {
    Fail::Unsupported(reason.into())
}
