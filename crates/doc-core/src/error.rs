use thiserror::Error;

/// Errors carry only static descriptions, never text from the document,
/// so they are safe to log.
#[derive(Debug, Error)]
pub enum DocError {
    #[error("file too large: {0}")]
    TooLarge(&'static str),
    #[error("unsupported format: {0}")]
    Unsupported(&'static str),
    /// Word 97-2003 (.doc) or PowerPoint 97-2003 (.ppt): "doc" or "ppt".
    #[error("old office format: {0}")]
    OldOffice(&'static str),
    #[error("password-protected, encrypted or copy-protected")]
    Encrypted,
    #[error("corrupt or malformed: {0}")]
    Corrupt(&'static str),
    #[error("timed out")]
    Timeout,
    #[error("i/o error: {0:?}")]
    Io(std::io::ErrorKind),
    #[error("internal error")]
    Internal,
}

impl From<std::io::Error> for DocError {
    fn from(e: std::io::Error) -> Self {
        DocError::Io(e.kind())
    }
}

impl DocError {
    /// Short machine code for the frontend.
    pub fn code(&self) -> &'static str {
        match self {
            DocError::TooLarge(_) => "too_large",
            DocError::Unsupported(_) | DocError::OldOffice(_) => "unsupported",
            DocError::Encrypted => "encrypted",
            DocError::Corrupt(_) => "corrupt",
            DocError::Timeout => "timeout",
            DocError::Io(_) => "io",
            DocError::Internal => "internal",
        }
    }

    /// The only text the user sees: plain and generic.
    pub fn user_message(&self) -> &'static str {
        match self {
            DocError::TooLarge(_) => "This file is too large to open on your phone.",
            DocError::Unsupported(_) => "DocReader can't read this kind of file yet.",
            DocError::OldOffice("ppt") => {
                "This is an old PowerPoint 97-2003 file (.ppt). DocReader can't open these yet: save it as .pptx in another app to read it here."
            }
            DocError::OldOffice(_) => {
                "This is an old Word 97-2003 file (.doc). DocReader can't open these yet: save it as .docx in another app to read it here."
            }
            DocError::Encrypted => "This file is password-protected or copy-protected, so it can't be opened.",
            DocError::Corrupt(_) => "This file seems to be damaged, so it can't be opened.",
            DocError::Timeout => "This file took too long to open, so DocReader stopped.",
            DocError::Io(_) => "DocReader couldn't read this file from your phone.",
            DocError::Internal => "Something went wrong while opening this file.",
        }
    }
}

pub type Result<T> = std::result::Result<T, DocError>;
