//! The Bid Manager offers a passage from a document on the own PC to the Authority, for one requirement of a tender
//! (FR-110, ADR-0078).
//!
//! The name of the file and its words may not travel in an event (C-19), so the list of a PC is a signed file in the
//! shared folder that only the PC of the Authority can open. It is also sealed with the key of the tender: once the
//! tender is deleted, nobody can read a copy of the file that was left behind (C-15).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::PoisonError;

use kotev_app::ports::{ObjectKind, ObjectName, PortErrorKind, PortResult, Transport as _, WorkPackStore as _};
use kotev_crypto::directory::{DirectoryEntry, VerifiedDirectory};
use kotev_crypto::names;
use kotev_crypto::object::{open_object, seal_object_chunked};
use kotev_crypto::team_objects::{OFFERS_SIGNATURE, OffersFile, SealedRoute, verify_offers};
use kotev_crypto::wrap::{open_bytes, seal_bytes};
use kotev_domain::ids::{DeviceId, KeyId, ReqId, SuggestionId, Uuid7, WorkpackId};
use kotev_domain::org::Role;
use kotev_domain::state::TenderState;
use kotev_domain::suggestion::{Origin, SuggestionSource};
use kotev_domain::tender::{NonEmptyText, PageNo, Requirement, Sha256Hex, TenderStatus};
use kotev_domain::time::{PlainDate, UtcMillis};
use kotev_heritage::Ownership;
use kotev_store::{IndexedChunk, NameSearch, Offer, OfferList, SignedNames, StoredSuggestion};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::app::{App, DATA_DIR_UNAVAILABLE, NOT_LISTED};
use crate::ceremonies::Withdrawn;
use crate::error::{CommandError, ErrorCode};
use crate::organisation_names::{FileOwnership, ownership_code};
use crate::polish_drafts::require_before_release;
use crate::reminders::HostedIndex;
use crate::reuse::{OtherClients, ReuseCheck};
use crate::team_files::{active_entry, read_small_json, write_json};
use crate::views::{Sources, own_files, strip_path_segments};

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const REFUSED: CommandError = CommandError::new(ErrorCode::Refused);
const HELD_BACK: CommandError = CommandError::new(ErrorCode::HeldBack);

const OFFERS_PREFIX: &str = "offers-";
/// More than a person reads for one bid. The file with them stays far below what a PC reads from the shared folder.
const MAX_OFFERS: usize = 100;
/// The offers of a list that the Authority gets no word of.
const MAX_HELD: usize = 1000;

/// The PC and the tender that a file of this name is for, or none when it is no such file.
pub(crate) fn offers_file_of(name: &str) -> Option<(DeviceId, WorkpackId)> {
    let rest = name.strip_prefix(OFFERS_PREFIX)?.strip_suffix(".json")?;
    let (device, tender) = rest.split_at_checked(rest.rfind('-')?)?;
    let of = (device.parse().ok()?, tender.strip_prefix('-')?.parse().ok()?);
    (offers_file_name(of.0, of.1) == name).then_some(of)
}

fn offers_file_name(device_id: DeviceId, tender_id: WorkpackId) -> String {
    format!("{OFFERS_PREFIX}{device_id}-{tender_id}.json")
}

/// Names a passage by its text, because the number of its row in the index can pass to another one.
pub(crate) fn passage_hash(text: &str) -> Result<Sha256Hex, CommandError> {
    Sha256Hex::parse(&hex::encode(Sha256::digest(text))).map_err(|_| INVALID)
}

/// The PC of a Bid Manager with this ID, while it is in use.
fn bid_managers_pc<'a>(
    directory: &'a VerifiedDirectory,
    withdrawn: &Withdrawn,
    device_id: DeviceId,
) -> Option<&'a DirectoryEntry> {
    active_entry(directory, device_id).filter(|pc| pc.role == Role::BidManager && !withdrawn.holds(pc))
}

/// Why no draft may rest on an offered passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Withheld {
    /// This PC holds its document back, so somebody can allow it here.
    HeldHere,
    /// It names a client that the Bid Manager was not told of. Only they have the file, so only they can allow it.
    NamesClient,
}

/// What a list says. The PC of the Authority gets this, without the passages of a file that is held back.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed<O> {
    offers: Vec<O>,
    /// The offers whose words are held back, by ID, so that no text is released that was accepted from one of them. Also
    /// those that were taken back.
    held: BTreeSet<Uuid7>,
}

