//! Recovery, take-over, rotation and hand-over views (UC-13, UC-16).
//!
//! Share codes and the keep code travel as typed text. The rebuilt recovery key lives only
//! for the call. Directory bytes stay inside the 64 KiB bound the enrolment path already uses.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::PoisonError;

use kotev_app::AppError;
use kotev_crypto::DevicePublic;
use kotev_crypto::Framed;
use kotev_crypto::directory::{
    self, DeviceStatus, Directory, DirectoryEntry, EarlierAttested, MAX_DIRECTORY_BYTES, MAX_EARLIER_ATTESTED,
    RecoveryChange, VerifiedDirectory,
};
use kotev_crypto::recovery::{RecoveryKey, RecoveryPublic, RecoveryShare};
use kotev_crypto::signature::Signature;
use kotev_domain::event::{EventBody, HandOver};
use kotev_domain::ids::{DeviceId, KeyId, WorkpackId};
use kotev_domain::org::{KeyHolder, KeyRing, KeyStatus, Package, Role};
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};

pub(crate) const KEY_RING_FILE: &str = "key-ring.json";
const KEY_RING_PURPOSE: &str = "KotevIQ/key-ring/v1";
const KEY_RING_ACCEPTED: &str = "key-ring.accepted";
pub(crate) const REVOKED_KEYS_FILE: &str = "revoked-keys.json";
const REVOKED_KEYS_PURPOSE: &str = "KotevIQ/revoked-keys/v1";

use crate::alert_detail::{AlertDetail, new_in_app_alert};
use crate::app::{App, keep_code, keep_from_code, with_key_of};
use crate::error::{CommandError, ErrorCode};

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const CODE_MISTYPED: CommandError = CommandError::new(ErrorCode::CodeMistyped);

/// What a recovery with two printed shares took back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveredView {
    pub epochs: Vec<u32>,
    pub refused_count: u32,
}

/// What a team PC proposes for a take-over, as codes a person can read aloud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TakeOverProposalView {
    pub keep_code: String,
    pub removed: Vec<String>,
    pub review: Vec<String>,
}

/// The event a ceremony wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CeremonyAck {
    pub event_id: String,
}

fn parse_share(text: &str) -> Result<RecoveryShare, CommandError> {
    RecoveryShare::parse(text).map_err(|_| CODE_MISTYPED)
}

fn earlier_changes(directory: &VerifiedDirectory) -> Vec<RecoveryChange> {
    let mut changes = directory.recovery_changes();
    changes.pop();
    changes
}

fn parse_devices(ids: &[String]) -> Result<BTreeSet<DeviceId>, CommandError> {
    ids.iter().map(|id| id.parse().map_err(|_| INVALID)).collect()
}

/// A directory file, checked against the code its signer read aloud.
fn directory_read_aloud(signed: &[u8], code: &str) -> Result<VerifiedDirectory, CommandError> {
    let refused = |_| CommandError::new(ErrorCode::DirectoryRefused);
    let authority = directory::claimed_authority(signed).map_err(refused)?;
    if !authority.has_fingerprint_code(code).map_err(|_| CODE_MISTYPED)? {
        return Err(CommandError::new(ErrorCode::CodeMismatch));
    }
    directory::verify(signed, &authority, 0).map_err(refused)
}

/// The three shares of a recovery kit that is made and not yet in force, for paper.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryKitView {
    /// Tells its sheets from those of another kit ([`RecoveryPublic::kit_code`]).
    pub code: String,
    pub shares: Vec<String>,
}

impl RecoveryKitView {
    fn of(kit: &RecoveryPublic, shares: &[RecoveryShare]) -> Self {
        let shares = shares.iter().map(|share| share.to_printable().to_string()).collect();
        Self { code: kit.kit_code(), shares }
    }
}

impl std::fmt::Debug for RecoveryKitView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryKitView(<redacted>)")
    }
}

/// The kit in force, and whether every tender of this PC opens with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KitInForceView {
    pub code: String,
    pub every_tender: bool,
}

/// What this PC remembers of a kit that is on paper only, until two of its shares are typed back. No secret.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WaitingKit {
    public: RecoveryPublic,
    /// What two shares of the kit in force attested, for a kit that takes its place.
    change: Option<RecoveryChange>,
}

impl App {
    /// UC-13: makes the recovery kit of an organisation this PC is about to start, for the
    /// Authority to write down. Nothing is stored: this PC keeps only the kit's public half, in
    /// memory, until [`App::start_organisation_view`] is given two of the shares. Asking again
    /// makes another kit, and the one before it stops counting.
    pub fn first_recovery_kit_view(&self) -> Result<RecoveryKitView, CommandError> {
        self.refuse_when_enrolled()?;
        let key = RecoveryKey::generate(self.entropy.as_ref())?;
        let shares = key.split(self.entropy.as_ref())?;
        let public = key.public()?;
        *self.lock_waiting_kit() = Some(WaitingKit { public, change: None });
        Ok(RecoveryKitView::of(&public, &shares))
    }

    /// The waiting kit, once two of its shares are typed back. That proves that it is on paper before anything
    /// depends on it, because it can never be shown again.
    fn proven_kit(&self, first_share: &str, second_share: &str) -> Result<WaitingKit, CommandError> {
        let first = parse_share(first_share)?;
        let second = parse_share(second_share)?;
        // A restart forgets the kit. Shares of a kit this PC no longer knows prove nothing.
        let kit = (*self.lock_waiting_kit()).ok_or(CommandError::new(ErrorCode::NotFound))?;
        with_key_of(&[kit.public], &first, &second, |_| Ok(()))
            .map_err(|_| CommandError::new(ErrorCode::CodeMismatch))?;
        Ok(kit)
    }

