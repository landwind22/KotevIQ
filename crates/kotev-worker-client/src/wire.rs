//! The wire format, held to the schema files in `worker/schema/`.
//!
//! The worker is untrusted, so each reply passes three checks before anything else sees it: the
//! shared JSON Schema, a strict typed parse (`deny_unknown_fields`, `PageNo` is non-zero), and
//! the rules a schema cannot state, such as page numbers that rise. Any doubt refuses the reply.

use std::num::NonZeroU32;
use std::sync::LazyLock;

use base64::Engine as _;
use jsonschema::Validator;
use kotev_app::ports::{
    BlockKind, NormalizedBbox, OcrProvenance, PageBlock, PageKind, ParsedDocument, ParsedPage, PortError, PortErrorKind,
};
use kotev_domain::tender::{PageNo, ReadabilityReport, Sha256Hex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::client::{BuiltDocx, DocxParagraph, RedactedExcerpt, RedactionEngine, RenderedCrop};

const REPLY_SCHEMA: &str = include_str!("../../../worker/schema/reply.json");
const PREFLIGHT_SCHEMA: &str = include_str!("../../../worker/schema/preflight.result.json");
const PARSE_SCHEMA: &str = include_str!("../../../worker/schema/parse.result.json");
const BUILD_DOCX_SCHEMA: &str = include_str!("../../../worker/schema/build_docx.result.json");
const REDACT_PII_SCHEMA: &str = include_str!("../../../worker/schema/redact_pii.result.json");
const RENDER_CROP_SCHEMA: &str = include_str!("../../../worker/schema/render_crop.result.json");

/// The longest request line sent to the worker, newline included (`request.json`).
pub(crate) const MAX_REQUEST_BYTES: usize = 4 << 20;
/// The longest reply line read from the worker, newline included (`reply.json`).
pub(crate) const MAX_REPLY_BYTES: usize = 64 << 20;
/// The longest path sent to the worker, in characters (`request.json`).
pub(crate) const MAX_PATH_CHARS: usize = 4096;
/// The longest excerpt sent for PII redaction, in characters (`request.json`).
pub(crate) const MAX_REDACT_CHARS: usize = 512_000;
pub(crate) const MAX_REDACT_UTF8_BYTES: usize = 1 << 20;
/// The largest request id the schema allows: the largest integer a JSON reader keeps exact.
pub(crate) const MAX_ID: u64 = (1 << 53) - 1;
const MAX_PAGES: usize = 20_000;
const MAX_PAGE_CHARS: usize = 2_000_000;
const MAX_HEADING_DEPTH: usize = 32;
const MAX_HEADING_CHARS: usize = 1_000;
const MAX_MARGIN_CHARS: usize = 20_000;
const MAX_PAGE_BLOCKS: usize = 2_000;
const MAX_PROV_ENGINE_CHARS: usize = 64;
const MAX_PROV_LANGUAGES: usize = 16;
const MAX_PROV_LANG_CHARS: usize = 32;
const MIN_CROP_WIDTH: u32 = 64;
const MAX_CROP_WIDTH: u32 = 1_600;
const MAX_CROP_HEIGHT: u32 = 2_400;
const MAX_CROP_PNG_BYTES: usize = 2 << 20;
const MAX_CROP_BASE64_CHARS: usize = 2_800_000;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The most paragraphs that the worker puts in one document.
pub const MAX_DOCX_PARAGRAPHS: usize = 5_000;

static REPLY: LazyLock<Option<Validator>> = LazyLock::new(|| compile(REPLY_SCHEMA));
static PREFLIGHT: LazyLock<Option<Validator>> = LazyLock::new(|| compile(PREFLIGHT_SCHEMA));
static PARSE: LazyLock<Option<Validator>> = LazyLock::new(|| compile(PARSE_SCHEMA));
static BUILD_DOCX: LazyLock<Option<Validator>> = LazyLock::new(|| compile(BUILD_DOCX_SCHEMA));
static REDACT_PII: LazyLock<Option<Validator>> = LazyLock::new(|| compile(REDACT_PII_SCHEMA));
static RENDER_CROP: LazyLock<Option<Validator>> = LazyLock::new(|| compile(RENDER_CROP_SCHEMA));

fn compile(schema: &str) -> Option<Validator> {
    serde_json::from_str(schema).ok().and_then(|schema: Value| jsonschema::validator_for(&schema).ok())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Preflight,
    Parse,
    BuildDocx,
    RedactPii,
    RenderCrop,
}

impl Method {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Preflight => "preflight",
            Self::Parse => "parse",
            Self::BuildDocx => "build_docx",
            Self::RedactPii => "redact_pii",
            Self::RenderCrop => "render_crop",
        }
    }

    fn result_schema(self) -> &'static LazyLock<Option<Validator>> {
        match self {
            Self::Preflight => &PREFLIGHT,
            Self::Parse => &PARSE,
            Self::BuildDocx => &BUILD_DOCX,
            Self::RedactPii => &REDACT_PII,
            Self::RenderCrop => &RENDER_CROP,
        }
    }
}

