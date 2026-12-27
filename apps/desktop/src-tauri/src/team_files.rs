//! Two small files a team shares beside its Work Packs: the Authority's status switch (FR-87), and
//! the Proven Set that a key holder hands over (FR-96).
//!
//! Whoever can write to the shared folder can replace either file, so each carries the signature of
//! the PC that wrote it. A hand-over names files and holds notes, so it is also sealed to each
//! active PC of the team.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use kotev_app::ports::{LocalPolicy as _, PortResult};
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry, VerifiedDirectory};
use kotev_crypto::wrap::{open_bytes, seal_bytes};
use kotev_crypto::{Framed, Signature};
use kotev_domain::ids::{DeviceId, KeyId, Uuid7};
use kotev_domain::org::Role;
use kotev_domain::time::UtcMillis;
use kotev_store::{ProvenSetHandover, ProvenSetItem, StatusSwitch};
use serde::{Deserialize, Serialize};

use crate::app::{App, DATA_DIR_UNAVAILABLE};
use crate::files::write_atomically;

pub(crate) const STATUS_SWITCH_FILE: &str = "kotev-status.json";
const STATUS_SWITCH_SIGNATURE: &str = "KotevIQ/status-switch/signature/v1";
pub(crate) const HANDOVER_PREFIX: &str = "proven-set-";
const HANDOVER_PURPOSE: &str = "KotevIQ/proven-set/v1";
const HANDOVER_SIGNATURE: &str = "KotevIQ/proven-set/signature/v1";
/// Far above what a person keeps in a Proven Set, and small enough to read on every pass.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusSwitchFile {
    signer_device_id: DeviceId,
    /// Grows with each change, so an older signed file put back is told from the newest.
    serial: u32,
    visible: bool,
    signature: Signature,
}

fn switch_message(switch: &StatusSwitch) -> Framed {
    let parts = (id_bytes(switch.signer.get()), switch.serial.to_be_bytes(), [u8::from(switch.visible)]);
    Framed::new(STATUS_SWITCH_SIGNATURE, &[&parts.0, &parts.1, &parts.2])
}

/// A hand-over in the shared folder. The holder's PC writes it, and later the Authority's PC may,
/// because the holder's own PC can be gone by the time a successor joins.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HandoverFile {
    signer_device_id: DeviceId,
    from_key_id: KeyId,
    handover_id: Uuid7,
    handed_at: UtcMillis,
    sealed: BTreeMap<DeviceId, String>,
    signature: Signature,
}

fn handover_purpose(from: KeyId, handover_id: Uuid7, recipient: DeviceId) -> Framed {
    Framed::new(HANDOVER_PURPOSE, &[&id_bytes(from.get()), &id_bytes(handover_id), &id_bytes(recipient.get())])
}

fn handover_message(
    signer: DeviceId,
    from: KeyId,
    handover_id: Uuid7,
    handed_at: UtcMillis,
    sealed: &BTreeMap<DeviceId, String>,
) -> Framed {
    let fixed = [id_bytes(signer.get()), id_bytes(from.get()), id_bytes(handover_id)];
    let at = handed_at.get().to_be_bytes();
    let recipients: Vec<_> = sealed.iter().map(|(device, text)| (id_bytes(device.get()), text.as_bytes())).collect();
    let mut parts: Vec<&[u8]> = fixed.iter().map(<[u8; 16]>::as_slice).collect();
    parts.push(&at);
    for (device, text) in &recipients {
        parts.push(device);
        parts.push(text);
    }
    Framed::new(HANDOVER_SIGNATURE, &parts)
}

pub(crate) fn id_bytes(id: Uuid7) -> [u8; 16] {
    id.get().into_bytes()
}

pub(crate) fn active_entry(directory: &VerifiedDirectory, device_id: DeviceId) -> Option<&DirectoryEntry> {
    let listed = |entry: &&DirectoryEntry| entry.device.device_id == device_id && entry.status == DeviceStatus::Active;
    directory.entries().iter().find(listed)
}

pub(crate) fn read_small_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let small = fs::metadata(path).is_ok_and(|file| file.is_file() && file.len() <= MAX_FILE_BYTES);
    small.then(|| fs::read(path).ok()).flatten().and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> PortResult<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| DATA_DIR_UNAVAILABLE)?;
    write_atomically(path, &bytes).map_err(|_| DATA_DIR_UNAVAILABLE)
}

impl App {
    /// Signs the Authority's choice into the shared folder, under the next number.
    pub(crate) fn publish_status_switch(&self, visible: bool) -> PortResult<()> {
        let signer = self.device_id();
        let last = self.store.status_switch(signer)?.map_or(0, |switch| switch.serial);
        let switch = StatusSwitch { signer, serial: last.saturating_add(1), visible };
        self.store.accept_status_switch(&switch)?;
        self.write_status_switch(&switch)
    }

    fn write_status_switch(&self, switch: &StatusSwitch) -> PortResult<()> {
        let signature = self.identity.sign(&switch_message(switch));
        let StatusSwitch { signer, serial, visible } = *switch;
        let file = StatusSwitchFile { signer_device_id: signer, serial, visible, signature };
        write_json(&self.workpack_dir().join(STATUS_SWITCH_FILE), &file)
    }

    /// The switch in the shared folder, when the active Authority PC signed it.
    fn shared_status_switch(&self, directory: &VerifiedDirectory) -> Option<StatusSwitch> {
        let file = read_small_json::<StatusSwitchFile>(&self.workpack_dir().join(STATUS_SWITCH_FILE))?;
        let switch = StatusSwitch { signer: file.signer_device_id, serial: file.serial, visible: file.visible };
        let signer = active_entry(directory, switch.signer).filter(|entry| entry.role == Role::Authority)?;
        signer.device.ed25519_public.verify(&switch_message(&switch), &file.signature).ok()?;
        Some(switch)
    }