    /// Starts an organisation with this PC as its Authority: signs its first device directory and
    /// pins this PC's own key (ADR-0060). Two shares typed back from the kit come first.
    pub fn start_organisation_view(
        &self,
        person: &str,
        first_share: &str,
        second_share: &str,
    ) -> Result<(), CommandError> {
        self.refuse_when_enrolled()?;
        if person.trim().is_empty() {
            return Err(INVALID);
        }
        let kit = self.proven_kit(first_share, second_share)?;
        let key_id = KeyId::from(self.ids.next());
        let listed = Directory {
            org_id: self.ids.next().into(),
            serial: 1,
            recovery_public: kit.public,
            recovery_change: None,
            earlier_recovery_changes: Vec::new(),
            earlier_attested: None,
            devices: vec![DirectoryEntry {
                device: self.device_public()?,
                key_id,
                role: Role::Authority,
                status: DeviceStatus::Active,
            }],
        };
        self.sign_directory(&listed, self.package_for_signing()?)?;
        *self.lock_waiting_kit() = None;
        // The organisation exists from here on, so a name that cannot be saved is no failure of
        // this call. The Authority can name the key again under People and PCs.
        let _ = self.rename_key_view(&key_id.to_string(), person);
        Ok(())
    }

    fn refuse_when_enrolled(&self) -> Result<(), CommandError> {
        match self.org.pinned() {
            Ok(_) => Err(CommandError::new(ErrorCode::AlreadyPinned)),
            Err(kotev_crypto::enrolment::NOT_ENROLLED) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// UC-13: a replacement Authority PC lists itself after the old PC is lost.
    pub fn replace_authority_pc_view(
        &self,
        old_directory: &[u8],
        old_code: &str,
        first_share: &str,
        second_share: &str,
    ) -> Result<SignedDirectoryView, CommandError> {
        let verified = directory_read_aloud(old_directory, old_code)?;
        let first = parse_share(first_share)?;
        let second = parse_share(second_share)?;
        with_key_of(&[verified.recovery_public()], &first, &second, |_| Ok(())).map_err(|_| CODE_MISTYPED)?;
        let Some(authority) = verified
            .entries()
            .iter()
            .find(|entry| entry.role == Role::Authority && entry.status == DeviceStatus::Active)
        else {
            return Err(INVALID);
        };
        if authority.device.device_id == self.device_id() {
            return Err(NOT_ALLOWED);
        }
        let mut devices = verified.entries().to_vec();
        for entry in &mut devices {
            if entry.role == Role::Authority && entry.status == DeviceStatus::Active {
                entry.status = DeviceStatus::Inactive;
            }
        }
        devices.push(DirectoryEntry {
            device: self.device_public().map_err(CommandError::from)?,
            key_id: authority.key_id,
            role: Role::Authority,
            status: DeviceStatus::Active,
        });
        let next = Directory {
            org_id: verified.org_id(),
            serial: verified.serial().saturating_add(1),
            recovery_public: verified.recovery_public(),
            recovery_change: verified.recovery_change(),
            earlier_recovery_changes: earlier_changes(&verified),
            earlier_attested: verified.earlier_attested().cloned(),
            devices,
        };
        let signed = self.sign_directory(&next, self.package_to_list(verified.entries(), &next.devices)?)?;
        Ok(SignedDirectoryView { serial: next.serial, signed })
    }

    /// UC-13: makes the kit that will take the place of the one in force, once two shares of that one attest it.
    /// Nothing changes until [`App::change_recovery_kit_view`] is given two of the new shares: a PC that stops
    /// before then leaves the old kit in force.
    pub fn next_recovery_kit_view(
        &self,
        first_share: &str,
        second_share: &str,
    ) -> Result<RecoveryKitView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let first = parse_share(first_share)?;
        let second = parse_share(second_share)?;
        let current = self.org.current()?;
        with_key_of(&[current.recovery_public()], &first, &second, |_| Ok(())).map_err(|_| CODE_MISTYPED)?;
        let (kit, shares) = self.with_recovery_key(&first, &second, |old| {
            let previous = old.public()?;
            let key = RecoveryKey::generate(self.entropy.as_ref())?;
            let public = key.public()?;
            let signature = old.attest_key_change(current.org_id(), &previous, &public);
            let change = Some(RecoveryChange { previous, signature });
            Ok((WaitingKit { public, change }, key.split(self.entropy.as_ref())?))
        })?;
        *self.lock_waiting_kit() = Some(kit);
        Ok(RecoveryKitView::of(&kit.public, &shares))
    }

    /// UC-13: puts the waiting kit in force, once two of its shares are typed back from paper (ADR-0085). Each sync
    /// moves the tenders that are left, and until then those need the old kit.
    pub fn change_recovery_kit_view(
        &self,
        first_share: &str,
        second_share: &str,
    ) -> Result<KitInForceView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let kit = match self.proven_kit(first_share, second_share) {
            // An earlier try can have put it in force and lost its answer. Whoever then hears that these sheets are
            // of no known kit destroys the sheets of the kit in force.
            Err(error)
                if error.code == ErrorCode::NotFound && self.is_the_kit_in_force(first_share, second_share)? =>
            {
                return self.kit_in_force_after_a_sync();
            }
            kit => kit?,
        };
        if self.org.current()?.recovery_public() != kit.public {
            // The key of the new kit is here only now, so the list of what the earlier ones attested cannot wait.
            let _ = self.sync();
            let (first, second) = (parse_share(first_share)?, parse_share(second_share)?);
            let alone = self.kit_change.write().unwrap_or_else(PoisonError::into_inner);
            self.change_list(|listed| {
                if listed.recovery_public == kit.public {
                    // The same sheets were typed twice at once, and the other try was first.
                    return Ok(());
                }
                // A kit that another change overtook was attested by a kit that is no longer in force.
                let change = kit.change.filter(|change| change.previous == listed.recovery_public);
                let change = change.ok_or(CommandError::new(ErrorCode::NotFound))?;
                listed.earlier_recovery_changes.extend(listed.recovery_change.replace(change));
                listed.recovery_public = kit.public;
                // Under the lock that whoever writes an attested event takes, so the list misses none of this PC.
                let earlier = with_key_of(&[kit.public], &first, &second, |key| self.earlier_attested(key))?;
                listed.earlier_attested = Some(earlier);
                self.every_tender_waits_for_the_kit().map_err(CommandError::from)
            })?;
            drop(alone);
        }
        *self.lock_waiting_kit() = None;
        self.kit_in_force_after_a_sync()
    }

