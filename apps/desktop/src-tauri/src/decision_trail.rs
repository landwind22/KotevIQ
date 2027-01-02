use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use kotev_app::ports::{
    ObjectKind, ObjectName, PortError, PortErrorKind, PortResult, Transport as _, WorkPackStore as _,
};
use kotev_crypto::DevicePublic;
use kotev_crypto::directory::VerifiedDirectory;
use kotev_crypto::names;
use kotev_crypto::object::{open_object, seal_object_chunked};
use kotev_crypto::team_objects::{
    DECISION_TRAIL_SIGNATURE, DecisionTrailFile, MAX_DECISION_TRAIL_BYTES, SealedRoute, verify_decision_trail,
};
use kotev_crypto::wrap::{open_bytes, seal_bytes};
use kotev_domain::event::{EventBody, HandOver};
use kotev_domain::ids::{DeviceId, EventId, SuggestionId, WorkpackId};
use kotev_domain::org::Role;
use kotev_domain::time::UtcMillis;
use kotev_store::{PendingDecisionTrail, StoredSuggestion, TransferredDecision};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::app::{App, DATA_DIR_UNAVAILABLE};
use crate::error::{CommandError, ErrorCode};
use crate::files::write_atomically;
use crate::reminders::HostedIndex;

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const UNAVAILABLE: CommandError = CommandError::new(ErrorCode::Unavailable);
const DECISION_TRAIL_PREFIX: &str = "decision-trail-";
const MAX_TRANSFERRED_DECISIONS: usize = 20_000;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrailPayload {
    decisions: Vec<TransferredDecision>,
}

pub(crate) fn decision_trail_file_name(device_id: DeviceId, tender_id: WorkpackId) -> String {
    format!("{DECISION_TRAIL_PREFIX}{device_id}-{tender_id}.json")
}

pub(crate) fn decision_trail_file_of(name: &str) -> Option<(DeviceId, WorkpackId)> {
    let rest = name.strip_prefix(DECISION_TRAIL_PREFIX)?.strip_suffix(".json")?;
    let (device, tender) = rest.split_at_checked(rest.rfind('-')?)?;
    let of = (device.parse().ok()?, tender.strip_prefix('-')?.parse().ok()?);
    (decision_trail_file_name(of.0, of.1) == name).then_some(of)
}

fn read_decision_trail_json(path: &Path) -> Option<DecisionTrailFile> {
    let file = fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let limit = u64::try_from(MAX_DECISION_TRAIL_BYTES).ok()?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes).ok()?;
    if bytes.len() > MAX_DECISION_TRAIL_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

enum OpenTrail {
    Opened(Vec<TransferredDecision>),
    Retry,
    Skip,
}

impl App {
    fn decision_trail_path(&self, device_id: DeviceId, tender_id: WorkpackId) -> PathBuf {
        self.workpack_dir().join(decision_trail_file_name(device_id, tender_id))
    }

