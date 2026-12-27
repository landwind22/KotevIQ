//! This PC's licence (FR-70, FR-104): what the window shows of it, and the vendor's public key
//! that a licence file and a Reference Library bundle are checked against.

use std::path::Path;

use kotev_crypto::VerifyingKey;
use kotev_domain::org::Package;
use kotev_domain::time::UtcMillis;
use kotev_licensing::{LicenceError, LicenceStanding, MAX_LICENCE_BYTES};
use serde::Serialize;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};

const VENDOR_KEY_VAR: &str = "KOTEV_LICENCE_VENDOR_PUBKEY";
/// Named when the app is built. `build.rs` refuses a release build of the window without it.
const BUILT_IN_VENDOR_KEY: Option<&str> = option_env!("KOTEV_LICENCE_VENDOR_PUBKEY");

/// The vendor's public key. A release build knows only the one it was built with: if it read the
/// environment of the PC, whoever sets a variable there could name themselves the vendor.
pub(crate) fn vendor_key() -> Option<VerifyingKey> {
    let run_time = if cfg!(debug_assertions) { std::env::var(VENDOR_KEY_VAR).ok() } else { None };
    parse_vendor_key(BUILT_IN_VENDOR_KEY.or(run_time.as_deref())?)
}

fn parse_vendor_key(hex_text: &str) -> Option<VerifyingKey> {
    let bytes = hex::decode(hex_text.trim()).ok()?;
    VerifyingKey::from_bytes(&bytes.try_into().ok()?).ok()
}

pub(crate) const NO_VENDOR_KEY: CommandError = CommandError::new(ErrorCode::NoVendorKey);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LicenceState {
    /// This build names no vendor, so it can check no licence.
    NoVendorKey,
    /// No licence file was installed on this PC.
    NotInstalled,
    Current,
    /// 30 days or less are left.
    ExpiresSoon,
    Expired,
    /// The installed file no longer passes: another PC's, or not signed by this build's vendor.
    Refused,
}

/// What the window shows of this PC's licence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LicenceView {
    pub state: LicenceState,
    pub package: Option<Package>,
    pub expires_at: Option<UtcMillis>,
    /// The code the vendor issues a licence for: the key ID and a hash of the device ID (FR-70).
    /// A PC that no directory lists has no key, so it has no code yet.
    pub activation_code: Option<String>,
}

impl From<LicenceError> for CommandError {
    fn from(error: LicenceError) -> Self {
        Self::new(match error {
            LicenceError::Malformed => ErrorCode::LicenceUnreadable,
            LicenceError::BadSignature => ErrorCode::LicenceNotGenuine,
            LicenceError::WrongDevice => ErrorCode::LicenceForAnotherPc,
            LicenceError::Expired => ErrorCode::LicenceExpired,
        })
    }
}

impl App {
    /// The licence on this PC, as this build's vendor signed it.
    pub fn licence_view(&self) -> Result<LicenceView, CommandError> {
        self.licence_from(vendor_key().as_ref())
    }

    /// As [`Self::licence_view`], for a named vendor.
    pub fn licence_from(&self, vendor: Option<&VerifyingKey>) -> Result<LicenceView, CommandError> {
        let mut view = LicenceView {
            state: LicenceState::NoVendorKey,
            package: None,
            expires_at: None,
            activation_code: self.activation_challenge().ok(),
        };
        let Some(vendor) = vendor else { return Ok(view) };
        view.state = match self.check_stored_licence(vendor)? {
            None => LicenceState::NotInstalled,
            Some(Err(LicenceError::Expired)) => LicenceState::Expired,
            Some(Err(_)) => LicenceState::Refused,
            Some(Ok((verified, standing))) => {
                view.package = Some(verified.licence().package);
                view.expires_at = Some(verified.licence().expires_at);
                match standing {
                    LicenceStanding::Current => LicenceState::Current,
                    LicenceStanding::ExpiresWithin30Days | LicenceStanding::ExpiresWithin7Days => {
                        LicenceState::ExpiresSoon
                    }
                    LicenceStanding::Expired => LicenceState::Expired,
                }
            }
        };
        Ok(view)
    }

    /// Installs a signed licence chosen on this PC. The window never sees the path.
    pub fn install_licence_picked_view(&self, path: &Path) -> Result<LicenceView, CommandError> {
        self.install_licence_file_view(path, &vendor_key().ok_or(NO_VENDOR_KEY)?)
    }

    /// As [`Self::install_licence_picked_view`], for a named vendor.
    pub fn install_licence_file_view(&self, path: &Path, vendor: &VerifyingKey) -> Result<LicenceView, CommandError> {
        const UNREADABLE: CommandError = CommandError::new(ErrorCode::LicenceUnreadable);
        let size = std::fs::metadata(path).map_err(|_| UNREADABLE)?.len();
        if size > MAX_LICENCE_BYTES as u64 {
            return Err(UNREADABLE);
        }
        let bytes = std::fs::read(path).map_err(|_| UNREADABLE)?;
        self.install_licence(&bytes, vendor)??;
        self.licence_from(Some(vendor))
    }
}

#[cfg(test)]
mod tests {
    use kotev_crypto::SigningKey;

    use super::*;

    #[test]
    fn fr_70_only_a_whole_ed25519_key_in_hexadecimal_names_the_vendor() {
        let key = SigningKey::from_seed(&[7; 32]).verifying_key();
        let hex_text = hex::encode(key.to_bytes());
        assert_eq!(parse_vendor_key(&hex_text).unwrap().to_bytes(), key.to_bytes());
        assert_eq!(parse_vendor_key(&format!(" {hex_text}\n")).unwrap().to_bytes(), key.to_bytes());
        for wrong in ["", "REPLACE-ME", &hex_text[..62], &format!("{hex_text}00")] {
            assert!(parse_vendor_key(wrong).is_none(), "{wrong}");
        }
    }
}