    fn is_the_kit_in_force(&self, first_share: &str, second_share: &str) -> Result<bool, CommandError> {
        let (first, second) = (parse_share(first_share)?, parse_share(second_share)?);
        Ok(with_key_of(&[self.org.current()?.recovery_public()], &first, &second, |_| Ok(())).is_ok())
    }

    /// The word of the new `kit` on every event that this PC knows an earlier one attested (ADR-0091). When there are too
    /// many, an event that this PC could not open never takes the place of another.
    fn earlier_attested(&self, kit: &RecoveryKey) -> Result<EarlierAttested, AppError> {
        self.sync.note_the_refused()?;
        let current = self.org.current()?;
        let opened = self.store.attested_events(true, MAX_EARLIER_ATTESTED)?;
        let unopened = self.store.attested_events(false, MAX_EARLIER_ATTESTED)?;
        let listed_before = current.earlier_attested().into_iter().flat_map(|earlier| earlier.events.iter().copied());
        let by_trust = opened.into_iter().chain(listed_before).chain(unopened);
        Ok(EarlierAttested::by(kit, current.org_id(), by_trust))
    }

    fn kit_in_force_after_a_sync(&self) -> Result<KitInForceView, CommandError> {
        let _ = self.sync();
        // A change of the kit in between would give its code with the answer for the kit before.
        let _turn = self.lock_directory_change();
        let every_tender = self.lock_local()?.waits_for_the_kit.is_empty();
        Ok(KitInForceView { code: self.org.current()?.recovery_public().kit_code(), every_tender })
    }