    pub(crate) fn purge_decision_trail_files(&self, tender_id: WorkpackId) -> PortResult<()> {
        let entries = match fs::read_dir(self.workpack_dir()) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(DATA_DIR_UNAVAILABLE),
        };
        for entry in entries {
            let entry = entry.map_err(|_| DATA_DIR_UNAVAILABLE)?;
            let matches =
                entry.file_name().to_str().and_then(decision_trail_file_of).is_some_and(|(_, id)| id == tender_id);
            if matches {
                match fs::remove_file(entry.path()) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => return Err(DATA_DIR_UNAVAILABLE),
                }
            }
        }
        Ok(())
    }

    pub(crate) fn build_decision_trail(
        &self,
        tender_id: WorkpackId,
        recipient: &DevicePublic,
    ) -> Result<PendingDecisionTrail, CommandError> {
        let (stored, steps) = self.store.suggestion_record(tender_id)?;
        let existing = self.store.transferred_decisions(tender_id)?;
        let by_id: BTreeMap<SuggestionId, &StoredSuggestion> =
            stored.iter().map(|item| (item.suggestion_id, item)).collect();
        let mut counts: BTreeMap<SuggestionId, u32> = BTreeMap::new();
        let mut decisions: Vec<TransferredDecision> = Vec::with_capacity(steps.len() + existing.len());
        let mut seen: BTreeSet<(DeviceId, SuggestionId, u32)> = BTreeSet::new();
        let me = self.device_id();
        for step in steps {
            let Some(item) = by_id.get(&step.suggestion_id) else { continue };
            let index = counts.entry(step.suggestion_id).or_insert(0);
            let step_index = *index;
            *index = index.saturating_add(1);
            if seen.insert((me, step.suggestion_id, step_index)) {
                decisions.push(TransferredDecision {
                    from_device_id: me,
                    suggestion_id: step.suggestion_id,
                    step_index,
                    req_id: item.req_id,
                    text: item.text.clone(),
                    origin: item.origin,
                    kind: step.kind,
                    at: step.at,
                    by: step.by,
                    reason: step.reason,
                    lead: step.lead,
                });
            }
        }
        for entry in existing {
            if seen.insert((entry.from_device_id, entry.suggestion_id, entry.step_index)) {
                decisions.push(entry);
            }
        }
        if decisions.len() > MAX_TRANSFERRED_DECISIONS {
            return Err(INVALID);
        }
        let (_, state) = self.tender(tender_id)?;
        let key = self.current_content_key(tender_id, &state)?;
        let plain = Zeroizing::new(serde_json::to_vec(&TrailPayload { decisions }).map_err(|_| INVALID)?);
        let for_the_tender = Zeroizing::new(seal_object_chunked(&plain, &key, self.entropy.as_ref())?.bytes);
        let last = self.store.last_sent_decision_trail_at(tender_id)?;
        let now = self.clock.now().get().max(0);
        let raw = last.map_or(now, |prev| prev.get().saturating_add(1).max(now));
        let written_at = UtcMillis::new(raw).map_err(|_| INVALID)?;
        let route = SealedRoute { tender_id, signer_device_id: me, sealed_for: recipient.device_id, written_at };
        let sealed = seal_bytes(recipient, &route.decision_trail_purpose(), &for_the_tender, self.entropy.as_ref())?;
        let signature = self.identity.sign(&route.framed(DECISION_TRAIL_SIGNATURE, sealed.as_bytes()));
        let payload = serde_json::to_vec(&DecisionTrailFile { route, sealed, signature }).map_err(|_| INVALID)?;
        if payload.len() > MAX_DECISION_TRAIL_BYTES {
            return Err(INVALID);
        }
        Ok(PendingDecisionTrail { tender_id, recipient_id: recipient.device_id, written_at, payload })
    }

    pub(crate) fn flush_decision_trail_outbox(
        &self,
        only: Option<WorkpackId>,
    ) -> PortResult<BTreeMap<WorkpackId, PortError>> {
        let pending = self.store.pending_decision_trails(only)?;
        if pending.is_empty() {
            return Ok(BTreeMap::new());
        }
        let me = self.device_id();
        let mut failed: BTreeMap<WorkpackId, PortError> = BTreeMap::new();
        for item in pending {
            if self.store.shredded(item.tender_id)?.is_some() {
                if let Err(err) =
                    self.store.clear_decision_trail_outbox(item.tender_id, item.recipient_id, item.written_at)
                {
                    failed.entry(item.tender_id).or_insert(err);
                }
                continue;
            }
            if !self.place.is_hosted() && failed.contains_key(&item.tender_id) {
                continue;
            }
            let sent = if self.place.is_hosted() {
                u64::try_from(item.written_at.get())
                    .map_err(|_| PortError::new(PortErrorKind::Invalid, "decision trail timestamp out of range"))
                    .and_then(|ts| self.place.put(item.tender_id, &ObjectName::decision_trail(me, ts), &item.payload))
            } else {
                write_atomically(&self.decision_trail_path(me, item.tender_id), &item.payload)
                    .map_err(|_| DATA_DIR_UNAVAILABLE)
            };
            match sent {
                Ok(()) => {
                    if let Err(err) =
                        self.store.clear_decision_trail_outbox(item.tender_id, item.recipient_id, item.written_at)
                    {
                        failed.entry(item.tender_id).or_insert(err);
                    }
                }
                Err(err) => {
                    failed.entry(item.tender_id).or_insert(err);
                }
            }
        }
        Ok(failed)
    }

    fn handovers_to_me(&self, tender_id: WorkpackId) -> Result<BTreeMap<DeviceId, usize>, CommandError> {
        let fold = self.service.view(tender_id)?;
        let spine: BTreeSet<EventId> = fold.spine.iter().copied().collect();
        let me = self.device_id();
        let events = self.store.events_of_type(tender_id, "HandOver")?;
        let mut counts = BTreeMap::new();
        for event in events {
            if spine.contains(&event.meta.event_id)
                && matches!(event.payload.body, EventBody::HandOver(HandOver { to }) if to == me)
            {
                *counts.entry(event.meta.device_id).or_insert(0) += 1;
            }
        }
        Ok(counts)
    }

    pub(crate) fn collect_decision_trails(
        &self,
        only: Option<WorkpackId>,
        index: Option<&HostedIndex>,
    ) -> Result<(), CommandError> {
        let is_authority = self.actor().is_ok_and(|actor| actor.is_authority());
        if self.place.is_hosted() {
            if is_authority {
                let directory = self.org.current()?;
                return self.collect_hosted_decision_trails(&directory, only, index);
            }
            return Ok(());
        }
        let directory = self.org.current()?;
        let entries = fs::read_dir(self.workpack_dir()).map_err(|_| DATA_DIR_UNAVAILABLE)?;
        let mut first_retry: Option<CommandError> = None;
        let mut handovers_by_tender: BTreeMap<WorkpackId, BTreeMap<DeviceId, usize>> = BTreeMap::new();
        for entry in entries.flatten() {
            let Some((signer_id, tender_id)) = entry.file_name().to_str().and_then(decision_trail_file_of) else {
                continue;
            };
            if self.store.shredded(tender_id)?.is_some() {
                let _ = fs::remove_file(entry.path());
                continue;
            }
            if !is_authority || only.is_some_and(|want| want != tender_id) {
                continue;
            }
            let handovers = match handovers_by_tender.entry(tender_id) {
                std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
                std::collections::btree_map::Entry::Vacant(slot) => slot.insert(self.handovers_to_me(tender_id)?),
            };
            let Some(&expected) = handovers.get(&signer_id) else {
                continue;
            };
            if self.store.imported_decision_trail_count(tender_id, signer_id)? >= expected {
                continue;
            }
            let Some(file) = read_decision_trail_json(&entry.path()) else { continue };
            if (file.route.signer_device_id, file.route.tender_id, file.route.sealed_for)
                != (signer_id, tender_id, self.device_id())
            {
                continue;
            }
            if self.store.has_imported_decision_trail(tender_id, signer_id, file.route.written_at)? {
                continue;
            }
            match self.open_decision_trail(&directory, &file) {
                OpenTrail::Opened(decisions) => {
                    self.store.save_transferred_decisions(tender_id, signer_id, file.route.written_at, &decisions)?;
                }
                OpenTrail::Retry => {
                    first_retry.get_or_insert(UNAVAILABLE);
                }
                OpenTrail::Skip => {}
            }
        }
        first_retry.map_or(Ok(()), Err)
    }

    fn collect_hosted_decision_trails(
        &self,
        directory: &VerifiedDirectory,
        only: Option<WorkpackId>,
        index: Option<&HostedIndex>,
    ) -> Result<(), CommandError> {
        let workpacks = match only {
            Some(tender_id) => vec![tender_id],
            None => self.live_workpacks()?,
        };
        let dir_serial = directory.serial();
        let mut first_unavailable: Option<CommandError> = None;
        for tender_id in workpacks {
            let handovers = self.handovers_to_me(tender_id)?;
            let mut pending_senders = BTreeMap::new();
            for (signer, expected) in handovers {
                if self.store.imported_decision_trail_count(tender_id, signer)? < expected {
                    pending_senders.insert(signer, expected);
                }
            }
            if pending_senders.is_empty() {
                continue;
            }
            let fetched;
            let listed = match index.and_then(|map| map.get(&tender_id)) {
                Some(Ok(objects)) => objects.as_slice(),
                Some(Err(err)) => {
                    if err.kind == PortErrorKind::Unavailable {
                        first_unavailable.get_or_insert(UNAVAILABLE);
                    }
                    continue;
                }
                None => match self.place.list(tender_id) {
                    Ok(objects) => {
                        fetched = objects;
                        fetched.as_slice()
                    }
                    Err(err) => {
                        if err.kind == PortErrorKind::Unavailable {
                            first_unavailable.get_or_insert(UNAVAILABLE);
                        }
                        continue;
                    }
                },
            };
            let mut by_device: BTreeMap<DeviceId, Vec<u64>> = BTreeMap::new();
            for name in listed {
                let Some(ObjectKind::DecisionTrail { device_id, written_at }) = name.kind() else { continue };
                if pending_senders.contains_key(&device_id) {
                    by_device.entry(device_id).or_default().push(written_at);
                }
            }
            for (device_id, mut times) in by_device {
                times.sort_unstable_by_key(|ts| std::cmp::Reverse(*ts));
                let expected = pending_senders[&device_id];
                if let Some(err) =
                    self.collect_hosted_sender_trails(directory, dir_serial, tender_id, device_id, expected, times)?
                {
                    first_unavailable.get_or_insert(err);
                }
            }
        }
        first_unavailable.map_or(Ok(()), Err)
    }

    fn collect_hosted_sender_trails(
        &self,
        directory: &VerifiedDirectory,
        dir_serial: u64,
        tender_id: WorkpackId,
        device_id: DeviceId,
        expected: usize,
        times: Vec<u64>,
    ) -> Result<Option<CommandError>, CommandError> {
        let mut imported = self.store.imported_decision_trail_count(tender_id, device_id)?;
        for ts in times {
            if imported >= expected {
                break;
            }
            let name = ObjectName::decision_trail(device_id, ts);
            let Some(ts_utc) = i64::try_from(ts).ok().and_then(|raw| UtcMillis::new(raw).ok()) else {
                self.skip_hosted(tender_id, name, dir_serial);
                continue;
            };
            if self.store.has_imported_decision_trail(tender_id, device_id, ts_utc)? {
                continue;
            }
            if self.is_skipped_hosted(tender_id, &name, dir_serial) {
                continue;
            }
            let bytes = match self.place.get(tender_id, &name) {
                Ok(bytes) => bytes,
                Err(err) if matches!(err.kind, PortErrorKind::Corrupt | PortErrorKind::Invalid) => {
                    self.skip_hosted(tender_id, name, dir_serial);
                    continue;
                }
                Err(_) => return Ok(Some(UNAVAILABLE)),
            };
            let file = match verify_decision_trail(&bytes, tender_id, device_id, ts, directory) {
                Ok(file) => file,
                Err(err) if err.kind == PortErrorKind::Unavailable => return Ok(Some(UNAVAILABLE)),
                Err(_) => {
                    self.skip_hosted(tender_id, name, dir_serial);
                    continue;
                }
            };
            match self.open_decision_trail(directory, &file) {
                OpenTrail::Opened(decisions) => {
                    self.store.save_transferred_decisions(tender_id, device_id, ts_utc, &decisions)?;
                    imported += 1;
                }
                OpenTrail::Retry => return Ok(Some(UNAVAILABLE)),
                OpenTrail::Skip => self.skip_hosted(tender_id, name, dir_serial),
            }
        }
        Ok(None)
    }

    fn open_decision_trail(&self, directory: &VerifiedDirectory, file: &DecisionTrailFile) -> OpenTrail {
        let SealedRoute { tender_id, signer_device_id, sealed_for, .. } = file.route;
        if sealed_for != self.device_id() {
            return OpenTrail::Skip;
        }
        let Some(signer) =
            directory.entries().iter().find(|e| e.device.device_id == signer_device_id && e.role == Role::Authority)
        else {
            return OpenTrail::Skip;
        };
        if !file.is_signed_by(&signer.device) {
            return OpenTrail::Skip;
        }
        let for_the_tender =
            Zeroizing::new(match open_bytes(&self.identity, &file.route.decision_trail_purpose(), &file.sealed) {
                Ok(bytes) => bytes,
                Err(err) if err.kind == PortErrorKind::Unavailable => return OpenTrail::Retry,
                Err(_) => return OpenTrail::Skip,
            });
        let named = names::version_id(&for_the_tender);
        let plain = Zeroizing::new(match open_object(&for_the_tender, tender_id, named, self.store.as_ref()) {
            Ok(bytes) => bytes,
            Err(err) if matches!(err.kind, PortErrorKind::NotFound | PortErrorKind::Unavailable) => {
                return OpenTrail::Retry;
            }
            Err(_) => return OpenTrail::Skip,
        });
        let Ok(TrailPayload { decisions }) = serde_json::from_slice(&plain) else {
            return OpenTrail::Skip;
        };
        if decisions.len() > MAX_TRANSFERRED_DECISIONS {
            return OpenTrail::Skip;
        }
        OpenTrail::Opened(decisions)
    }
}

#[cfg(test)]
mod tests {
    use super::{decision_trail_file_name, decision_trail_file_of};

    #[test]
    fn g_38_only_a_name_that_the_app_gives_is_a_file_of_a_decision_trail() {
        let device = "01a0c450-6c02-7002-8000-000000000002".parse().unwrap();
        let tender = "0a".repeat(32).parse().unwrap();
        let name = decision_trail_file_name(device, tender);
        assert_eq!(decision_trail_file_of(&name), Some((device, tender)));
        for other in [
            "decision-trail-.json",
            "decision-trail-x-y.json",
            "offers-x-y.json",
            &name.to_uppercase(),
            &format!("{name}~"),
        ] {
            assert_eq!(decision_trail_file_of(other), None, "{other}");
        }
    }
}