#[cfg(test)]
pub(crate) fn request_line(id: u64, method: Method, path: &str) -> Vec<u8> {
    params_request_line(id, method, &serde_json::json!({ "path": path })).unwrap_or_default()
}

pub(crate) fn params_request_line(id: u64, method: Method, params: &Value) -> Result<Vec<u8>, PortError> {
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method.name(),
        "params": params,
    });
    let mut line = request.to_string().into_bytes();
    line.push(b'\n');
    if line.len() > MAX_REQUEST_BYTES {
        return Err(PortError::new(PortErrorKind::Invalid, "request exceeds worker line size limit"));
    }
    Ok(line)
}

pub(crate) fn build_docx_params(paragraphs: &[DocxParagraph]) -> Result<Value, PortError> {
    if paragraphs.len() > MAX_DOCX_PARAGRAPHS {
        return Err(PortError::new(PortErrorKind::Invalid, "too many paragraphs for docx export"));
    }
    serde_json::to_value(WireDocxParams { paragraphs })
        .map_err(|_| PortError::new(PortErrorKind::Invalid, "docx paragraphs could not be encoded"))
}

pub(crate) fn redact_pii_params(text: &str) -> Result<Value, PortError> {
    if text.len() > MAX_REDACT_UTF8_BYTES || text.chars().count() > MAX_REDACT_CHARS {
        return Err(PortError::new(PortErrorKind::Invalid, "excerpt is too long to redact"));
    }
    Ok(serde_json::json!({ "text": text }))
}

pub(crate) fn render_crop_params(
    path: &str,
    page: PageNo,
    bbox: NormalizedBbox,
    max_width: Option<u32>,
) -> Result<Value, PortError> {
    if !usize::try_from(page.get()).is_ok_and(|n| n <= MAX_PAGES) {
        return Err(PortError::new(PortErrorKind::Invalid, "crop parameters are invalid"));
    }
    let mut params = serde_json::json!({
        "path": path,
        "page": page.get(),
        "bbox": bbox.to_unit_f64(),
    });
    if let Some(width) = max_width {
        if !(MIN_CROP_WIDTH..=MAX_CROP_WIDTH).contains(&width) {
            return Err(PortError::new(PortErrorKind::Invalid, "crop width is out of bounds"));
        }
        params["max_width"] = width.into();
    }
    Ok(params)
}

#[derive(Serialize)]
struct WireDocxParams<'a> {
    paragraphs: &'a [DocxParagraph],
}

/// Why a reply was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplyError {
    /// A well-formed error reply: the worker is sound and declined this file.
    Declined(PortError),
    /// The reply broke the contract. The worker cannot be trusted with another request.
    Broken(PortError),
}