    /// Rewrites the recovery grants of every tender to the recovery key now listed, without another kit.
    pub fn rewrite_recovery_grants_view(&self) -> Result<KitInForceView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        self.every_tender_waits_for_the_kit()?;
        self.kit_in_force_after_a_sync()
    }

    /// UC-13: take the tender keys back with two printed shares and the last directory the
    /// lost Authority PC signed.
    pub fn recover_keys_view(
        &self,
        tender_id: WorkpackId,
        old_directory: &[u8],
        old_code: &str,
        first_share: &str,
        second_share: &str,
    ) -> Result<RecoveredView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        if old_directory.len() > MAX_DIRECTORY_BYTES {
            return Err(INVALID);
        }
        let first = parse_share(first_share)?;
        let second = parse_share(second_share)?;
        let recovered = self.recover_keys(tender_id, old_directory, old_code, &first, &second)?;
        Ok(RecoveredView {
            epochs: recovered.epochs,
            refused_count: u32::try_from(recovered.refused.len()).unwrap_or(u32::MAX),
        })
    }

    /// UC-13: a team PC that synced before the loss proposes what a take-over should keep.
    pub fn take_over_proposal_view(
        &self,
        tender_id: WorkpackId,
        lost: DeviceId,
        lost_at: UtcMillis,
        successor: DeviceId,
    ) -> Result<TakeOverProposalView, CommandError> {
        let proposal = self.take_over_proposal(tender_id, lost, lost_at, successor)?;
        let keep = proposal.keep.known().ok_or(CommandError::new(ErrorCode::NotSyncedBeforeTheLoss))?;
        Ok(TakeOverProposalView {
            keep_code: keep_code(keep),
            removed: proposal.removed.iter().map(ToString::to_string).collect(),
            review: proposal.review.iter().map(ToString::to_string).collect(),
        })
    }

    /// UC-13: the new Authority PC takes over with the keep code and two printed shares.
    pub fn take_over_view(
        &self,
        tender_id: WorkpackId,
        keep_code_text: &str,
        removed: &[String],
        first_share: &str,
        second_share: &str,
    ) -> Result<CeremonyAck, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let keep = keep_from_code(keep_code_text).map_err(|_| CODE_MISTYPED)?;
        let first = parse_share(first_share)?;
        let second = parse_share(second_share)?;
        let event = self.take_over(tender_id, keep, parse_devices(removed)?, &first, &second)?;
        Ok(CeremonyAck { event_id: event.to_string() })
    }

    /// UC-13, UC-16: the sequencer rotates the tender key and removes the named PCs.
    pub fn rotate_key_view(&self, tender_id: WorkpackId, removed: &[String]) -> Result<CeremonyAck, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let event = self.rotate_key(tender_id, parse_devices(removed)?)?;
        Ok(CeremonyAck { event_id: event.to_string() })
    }

    /// UC-13: this PC still works and passes the sequencer role to the new Authority PC.
    ///
    /// The new PC is the one that signed `new_directory`, checked against the code its holder read
    /// aloud. This PC trusts only its own directory, which cannot list a second active Authority,
    /// and a typed device ID with a slip in it would leave the tender with no sequencer at all.
    pub fn hand_over_view(
        &self,
        tender_id: WorkpackId,
        new_directory: &[u8],
        new_code: &str,
    ) -> Result<CeremonyAck, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let listed = directory_read_aloud(new_directory, new_code)?;
        let to = listed.authority_device().filter(|to| *to != self.device_id());
        let (Some(to), true) = (to, listed.org_id() == self.org.current()?.org_id()) else {
            return Err(CommandError::new(ErrorCode::DirectoryRefused));
        };
        let recipient = listed
            .entries()
            .iter()
            .find(|entry| entry.device.device_id == to && entry.status == DeviceStatus::Active)
            .map(|entry| entry.device)
            .ok_or(CommandError::new(ErrorCode::DirectoryRefused))?;
        self.collect_decision_trails(Some(tender_id), None)?;
        let pending = self.build_decision_trail(tender_id, &recipient)?;
        let event = self.execute(tender_id, EventBody::HandOver(HandOver { to }))?;
        self.store.keep_decision_trail_outbox(&pending)?;
        let pushed = self.push();
        let flush_failures = self.flush_decision_trail_outbox(Some(tender_id));
        pushed?;
        if let Some((_, err)) = flush_failures?.into_iter().next() {
            return Err(err.into());
        }
        Ok(CeremonyAck { event_id: event.to_string() })
    }

    /// FR-88: the Authority requests an early shred with two printed shares.
    pub fn request_early_shred_view(
        &self,
        tender_id: WorkpackId,
        first_share: &str,
        second_share: &str,
    ) -> Result<CeremonyAck, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let first = parse_share(first_share)?;
        let second = parse_share(second_share)?;
        self.request_early_shred(tender_id, &first, &second)?;
        Ok(CeremonyAck { event_id: tender_id.to_string() })
    }

    /// F9: the sequencer re-anchors with two printed shares after a restore that lost its last event.
    pub fn reanchor_view(
        &self,
        tender_id: WorkpackId,
        first_share: &str,
        second_share: &str,
    ) -> Result<CeremonyAck, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let first = parse_share(first_share)?;
        let second = parse_share(second_share)?;
        let event = self.reanchor(tender_id, &first, &second)?;
        Ok(CeremonyAck { event_id: event.to_string() })
    }

    /// The directory this PC currently holds, as display rows. The Bid Manager reads it too, to name
    /// the lost PC and its successor in a take-over proposal (UC-13).
    pub fn directory_view(&self) -> Result<DirectoryView, CommandError> {
        if self.actor()?.role == Role::DepartmentLead {
            return Err(NOT_ALLOWED);
        }
        let current = self.org.current()?;
        Ok(DirectoryView {
            serial: current.serial(),
            authority_code: self.pinned_authority_code_view()?,
            devices: current
                .entries()
                .iter()
                .map(|entry| DirectoryDeviceView {
                    device_id: entry.device.device_id.to_string(),
                    key_id: entry.key_id.to_string(),
                    person: self.named_person(entry.key_id),
                    role: role_name(entry.role).to_owned(),
                    status: status_name(entry.status).to_owned(),
                    fingerprint_code: entry.device.fingerprint_code(),
                })
                .collect(),
        })
    }

    /// Adds a PC to the directory after the Authority checks the code the key holder read aloud.
    ///
    /// With `key_id` the PC replaces the one that key's holder used. Without it the PC belongs to
    /// someone new: the core makes their key, and `person` is the name shown for it.
    pub fn add_directory_device_view(
        &self,
        public_keys: &str,
        key_id: Option<&str>,
        person: Option<&str>,
        role: &str,
        fingerprint_code: &str,
    ) -> Result<DirectoryView, CommandError> {
        let actor = self.actor()?;
        if !actor.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let device: DevicePublic = serde_json::from_str(public_keys).map_err(|_| INVALID)?;
        if !device.has_fingerprint_code(fingerprint_code).map_err(|_| CODE_MISTYPED)? {
            return Err(CommandError::new(ErrorCode::CodeMismatch));
        }
        let person = person.map(str::trim).filter(|name| !name.is_empty());
        let key_id = match key_id {
            Some(listed) => listed.parse().map_err(|_| INVALID)?,
            // A key without a name would be shown to everyone as a bare identifier.
            None if person.is_none() => return Err(INVALID),
            None => KeyId::from(self.ids.next()),
        };
        let role = parse_role(role)?;
        if let Some(person) = person {
            // The name is saved after the PC is listed, so what would refuse it is checked first.
            self.require_shared_folder()?;
            if self.load_or_seed_key_ring()?.holds_name(person, key_id) {
                return Err(CommandError::new(ErrorCode::Conflict));
            }
        }
        if self.key_is_revoked(key_id)? {
            return Err(NOT_ALLOWED);
        }
        self.refuse_a_new_key_past_the_package(key_id)?;
        // The address came from the PC that this one replaces. The new one leaves its own, whatever its clock says. A pass
        // that still knows the old PC must not write its address back.
        let turn = self.alert_addresses.lock().unwrap_or_else(PoisonError::into_inner);
        if key_id != actor.key_id {
            self.store.forget_notification_address(key_id)?;
        }
        self.change_list(|listed| {
            for entry in &mut listed.devices {
                if entry.key_id == key_id && entry.status == DeviceStatus::Active {
                    entry.status = DeviceStatus::Inactive;
                }
            }
            listed.devices.push(DirectoryEntry { device, key_id, role, status: DeviceStatus::Active });
            Ok(())
        })?;
        drop(turn);
        if let Some(person) = person {
            self.rename_key_view(&key_id.to_string(), person)?;
        }
        self.directory_view()
    }

    /// Marks one listed PC inactive. The Authority entry stays active.
    pub fn mark_directory_inactive_view(&self, device_id: DeviceId) -> Result<DirectoryView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        self.change_list(|listed| {
            let entry = listed.devices.iter_mut().find(|entry| entry.device.device_id == device_id).ok_or(INVALID)?;
            if entry.role == Role::Authority {
                return Err(NOT_ALLOWED);
            }
            entry.status = DeviceStatus::Inactive;
            Ok(())
        })?;
        self.directory_view()
    }

    /// Signs the next serial of the directory this PC holds and returns the signed bytes.
    pub fn sign_directory_view(&self) -> Result<SignedDirectoryView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (serial, signed) = self.change_list(|_| Ok(()))?;
        Ok(SignedDirectoryView { serial, signed })
    }

    fn listed_directory(&self) -> Result<Directory, CommandError> {
        let current = self.org.current()?;
        Ok(Directory {
            org_id: current.org_id(),
            serial: current.serial(),
            recovery_public: current.recovery_public(),
            recovery_change: current.recovery_change(),
            earlier_recovery_changes: earlier_changes(&current),
            earlier_attested: current.earlier_attested().cloned(),
            devices: current.entries().to_vec(),
        })
    }

    /// Signs the next directory, changed by `change`, and returns its serial and its bytes. One change at a time: each
    /// starts from the directory in force, so two at once would sign the same serial and the last would undo the other.
    fn change_list(
        &self,
        change: impl FnOnce(&mut Directory) -> Result<(), CommandError>,
    ) -> Result<(u64, Vec<u8>), CommandError> {
        // Nobody opens what a PC signed once it is off the list, and its holder may have handed over a minute ago.
        let _ = self.collect_handovers();
        let _turn = self.lock_directory_change();
        let mut next = self.listed_directory()?;
        change(&mut next)?;
        next.serial = next.serial.saturating_add(1);
        let package = self.package_to_list(self.org.current()?.entries(), &next.devices)?;
        Ok((next.serial, self.sign_directory(&next, package)?))
    }

    /// C-01 limits the keys an organisation adds. A list without one more active PC than the list `before` needs
    /// no licence, so an organisation can replace its lost Authority PC, or stop using a PC, whatever became of
    /// the licence.
    fn package_to_list(&self, before: &[DirectoryEntry], next: &[DirectoryEntry]) -> Result<Package, CommandError> {
        let active = |list: &[DirectoryEntry]| list.iter().filter(|e| e.status == DeviceStatus::Active).count();
        if active(next) <= active(before) { Ok(Package::Extended) } else { self.package_for_signing() }
    }

    pub(crate) fn package_for_signing(&self) -> Result<Package, CommandError> {
        let Some(accepted) = self.store.local_licence()? else { return Ok(Package::Core) };
        kotev_licensing::read_accepted(&accepted).map(|licence| licence.package).map_err(|_| INVALID)
    }

    fn require_shared_folder(&self) -> Result<(), CommandError> {
        if self.workpack_dir().is_dir() { Ok(()) } else { Err(CommandError::from(crate::app::DATA_DIR_UNAVAILABLE)) }
    }

    /// The Authority key this PC has pinned, as the code a key holder reads aloud.
    pub fn pinned_authority_code_view(&self) -> Result<String, CommandError> {
        Ok(self.org.pinned().map_err(CommandError::from)?.authority.fingerprint_code())
    }

    /// The organisation key ring this Authority PC holds (UC-13, UC-16).
    pub fn key_ring_view(&self) -> Result<KeyRingView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let ring = self.load_or_seed_key_ring()?;
        Ok(KeyRingView {
            holders: ring
                .holders()
                .map(|holder| KeyHolderView {
                    key_id: holder.key_id.to_string(),
                    person: given_name(holder),
                    role: role_name(holder.role).to_owned(),
                    status: key_status_name(holder.status).to_owned(),
                    device_id: holder.device_id.map(|id| id.to_string()),
                })
                .collect(),
        })
    }

    /// UC-13: revoke a key and mark its PC inactive. The Authority then rotates every open tender.
    pub fn revoke_key_view(&self, key_id: &str) -> Result<KeyChangeView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let key_id: KeyId = key_id.parse().map_err(|_| INVALID)?;
        self.require_shared_folder()?;
        let mut ring = self.load_or_seed_key_ring()?;
        let change = ring.revoke(key_id, self.clock.now()).map_err(CommandError::from)?;
        let removed = change.removed_device.or(self.listed_device_for_key(key_id)?);
        self.retire_listed_devices(&mut ring, key_id)?;
        self.note_removals(key_id)?;
        // First, so that no failure after it leaves the address behind. If the key stays, the next pass reads it again.
        self.store.forget_notification_address(key_id)?;
        self.save_revoked_keys(&ring)?;
        self.save_key_ring(&ring)?;
        self.take_off_the_list()?;
        self.raise_key_change_alert(&AlertDetail::PersonRemoved)?;
        Ok(KeyChangeView { key_id: key_id.to_string(), removed_device: removed.map(|id| id.to_string()) })
    }

    /// Notes the PCs that leave with this key, before anything else changes. The key ring changes before the
    /// directory does, so a crash between the two would leave them active in the directory.
    fn note_removals(&self, key_id: KeyId) -> Result<(), CommandError> {
        let leave = self.org.current()?;
        let leave = leave.entries().iter().filter(|entry| entry.key_id == key_id).map(|entry| entry.device.device_id);
        self.remember_removals(leave).map_err(CommandError::from)
    }

    /// Ends a revoke or a hand-over that was cut short. Each sync does this. It goes only by what a person did on this
    /// PC: a new Authority PC takes over the lost one's key ring, and whoever has the lost PC can sign such a file.
    pub(crate) fn finish_removals(&self) -> Result<(), CommandError> {
        if self.actor()?.is_authority() && self.take_off_the_list()? {
            self.raise_key_change_alert(&AlertDetail::PersonRemoved)?;
        }
        Ok(())
    }

    /// Marks each PC inactive that a person removed here, once this PC has saved that its key was withdrawn. If that
    /// could not be saved, the revoke failed: with its PC off the list, the key would look free to hand on. True when
    /// one was still active.
    fn take_off_the_list(&self) -> Result<bool, CommandError> {
        let removed = self.removals()?;
        let Some(withdrawn) = self.withdrawn() else { return Ok(false) };
        let still_active = |entry: &DirectoryEntry| {
            entry.status == DeviceStatus::Active
                && entry.role != Role::Authority
                && removed.contains(&entry.device.device_id)
                && withdrawn.holds(entry)
        };
        if !self.org.current()?.entries().iter().any(still_active) {
            return Ok(false);
        }
        self.change_list(|listed| {
            for entry in listed.devices.iter_mut().filter(|entry| still_active(entry)) {
                entry.status = DeviceStatus::Inactive;
            }
            Ok(())
        })?;
        Ok(true)
    }

    /// UC-16: hand a key to a named successor. The old PC is marked inactive.
    pub fn reassign_key_view(&self, key_id: &str, successor: &str) -> Result<KeyChangeView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let key_id: KeyId = key_id.parse().map_err(|_| INVALID)?;
        self.require_shared_folder()?;
        let mut ring = self.load_or_seed_key_ring()?;
        if ring.holders().any(|holder| holder.key_id == key_id && holder.role == Role::Authority) {
            return Err(NOT_ALLOWED);
        }
        let change = ring.reassign(key_id, successor).map_err(CommandError::from)?;
        let removed = change.removed_device.or(self.listed_device_for_key(key_id)?);
        self.retire_listed_devices(&mut ring, key_id)?;
        self.note_removals(key_id)?;
        self.store.forget_notification_address(key_id)?;
        self.save_key_ring(&ring)?;
        self.take_off_the_list()?;
        self.raise_key_change_alert(&AlertDetail::KeyHandedOver)?;
        Ok(KeyChangeView { key_id: key_id.to_string(), removed_device: removed.map(|id| id.to_string()) })
    }

    /// UC-16: save the organisation's own reference for a live key holder.
    pub fn rename_key_view(&self, key_id: &str, person: &str) -> Result<KeyRingView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let key_id: KeyId = key_id.parse().map_err(|_| INVALID)?;
        if person.trim().is_empty() {
            return Err(INVALID);
        }
        self.require_shared_folder()?;
        let mut ring = self.load_or_seed_key_ring()?;
        ring.rename(key_id, person).map_err(CommandError::from)?;
        self.save_key_ring(&ring)?;
        self.key_ring_view()
    }

    /// The name the Authority gave the holder of this key.
    pub(crate) fn named_person(&self, key_id: KeyId) -> Option<String> {
        let ring = self.read_key_ring_for_display()?;
        let holder = ring.holders().find(|holder| holder.key_id == key_id)?;
        given_name(holder)
    }

    fn read_key_ring_for_display(&self) -> Option<KeyRing> {
        let local_path = self.data_dir().join(KEY_RING_FILE);
        match crate::app::read_local_json::<KeyRing>(&local_path) {
            Ok(Some(ring)) => return Some(ring),
            Ok(None) => {}
            Err(error) if error.kind == kotev_app::ports::PortErrorKind::Corrupt => {}
            Err(_) => return None,
        }
        self.read_shared_key_ring(self.bootstrap_allowed()).ok().flatten()
    }

    /// Destroys this PC's local data by deleting the store key and the store file. `told` is the number of changes that the
    /// person knows to be lost with it, because they never reached the Work Pack, or `None` when nobody can count them.
    pub fn destroy_local_data_view(&self, confirm: &str, told: Option<u32>) -> Result<bool, CommandError> {
        if confirm != "DESTROY" {
            return Err(INVALID);
        }
        self.clear_interrogation_cache();
        let _ = self.stop_worker();
        self.store.close_for_good(told)?;
        for name in [
            crate::secrets::SecretName::StoreKey,
            crate::secrets::SecretName::DeviceIdentity,
            crate::secrets::SecretName::OwnHistory,
            crate::secrets::SecretName::AppLock,
            crate::secrets::SecretName::ModeBApiKey,
            crate::secrets::SecretName::NotificationSecrets,
        ] {
            self.secrets.delete(name).map_err(CommandError::from)?;
        }
        for file in [
            "kotev.db",
            "kotev.db-wal",
            "kotev.db-shm",
            "local.json",
            KEY_RING_FILE,
            KEY_RING_ACCEPTED,
            REVOKED_KEYS_FILE,
            "notification-routes.json",
        ] {
            let path = self.data_dir().join(file);
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(CommandError::from(crate::app::DATA_DIR_UNAVAILABLE)),
            }
        }
        self.diagnostics().destroy().map_err(|_| CommandError::from(crate::app::DATA_DIR_UNAVAILABLE))?;
        Ok(true)
    }

    fn load_or_seed_key_ring(&self) -> Result<KeyRing, CommandError> {
        let local_path = self.data_dir().join(KEY_RING_FILE);
        let local = match crate::app::read_local_json::<KeyRing>(&local_path) {
            Ok(local) => local,
            Err(error) if error.kind == kotev_app::ports::PortErrorKind::Corrupt => None,
            Err(error) => return Err(CommandError::from(error)),
        };
        let bootstrap = local.is_none() && !self.data_dir().join(KEY_RING_ACCEPTED).is_file();
        let mut ring = match local.clone() {
            Some(ring) => ring,
            None => match self.read_shared_key_ring(bootstrap)? {
                Some(ring) => ring,
                None => KeyRing::new(self.package_for_directory()?),
            },
        };
        ring.raise_package(self.package_for_signing()?);
        let before = ring.clone();
        self.reconcile_key_ring(&mut ring, bootstrap)?;
        if local.as_ref() != Some(&ring) || before != ring || !self.shared_ring_matches(&ring)? {
            self.save_key_ring(&ring)?;
        }
        Ok(ring)
    }

    fn package_for_directory(&self) -> Result<Package, CommandError> {
        let current = self.org.current().map_err(CommandError::from)?;
        let mut keys = BTreeSet::new();
        for entry in current.entries() {
            if entry.status == DeviceStatus::Active {
                keys.insert(entry.key_id);
            }
        }
        if keys.len() > Package::Core.key_limit() { Ok(Package::Extended) } else { Ok(Package::Core) }
    }

    fn key_is_revoked(&self, key_id: KeyId) -> Result<bool, CommandError> {
        let ring = self.load_or_seed_key_ring()?;
        if ring.holders().any(|holder| holder.key_id == key_id && holder.status == KeyStatus::Revoked) {
            return Ok(true);
        }
        Ok(self.revoked_keys()?.contains(&key_id))
    }

    /// Whether this PC never had a key ring. One that had one and lost it cannot tell who was withdrawn.
    pub(crate) fn bootstrap_allowed(&self) -> bool {
        !self.data_dir().join(KEY_RING_FILE).is_file() && !self.data_dir().join(KEY_RING_ACCEPTED).is_file()
    }

    fn refuse_a_new_key_past_the_package(&self, key_id: KeyId) -> Result<(), CommandError> {
        let ring = self.load_or_seed_key_ring()?;
        if ring.holders().any(|holder| holder.key_id == key_id && holder.status != KeyStatus::Revoked) {
            return Ok(());
        }
        let live = ring.holders().filter(|holder| holder.status != KeyStatus::Revoked).count();
        if live >= self.package_for_signing()?.key_limit() {
            return Err(CommandError::from(kotev_domain::DomainError::KeyLimitReached));
        }
        Ok(())
    }

    fn read_shared_key_ring(&self, bootstrap: bool) -> Result<Option<KeyRing>, CommandError> {
        let path = self.workpack_dir().join(KEY_RING_FILE);
        let Ok(Some(file)) = crate::app::read_local_json::<KeyRingFile>(&path) else {
            return Ok(None);
        };
        let bytes = serde_json::to_vec(&file.ring).map_err(|_| INVALID)?;
        if !self.authority_signed(
            file.device_id,
            &key_ring_message(file.device_id, &bytes),
            &file.signature,
            bootstrap,
        )? {
            return Ok(None);
        }
        Ok(Some(file.ring))
    }

    fn shared_ring_matches(&self, ring: &KeyRing) -> Result<bool, CommandError> {
        if !self.workpack_dir().is_dir() {
            return Ok(true);
        }
        Ok(self.read_shared_key_ring(false)?.as_ref() == Some(ring))
    }

    fn listed_device_for_key(&self, key_id: KeyId) -> Result<Option<DeviceId>, CommandError> {
        let current = self.org.current().map_err(CommandError::from)?;
        Ok(current.entries().iter().rev().find(|entry| entry.key_id == key_id).map(|entry| entry.device.device_id))
    }

    fn retire_listed_devices(&self, ring: &mut KeyRing, key_id: KeyId) -> Result<(), CommandError> {
        let current = self.org.current().map_err(CommandError::from)?;
        for entry in current.entries() {
            if entry.key_id == key_id {
                ring.retire_device(entry.device.device_id, key_id);
            }
        }
        Ok(())
    }

    fn authority_signed(
        &self,
        device_id: DeviceId,
        message: &Framed,
        signature: &Signature,
        bootstrap: bool,
    ) -> Result<bool, CommandError> {
        let current = self.org.current().map_err(CommandError::from)?;
        let Some(signer) =
            current.entries().iter().find(|entry| entry.device.device_id == device_id && entry.role == Role::Authority)
        else {
            return Ok(false);
        };
        if signer.status != DeviceStatus::Active && !bootstrap {
            return Ok(false);
        }
        Ok(signer.device.ed25519_public.verify(message, signature).is_ok())
    }

    fn reconcile_key_ring(&self, ring: &mut KeyRing, bootstrap: bool) -> Result<(), CommandError> {
        let current = self.org.current().map_err(CommandError::from)?;
        let now = self.clock.now();
        for key_id in self.read_revoked_keys(bootstrap)? {
            let existing =
                ring.holders().find(|holder| holder.key_id == key_id).map(|holder| (holder.status, holder.role));
            if let Some((status, role)) = existing {
                if status != KeyStatus::Revoked && role != Role::Authority {
                    let _ = ring.revoke(key_id, now).map_err(CommandError::from)?;
                }
                continue;
            }
            let Some(entry) = current.entries().iter().find(|entry| entry.key_id == key_id) else {
                continue;
            };
            let retired: Vec<DeviceId> = current
                .entries()
                .iter()
                .filter(|listed| listed.key_id == key_id)
                .map(|listed| listed.device.device_id)
                .collect();
            ring.record_revoked(key_id, &seed_person(entry.role, key_id), entry.role, &retired, now)
                .map_err(CommandError::from)?;
        }
        for entry in current.entries() {
            if ring.holders().any(|holder| holder.key_id == entry.key_id) {
                continue;
            }
            let key_has_active = current
                .entries()
                .iter()
                .any(|listed| listed.key_id == entry.key_id && listed.status == DeviceStatus::Active);
            if entry.status != DeviceStatus::Active && key_has_active {
                continue;
            }
            ring.issue(entry.key_id, &seed_person(entry.role, entry.key_id), entry.role, None)
                .map_err(CommandError::from)?;
        }
        for entry in current.entries() {
            if entry.status != DeviceStatus::Active {
                continue;
            }
            let Some(holder) = ring.holders().find(|holder| holder.key_id == entry.key_id) else {
                continue;
            };
            match holder.status {
                KeyStatus::Issued if ring.device_retired(entry.device.device_id) => {}
                KeyStatus::Issued => {
                    ring.activate(entry.key_id, entry.device.device_id, now).map_err(CommandError::from)?;
                }
                KeyStatus::Active if holder.device_id != Some(entry.device.device_id) => {
                    ring.rebind(entry.key_id, entry.device.device_id, now).map_err(CommandError::from)?;
                }
                KeyStatus::Active | KeyStatus::Suspended | KeyStatus::Revoked => {}
            }
        }
        let stale: Vec<KeyId> =
            ring.holders()
                .filter(|holder| {
                    holder.role != Role::Authority
                        && holder.status == KeyStatus::Active
                        && holder.device_id.is_some_and(|device_id| {
                            !current.entries().iter().any(|entry| {
                                entry.device.device_id == device_id && entry.status == DeviceStatus::Active
                            })
                        })
                })
                .map(|holder| holder.key_id)
                .collect();
        for key_id in stale {
            let _ = ring.release(key_id).map_err(CommandError::from)?;
        }
        Ok(())
    }

    pub(crate) fn revoked_keys(&self) -> Result<Vec<KeyId>, CommandError> {
        self.read_revoked_keys(self.bootstrap_allowed())
    }

    fn read_revoked_keys(&self, bootstrap: bool) -> Result<Vec<KeyId>, CommandError> {
        let mut keys = BTreeSet::new();
        if let Some(local) = self.read_revoked_file(&self.data_dir().join(REVOKED_KEYS_FILE), bootstrap)? {
            keys.extend(local);
        }
        if let Some(shared) = self.read_revoked_file(&self.workpack_dir().join(REVOKED_KEYS_FILE), bootstrap)? {
            keys.extend(shared);
        }
        Ok(keys.into_iter().collect())
    }

    fn read_revoked_file(&self, path: &Path, bootstrap: bool) -> Result<Option<Vec<KeyId>>, CommandError> {
        let Ok(Some(file)) = crate::app::read_local_json::<RevokedKeysFile>(path) else {
            return Ok(None);
        };
        let bytes = serde_json::to_vec(&file.keys).map_err(|_| INVALID)?;
        if !self.authority_signed(
            file.device_id,
            &revoked_keys_message(file.device_id, &bytes),
            &file.signature,
            bootstrap,
        )? {
            return Ok(None);
        }
        Ok(Some(file.keys))
    }

    fn save_revoked_keys(&self, ring: &KeyRing) -> Result<(), CommandError> {
        let keys: Vec<KeyId> =
            ring.holders().filter(|holder| holder.status == KeyStatus::Revoked).map(|holder| holder.key_id).collect();
        let bytes = serde_json::to_vec(&keys).map_err(|_| INVALID)?;
        let device_id = self.identity.device_id();
        let file = RevokedKeysFile {
            device_id,
            keys,
            signature: self.identity.sign(&revoked_keys_message(device_id, &bytes)),
        };
        let json = serde_json::to_vec_pretty(&file).map_err(|_| INVALID)?;
        crate::files::write_atomically(&self.data_dir().join(REVOKED_KEYS_FILE), &json)
            .map_err(|_| CommandError::from(crate::app::DATA_DIR_UNAVAILABLE))?;
        if self.workpack_dir().is_dir() {
            crate::files::write_atomically(&self.workpack_dir().join(REVOKED_KEYS_FILE), &json)
                .map_err(|_| CommandError::from(crate::app::DATA_DIR_UNAVAILABLE))?;
        }
        Ok(())
    }

    /// None while this PC cannot tell who was withdrawn, because it lost its key ring or cannot read what it knows.
    pub(crate) fn withdrawn(&self) -> Option<Withdrawn> {
        let ring = crate::app::read_local_json::<KeyRing>(&self.data_dir().join(KEY_RING_FILE)).ok()?;
        let revoked = self.revoked_keys().ok()?;
        (ring.is_some() || self.bootstrap_allowed()).then_some(Withdrawn { ring, revoked })
    }

    fn save_key_ring(&self, ring: &KeyRing) -> Result<(), CommandError> {
        let json = serde_json::to_vec_pretty(ring).map_err(|_| INVALID)?;
        crate::files::write_atomically(&self.data_dir().join(KEY_RING_FILE), &json)
            .map_err(|_| CommandError::from(crate::app::DATA_DIR_UNAVAILABLE))?;
        crate::files::write_atomically(&self.data_dir().join(KEY_RING_ACCEPTED), b"accepted\n")
            .map_err(|_| CommandError::from(crate::app::DATA_DIR_UNAVAILABLE))?;
        let bytes = serde_json::to_vec(ring).map_err(|_| INVALID)?;
        let device_id = self.identity.device_id();
        let file = KeyRingFile {
            device_id,
            ring: ring.clone(),
            signature: self.identity.sign(&key_ring_message(device_id, &bytes)),
        };
        let shared = serde_json::to_vec_pretty(&file).map_err(|_| INVALID)?;
        if self.workpack_dir().is_dir() {
            crate::files::write_atomically(&self.workpack_dir().join(KEY_RING_FILE), &shared)
                .map_err(|_| CommandError::from(crate::app::DATA_DIR_UNAVAILABLE))?;
        }
        self.save_revoked_keys(ring)
    }

    fn raise_key_change_alert(&self, detail: &AlertDetail) -> Result<(), CommandError> {
        let now = self.clock.now();
        let alert = new_in_app_alert(
            self.ids.next(),
            None,
            "N-13",
            None,
            detail,
            now,
            format!("N-13/key-change/{}", now.get()),
        )?;
        let _ = self.store.record_in_app_alert(&alert);
        Ok(())
    }
}

