//! The names the organisation goes by (FR-106) and those of its other clients (FR-16, FR-34). The first tell its own
//! documents from those of a partner, a supplier or a client (ADR-0071). The others tell what no text for this client
//! may say (ADR-0092).
//!
//! The Authority enters both, and every PC of the team needs them, because each searches its own files.
//! They travel as one file in the shared folder, signed by the Authority's PC and sealed to each active PC.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::PoisonError;

use kotev_app::ports::PortResult;
use kotev_crypto::directory::VerifiedDirectory;
use kotev_crypto::wrap::{open_bytes, seal_bytes};
use kotev_crypto::{Framed, Signature};
use kotev_domain::ids::{DeviceId, Uuid7};
use kotev_domain::names::{ClientNames, OrganisationNames, same_name};
use kotev_heritage::{Ownership, ownership};
use kotev_store::SignedNames;
use serde::{Deserialize, Serialize};

use crate::app::{App, DATA_DIR_UNAVAILABLE};
use crate::error::{CommandError, ErrorCode};
use crate::team_files::{active_entry, id_bytes, read_small_json, write_json};

pub(crate) const ORGANISATION_NAMES_FILE: &str = "organisation-names.json";
const PURPOSE: &str = "KotevIQ/organisation-names/v2";
const SIGNATURE: &str = "KotevIQ/organisation-names/signature/v2";

/// The names as every PC of the team shows them. Only the Authority changes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrganisationNamesView {
    pub names: Vec<String>,
    /// The other clients.
    pub clients: Vec<String>,
}

/// What is sealed to each PC.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BothLists {
    names: OrganisationNames,
    clients: ClientNames,
}

impl From<SignedNames> for BothLists {
    fn from(SignedNames { names, clients, .. }: SignedNames) -> Self {
        Self { names, clients }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamesFile {
    signer_device_id: DeviceId,
    /// Grows with each change, so an older signed file put back is told from the newest.
    serial: u32,
    sealed: BTreeMap<DeviceId, String>,
    signature: Signature,
}

fn purpose(signer: DeviceId, serial: u32, recipient: DeviceId) -> Framed {
    Framed::new(PURPOSE, &[&id_bytes(signer.get()), &serial.to_be_bytes(), &id_bytes(recipient.get())])
}

fn message(signer: DeviceId, serial: u32, sealed: &BTreeMap<DeviceId, String>) -> Framed {
    let (signer, serial) = (id_bytes(signer.get()), serial.to_be_bytes());
    let recipients: Vec<_> = sealed.iter().map(|(device, text)| (id_bytes(device.get()), text.as_bytes())).collect();
    let mut parts: Vec<&[u8]> = vec![&signer, &serial];
    for (device, text) in &recipients {
        parts.push(device);
        parts.push(text);
    }
    Framed::new(SIGNATURE, &parts)
}

/// Whose documents some files of the index are.
#[derive(Debug, Clone, Default)]
pub(crate) struct FileOwnership {
    /// Whether anyone entered a name. Without one nobody can tell.
    named: bool,
    /// The files that are in the index.
    files: BTreeMap<Uuid7, Ownership>,
}

impl FileOwnership {
    /// `named` says whether anyone entered a name, by which the PC that read a file could tell.
    pub(crate) fn new(named: bool, files: impl IntoIterator<Item = (Uuid7, Ownership)>) -> Self {
        Self { named, files: files.into_iter().collect() }
    }

    /// Unknown for a file that is not in the index any more, and for each one while there is no name.
    pub(crate) fn of(&self, file: Uuid7) -> Ownership {
        self.files.get(&file).copied().unwrap_or(Ownership::Unknown)
    }

    /// Whether the text of a file may prove something about the organisation. Once it has a name, the file has to
    /// hold it. A file that left the index proves nothing, because nobody can tell whose it was.
    pub(crate) fn may_prove(&self, file: Uuid7) -> bool {
        match self.of(file) {
            Ownership::Ours => true,
            Ownership::NotOurs => false,
            Ownership::Unknown => !self.named && self.files.contains_key(&file),
        }
    }

    pub(crate) fn add(&mut self, more: Self) {
        self.named |= more.named;
        self.files.extend(more.files);
    }

    /// Says of each of these files what it says of the one that took its place.
    pub(crate) fn follow(&mut self, moved: &BTreeMap<Uuid7, Uuid7>) {
        let known = moved.iter().filter_map(|(was, now)| Some((*was, *self.files.get(now)?)));
        self.files.extend(known.collect::<Vec<_>>());
    }
}

/// How an [`Ownership`] reads on the wire.
pub(crate) const fn ownership_code(ownership: Ownership) -> &'static str {
    match ownership {
        Ownership::Ours => "ours",
        Ownership::NotOurs => "not_ours",
        Ownership::Unknown => "unknown",
    }
}

impl App {
    pub fn organisation_names_view(&self) -> Result<OrganisationNamesView, CommandError> {
        let _ = self.collect_organisation_names();
        self.names_view()
    }

    fn names_view(&self) -> Result<OrganisationNamesView, CommandError> {
        let BothLists { names, clients } = self.store.organisation_names()?.map_or_default(BothLists::from);
        Ok(OrganisationNamesView { names: names.into(), clients: clients.into() })
    }