    /// The Authority's PC writes its switch again when the shared copy is gone, was changed or is an
    /// older one, so a PC that never saw the newest gets it. A choice made before the switch was signed
    /// gets its first signature here.
    pub(crate) fn repair_status_switch(&self) -> PortResult<()> {
        match self.store.status_switch(self.device_id())? {
            None if !self.store.org_policy()?.with_authority_status_visible => self.publish_status_switch(false),
            Some(mine) if self.shared_status_switch(&self.org.current()?) != Some(mine) => {
                self.write_status_switch(&mine)
            }
            _ => Ok(()),
        }
    }

    /// Whether team PCs show that the Authority holds their section. The Authority's own PC knows.
    /// Another PC goes by the newest switch of the active Authority PC that it ever read, and shows
    /// the status until it reads one.
    pub(crate) fn status_visible(&self) -> PortResult<bool> {
        let kept = self.store.org_policy()?.with_authority_status_visible;
        if self.actor()?.is_authority() {
            return Ok(kept);
        }
        let directory = self.org.current()?;
        let Some(authority) = directory.authority_device() else { return Ok(kept) };
        let known = self.store.status_switch(authority)?;
        let newer = |switch: &StatusSwitch| known.is_none_or(|known| known.serial < switch.serial);
        let Some(switch) = self.shared_status_switch(&directory).filter(newer) else {
            return Ok(known.map_or(kept, |known| known.visible));
        };
        self.store.accept_status_switch(&switch)?;
        Ok(switch.visible)
    }

    fn handover_path(&self, from: KeyId) -> PathBuf {
        self.workpack_dir().join(format!("{HANDOVER_PREFIX}{from}.json"))
    }

    /// Writes a hand-over into the shared folder, sealed to every active PC and signed by this one.
    pub(crate) fn publish_handover(&self, handover: &ProvenSetHandover) -> PortResult<()> {
        let handover_id: Uuid7 = handover.handover_id.parse().map_err(|_| DATA_DIR_UNAVAILABLE)?;
        let items: Vec<_> = handover.items.iter().map(|item| (&item.file_name, &item.note)).collect();
        let plain = serde_json::to_vec(&items).map_err(|_| DATA_DIR_UNAVAILABLE)?;
        let mut sealed = BTreeMap::new();
        for device in self.org.current()?.active_devices() {
            let purpose = handover_purpose(handover.from_key_id, handover_id, device.device_id);
            sealed.insert(device.device_id, seal_bytes(&device, &purpose, &plain, self.entropy.as_ref())?);
        }
        let (signer_device_id, from_key_id, handed_at) = (self.device_id(), handover.from_key_id, handover.handed_at);
        let message = handover_message(signer_device_id, from_key_id, handover_id, handed_at, &sealed);
        let signature = self.identity.sign(&message);
        let file = HandoverFile { signer_device_id, from_key_id, handover_id, handed_at, sealed, signature };
        write_json(&self.handover_path(from_key_id), &file)
    }

    /// Takes the hand-overs that others left for this PC into its own store. The Authority's PC also
    /// writes the newest of each holder again when the shared copy is gone, was changed, is an older
    /// one, or cannot be opened by a PC that joined later.
    pub(crate) fn collect_handovers(&self) -> PortResult<()> {
        let directory = self.org.current()?;
        let shared = |from: KeyId| {
            // Another holder's file in this place is not this holder's hand-over, although it is signed.
            let file = read_small_json::<HandoverFile>(&self.handover_path(from)).filter(|f| f.from_key_id == from)?;
            Some((self.open_handover(&directory, &file)?, file))
        };
        for entry in directory.entries() {
            if let Some((handover, _)) = shared(entry.key_id) {
                self.store.save_proven_set_handover(&handover)?;
            }
        }
        if directory.authority_device() != Some(self.device_id()) {
            return Ok(());
        }
        let kept = self.store.proven_set_handovers()?;
        let newest: BTreeMap<_, _> = kept.into_iter().map(|handover| (handover.from_key_id, handover)).collect();
        for (from, handover) in newest {
            let newest_for_everyone = shared(from).is_some_and(|(current, file)| {
                current.handover_id == handover.handover_id
                    && directory.active_devices().iter().all(|pc| file.sealed.contains_key(&pc.device_id))
            });
            if !newest_for_everyone {
                self.publish_handover(&handover)?;
            }
        }
        Ok(())
    }

    /// The hand-over in `file`, when the holder's PC or the Authority's PC signed it and this PC is
    /// one of those it is sealed to.
    fn open_handover(&self, directory: &VerifiedDirectory, file: &HandoverFile) -> Option<ProvenSetHandover> {
        let signer = active_entry(directory, file.signer_device_id)?;
        if signer.key_id != file.from_key_id && signer.role != Role::Authority {
            return None;
        }
        let message =
            handover_message(file.signer_device_id, file.from_key_id, file.handover_id, file.handed_at, &file.sealed);
        signer.device.ed25519_public.verify(&message, &file.signature).ok()?;
        let purpose = handover_purpose(file.from_key_id, file.handover_id, self.device_id());
        let plain = open_bytes(&self.identity, &purpose, file.sealed.get(&self.device_id())?).ok()?;
        let items: Vec<(String, String)> = serde_json::from_slice(&plain).ok()?;
        Some(ProvenSetHandover {
            handover_id: file.handover_id.to_string(),
            from_key_id: file.from_key_id,
            items: items.into_iter().map(|(file_name, note)| ProvenSetItem { file_name, note }).collect(),
            handed_at: file.handed_at,
        })
    }
}
