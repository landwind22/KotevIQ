//! Read a local Outlook PST and return the messages that match a query.
//!
//! The file is untrusted input. A damaged store is an error. One bad message is skipped.
//! Folder cycles stop at a visited set and a depth cap.

use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use outlook_pst::ltp::prop_context::PropertyValue;
use outlook_pst::messaging::folder::Folder;
use outlook_pst::messaging::message::MessageProperties;
use outlook_pst::messaging::store::Store;
use outlook_pst::ndb::node_id::{NID_ROOT_FOLDER, NodeId};

const MAX_DEPTH: usize = 32;
const MAX_FOLDERS: usize = 4_096;
const MAX_MESSAGES: usize = 50_000;

const SUBJECT: u16 = 0x0037;
const NORMALIZED_SUBJECT: u16 = 0x0E1D;
const SENDER_NAME: u16 = 0x0C1A;
const SENDER_EMAIL: u16 = 0x0C1F;
const SENDER_SMTP: u16 = 0x5D01;
const BODY: u16 = 0x1000;
const RTF_BODY: u16 = 0x1009;
const HTML_BODY: u16 = 0x1013;
const MAX_RTF_BYTES: u32 = 16 * 1024 * 1024;
const RTF_COMPRESSED: u32 = 0x7546_5A4C;
const RTF_UNCOMPRESSED: u32 = 0x414C_454D;

/// One matching message. `text` is the field excerpting reads.
pub(crate) struct PstHit {
    pub subject: Option<String>,
    pub text: String,
}

struct Scan {
    query: String,
    hits: Vec<PstHit>,
    seen: HashSet<u32>,
    folders: usize,
    messages: usize,
}

/// Search subject, sender, and body. The path stays in Rust.
pub(crate) fn search(path: &Path, query: &str) -> Result<Vec<PstHit>, ()> {
    let store = outlook_pst::open_store(path).map_err(|_| ())?;
    let root = mail_root(&store)?;
    store.open_folder(&root).map_err(|_| ())?;
    let mut scan =
        Scan { query: query.to_lowercase(), hits: Vec::new(), seen: HashSet::new(), folders: 0, messages: 0 };
    walk(&store, u32::from(root.node_id()), 0, &mut scan);
    Ok(scan.hits)
}

fn mail_root(store: &Rc<dyn Store>) -> Result<outlook_pst::messaging::store::EntryId, ()> {
    store
        .properties()
        .ipm_sub_tree_entry_id()
        .or_else(|_| store.properties().make_entry_id(NID_ROOT_FOLDER))
        .map_err(|_| ())
}

fn walk(store: &Rc<dyn Store>, node: u32, depth: usize, scan: &mut Scan) {
    if depth > MAX_DEPTH || scan.folders >= MAX_FOLDERS || !scan.seen.insert(node) {
        return;
    }
    scan.folders += 1;
    let Ok(entry) = store.properties().make_entry_id(NodeId::from(node)) else {
        return;
    };
    let Ok(folder) = store.open_folder(&entry) else {
        return;
    };
    collect_messages(&folder, scan);
    if depth == MAX_DEPTH {
        return;
    }
    let Some(hierarchy) = folder.hierarchy_table() else {
        return;
    };
    for row in hierarchy.rows_matrix() {
        walk(store, u32::from(row.id()), depth + 1, scan);
    }
}

fn collect_messages(folder: &Rc<dyn Folder>, scan: &mut Scan) {
    let Some(contents) = folder.contents_table() else {
        return;
    };
    let store = folder.store();
    for row in contents.rows_matrix() {
        if scan.messages >= MAX_MESSAGES {
            return;
        }
        scan.messages += 1;
        let Ok(entry) = store.properties().make_entry_id(NodeId::from(u32::from(row.id()))) else {
            continue;
        };
        let Ok(message) = store.open_message(&entry, None) else {
            continue;
        };
        if let Some(hit) = hit_from(message.properties(), &scan.query) {
            scan.hits.push(hit);
        }
    }
}

fn hit_from(props: &MessageProperties, query: &str) -> Option<PstHit> {
    let subject = message_subject(props);
    let sender = prop_text(props, SENDER_NAME).unwrap_or_default();
    let email = prop_text(props, SENDER_SMTP).or_else(|| prop_text(props, SENDER_EMAIL)).unwrap_or_default();
    let body = prop_text(props, BODY).unwrap_or_default();
    let html = prop_text(props, HTML_BODY).unwrap_or_default();
    let rtf = rtf_body(props);
    let text = format!("{}\n{sender}\n{email}\n{body}\n{html}\n{rtf}", subject.as_deref().unwrap_or(""));
    if text.to_lowercase().contains(query) { Some(PstHit { subject, text }) } else { None }
}

fn message_subject(props: &MessageProperties) -> Option<String> {
    let raw = prop_text(props, SUBJECT).or_else(|| prop_text(props, NORMALIZED_SUBJECT)).unwrap_or_default();
    let decoded = decode_subject(&raw);
    (!decoded.is_empty()).then_some(decoded)
}

fn decode_subject(raw: &str) -> String {
    let mut chars = raw.chars();
    if chars.next() == Some('\u{0001}') {
        let _ = chars.next();
        chars.as_str().trim().to_owned()
    } else {
        raw.trim().to_owned()
    }
}

fn prop_text(props: &MessageProperties, id: u16) -> Option<String> {
    match props.get(id)? {
        PropertyValue::Unicode(value) => Some(value.to_string()),
        PropertyValue::String8(value) => Some(value.to_string()),
        PropertyValue::Binary(value) => Some(String::from_utf8_lossy(value.buffer()).into_owned()),
        _ => None,
    }
}

fn rtf_body(props: &MessageProperties) -> String {
    match props.get(RTF_BODY) {
        Some(PropertyValue::Binary(value)) => decompress_rtf_body(value.buffer()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// compressed-rtf panics on a short buffer and on an uncompressed size past the end.
/// Refuse those shapes before calling it. A bad body is skipped.
fn decompress_rtf_body(data: &[u8]) -> Option<String> {
    if data.len() < 16 {
        return None;
    }
    let compressed_size = u32::from_le_bytes(data.get(0..4)?.try_into().ok()?);
    let raw_size = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?);
    let kind = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?);
    if compressed_size as usize + 4 != data.len() || raw_size > MAX_RTF_BYTES {
        return None;
    }
    if kind == RTF_UNCOMPRESSED {
        let end = 16usize.checked_add(raw_size as usize)?;
        if end > data.len() {
            return None;
        }
    } else if kind != RTF_COMPRESSED {
        return None;
    }
    compressed_rtf::decompress_rtf(data).ok()
}

#[cfg(test)]
mod tests {
    use super::decompress_rtf_body;

    #[test]
    fn fr_17_malformed_compressed_rtf_is_ignored() {
        assert_eq!(decompress_rtf_body(&[]), None);
        assert_eq!(decompress_rtf_body(&[0; 15]), None);
        let mut huge = [0u8; 20];
        huge[0..4].copy_from_slice(&16u32.to_le_bytes());
        huge[4..8].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
        huge[8..12].copy_from_slice(&0x414C_454Du32.to_le_bytes());
        assert_eq!(decompress_rtf_body(&huge), None);
        let packed = compressed_rtf::compress_rtf(r"{\rtf1\ansi zephyr-rtf-only-token\par}").unwrap();
        let text = decompress_rtf_body(&packed).expect("round trip");
        assert!(text.contains("zephyr-rtf-only-token"), "{text}");
    }
}
