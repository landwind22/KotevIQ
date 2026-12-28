//! Why the domain refuses something. Variants name the rule, never a file path or document text.

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DomainError {
    #[error("an identifier must be a UUIDv7 (C-20)")]
    NotUuidV7,
    #[error("a timestamp is outside the supported range (C-20)")]
    TimestampOutOfRange,
    #[error("the time zone is not a named IANA zone")]
    UnknownTimeZone,
    #[error("a SHA-256 fingerprint or a name made from one must be 64 lowercase hex characters")]
    MalformedDigest,
    #[error("a salt must be 32 lowercase hex characters")]
    MalformedSalt,
    #[error("a required text field is empty")]
    EmptyText,
    #[error("a name of the organisation is too common, too long or one too many (FR-106)")]
    UnusableName,
    #[error("a component needs words that tell it from others, and the list holds up to 100 (FR-41)")]
    UnusableComponent,
    #[error("a weight must be greater than zero (C-05)")]
    WeightNotPositive,
    #[error("a release needs at least 70% and at most 100% (FR-95)")]
    ReleaseThresholdOutOfRange,
    #[error("a page number starts at 1 and stays within the document (C-03)")]
    PageOutOfRange,

    #[error("this key may not do that (C-10, C-11)")]
    NotAllowed,
    #[error("only the tender's sequencer acts for the Authority, and only on its spine")]
    NotSequencer,
    #[error("this act needs the organisation's recovery key")]
    NotAttested,
    #[error("the tender does not exist yet")]
    NoTender,
    #[error("the tender is in the wrong state for this step")]
    WrongTenderState,
    #[error("the tender was shredded and accepts nothing more")]
    Shredded,
    #[error("the deadline is not confirmed (C-06)")]
    DeadlineNotConfirmed,
    #[error("the deadline is already confirmed; change it through a logged deadline change (C-18)")]
    DeadlineAlreadyConfirmed,
    #[error("the deadline change does not change anything")]
    DeadlineUnchanged,
    #[error("an internal milestone must fall before the submission deadline")]
    MilestoneAfterDeadline,
    #[error("the referenced record does not exist")]
    UnknownReference,
    #[error("a record with this identifier already exists")]
    DuplicateId,
    #[error("the same file is already in the tender pack")]
    DuplicateDocument,
    #[error("each department has exactly one section per tender")]
    DuplicateDepartment,
    #[error("a superseded requirement is read-only (C-16)")]
    Superseded,
    #[error("only an addendum supersedes or withdraws a requirement (C-16)")]
    AddendumRequired,
    #[error("a requirement is met only with unexpired evidence or a logged Authority reason (C-04)")]
    MetWithoutEvidence,
    #[error("a manifest may set only a working status")]
    StatusNotAllowed,
    #[error("section versions are numbered strictly in order (C-08)")]
    VersionOutOfOrder,
    #[error("the requirement already has an open missing item (C-17)")]
    MissingItemAlreadyOpen,
    #[error("the missing item is already closed")]
    MissingItemClosed,
    #[error("the doubt is already settled (FR-107)")]
    DoubtSettled,
    #[error("an open doubt about the AI's work holds the release (FR-107)")]
    OpenDoubt,
    #[error("the round number does not follow the last round")]
    WrongRound,
    #[error("every blocking gap must be acknowledged before Approve (FR-41)")]
    GapsNotAcknowledged,
    #[error("the key epoch must be above the tender's and named by no earlier rotation")]
    WrongKeyEpoch,
    #[error("a tender is shredded only after it is closed and its retention has run (C-15)")]
    RetentionNotReached,

    #[error("the package has no free key (C-01)")]
    KeyLimitReached,
    #[error("this person already holds a key (C-02)")]
    PersonAlreadyHoldsKey,
    #[error("this PC is already bound to a key (C-02)")]
    DeviceAlreadyBound,
    #[error("an organisation has exactly one Authority key")]
    AuthorityKeyRule,
    #[error("the key is in the wrong state for this step")]
    WrongKeyState,

    #[error("a suggestion needs every check passed and at least one source before it is accepted (C-09)")]
    SuggestionNotAcceptable,
    #[error("the suggestion is in the wrong state for this step")]
    WrongSuggestionState,

    #[error("Mode B is locked off for this installation (FR-71)")]
    ModeLocked,
    #[error("an item marked never-send cannot leave the PC (C-13)")]
    NeverSendItem,
    #[error("the excerpt has not passed redaction (C-13)")]
    RedactionNotPassed,
    #[error("the user has not confirmed the preview (C-13)")]
    PreviewNotConfirmed,
    #[error("no Mode B provider with a verified no-retention contract is configured (FR-102)")]
    ProviderNotVerified,

    #[error("the notification is in the wrong state for this step")]
    WrongNotificationState,
}