const fn broken(context: &'static str) -> ReplyError {
    ReplyError::Broken(PortError::new(PortErrorKind::Corrupt, context))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    #[serde(rename = "jsonrpc")]
    _version: String,
    id: Option<u64>,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<WireError>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireError {
    code: i64,
    #[serde(rename = "message")]
    _message: String,
}

pub const PASSWORD_PROTECTED: PortError = PortError::new(PortErrorKind::Denied, "the file is password-protected");
pub const UNSUPPORTED_FORMAT: PortError = PortError::new(PortErrorKind::Invalid, "no parser reads this file type");

/// Each error code in `reply.json`, its title there, and what the client reports for it.
/// The worker's message is never passed on: a fixed context is.
pub(crate) const ERROR_CODES: [(i64, &str, PortErrorKind, &str); 10] = [
    (-32700, "parse_error", PortErrorKind::Corrupt, "the worker could not read the request"),
    (-32600, "invalid_request", PortErrorKind::Corrupt, "the worker could not read the request"),
    (-32601, "method_not_found", PortErrorKind::Corrupt, "the worker does not know the method"),
    (-32602, "invalid_params", PortErrorKind::Invalid, "the worker refused the path"),
    (-32603, "internal_error", PortErrorKind::Unavailable, "the worker failed on this file"),
    (-32001, "unsupported_format", UNSUPPORTED_FORMAT.kind, UNSUPPORTED_FORMAT.context),
    (-32002, "unreadable", PortErrorKind::Invalid, "the file is unreadable"),
    (-32003, "password_protected", PASSWORD_PROTECTED.kind, PASSWORD_PROTECTED.context),
    (-32004, "too_large", PortErrorKind::Invalid, "the file is too large to parse"),
    (-32005, "file_not_found", PortErrorKind::NotFound, "the file was not found"),
];

/// Checks one reply line and returns the method's result, itself checked against its schema.
pub(crate) fn read_reply(line: &[u8], expected_id: u64, method: Method) -> Result<Value, ReplyError> {
    let value: Value = serde_json::from_slice(line).map_err(|_| broken("worker reply is not JSON"))?;
    if !REPLY.as_ref().is_some_and(|schema| schema.is_valid(&value)) {
        return Err(broken("worker reply breaks reply.json"));
    }
    let envelope: Envelope = serde_json::from_value(value).map_err(|_| broken("worker reply breaks reply.json"))?;
    if envelope.id != Some(expected_id) {
        return Err(broken("worker reply answers another request"));
    }
    match (envelope.result, envelope.error) {
        (Some(result), None) if method.result_schema().as_ref().is_some_and(|schema| schema.is_valid(&result)) => {
            Ok(result)
        }
        (Some(_), None) => Err(broken("worker result breaks its schema")),
        (None, Some(error)) => ERROR_CODES
            .iter()
            .find(|(code, ..)| *code == error.code)
            .map_or(Err(broken("worker error code is unknown")), |&(_, _, kind, context)| {
                Err(ReplyError::Declined(PortError::new(kind, context)))
            }),
        _ => Err(broken("worker reply needs exactly one of result and error")),
    }
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
pub(crate) struct WirePreflight {
    pages_scanned: u32,
    pages_unreadable: u32,
    password_protected: bool,
    ocr_confidence: Option<u8>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
pub(crate) struct WireParse {
    sha256: String,
    pages: Vec<WirePage>,
    margins: String,
    #[serde(default)]
    ocr_provenance: Option<WireOcrProvenance>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
struct WireOcrProvenance {
    engine: String,
    model_manifest_sha256: Option<String>,
    languages: Vec<String>,
    pages_ocr: u32,
    mean_confidence: Option<u8>,
    min_confidence: Option<u8>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
struct WireBlock {
    kind: String,
    char_start: u32,
    char_end: u32,
    bbox: Option<[f64; 4]>,
    confidence: Option<u8>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
struct WirePage {
    number: NonZeroU32,
    text: String,
    heading_path: Vec<String>,
    ocr_used: bool,
    #[serde(default)]
    ocr_confidence: Option<u8>,
    #[serde(default)]
    #[cfg_attr(test, serde(skip_serializing_if = "Option::is_none"))]
    page_kind: Option<String>,
    #[serde(default)]
    blocks: Vec<WireBlock>,
}

pub(crate) fn readability(result: Value) -> Result<ReadabilityReport, PortError> {
    let wire: WirePreflight = typed(result)?;
    let pages_fit = |n: u32| usize::try_from(n).is_ok_and(|n| n <= MAX_PAGES);
    let fits = pages_fit(wire.pages_scanned)
        && pages_fit(wire.pages_unreadable)
        && wire.ocr_confidence.is_none_or(|percent| percent <= 100);
    if !fits {
        return Err(corrupt("worker preflight is out of bounds"));
    }
    Ok(ReadabilityReport {
        pages_scanned: wire.pages_scanned,
        pages_unreadable: wire.pages_unreadable,
        password_protected: wire.password_protected,
        ocr_confidence: wire.ocr_confidence,
    })
}

fn parse_provenance(raw: Option<WireOcrProvenance>) -> Result<Option<OcrProvenance>, PortError> {
    let Some(prov) = raw else { return Ok(None) };
    let engine_len = prov.engine.chars().count();
    let valid = (1..=MAX_PROV_ENGINE_CHARS).contains(&engine_len)
        && prov.languages.len() <= MAX_PROV_LANGUAGES
        && prov.languages.iter().all(|lang| (1..=MAX_PROV_LANG_CHARS).contains(&lang.chars().count()))
        && usize::try_from(prov.pages_ocr).is_ok_and(|n| n <= MAX_PAGES)
        && prov.mean_confidence.is_none_or(|c| c <= 100)
        && prov.min_confidence.is_none_or(|c| c <= 100);
    if !valid {
        return Err(corrupt("worker OCR provenance is out of bounds"));
    }
    let model_manifest_sha256 = prov
        .model_manifest_sha256
        .map(|raw_hash| Sha256Hex::parse(&raw_hash).map_err(|_| corrupt("worker manifest hash is malformed")))
        .transpose()?;
    Ok(Some(OcrProvenance {
        engine: prov.engine,
        model_manifest_sha256,
        languages: prov.languages,
        pages_ocr: prov.pages_ocr,
        mean_confidence: prov.mean_confidence,
        min_confidence: prov.min_confidence,
    }))
}

fn unit_to_bp(value: f64) -> Option<u16> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return None;
    }
    let scaled = (value * f64::from(NormalizedBbox::MAX)).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "range-checked finite value in 0..=10_000"
    )]
    Some(scaled as u16)
}

fn parse_blocks(raw_blocks: Vec<WireBlock>, page_chars: usize) -> Result<Vec<PageBlock>, PortError> {
    if raw_blocks.len() > MAX_PAGE_BLOCKS {
        return Err(corrupt("worker page blocks are out of bounds"));
    }
    let mut blocks = Vec::with_capacity(raw_blocks.len());
    for block in raw_blocks {
        let kind = BlockKind::parse(&block.kind).ok_or_else(|| corrupt("worker block kind is unknown"))?;
        let end = usize::try_from(block.char_end).map_err(|_| corrupt("worker block span is out of bounds"))?;
        if block.char_start > block.char_end || end > page_chars || block.confidence.is_some_and(|c| c > 100) {
            return Err(corrupt("worker block span is out of bounds"));
        }
        let bbox = block
            .bbox
            .map(|[x0, y0, x1, y1]| {
                let (Some(x0), Some(y0), Some(x1), Some(y1)) =
                    (unit_to_bp(x0), unit_to_bp(y0), unit_to_bp(x1), unit_to_bp(y1))
                else {
                    return Err(corrupt("worker block bbox is out of bounds"));
                };
                NormalizedBbox::new(x0, y0, x1, y1).ok_or_else(|| corrupt("worker block bbox is out of bounds"))
            })
            .transpose()?;
        blocks.push(PageBlock {
            kind,
            char_start: block.char_start,
            char_end: block.char_end,
            bbox,
            confidence: block.confidence,
        });
    }
    Ok(blocks)
}

pub(crate) fn document(result: Value) -> Result<ParsedDocument, PortError> {
    let wire: WireParse = typed(result)?;
    let sha256 = Sha256Hex::parse(&wire.sha256).map_err(|_| corrupt("worker hash is malformed"))?;
    let ocr_provenance = parse_provenance(wire.ocr_provenance)?;
    if wire.pages.len() > MAX_PAGES {
        return Err(corrupt("worker returned too many pages"));
    }
    if wire.margins.chars().count() > MAX_MARGIN_CHARS {
        return Err(corrupt("worker page headers are out of bounds"));
    }
    let mut previous = 0;
    let mut pages = Vec::with_capacity(wire.pages.len());
    for page in wire.pages {
        let number = page.number.get();
        let page_chars = page.text.chars().count();
        let bounded = usize::try_from(number).is_ok_and(|n| n <= MAX_PAGES)
            && page_chars <= MAX_PAGE_CHARS
            && page.heading_path.len() <= MAX_HEADING_DEPTH
            && page.heading_path.iter().all(|heading| heading.chars().count() <= MAX_HEADING_CHARS)
            && page.ocr_confidence.is_none_or(|percent| percent <= 100);
        if !bounded {
            return Err(corrupt("worker page is out of bounds"));
        }
        if number <= previous {
            return Err(corrupt("worker page numbers do not rise"));
        }
        previous = number;
        let page_kind = match page.page_kind.as_deref() {
            None => PageKind::Native,
            Some(raw) => PageKind::parse(raw).ok_or_else(|| corrupt("worker page kind is unknown"))?,
        };
        let blocks = parse_blocks(page.blocks, page_chars)?;
        pages.push(ParsedPage {
            number: page.number,
            text: page.text,
            heading_path: page.heading_path,
            ocr_used: page.ocr_used,
            ocr_confidence: page.ocr_confidence,
            page_kind,
            blocks,
        });
    }
    Ok(ParsedDocument { sha256, pages, margins: wire.margins, ocr_provenance })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireBuildDocx {
    docx_base64: String,
    sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRedactPii {
    text: String,
    redactions: u32,
    engine: String,
}

pub(crate) fn built_docx(result: Value) -> Result<BuiltDocx, PortError> {
    let wire: WireBuildDocx = typed(result)?;
    let expected = Sha256Hex::parse(&wire.sha256).map_err(|_| corrupt("worker docx hash is malformed"))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&wire.docx_base64)
        .map_err(|_| corrupt("worker docx base64 is malformed"))?;
    let actual = hex::encode(Sha256::digest(&bytes));
    if actual != expected.as_str() {
        return Err(corrupt("worker docx sha256 mismatch"));
    }
    Ok(BuiltDocx { bytes, sha256: expected })
}

pub(crate) fn redacted_excerpt(result: Value) -> Result<RedactedExcerpt, PortError> {
    let wire: WireRedactPii = typed(result)?;
    let engine = match wire.engine.as_str() {
        "presidio" => RedactionEngine::Presidio,
        "rule_based" => RedactionEngine::RuleBased,
        _ => return Err(corrupt("worker redaction engine is unknown")),
    };
    Ok(RedactedExcerpt { text: wire.text, redactions: wire.redactions, engine })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRenderCrop {
    png_base64: String,
    width: u32,
    height: u32,
    sha256: String,
}

pub(crate) fn rendered_crop(result: Value) -> Result<RenderedCrop, PortError> {
    let wire: WireRenderCrop = typed(result)?;
    if wire.png_base64.is_empty()
        || wire.png_base64.len() > MAX_CROP_BASE64_CHARS
        || !(1..=MAX_CROP_WIDTH).contains(&wire.width)
        || !(1..=MAX_CROP_HEIGHT).contains(&wire.height)
    {
        return Err(corrupt("worker crop is out of bounds"));
    }
    let expected = Sha256Hex::parse(&wire.sha256).map_err(|_| corrupt("worker crop hash is malformed"))?;
    let png_bytes = base64::engine::general_purpose::STANDARD
        .decode(&wire.png_base64)
        .map_err(|_| corrupt("worker crop base64 is malformed"))?;
    if png_bytes.len() > MAX_CROP_PNG_BYTES || !png_bytes.starts_with(PNG_MAGIC) {
        return Err(corrupt("worker crop is not a valid bounded PNG"));
    }
    if png_bytes.len() < 24 || &png_bytes[12..16] != b"IHDR" {
        return Err(corrupt("worker crop PNG header is missing"));
    }
    let ihdr_w = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
    let ihdr_h = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
    if ihdr_w != wire.width || ihdr_h != wire.height {
        return Err(corrupt("worker crop PNG dimensions mismatch"));
    }
    let actual = hex::encode(Sha256::digest(&png_bytes));
    if actual != expected.as_str() {
        return Err(corrupt("worker crop sha256 mismatch"));
    }
    Ok(RenderedCrop { png_bytes, width: wire.width, height: wire.height, sha256: expected })
}

fn typed<T: serde::de::DeserializeOwned>(result: Value) -> Result<T, PortError> {
    serde_json::from_value(result).map_err(|_| corrupt("worker result has the wrong shape"))
}

const fn corrupt(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Corrupt, context)
}

#[cfg(test)]
mod tests {
    //! Contract: the Rust side of the wire agrees with `worker/schema/*.json`.
    //! The worker's own tests (`worker/tests/test_schema.py`) run the mirror of these checks.

    use std::collections::BTreeSet;

    use serde_json::json;

    use super::*;

    const REQUEST_SCHEMA: &str = include_str!("../../../worker/schema/request.json");

    fn schema(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    fn conforms(schema_text: &str, instance: &Value) -> bool {
        jsonschema::validator_for(&schema(schema_text)).unwrap().is_valid(instance)
    }

    fn page(number: u32, text: &str, heading_path: Vec<String>) -> WirePage {
        WirePage {
            number: NonZeroU32::new(number).unwrap(),
            text: text.into(),
            heading_path,
            ocr_used: false,
            ocr_confidence: None,
            page_kind: None,
            blocks: Vec::new(),
        }
    }

    #[test]
    fn contract_every_schema_compiles() {
        for text in [
            REQUEST_SCHEMA,
            REPLY_SCHEMA,
            PREFLIGHT_SCHEMA,
            PARSE_SCHEMA,
            BUILD_DOCX_SCHEMA,
            REDACT_PII_SCHEMA,
            RENDER_CROP_SCHEMA,
        ] {
            assert!(compile(text).is_some());
        }
    }

    #[test]
    fn contract_error_codes_match_reply_json() {
        let codes = &schema(REPLY_SCHEMA)["$defs"]["error"]["properties"]["code"]["oneOf"];
        let in_schema: BTreeSet<(i64, String)> = codes
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| (entry["const"].as_i64().unwrap(), entry["title"].as_str().unwrap().to_owned()))
            .collect();
        let in_rust: BTreeSet<(i64, String)> =
            ERROR_CODES.iter().map(|(code, title, ..)| (*code, (*title).to_owned())).collect();
        assert_eq!(in_schema, in_rust);
    }

    #[test]
    fn contract_limits_match_the_schemas() {
        let request = schema(REQUEST_SCHEMA);
        let reply = schema(REPLY_SCHEMA);
        let parse = schema(PARSE_SCHEMA);
        let preflight = schema(PREFLIGHT_SCHEMA);
        let page = &parse["$defs"]["page"]["properties"];
        let as_usize = |value: &Value| usize::try_from(value.as_u64().unwrap()).unwrap();
        assert_eq!(as_usize(&request["x-kotev-max-line-bytes"]), MAX_REQUEST_BYTES);
        assert_eq!(as_usize(&reply["x-kotev-max-line-bytes"]), MAX_REPLY_BYTES);
        assert_eq!(as_usize(&request["properties"]["params"]["properties"]["path"]["maxLength"]), MAX_PATH_CHARS);
        assert_eq!(request["properties"]["id"]["maximum"].as_u64(), Some(MAX_ID));
        assert_eq!(reply["properties"]["id"]["maximum"].as_u64(), Some(MAX_ID));
        assert_eq!(as_usize(&parse["properties"]["pages"]["maxItems"]), MAX_PAGES);
        assert_eq!(as_usize(&parse["properties"]["margins"]["maxLength"]), MAX_MARGIN_CHARS);
        assert_eq!(as_usize(&page["number"]["maximum"]), MAX_PAGES);
        assert_eq!(as_usize(&page["text"]["maxLength"]), MAX_PAGE_CHARS);
        assert_eq!(as_usize(&page["heading_path"]["maxItems"]), MAX_HEADING_DEPTH);
        assert_eq!(as_usize(&page["heading_path"]["items"]["maxLength"]), MAX_HEADING_CHARS);
        assert_eq!(as_usize(&page["blocks"]["maxItems"]), MAX_PAGE_BLOCKS);
        assert_eq!(as_usize(&preflight["properties"]["pages_scanned"]["maximum"]), MAX_PAGES);
        assert_eq!(as_usize(&preflight["properties"]["pages_unreadable"]["maximum"]), MAX_PAGES);
        let crop = schema(RENDER_CROP_SCHEMA);
        assert_eq!(as_usize(&crop["properties"]["png_base64"]["maxLength"]), MAX_CROP_BASE64_CHARS);
        assert_eq!(u32::try_from(crop["properties"]["width"]["maximum"].as_u64().unwrap()).unwrap(), MAX_CROP_WIDTH);
        assert_eq!(u32::try_from(crop["properties"]["height"]["maximum"].as_u64().unwrap()).unwrap(), MAX_CROP_HEIGHT);
    }

    #[test]
    fn contract_requests_conform_to_request_json() {
        let request = schema(REQUEST_SCHEMA);
        let methods: BTreeSet<&str> =
            request["properties"]["method"]["enum"].as_array().unwrap().iter().map(|m| m.as_str().unwrap()).collect();
        assert_eq!(
            methods,
            BTreeSet::from([
                Method::Preflight.name(),
                Method::Parse.name(),
                Method::BuildDocx.name(),
                Method::RedactPii.name(),
                Method::RenderCrop.name(),
            ])
        );
        for method in [Method::Preflight, Method::Parse] {
            let line = request_line(MAX_ID, method, "/tmp/pack/itt.pdf");
            assert_eq!(line.last(), Some(&b'\n'));
            assert!(conforms(REQUEST_SCHEMA, &serde_json::from_slice(&line).unwrap()));
        }
        let docx_req = params_request_line(1, Method::BuildDocx, &build_docx_params(&[]).unwrap()).unwrap();
        assert!(conforms(REQUEST_SCHEMA, &serde_json::from_slice(&docx_req).unwrap()));
        let pii_req = params_request_line(2, Method::RedactPii, &redact_pii_params("hello").unwrap()).unwrap();
        assert!(conforms(REQUEST_SCHEMA, &serde_json::from_slice(&pii_req).unwrap()));

        let oversized_text = "€".repeat(MAX_REDACT_CHARS);
        assert_eq!(redact_pii_params(&oversized_text).unwrap_err().kind, PortErrorKind::Invalid);
        let huge_params = serde_json::json!({ "text": "a".repeat(MAX_REQUEST_BYTES) });
        assert_eq!(params_request_line(3, Method::RedactPii, &huge_params).unwrap_err().kind, PortErrorKind::Invalid);
    }

    #[test]
    fn contract_rust_wire_types_and_result_schemas_accept_the_same_shapes() {
        let full = WireParse {
            sha256: "a".repeat(64),
            pages: vec![page(1, "x", vec!["4 Scope".into()]), page(2, "", vec![])],
            margins: "Kestrel Marine Ltd\nPage 1".into(),
            ocr_provenance: Some(WireOcrProvenance {
                engine: "rapidocr-onnxruntime".into(),
                model_manifest_sha256: Some("b".repeat(64)),
                languages: vec!["iso:fr".into()],
                pages_ocr: 1,
                mean_confidence: Some(91),
                min_confidence: Some(88),
            }),
        };
        let full = serde_json::to_value(full).unwrap();
        assert!(conforms(PARSE_SCHEMA, &full));
        let parsed = document(full).unwrap();
        assert_eq!(parsed.ocr_provenance.unwrap().min_confidence, Some(88));
        let crop_req = params_request_line(
            4,
            Method::RenderCrop,
            &render_crop_params(
                "/tmp/a.pdf",
                PageNo::new(1).unwrap(),
                NormalizedBbox::new(0, 0, 5_000, 5_000).unwrap(),
                Some(480),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(conforms(REQUEST_SCHEMA, &serde_json::from_slice(&crop_req).unwrap()));
        let mut png = [PNG_MAGIC, &[0, 0, 0, 13], b"IHDR", &100_u32.to_be_bytes(), &50_u32.to_be_bytes()].concat();
        png.extend_from_slice(b"crop");
        let crop_val = json!({
            "png_base64": base64::engine::general_purpose::STANDARD.encode(&png),
            "width": 100,
            "height": 50,
            "sha256": hex::encode(Sha256::digest(&png)),
        });
        assert!(conforms(RENDER_CROP_SCHEMA, &crop_val));
        assert_eq!(rendered_crop(crop_val).unwrap().png_bytes, png);
        for ocr_confidence in [Some(100), None] {
            let wire =
                WirePreflight { pages_scanned: 20_000, pages_unreadable: 0, password_protected: true, ocr_confidence };
            let value = serde_json::to_value(wire).unwrap();
            assert!(conforms(PREFLIGHT_SCHEMA, &value));
            assert!(readability(value).is_ok());
        }
    }

    #[test]
    fn contract_one_past_each_bound_is_refused_by_both_the_schema_and_the_rust_parse() {
        let at_bound = |text_chars: usize, headings: usize, heading_chars: usize, number: u32| {
            serde_json::to_value(WireParse {
                sha256: "0".repeat(64),
                pages: vec![page(number, &"t".repeat(text_chars), vec!["h".repeat(heading_chars); headings])],
                margins: "m".repeat(MAX_MARGIN_CHARS),
                ocr_provenance: None,
            })
            .unwrap()
        };
        let fitting = at_bound(MAX_PAGE_CHARS, MAX_HEADING_DEPTH, MAX_HEADING_CHARS, 20_000);
        assert!(conforms(PARSE_SCHEMA, &fitting));
        assert!(document(fitting).is_ok());
        for over in [
            at_bound(MAX_PAGE_CHARS + 1, 1, 1, 1),
            at_bound(1, MAX_HEADING_DEPTH + 1, 1, 1),
            at_bound(1, 1, MAX_HEADING_CHARS + 1, 1),
            at_bound(1, 1, 1, 20_001),
        ] {
            assert!(!conforms(PARSE_SCHEMA, &over));
            assert_eq!(document(over), Err(corrupt("worker page is out of bounds")));
        }
        let mut long_margins = at_bound(1, 1, 1, 1);
        long_margins["margins"] = "m".repeat(MAX_MARGIN_CHARS + 1).into();
        assert!(!conforms(PARSE_SCHEMA, &long_margins));
        assert_eq!(document(long_margins), Err(corrupt("worker page headers are out of bounds")));
        let over_confidence =
            json!({"pages_scanned": 0, "pages_unreadable": 0, "password_protected": false, "ocr_confidence": 101});
        assert!(!conforms(PREFLIGHT_SCHEMA, &over_confidence));
        assert_eq!(readability(over_confidence), Err(corrupt("worker preflight is out of bounds")));
    }

    #[test]
    fn c_03_a_page_numbered_zero_is_refused() {
        let zero = json!({"sha256": "0".repeat(64), "pages": [{"number": 0, "text": "", "heading_path": [], "ocr_used": false}], "margins": ""});
        assert!(document(zero).is_err());
    }

    #[test]
    fn page_numbers_that_repeat_or_fall_are_refused() {
        for numbers in [[2, 1], [1, 1]] {
            let wire = WireParse {
                sha256: "0".repeat(64),
                pages: numbers.map(|n| page(n, "", vec![])).into(),
                margins: String::new(),
                ocr_provenance: None,
            };
            assert_eq!(document(serde_json::to_value(wire).unwrap()), Err(corrupt("worker page numbers do not rise")));
        }
    }

    #[test]
    fn a_field_the_contract_does_not_name_is_refused() {
        let extra = json!({"pages_scanned": 0, "pages_unreadable": 0, "password_protected": false,
                           "ocr_confidence": null, "status": "met"});
        assert!(!conforms(PREFLIGHT_SCHEMA, &extra));
        assert_eq!(readability(extra), Err(corrupt("worker result has the wrong shape")));
    }

    #[test]
    fn a_reply_needs_the_expected_id_and_exactly_one_of_result_and_error() {
        let ok = |id: Value| json!({"jsonrpc": "2.0", "id": id, "result": {}}).to_string();
        assert_eq!(
            read_reply(ok(json!(8)).as_bytes(), 7, Method::Preflight),
            Err(broken("worker reply answers another request"))
        );
        assert_eq!(
            read_reply(ok(Value::Null).as_bytes(), 7, Method::Preflight),
            Err(broken("worker reply answers another request"))
        );
        let both = json!({"jsonrpc": "2.0", "id": 7, "result": {}, "error": {"code": -32002, "message": "x"}});
        assert_eq!(
            read_reply(both.to_string().as_bytes(), 7, Method::Preflight),
            Err(broken("worker reply breaks reply.json"))
        );
    }

    #[test]
    fn an_error_reply_maps_to_a_fixed_port_error_and_drops_the_worker_message() {
        let reply = json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32003, "message": "/secret/path.docx"}});
        assert_eq!(
            read_reply(reply.to_string().as_bytes(), 1, Method::Parse),
            Err(ReplyError::Declined(PASSWORD_PROTECTED))
        );
    }

    #[test]
    fn crop_and_block_boundaries_reject_malformed_inputs() {
        assert!(NormalizedBbox::new(100, 100, 100, 200).is_none());
        assert!(NormalizedBbox::new(100, 200, 300, 200).is_none());
        assert!(NormalizedBbox::new(300, 100, 100, 200).is_none());
        assert!(NormalizedBbox::new(0, 0, 10_001, 500).is_none());

        let valid_bbox = NormalizedBbox::new(0, 0, 5_000, 5_000).unwrap();
        assert!(render_crop_params("/tmp/a.pdf", PageNo::new(1).unwrap(), valid_bbox, Some(63)).is_err());
        assert!(render_crop_params("/tmp/a.pdf", PageNo::new(1).unwrap(), valid_bbox, Some(1_601)).is_err());
        assert!(render_crop_params("/tmp/a.pdf", PageNo::new(20_001).unwrap(), valid_bbox, None).is_err());

        let make_png = |w: u32, h: u32| {
            let mut png = [PNG_MAGIC, &[0, 0, 0, 13], b"IHDR", &w.to_be_bytes(), &h.to_be_bytes()].concat();
            png.extend_from_slice(b"crop");
            png
        };
        let encode_crop = |bytes: &[u8], w: u32, h: u32, sha: String| {
            json!({
                "png_base64": base64::engine::general_purpose::STANDARD.encode(bytes),
                "width": w,
                "height": h,
                "sha256": sha,
            })
        };
        let ok_png = make_png(100, 50);
        let ok_sha = hex::encode(Sha256::digest(&ok_png));
        assert_eq!(
            rendered_crop(encode_crop(&ok_png, 101, 50, ok_sha.clone())),
            Err(corrupt("worker crop PNG dimensions mismatch"))
        );
        assert_eq!(
            rendered_crop(encode_crop(&ok_png, 100, 50, "0".repeat(64))),
            Err(corrupt("worker crop sha256 mismatch"))
        );
        let bad_magic = vec![0_u8; 32];
        assert_eq!(
            rendered_crop(encode_crop(&bad_magic, 100, 50, hex::encode(Sha256::digest(&bad_magic)))),
            Err(corrupt("worker crop is not a valid bounded PNG"))
        );
        let no_ihdr = [PNG_MAGIC, &[0, 0, 0, 13], b"IDAT", &[0; 12]].concat();
        assert_eq!(
            rendered_crop(encode_crop(&no_ihdr, 100, 50, hex::encode(Sha256::digest(&no_ihdr)))),
            Err(corrupt("worker crop PNG header is missing"))
        );
        let mut oversized = make_png(100, 50);
        oversized.resize(MAX_CROP_PNG_BYTES + 1, 0);
        assert_eq!(
            rendered_crop(encode_crop(&oversized, 100, 50, hex::encode(Sha256::digest(&oversized)))),
            Err(corrupt("worker crop is not a valid bounded PNG"))
        );

        let block_doc = |blocks: Value| {
            json!({
                "sha256": "0".repeat(64),
                "margins": "",
                "pages": [{
                    "number": 1,
                    "text": "abc",
                    "heading_path": [],
                    "ocr_used": false,
                    "blocks": blocks,
                }],
            })
        };
        assert_eq!(
            document(block_doc(json!([{"kind": "paragraph", "char_start": 0, "char_end": 4}]))),
            Err(corrupt("worker block span is out of bounds"))
        );
        assert_eq!(
            document(block_doc(json!([{"kind": "paragraph", "char_start": 2, "char_end": 1}]))),
            Err(corrupt("worker block span is out of bounds"))
        );
        assert_eq!(
            document(block_doc(json!([{"kind": "paragraph", "char_start": 0, "char_end": 3, "confidence": 101}]))),
            Err(corrupt("worker block span is out of bounds"))
        );
        assert_eq!(
            document(block_doc(
                json!([{"kind": "paragraph", "char_start": 0, "char_end": 3, "bbox": [0.5, 0.1, 0.5, 0.4]}])
            )),
            Err(corrupt("worker block bbox is out of bounds"))
        );
        assert_eq!(
            document(block_doc(
                json!([{"kind": "paragraph", "char_start": 0, "char_end": 3, "bbox": [0.7, 0.1, 0.2, 0.4]}])
            )),
            Err(corrupt("worker block bbox is out of bounds"))
        );
        let too_many =
            Value::Array(vec![json!({"kind": "paragraph", "char_start": 0, "char_end": 1}); MAX_PAGE_BLOCKS + 1]);
        assert_eq!(document(block_doc(too_many)), Err(corrupt("worker page blocks are out of bounds")));
    }
}