/// Adds `offer`, or puts it in the place of the one with the same words. Gives the one that changed.
fn put_offer(
    offers: &mut Vec<Offer>,
    offer: Offer,
    state: &TenderState,
) -> Result<Option<(Uuid7, ReqId)>, CommandError> {
    let is_same = |had: &&mut Offer| state.successor_of(had.req_id) == Ok(offer.req_id) && had.passage == offer.passage;
    let is_full = offers.iter().filter(|offer| !offer.is_withdrawn).count() >= MAX_OFFERS;
    let Some(had) = offers.iter_mut().find(is_same) else {
        if is_full {
            return Err(REFUSED);
        }
        let changed = (offer.offer_id, offer.req_id);
        offers.push(offer);
        return Ok(Some(changed));
    };
    let (offer_id, req_id) = (had.offer_id, had.req_id);
    let now = if had.is_withdrawn {
        if is_full {
            return Err(REFUSED);
        }
        // The words come from a file that nobody holds back, so a text that was accepted from them is free.
        Offer { offer_id, req_id, ..offer }
    } else {
        // The same press may come twice. Later the same words may come from a better document, or with a note.
        let note = offer.note.or_else(|| had.note.clone());
        Offer { offer_id, req_id, note, offered_at: had.offered_at, ..offer }
    };
    if *had == now {
        return Ok(None);
    }
    *had = now;
    Ok(Some((offer_id, req_id)))
}

const fn searched(names: &SignedNames, is_named: bool) -> NameSearch {
    NameSearch { signer: names.signer, serial: names.serial, is_named }
}