/// One listed PC, as the Authority screen shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DirectoryDeviceView {
    pub device_id: String,
    pub key_id: String,
    /// The name the organisation gave this key holder. `None` until someone names them.
    pub person: Option<String>,
    pub role: String,
    pub status: String,
    pub fingerprint_code: String,
}

/// The directory in force on the Authority PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DirectoryView {
    pub serial: u64,
    pub authority_code: String,
    pub devices: Vec<DirectoryDeviceView>,
}

/// The signed directory file the Authority sends to a new PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedDirectoryView {
    pub serial: u64,
    pub signed: Vec<u8>,
}

/// One issued key, as the Authority screen shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyHolderView {
    pub key_id: String,
    /// The name the Authority gave this holder, or none when nobody has named them yet.
    pub person: Option<String>,
    pub role: String,
    pub status: String,
    pub device_id: Option<String>,
}

/// The organisation key ring on the Authority PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyRingView {
    pub holders: Vec<KeyHolderView>,
}

/// The PC a revoke or a reassign removed, if the key was bound to one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyChangeView {
    pub key_id: String,
    pub removed_device: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct KeyRingFile {
    device_id: DeviceId,
    ring: KeyRing,
    signature: Signature,
}

#[derive(Serialize, Deserialize)]
struct RevokedKeysFile {
    device_id: DeviceId,
    keys: Vec<KeyId>,
    signature: Signature,
}

