//! What the interface is told when a command fails: a small code and a fixed sentence. Neither
//! can carry a path, a file name or document text, because both are chosen here.

use kotev_app::AppError;
use kotev_app::ports::{PortError, PortErrorKind};
use kotev_crypto::enrolment::NOT_ENROLLED;
use kotev_domain::DomainError;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "shell", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// This PC has not pinned the Authority's key yet.
    NotEnrolled,
    /// This key may not see or do that.
    NotAllowed,
    NotFound,
    /// The tender was shredded. Nothing of it is shown.
    Shredded,
    /// The tender rules refuse the change.
    Refused,
    /// Something this PC needs cannot be reached now. Retrying later may work.
    Unavailable,
    /// Stored or received data failed a check.
    Corrupt,
    /// The operating system or a policy refused.
    Denied,
    Conflict,
    Invalid,
    /// Enrolment: the typed code is not a code at all, or fails its own checksum.
    CodeMistyped,
    /// Enrolment: the code is not the code of the directory's Authority key.
    CodeMismatch,
    /// Enrolment: the directory does not list this PC as active.
    NotListed,
    /// Enrolment: this PC already trusts another Authority key.
    AlreadyPinned,
    /// Enrolment: the file is not a signed device directory, or it changed after signing.
    DirectoryRefused,
}

/// A failed command, as the interface receives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, thiserror::Error)]
#[cfg_attr(feature = "shell", derive(specta::Type))]
#[error("{message}")]
pub struct CommandError {
    pub code: ErrorCode,
    pub message: &'static str,
}

impl CommandError {
    pub const fn new(code: ErrorCode) -> Self {
        let message = match code {
            ErrorCode::NotEnrolled => "This PC is not enrolled with your organisation yet.",
            ErrorCode::NotAllowed => "Your key does not allow this.",
            ErrorCode::NotFound => "That item is not on this PC.",
            ErrorCode::Shredded => "This tender was shredded.",
            ErrorCode::Refused => "The tender rules do not allow this change.",
            ErrorCode::Unavailable => "Something KotevIQ needs is out of reach. Try again later.",
            ErrorCode::Corrupt => "Stored or received data failed a check.",
            ErrorCode::Denied => "The operating system or a policy refused this.",
            ErrorCode::Conflict => "This was changed elsewhere first.",
            ErrorCode::Invalid => "KotevIQ cannot accept this input.",
            ErrorCode::CodeMistyped => "The code has a typing error.",
            ErrorCode::CodeMismatch => "The code is not the code of the Authority key in this directory.",
            ErrorCode::NotListed => "The directory does not list this PC.",
            ErrorCode::AlreadyPinned => "This PC already trusts another Authority key.",
            ErrorCode::DirectoryRefused => "This file is not a signed device directory KotevIQ can read.",
        };
        Self { code, message }
    }
}

impl From<PortError> for CommandError {
    fn from(error: PortError) -> Self {
        if error == NOT_ENROLLED {
            return Self::new(ErrorCode::NotEnrolled);
        }
        Self::new(match error.kind {
            PortErrorKind::Unavailable => ErrorCode::Unavailable,
            PortErrorKind::Conflict => ErrorCode::Conflict,
            PortErrorKind::Corrupt => ErrorCode::Corrupt,
            PortErrorKind::Denied => ErrorCode::Denied,
            PortErrorKind::NotFound => ErrorCode::NotFound,
            PortErrorKind::Invalid => ErrorCode::Invalid,
        })
    }
}

impl From<DomainError> for CommandError {
    fn from(error: DomainError) -> Self {
        Self::new(match error {
            DomainError::NotAllowed => ErrorCode::NotAllowed,
            DomainError::Shredded => ErrorCode::Shredded,
            DomainError::NoTender | DomainError::UnknownReference => ErrorCode::NotFound,
            _ => ErrorCode::Refused,
        })
    }
}

impl From<AppError> for CommandError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::Domain(error) => error.into(),
            AppError::Port(error) => error.into(),
            AppError::SectionPrivate => Self::new(ErrorCode::NotAllowed),
            AppError::Encoding | AppError::CreatesAWorkPack => Self::new(ErrorCode::Invalid),
            // Each clears after a sync, so the shell offers one.
            AppError::OwnHistoryBehind | AppError::OwnEventWaits | AppError::NotPulledSinceStart => {
                Self::new(ErrorCode::Unavailable)
            }
        }
    }
}