    /// Replaces the names of the organisation and those of its other clients. An empty list takes them all back.
    /// Without a name of its own nobody can tell whose a file is.
    pub fn set_organisation_names_view(
        &self,
        names: Vec<String>,
        clients: Vec<String>,
    ) -> Result<OrganisationNamesView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(CommandError::new(ErrorCode::NotAllowed));
        }
        let names = OrganisationNames::try_from(names).map_err(|_| CommandError::new(ErrorCode::Invalid))?;
        let clients = ClientNames::try_from(clients).map_err(|_| CommandError::new(ErrorCode::Invalid))?;
        // Every own document would be held back as another client's.
        if clients.as_slice().iter().any(|client| names.as_slice().iter().any(|own| same_name(own, client))) {
            return Err(CommandError::new(ErrorCode::Invalid));
        }
        let entered = BothLists { names, clients };
        // A PC that was restored from a backup may know an older number than the shared folder.
        let _ = self.collect_organisation_names();
        if self.store.organisation_names()?.map_or_default(BothLists::from) != entered {
            // The number is the time in seconds. A PC that was restored from a backup, with the folder out of reach,
            // cannot know which numbers the others have seen, and they refuse one that is not higher.
            let serial = u32::try_from(self.clock.now().get() / 1000).unwrap_or(0).max(1);
            let change = self.change_entry("OrganisationNamesChanged", "organisation-names")?;
            let BothLists { names, clients } = entered;
            let signed = SignedNames { signer: self.device_id(), serial, names, clients };
            let _turn = self.what_is_held.lock().unwrap_or_else(PoisonError::into_inner);
            self.store.enter_organisation_names(&signed, change)?;
        }
        // They hold on this PC from here on. When the shared folder is out of reach, the next pass writes them.
        let _ = self.repair_organisation_names();
        self.names_view()
    }

    /// The newest names that this PC took in. Each pass looks for newer ones, and no search waits for the folder.
    pub(crate) fn organisation_names(&self) -> PortResult<OrganisationNames> {
        Ok(self.store.organisation_names()?.map_or_default(|signed| signed.names))
    }

    /// Whose documents these files are.
    pub(crate) fn whose_files(&self, files: &BTreeSet<Uuid7>) -> PortResult<FileOwnership> {
        let names = self.organisation_names()?;
        let can_tell = !names.is_empty();
        let indexed = self.store.files_where(files, |text| !can_tell || ownership(text, &names) == Ownership::Ours)?;
        let whose = |ours| match (can_tell, ours) {
            (false, _) => Ownership::Unknown,
            (true, true) => Ownership::Ours,
            (true, false) => Ownership::NotOurs,
        };
        let files = indexed.into_iter().map(|(file, ours)| (file, whose(ours))).collect();
        Ok(FileOwnership { named: can_tell, files })
    }

    fn organisation_names_path(&self) -> PathBuf {
        self.workpack_dir().join(ORGANISATION_NAMES_FILE)
    }

    fn write_organisation_names(&self, signed: &SignedNames) -> PortResult<()> {
        let SignedNames { signer, serial, .. } = signed;
        let plain = serde_json::to_vec(&BothLists::from(signed.clone())).map_err(|_| DATA_DIR_UNAVAILABLE)?;
        let mut sealed = BTreeMap::new();
        for device in self.org.current()?.active_devices() {
            let purpose = purpose(*signer, *serial, device.device_id);
            sealed.insert(device.device_id, seal_bytes(&device, &purpose, &plain, self.entropy.as_ref())?);
        }
        let signature = self.identity.sign(&message(*signer, *serial, &sealed));
        let file = NamesFile { signer_device_id: *signer, serial: *serial, sealed, signature };
        write_json(&self.organisation_names_path(), &file)
    }

    /// The names in the shared folder, when the active Authority PC signed them and sealed them to this one,
    /// and whether every active PC can open them.
    fn shared_organisation_names(&self, directory: &VerifiedDirectory) -> Option<(SignedNames, bool)> {
        let NamesFile { signer_device_id: signer, serial, sealed, signature } =
            read_small_json(&self.organisation_names_path())?;
        let authority = active_entry(directory, signer).filter(|_| directory.authority_device() == Some(signer))?;
        authority.device.ed25519_public.verify(&message(signer, serial, &sealed), &signature).ok()?;
        let mine = sealed.get(&self.device_id())?;
        let plain = open_bytes(&self.identity, &purpose(signer, serial, self.device_id()), mine).ok()?;
        let BothLists { names, clients } = serde_json::from_slice(&plain).ok()?;
        let for_everyone = directory.active_devices().iter().all(|pc| sealed.contains_key(&pc.device_id));
        Some((SignedNames { signer, serial, names, clients }, for_everyone))
    }

    /// Takes in the names in the shared folder when they are newer than those that this PC knows.
    pub(crate) fn collect_organisation_names(&self) -> PortResult<()> {
        let Some((signed, _)) = self.shared_organisation_names(&self.org.current()?) else { return Ok(()) };
        let _turn = self.what_is_held.lock().unwrap_or_else(PoisonError::into_inner);
        self.store.accept_organisation_names(&signed)
    }

    /// The Authority's PC writes its names again when the shared copy is gone, was changed, is an older one,
    /// or cannot be opened by a PC that joined later.
    pub(crate) fn repair_organisation_names(&self) -> PortResult<()> {
        self.collect_organisation_names()?;
        let shared = self.shared_organisation_names(&self.org.current()?);
        let kept = || Ok(self.store.organisation_names()?.filter(|signed| signed.signer == self.device_id()));
        let Some(mut signed) = kept()? else { return Ok(()) };
        if let Some((shared, _)) = &shared
            && *shared != signed
        {
            // A PC that was restored from a backup and whose clock is behind may have given a number that the others
            // have. They refuse it.
            self.store.number_waiting_names_above(shared.serial)?;
            signed = kept()?.unwrap_or(signed);
        }
        if !matches!(shared, Some((shared, true)) if shared == signed) {
            self.write_organisation_names(&signed)?;
        }
        self.store.organisation_names_arrived(&signed)
    }
}