struct SharedOffers {
    latest_valid: Option<SealedRoute>,
    max_timestamp: Option<UtcMillis>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OffersView {
    /// Why nobody can offer a passage now: `released` or `closed`. None while the Bid Manager can.
    pub closed: Option<&'static str>,
    /// The last change on this PC is not in the Work Pack yet, so the Authority does not know of it.
    pub unsent: bool,
    pub offers: Vec<OfferView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OfferView {
    pub offer_id: Uuid7,
    /// The clause as it is worded now.
    pub req_id: ReqId,
    pub clause_ref: Option<String>,
    pub clause_page: PageNo,
    pub quote: NonEmptyText,
    /// False once the clause left the bid.
    pub stands: bool,
    pub title: NonEmptyText,
    pub passage: NonEmptyText,
    pub page: Option<PageNo>,
    pub doc_date: Option<PlainDate>,
    pub ownership: &'static str,
    /// Whether a draft may rest on it: once the organisation has a name, the document has to hold it.
    pub may_prove: bool,
    pub note: Option<NonEmptyText>,
    pub by_person: NonEmptyText,
    pub offered_at: UtcMillis,
    /// None while a draft may rest on it. On the PC that offers it, the Authority does not get it for as long as its
    /// file is held back.
    pub withheld: Option<Withheld>,
}

impl App {
    /// The passages that were offered for a tender: on the PC of a Bid Manager the own ones, and on the PC of the
    /// Authority those of every Bid Manager.
    pub fn offers(&self, tender_id: WorkpackId) -> Result<OffersView, CommandError> {
        let actor = self.actor()?;
        if !actor.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        // Without the Work Pack the Authority still sees what this PC took in before.
        let _ = self.collect_offers(Some(tender_id), None);
        let (_, state) = self.tender(tender_id)?;
        let closed = match state.tender.as_ref().ok_or(NOT_FOUND)?.status {
            TenderStatus::Draft | TenderStatus::Open | TenderStatus::WithAuthority => None,
            TenderStatus::Approved | TenderStatus::Submitted => Some("released"),
            TenderStatus::Closed | TenderStatus::Shredded => Some("closed"),
        };
        let own = self.own_offers(tender_id)?;
        let authority = self.org.current()?.authority_device();
        let unsent = own.is_some_and(|list| list.sent_to != authority);
        let whose = self.whose_offers(tender_id, &state)?;
        let mut offers = Vec::new();
        let offered = self.offered(tender_id)?;
        let other_clients = self.known_tenders(tender_id, &state)?.other_clients;
        let withheld = self.withheld(offered.iter().map(|(_, offer)| offer), &other_clients)?;
        for (offered_by, offer) in offered {
            let Some(clause) = state.successor_of(offer.req_id).ok().and_then(|id| state.requirements.get(&id)) else {
                continue;
            };
            let withheld = withheld.get(&offer.offer_id).copied();
            offers.push(OfferView {
                offer_id: offer.offer_id,
                req_id: clause.req_id,
                clause_ref: clause.clause_ref.clone(),
                clause_page: clause.page,
                quote: clause.quote.clone(),
                stands: clause.is_asked(),
                title: offer.title,
                passage: offer.passage,
                page: offer.page,
                doc_date: offer.doc_date,
                ownership: ownership_code(whose.of(offer.offer_id)),
                may_prove: whose.may_prove(offer.offer_id),
                note: offer.note,
                by_person: self.display_person(offered_by, Role::BidManager, None)?,
                offered_at: offer.offered_at,
                // The PC that offers a passage has its file.
                withheld: withheld.map(|why| if actor.is_authority() { why } else { Withheld::HeldHere }),
            });
        }
        offers.sort_by_key(|offer| std::cmp::Reverse(offer.offered_at));
        Ok(OffersView { closed, unsent, offers })
    }

    /// Offers the passage with this text, from a file with this content, for a requirement.
    pub fn offer_passage(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
        content: &Sha256Hex,
        passage: &Sha256Hex,
        note: Option<NonEmptyText>,
    ) -> Result<OffersView, CommandError> {
        if self.actor()?.role != Role::BidManager {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        require_before_release(&state)?;
        if !state.requirements.get(&req_id).is_some_and(Requirement::is_asked) {
            return Err(NOT_FOUND);
        }
        // A tender says what a bidder must hold, which proves nothing about this one.
        let tenders = self.known_tenders(tender_id, &state)?;
        if tenders.documents.contains(content) {
            return Err(REFUSED);
        }
        let mut same = self.store.passages_of(content)?;
        same.retain(|chunk| passage_hash(&chunk.text).is_ok_and(|hash| hash == *passage));
        let whose = self.whose_files(&same.iter().map(|chunk| chunk.file_id).collect())?;
        let texts = same.iter().map(|chunk| (chunk.chunk_rowid, chunk.file_id, chunk.text.as_str()));
        let checks = self.check_reuse(texts, &tenders.other_clients)?;
        let is_held = |chunk: &IndexedChunk| checks.get(&chunk.chunk_rowid).is_none_or(|check| check.is_held);
        let mut own = same.iter().filter(|chunk| whose.may_prove(chunk.file_id)).peekable();
        if own.peek().is_none() {
            return Err(if same.is_empty() { NOT_FOUND } else { REFUSED });
        }
        let Some(chunk) = own.find(|chunk| !is_held(chunk)) else {
            return Err(HELD_BACK);
        };
        let mut offer = Offer {
            offer_id: self.ids.next(),
            req_id,
            content: content.clone(),
            title: strip_path_segments(&chunk.file_name)?,
            passage: NonEmptyText::new(&chunk.text).map_err(|_| INVALID)?,
            page: chunk.page,
            doc_date: chunk.doc_date,
            names: self.names_to_search()?.map(|names| searched(&names, whose.of(chunk.file_id) == Ownership::Ours)),
            note,
            offered_at: self.clock.now(),
            is_held: false,
            is_withdrawn: false,
            told_clients: checks.get(&chunk.chunk_rowid).map_or_default(|check| check.warnings.clients.clone()),
        };
        self.change_offers(tender_id, "PassageOffered", |offers| {
            // A person can have held the file back since it was checked above.
            self.hold_offers(tender_id, std::slice::from_mut(&mut offer))?;
            if offer.is_held {
                return Err(HELD_BACK);
            }
            put_offer(offers, offer, &state)
        })?;
        self.offers(tender_id)
    }

    /// Takes an offered passage back. A text that the Authority accepted from it keeps it as its source.
    pub fn withdraw_offer(&self, tender_id: WorkpackId, offer_id: Uuid7) -> Result<OffersView, CommandError> {
        if self.actor()?.role != Role::BidManager {
            return Err(NOT_ALLOWED);
        }
        self.change_offers(tender_id, "OfferWithdrawn", |offers| {
            let is_it = |offer: &Offer| offer.offer_id == offer_id && !offer.is_withdrawn;
            let Some(at) = offers.iter().position(is_it) else { return Ok(None) };
            // The Authority can have accepted a text from it, and a person can hold its file back later. So it stays, behind
            // the ones that were taken back before it.
            let offer = Offer { is_withdrawn: true, ..offers.remove(at) };
            let changed = (offer_id, offer.req_id);
            offers.push(offer);
            if offers.iter().filter(|offer| offer.is_withdrawn).count() > MAX_HELD - MAX_OFFERS {
                let is_free = |offer: &Offer| offer.is_withdrawn && !offer.is_held;
                offers.remove(offers.iter().position(is_free).ok_or(REFUSED)?);
            }
            Ok(Some(changed))
        })?;
        self.offers(tender_id)
    }

    /// `change` answers with the offer that it changed and its requirement, or with none when nothing is different.
    fn change_offers(
        &self,
        tender_id: WorkpackId,
        event_type: &str,
        change: impl FnOnce(&mut Vec<Offer>) -> Result<Option<(Uuid7, ReqId)>, CommandError>,
    ) -> Result<(), CommandError> {
        let _turn = self.offer_list.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = self.own_offers(tender_id)?;
        let last = self.last_number(tender_id, kept.as_ref());
        let mut offers = kept.map_or_default(|list| list.offers);
        // A file can have got a warning since the last pass.
        self.look_again(tender_id, &mut offers)?;
        let Some((offer_id, req_id)) = change(&mut offers)? else { return Ok(()) };
        let next = self.next_list(tender_id, last, offers)?;
        if !self.store.change_offers(&next, self.change_entry(event_type, &format!("{req_id}/{offer_id}"))?)? {
            return Err(NOT_FOUND);
        }
        // A PC that cannot reach the folder now writes the list on a later pass, and the view says so until then.
        let _ = self.publish_offers(&next);
        Ok(())
    }

    /// The time of the latest list of this PC. A PC that was restored from a backup finds a later one in the Work Pack.
    fn last_number(&self, tender_id: WorkpackId, kept: Option<&OfferList>) -> Option<UtcMillis> {
        self.shared_offers_and_max(tender_id, None).max_timestamp.max(kept.map(|list| list.written_at))
    }

    /// The list that follows the one written at `last`. The clock of a PC can go back, and an older list would be
    /// refused.
    fn next_list(
        &self,
        tender_id: WorkpackId,
        last: Option<UtcMillis>,
        offers: Vec<Offer>,
    ) -> Result<OfferList, CommandError> {
        let actor = self.actor()?;
        let now = self.clock.now();
        let after = last.and_then(|at| UtcMillis::new(at.get().saturating_add(1)).ok());
        let written_at = after.map_or(now, |after| after.max(now));
        let (device_id, offered_by) = (actor.device_id, actor.key_id);
        let held = BTreeSet::new();
        Ok(OfferList { tender_id, device_id, offered_by, written_at, sent_to: None, offers, held })
    }

    fn own_offers(&self, tender_id: WorkpackId) -> PortResult<Option<OfferList>> {
        let own = self.device_id();
        Ok(self.store.offers_for_tender(tender_id)?.into_iter().find(|list| list.device_id == own))
    }

    /// Every passage that is offered for a tender, with who offers it. A PC that is no longer in use offers nothing: it
    /// may have been stolen, and nobody could take its passages back. While this PC cannot tell which PCs were withdrawn,
    /// none offers anything.
    pub(crate) fn offered(&self, tender_id: WorkpackId) -> PortResult<Vec<(KeyId, Offer)>> {
        let Some(withdrawn) = self.withdrawn() else { return Ok(Vec::new()) };
        let directory = self.org.current()?;
        let mut lists = self.store.offers_for_tender(tender_id)?;
        lists.retain(|list| {
            bid_managers_pc(&directory, &withdrawn, list.device_id).is_some_and(|pc| pc.key_id == list.offered_by)
        });
        let offers = lists.into_iter().flat_map(|list| list.offers.into_iter().map(move |o| (list.offered_by, o)));
        Ok(offers.filter(|(_, offer)| !offer.is_withdrawn).collect())
    }

    /// The offers that no draft may rest on.
    pub(crate) fn withheld<'a>(
        &self,
        offers: impl Iterator<Item = &'a Offer> + Clone,
        other_clients: &[String],
    ) -> PortResult<BTreeMap<Uuid7, Withheld>> {
        // This PC may hold the same document, under a name that says more.
        let held = self.held_files(&offers.clone().map(|offer| offer.content.clone()).collect())?;
        let other_clients = OtherClients::new(other_clients);
        let why = |offer: &Offer| {
            // The PC that offers it told the Bid Manager of the clients that it knew, and this one can know of another.
            let named = other_clients.named_in(offer.passage.as_str(), &offer.told_clients);
            if offer.is_held || held.contains(&offer.content) {
                Some(Withheld::HeldHere)
            } else {
                (!named.is_subset(&offer.told_clients)).then_some(Withheld::NamesClient)
            }
        };
        Ok(offers.filter_map(|offer| Some((offer.offer_id, why(offer)?))).collect())
    }

    /// The passages that are offered for a clause, under whichever wording, the latest first.
    pub(crate) fn offered_for(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
        req_id: ReqId,
    ) -> PortResult<Vec<(KeyId, Offer)>> {
        let mut offers = self.offered(tender_id)?;
        offers.retain(|(_, offer)| state.successor_of(offer.req_id) == Ok(req_id));
        offers.sort_by_key(|(_, offer)| std::cmp::Reverse(offer.offered_at));
        Ok(offers)
    }

    /// Whose documents the offered passages come from. The PC that offers them searched each document for the names of
    /// the organisation, which counts as long as this PC knows the same names. A document that is a tender by now says
    /// what a bidder must hold, so it is not ours, whatever it names.
    pub(crate) fn whose_offers(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
    ) -> Result<FileOwnership, CommandError> {
        let offers = self.offered(tender_id)?;
        if offers.is_empty() {
            return Ok(FileOwnership::default());
        }
        let tenders = self.known_tenders(tender_id, state)?.documents;
        let names = self.names_to_search()?;
        let of = |offer: &Offer| {
            if tenders.contains(&offer.content) {
                Ownership::NotOurs
            } else if names.as_ref().is_some_and(|names| offer.names == Some(searched(names, true))) {
                Ownership::Ours
            } else {
                Ownership::Unknown
            }
        };
        Ok(FileOwnership::new(names.is_some(), offers.iter().map(|(_, offer)| (offer.offer_id, of(offer)))))
    }

    /// Whose documents the sources of these suggestions are: files of this PC, or passages that are still offered.
    pub(crate) fn whose_sources(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
        items: &[StoredSuggestion],
    ) -> Result<Sources, CommandError> {
        let mut sources: BTreeSet<Uuid7> = items.iter().flat_map(own_files).collect();
        let moved = self.store.moved_sources(&sources)?;
        sources.extend(moved.values());
        let mut whose = self.whose_files(&sources)?;
        whose.follow(&moved);
        whose.add(self.whose_offers(tender_id, state)?);
        let held = self.held_suggestions(tender_id, state, items, &moved)?;
        Ok(Sources { whose, held })
    }

    /// Why some of these suggestions, whatever was decided on them, cannot go into the bid now.
    fn held_suggestions(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
        items: &[StoredSuggestion],
        moved: &BTreeMap<Uuid7, Uuid7>,
    ) -> Result<BTreeMap<SuggestionId, &'static str>, CommandError> {
        let other_clients = self.known_tenders(tender_id, state)?.other_clients;
        let cited = items.iter().filter(|item| item.origin == Origin::OwnRecord).flat_map(|item| {
            let own = item.sources.iter().enumerate().filter(|(_, source)| source.offered_by.is_none());
            own.filter_map(|(n, source)| {
                let text = source.passage.as_ref().map_or("", NonEmptyText::as_str);
                let file = source.source_ref.as_str().parse().ok()?;
                Some(((item.suggestion_id, n), moved.get(&file).copied().unwrap_or(file), text))
            })
        });
        let checks = self.check_reuse(cited, &other_clients)?;
        let own_files: BTreeSet<_> =
            checks.into_iter().filter(|(_, check)| check.is_held).map(|((suggestion, _), _)| suggestion).collect();
        // Also those of a PC that is no longer in use, because the text that was accepted from one is still in the bid.
        let lists = self.store.offers_for_tender(tender_id)?;
        let withheld = self.withheld(lists.iter().flat_map(|list| &list.offers), &other_clients)?;
        let held_there: BTreeSet<Uuid7> = lists.iter().flat_map(|list| &list.held).copied().collect();
        let other_clients = OtherClients::new(&other_clients);
        let why = |item: &StoredSuggestion| {
            let of =
                |source: &SuggestionSource| source.offered_by.and(source.source_ref.as_str().parse::<Uuid7>().ok());
            let offers: Vec<Uuid7> = item.sources.iter().filter_map(of).collect();
            let is_withheld = |why| offers.iter().any(|offer| withheld.get(offer) == Some(&why));
            // A person who allows a file allows its words to be read again, and no text that names somebody else.
            if !other_clients.named_in(item.text.as_str(), &BTreeSet::new()).is_empty() {
                Some("names_other_client")
            } else if own_files.contains(&item.suggestion_id) || is_withheld(Withheld::HeldHere) {
                Some("source_held_back")
            } else {
                let is_there = is_withheld(Withheld::NamesClient) || offers.iter().any(|o| held_there.contains(o));
                is_there.then_some("offer_held_back")
            }
        };
        Ok(items.iter().filter_map(|item| Some((item.suggestion_id, why(item)?))).collect())
    }

    fn names_to_search(&self) -> PortResult<Option<SignedNames>> {
        Ok(self.store.organisation_names()?.filter(|signed| !signed.names.is_empty()))
    }

    fn offers_path(&self, device_id: DeviceId, tender_id: WorkpackId) -> PathBuf {
        self.workpack_dir().join(offers_file_name(device_id, tender_id))
    }

    fn build_offers_file(&self, list: &OfferList) -> Result<(DeviceId, DeviceId, OffersFile), CommandError> {
        let directory = self.org.current()?;
        active_entry(&directory, list.device_id).ok_or(NOT_LISTED)?;
        let sealed_for = directory.authority_device().ok_or(NOT_LISTED)?;
        let recipient = active_entry(&directory, sealed_for).ok_or(NOT_LISTED)?.device;
        let (_, state) = self.tender(list.tender_id)?;
        let key = self.current_content_key(list.tender_id, &state)?;
        let held = list.offers.iter().filter(|offer| offer.is_held).map(|offer| offer.offer_id).collect();
        let offers: Vec<_> = list.offers.iter().filter(|offer| !offer.is_held && !offer.is_withdrawn).collect();
        let plain = serde_json::to_vec(&Listed { offers, held }).map_err(|_| INVALID)?;
        let for_the_tender = seal_object_chunked(&plain, &key, self.entropy.as_ref())?.bytes;
        let OfferList { tender_id, device_id: signer_device_id, written_at, .. } = *list;
        let route = SealedRoute { tender_id, signer_device_id, sealed_for, written_at };
        let sealed = seal_bytes(&recipient, &route.purpose(), &for_the_tender, self.entropy.as_ref())?;
        let signature = self.identity.sign(&route.framed(OFFERS_SIGNATURE, sealed.as_bytes()));
        Ok((signer_device_id, sealed_for, OffersFile { route, sealed, signature }))
    }

    fn publish_offers(&self, list: &OfferList) -> Result<(), CommandError> {
        let (signer_device_id, sealed_for, file) = self.build_offers_file(list)?;
        if self.place.is_hosted() {
            let written_at = u64::try_from(list.written_at.get()).map_err(|_| INVALID)?;
            let bytes = serde_json::to_vec(&file).map_err(|_| INVALID)?;
            self.place.put(list.tender_id, &ObjectName::offers(signer_device_id, written_at), &bytes)?;
        } else {
            write_json(&self.offers_path(signer_device_id, list.tender_id), &file)?;
        }
        self.store.keep_offers(list)?;
        Ok(self.store.offers_were_sent(list, sealed_for)?)
    }

    fn hosted_offers_times(listed: &[ObjectName], owner: DeviceId) -> Vec<u64> {
        let mut times: Vec<u64> = listed
            .iter()
            .filter_map(|name| match name.kind() {
                Some(ObjectKind::Offers { device_id, written_at }) if device_id == owner => Some(written_at),
                _ => None,
            })
            .collect();
        times.sort_unstable_by_key(|ts| std::cmp::Reverse(*ts));
        times
    }

    fn shared_offers_and_max(&self, tender_id: WorkpackId, listed: Option<&[ObjectName]>) -> SharedOffers {
        let Ok(own) = self.device_public() else {
            return SharedOffers { latest_valid: None, max_timestamp: None };
        };
        if !self.place.is_hosted() {
            let file = read_small_json::<OffersFile>(&self.offers_path(own.device_id, tender_id));
            let route = file
                .filter(|file| {
                    (file.route.signer_device_id, file.route.tender_id) == (own.device_id, tender_id)
                        && file.is_signed_by(&own)
                })
                .map(|file| file.route);
            return SharedOffers { latest_valid: route, max_timestamp: route.map(|r| r.written_at) };
        }
        let fetched;
        let objects = if let Some(objects) = listed {
            objects
        } else {
            let Ok(objects) = self.place.list(tender_id) else {
                return SharedOffers { latest_valid: None, max_timestamp: None };
            };
            fetched = objects;
            &fetched
        };
        let times = Self::hosted_offers_times(objects, own.device_id);
        let max_timestamp = times.first().and_then(|ts| i64::try_from(*ts).ok()).and_then(|ts| UtcMillis::new(ts).ok());
        let own_dir = [own];
        for ts in times {
            let Ok(bytes) = self.place.get(tender_id, &ObjectName::offers(own.device_id, ts)) else { continue };
            if let Ok(file) = verify_offers(&bytes, tender_id, own.device_id, ts, own_dir.as_slice()) {
                return SharedOffers { latest_valid: Some(file.route), max_timestamp };
            }
        }
        SharedOffers { latest_valid: None, max_timestamp }
    }

    /// Writes each list of this PC again when the shared copy is gone, is not the latest, was not signed by this PC, or
    /// is for a PC that the Authority no longer uses.
    ///
    /// Each time it becomes the latest list, with a new number. A PC that was restored from a backup cannot open what it
    /// wrote since, so what it still knows counts, and the PC of the Authority takes it in.
    pub(crate) fn repair_offers(&self, index: Option<&HostedIndex>) -> Result<(), CommandError> {
        if self.actor()?.role != Role::BidManager {
            return Ok(());
        }
        let _turn = self.offer_list.lock().unwrap_or_else(PoisonError::into_inner);
        for tender_id in self.live_workpacks()? {
            let _ = self.repair_offers_of(tender_id, index);
        }
        Ok(())
    }

    fn repair_offers_of(&self, tender_id: WorkpackId, index: Option<&HostedIndex>) -> Result<(), CommandError> {
        let kept = self.own_offers(tender_id)?;
        let authority = self.org.current()?.authority_device();
        let (shared, last) = if self.place.is_hosted() {
            let listed = match index.and_then(|map| map.get(&tender_id)) {
                Some(Ok(objects)) => objects.clone(),
                Some(Err(err)) => return Err((*err).into()),
                None => self.place.list(tender_id)?,
            };
            let own_id = self.device_id();
            let times = Self::hosted_offers_times(&listed, own_id);
            let max_ts = times.first().and_then(|ts| i64::try_from(*ts).ok()).and_then(|ts| UtcMillis::new(ts).ok());
            if kept.as_ref().is_some_and(|list| list.sent_to == authority && max_ts == Some(list.written_at)) {
                let mut offers = kept.map_or_default(|list| list.offers);
                let is_changed = self.look_again(tender_id, &mut offers)?;
                if !is_changed {
                    return Ok(());
                }
                let next = self.next_list(tender_id, max_ts, offers)?;
                self.store.keep_offers(&next)?;
                return self.publish_offers(&next);
            }
            let found = self.shared_offers_and_max(tender_id, Some(&listed));
            (found, max_ts)
        } else {
            let found = self.shared_offers_and_max(tender_id, None);
            let max_ts = found.max_timestamp;
            (found, max_ts)
        };
        if kept.is_none() && shared.latest_valid.is_none() {
            return Ok(());
        }
        let is_current = kept.as_ref().zip(shared.latest_valid).is_some_and(|(list, route)| {
            route.written_at == list.written_at
                && shared.max_timestamp == Some(list.written_at)
                && list.sent_to == authority
                && Some(route.sealed_for) == authority
        });
        let last = last.max(kept.as_ref().map(|list| list.written_at));
        let mut offers = kept.map_or_default(|list| list.offers);
        let is_changed = self.look_again(tender_id, &mut offers)?;
        if is_current && !is_changed {
            return Ok(());
        }
        let next = self.next_list(tender_id, last, offers)?;
        if is_changed {
            self.store.keep_offers(&next)?;
        }
        self.publish_offers(&next)
    }

    /// Whether what this PC knows about the files of these offers has changed.
    fn look_again(&self, tender_id: WorkpackId, offers: &mut [Offer]) -> Result<bool, CommandError> {
        Ok(self.name_offers(offers)? | self.hold_offers(tender_id, offers)?)
    }

    /// The Authority can enter the names of the organisation, or correct them, after a passage was offered. Searches the
    /// documents once for each change of the names, and says whether it searched any. A document that left the index is
    /// searched once it is back.
    fn name_offers(&self, offers: &mut [Offer]) -> PortResult<bool> {
        let Some(names) = self.names_to_search()? else { return Ok(false) };
        let answers = |offer: &Offer| offer.names.is_some_and(|had| had == searched(&names, had.is_named));
        let mut files = BTreeMap::new();
        for Offer { content, .. } in offers.iter().filter(|offer| !answers(offer)) {
            if !files.contains_key(content) {
                files.insert(content.clone(), self.store.files_with(content)?);
            }
        }
        files.retain(|_, files: &mut BTreeSet<Uuid7>| !files.is_empty());
        if files.is_empty() {
            return Ok(false);
        }
        let whose = self.whose_files(&files.values().flatten().copied().collect())?;
        for offer in offers {
            let Some(files) = files.get(&offer.content) else { continue };
            offer.names = Some(searched(&names, files.iter().any(|file| whose.of(*file) == Ownership::Ours)));
        }
        Ok(true)
    }

    /// A person can hold a file back after a passage of it was offered, and the Authority can enter one more client. Says
    /// whether that changed what the Authority may get. A document that left the index keeps what it had, and is held back
    /// when its passage names a client that nobody was told of.
    fn hold_offers(&self, tender_id: WorkpackId, offers: &mut [Offer]) -> Result<bool, CommandError> {
        if offers.is_empty() {
            return Ok(false);
        }
        let mut texts = Vec::new();
        for offer in &*offers {
            let file = self.store.files_with(&offer.content)?.first().copied();
            texts.extend(file.map(|file| (offer.offer_id, file, offer.passage.clone())));
        }
        let (_, state) = self.tender(tender_id)?;
        let other_clients = self.known_tenders(tender_id, &state)?.other_clients;
        let checks =
            self.check_reuse(texts.iter().map(|(id, file, text)| (*id, *file, text.as_str())), &other_clients)?;
        let clients = OtherClients::new(&other_clients);
        let mut is_changed = false;
        for offer in offers {
            let Some(ReuseCheck { warnings, is_held, .. }) = checks.get(&offer.offer_id) else {
                let named = clients.named_in(offer.passage.as_str(), &offer.told_clients);
                if !offer.is_held && !named.is_subset(&offer.told_clients) {
                    offer.is_held = true;
                    is_changed = true;
                }
                continue;
            };
            is_changed |= offer.is_held != *is_held || offer.told_clients != warnings.clients;
            offer.is_held = *is_held;
            offer.told_clients.clone_from(&warnings.clients);
        }
        Ok(is_changed)
    }

    /// Removes folder files of deleted tenders. On the PC of the Authority it also takes in what Bid Managers offer.
    pub(crate) fn collect_offers(
        &self,
        only: Option<WorkpackId>,
        index: Option<&HostedIndex>,
    ) -> Result<(), CommandError> {
        let directory = self.org.current()?;
        let withdrawn = (directory.authority_device() == Some(self.device_id())).then(|| self.withdrawn()).flatten();
        if self.place.is_hosted() {
            if let Some(withdrawn) = &withdrawn {
                self.collect_hosted_offers(&directory, withdrawn, only, index)?;
            }
            return Ok(());
        }
        let entries = fs::read_dir(self.workpack_dir()).map_err(|_| DATA_DIR_UNAVAILABLE)?;
        for entry in entries.flatten() {
            let Some((device_id, tender_id)) = entry.file_name().to_str().and_then(offers_file_of) else { continue };
            if self.store.shredded(tender_id)?.is_some() {
                let _ = fs::remove_file(entry.path());
                continue;
            }
            let Some(withdrawn) = &withdrawn else { continue };
            let Some(file) = read_small_json::<OffersFile>(&entry.path()) else { continue };
            let is_theirs = (file.route.signer_device_id, file.route.tender_id) == (device_id, tender_id);
            if is_theirs && let OpenOffer::Opened(list) = self.open_offers(&directory, withdrawn, &file) {
                let _turn = self.what_is_held.lock().unwrap_or_else(PoisonError::into_inner);
                self.store.keep_offers(&list)?;
            }
        }
        Ok(())
    }

    fn collect_hosted_offers(
        &self,
        directory: &VerifiedDirectory,
        withdrawn: &Withdrawn,
        only: Option<WorkpackId>,
        index: Option<&HostedIndex>,
    ) -> Result<(), CommandError> {
        let workpacks = match only {
            Some(tender_id) => vec![tender_id],
            None => self.live_workpacks()?,
        };
        let dir_serial = directory.serial();
        for tender_id in workpacks {
            let fetched;
            let listed = match index.and_then(|map| map.get(&tender_id)) {
                Some(Ok(objects)) => objects.as_slice(),
                Some(Err(_)) => continue,
                None => {
                    let Ok(objects) = self.place.list(tender_id) else { continue };
                    fetched = objects;
                    fetched.as_slice()
                }
            };
            let known: BTreeMap<DeviceId, UtcMillis> = self
                .store
                .offers_for_tender(tender_id)?
                .into_iter()
                .map(|list| (list.device_id, list.written_at))
                .collect();
            let mut by_device: BTreeMap<DeviceId, Vec<u64>> = BTreeMap::new();
            for name in listed {
                let Some(ObjectKind::Offers { device_id, written_at }) = name.kind() else { continue };
                if bid_managers_pc(directory, withdrawn, device_id).is_none() {
                    continue;
                }
                let is_newer =
                    known.get(&device_id).is_none_or(|had| i64::try_from(written_at).is_ok_and(|ts| ts > had.get()));
                if is_newer {
                    by_device.entry(device_id).or_default().push(written_at);
                }
            }
            for (device_id, mut times) in by_device {
                times.sort_unstable_by_key(|ts| std::cmp::Reverse(*ts));
                for ts in times {
                    let name = ObjectName::offers(device_id, ts);
                    if self.is_skipped_hosted(tender_id, &name, dir_serial) {
                        continue;
                    }
                    let Ok(bytes) = self.place.get(tender_id, &name) else {
                        break;
                    };
                    let file = match verify_offers(&bytes, tender_id, device_id, ts, directory) {
                        Ok(file) => file,
                        Err(err) if err.kind == PortErrorKind::Unavailable => break,
                        Err(_) => {
                            self.skip_hosted(tender_id, name, dir_serial);
                            continue;
                        }
                    };
                    match self.open_offers(directory, withdrawn, &file) {
                        OpenOffer::Opened(list) => {
                            let _turn = self.what_is_held.lock().unwrap_or_else(PoisonError::into_inner);
                            self.store.keep_offers(&list)?;
                            break;
                        }
                        OpenOffer::Retry => break,
                        OpenOffer::Skip => self.skip_hosted(tender_id, name, dir_serial),
                    }
                }
            }
        }
        Ok(())
    }

    /// The list in `file`, when the PC of a Bid Manager signed it for this one.
    fn open_offers(&self, directory: &VerifiedDirectory, withdrawn: &Withdrawn, file: &OffersFile) -> OpenOffer {
        let SealedRoute { tender_id, signer_device_id, written_at, .. } = file.route;
        let Some(signer) = bid_managers_pc(directory, withdrawn, signer_device_id) else {
            return OpenOffer::Skip;
        };
        if !file.is_signed_by(&signer.device) {
            return OpenOffer::Skip;
        }
        let for_the_tender = match open_bytes(&self.identity, &file.route.purpose(), &file.sealed) {
            Ok(bytes) => bytes,
            Err(err) if err.kind == PortErrorKind::Unavailable => return OpenOffer::Retry,
            Err(_) => return OpenOffer::Skip,
        };
        let named = names::version_id(&for_the_tender);
        let plain = match open_object(&for_the_tender, tender_id, named, self.store.as_ref()) {
            Ok(bytes) => bytes,
            Err(err) if matches!(err.kind, PortErrorKind::NotFound | PortErrorKind::Unavailable) => {
                return OpenOffer::Retry;
            }
            Err(_) => return OpenOffer::Skip,
        };
        let Ok(Listed::<Offer> { offers, held }) = serde_json::from_slice(&plain) else {
            return OpenOffer::Skip;
        };
        let is_clean = |offer: &Offer| strip_path_segments(offer.title.as_str()).is_ok_and(|name| name == offer.title);
        let fits = offers.len() <= MAX_OFFERS && held.len() <= MAX_HELD;
        if fits && offers.iter().all(is_clean) {
            OpenOffer::Opened(OfferList {
                tender_id,
                device_id: signer_device_id,
                offered_by: signer.key_id,
                written_at,
                sent_to: None,
                offers,
                held,
            })
        } else {
            OpenOffer::Skip
        }
    }
}

enum OpenOffer {
    Opened(OfferList),
    Retry,
    Skip,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::{offers_file_name, offers_file_of};

    #[test]
    fn fr_110_only_a_name_that_the_app_gives_is_a_file_of_offered_passages() {
        let device = "01a0c450-6c02-7002-8000-000000000002".parse().unwrap();
        let tender = "0a".repeat(32).parse().unwrap();
        let name = offers_file_name(device, tender);
        assert_eq!(offers_file_of(&name), Some((device, tender)));
        for other in
            ["offers-.json", "offers-x-y.json", "alert-address-x.json", &name.to_uppercase(), &format!("{name}~")]
        {
            assert_eq!(offers_file_of(other), None, "{other}");
        }
    }
}
