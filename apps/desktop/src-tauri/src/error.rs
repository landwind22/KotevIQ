//! What the interface is told when a command fails: a small code and a fixed sentence. Neither
//! can carry a path, a file name or document text, because both are chosen here.

use kotev_app::ports::{PortError, PortErrorKind};
use kotev_app::{AppError, NOT_SYNCED_BEFORE_THE_LOSS};
use kotev_crypto::enrolment::NOT_ENROLLED;
use kotev_domain::DomainError;
use kotev_sync::hosted::client::CLOCK_OFF;
use kotev_sync::round;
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
    /// Take-over: only a team PC that synced before the loss proposes one (ADR-0048).
    NotSyncedBeforeTheLoss,
    /// Take-over: the kept event leaves a key epoch this PC lacks, or the last one.
    TakeOverUnsealable,
    /// A granted key is not the one the tender's events name for its epoch.
    KeyNotCommitted,
    /// The stored first event of the tender does not open with the key granted to this PC yet.
    CreationDoesNotOpen,
    /// Recovery: the Work Pack could not be pulled after the keys were taken back.
    RecoveryPullFailed,
    /// Licence: this build names no vendor, so it can check no licence and no library.
    NoVendorKey,
    /// Licence: the file is not a licence this version reads.
    LicenceUnreadable,
    /// Licence: the vendor of this build did not sign the file, or it changed after signing.
    LicenceNotGenuine,
    /// Licence: genuine, and issued for another PC.
    LicenceForAnotherPc,
    /// Licence: genuine, for this PC, and past its last day.
    LicenceExpired,
    /// Update: the download does not carry the release signature for the version on offer.
    UpdateNotGenuine,
    /// A chosen file has a password, or this PC does not let KotevIQ open it. Never `Denied`, which the interface
    /// reads as "KotevIQ is locked".
    FileNotOpened,
    /// No reader on this PC takes this type of file.
    FileTypeNotRead,
    /// The tender holds a document with the same content.
    AlreadyAdded,
    /// The file has a privacy flag that nobody on this PC allowed yet (ADR-0092).
    HeldBack,
    /// The hosted Work Pack refuses this PC, because the two clocks are too far apart (ADR-0098).
    ClockOff,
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
            ErrorCode::NotSyncedBeforeTheLoss => {
                "This PC did not sync the tender before the loss, so it cannot tell the lost PC's work from a \
                 thief's. Ask for the proposal on a team PC that did."
            }
            ErrorCode::TakeOverUnsealable => {
                "This PC cannot lock the take-over under the key of the event you keep, or no new key could \
                 follow it. Keep an earlier event."
            }
            ErrorCode::KeyNotCommitted => {
                "A key granted to this PC is not the key the tender names, so it was refused. The Authority's \
                 PC grants the right key on its next sync."
            }
            ErrorCode::CreationDoesNotOpen => {
                "The tender's first record in the shared folder does not open with the key granted to this PC. \
                 It waits until the Authority's PC puts the record back."
            }
            ErrorCode::RecoveryPullFailed => {
                "The recovery could not read the tender. The keys it took back are kept: run it again."
            }
            ErrorCode::NoVendorKey => "This build of KotevIQ cannot check a licence.",
            ErrorCode::LicenceUnreadable => "This file is not a KotevIQ licence.",
            ErrorCode::LicenceNotGenuine => "KotevIQ's vendor did not sign this licence.",
            ErrorCode::LicenceForAnotherPc => "This licence was issued for another PC.",
            ErrorCode::LicenceExpired => "This licence has expired.",
            ErrorCode::UpdateNotGenuine => "This update is not signed by KotevIQ's vendor, so it was not installed.",
            ErrorCode::FileNotOpened => "The file has a password, or this PC does not let KotevIQ open it.",
            ErrorCode::FileTypeNotRead => "KotevIQ cannot read this type of file on this PC.",
            ErrorCode::AlreadyAdded => "This file was already added to the tender.",
            ErrorCode::HeldBack => "This file is held back until a person on this PC allows it.",
            ErrorCode::ClockOff => "The clock of this PC and the clock of the Work Pack server are too far apart.",
        };
        Self { code, message }
    }
}

const REFUSALS: [(PortError, ErrorCode); 10] = [
    (NOT_ENROLLED, ErrorCode::NotEnrolled),
    (crate::app::NOT_LISTED, ErrorCode::NotListed),
    (NOT_SYNCED_BEFORE_THE_LOSS, ErrorCode::NotSyncedBeforeTheLoss),
    (round::TAKE_OVER_UNSEALABLE, ErrorCode::TakeOverUnsealable),
    (round::KEY_NOT_COMMITTED, ErrorCode::KeyNotCommitted),
    (round::CREATION_DOES_NOT_OPEN, ErrorCode::CreationDoesNotOpen),
    (round::RECOVERY_PULL_FAILED, ErrorCode::RecoveryPullFailed),
    (kotev_worker_client::PASSWORD_PROTECTED, ErrorCode::FileNotOpened),
    (kotev_worker_client::UNSUPPORTED_FORMAT, ErrorCode::FileTypeNotRead),
    (CLOCK_OFF, ErrorCode::ClockOff),
];

impl From<PortError> for CommandError {
    fn from(error: PortError) -> Self {
        if let Some((_, code)) = REFUSALS.iter().find(|(refusal, _)| *refusal == error) {
            return Self::new(*code);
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
            DomainError::DuplicateDocument => ErrorCode::AlreadyAdded,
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
            AppError::Encoding | AppError::CreatesAWorkPack | AppError::TooLargeToSend => Self::new(ErrorCode::Invalid),
            // Each clears after a sync, so the shell offers one.
            AppError::OwnHistoryBehind | AppError::OwnEventWaits | AppError::NotPulledSinceStart => {
                Self::new(ErrorCode::Unavailable)
            }
            AppError::NoLongerStands => Self::new(ErrorCode::Refused),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn adr_0049_each_take_over_and_key_refusal_reaches_the_caller_with_a_sentence_of_its_own() {
        let refusals = [
            NOT_SYNCED_BEFORE_THE_LOSS,
            round::TAKE_OVER_UNSEALABLE,
            round::KEY_NOT_COMMITTED,
            round::CREATION_DOES_NOT_OPEN,
            round::RECOVERY_PULL_FAILED,
        ];
        for refusal in refusals {
            let told = CommandError::from(AppError::from(refusal));
            let by_kind = CommandError::from(PortError::new(refusal.kind, "another refusal of this kind"));
            assert_ne!(told.message, by_kind.message, "{refusal:?} is told only what its kind says");
        }
        let told: BTreeSet<&str> = refusals.iter().map(|refusal| CommandError::from(*refusal).message).collect();
        assert_eq!(told.len(), refusals.len(), "two refusals are told the same sentence");
    }
}
