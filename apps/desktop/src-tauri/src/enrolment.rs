use kotev_app::ports::PortError;
use kotev_crypto::directory::{self, MAX_DIRECTORY_BYTES};
use kotev_crypto::{enrolment, readable};
use serde::Serialize;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};

/// What the key holder sends to the Authority, and the code that lets the Authority check it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThisPcView {
    /// This PC's `DevicePublic` as JSON, which the Authority lists in the directory as it is.
    /// It is not secret.
    pub public_keys: String,
    /// The code of this PC's signing key. Read aloud to the Authority, it shows that the keys
    /// arrived unchanged.
    pub fingerprint_code: String,
}

const REFUSALS: [(PortError, ErrorCode); 12] = [
    (readable::CODE_MALFORMED, ErrorCode::CodeMistyped),
    (readable::CODE_CHECKSUM, ErrorCode::CodeMistyped),
    (enrolment::CODE_MISMATCH, ErrorCode::CodeMismatch),
    (enrolment::NOT_LISTED, ErrorCode::NotListed),
    (enrolment::ALREADY_PINNED, ErrorCode::AlreadyPinned),
    (directory::MALFORMED, ErrorCode::DirectoryRefused),
    (directory::NOT_CANONICAL, ErrorCode::DirectoryRefused),
    (directory::UNKNOWN_VERSION, ErrorCode::DirectoryRefused),
    (directory::BAD_SIGNATURE, ErrorCode::DirectoryRefused),
    (directory::AUTHORITY_MISMATCH, ErrorCode::DirectoryRefused),
    (directory::DUPLICATE, ErrorCode::DirectoryRefused),
    (directory::OVER_PACKAGE, ErrorCode::DirectoryRefused),
];

impl App {
    pub fn this_pc(&self) -> Result<ThisPcView, CommandError> {
        let public = self.device_public()?;
        Ok(ThisPcView {
            public_keys: serde_json::to_string_pretty(&public).map_err(|_| CommandError::new(ErrorCode::Invalid))?,
            fingerprint_code: public.ed25519_public.fingerprint_code(),
        })
    }

    pub fn pin_authority(&self, directory: &[u8], code: &str) -> Result<(), CommandError> {
        if directory.len() > MAX_DIRECTORY_BYTES {
            return Err(CommandError::new(ErrorCode::Invalid));
        }
        self.enrol(directory, code, enrolment::RePin::Refuse).map_err(enrol_refusal)
    }

    /// UC-13: a team PC replaces the pinned Authority key after the key holder confirms the new code.
    pub fn confirm_repin(&self, directory: &[u8], code: &str) -> Result<(), CommandError> {
        if directory.len() > MAX_DIRECTORY_BYTES {
            return Err(CommandError::new(ErrorCode::Invalid));
        }
        self.enrol(directory, code, enrolment::RePin::Confirmed).map_err(enrol_refusal)
    }
}

fn enrol_refusal(error: PortError) -> CommandError {
    REFUSALS
        .iter()
        .find(|(refusal, _)| *refusal == error)
        .map_or_else(|| error.into(), |(_, code)| CommandError::new(*code))
}