/// The PCs and keys that were withdrawn, as the key ring says. It is saved before the directory, so it knows them also
/// when the update of the directory failed or has not arrived.
pub(crate) struct Withdrawn {
    ring: Option<KeyRing>,
    revoked: Vec<KeyId>,
}

impl Withdrawn {
    pub(crate) fn holds(&self, entry: &DirectoryEntry) -> bool {
        self.revoked.contains(&entry.key_id)
            || self.ring.as_ref().is_some_and(|ring| ring.device_retired(entry.device.device_id))
    }
}

fn key_ring_message(device_id: DeviceId, ring: &[u8]) -> Framed {
    Framed::new(KEY_RING_PURPOSE, &[&device_id.get().get().into_bytes(), ring])
}

fn revoked_keys_message(device_id: DeviceId, keys: &[u8]) -> Framed {
    Framed::new(REVOKED_KEYS_PURPOSE, &[&device_id.get().get().into_bytes(), keys])
}

/// A holder's name, unless it is still the one the ring was seeded with.
fn given_name(holder: &KeyHolder) -> Option<String> {
    let name = holder.person.trim();
    (!name.is_empty() && name != seed_person(holder.role, holder.key_id)).then(|| name.to_owned())
}

fn seed_person(role: Role, key_id: KeyId) -> String {
    format!("{} {key_id}", role_name(role))
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Authority => "authority",
        Role::BidManager => "bid_manager",
        Role::DepartmentLead => "department_lead",
    }
}

fn status_name(status: DeviceStatus) -> &'static str {
    match status {
        DeviceStatus::Active => "active",
        DeviceStatus::Inactive => "inactive",
    }
}

fn key_status_name(status: KeyStatus) -> &'static str {
    match status {
        KeyStatus::Issued => "issued",
        KeyStatus::Active => "active",
        KeyStatus::Suspended => "suspended",
        KeyStatus::Revoked => "revoked",
    }
}

fn parse_role(role: &str) -> Result<Role, CommandError> {
    match role {
        "authority" => Ok(Role::Authority),
        "bid_manager" => Ok(Role::BidManager),
        "department_lead" => Ok(Role::DepartmentLead),
        _ => Err(INVALID),
    }
}
