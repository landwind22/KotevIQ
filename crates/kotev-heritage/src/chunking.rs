//! Splits a parsed document into chunks for the keyword and vector indexes. Each chunk keeps its
//! page and heading path, so a match opens at the right place (spec, "Chunk and vector").

use kotev_app::ports::ParsedDocument;
use kotev_domain::tender::PageNo;

/// The most characters in one chunk. Paragraphs are packed up to this size and never cross a page.
pub const MAX_CHUNK_CHARS: usize = 1_200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub page: PageNo,
    pub heading_path: Vec<String>,
    /// Paragraphs with their whitespace collapsed, separated by line breaks.
    pub text: String,
}

/// Chunks every page. Empty pages give no chunk.
pub fn chunk_document(doc: &ParsedDocument) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    for page in &doc.pages {
        let mut packer = Packer { done: Vec::new(), open: String::new() };
        for paragraph in paragraphs(&page.text) {
            packer.add(&paragraph);
        }
        packer.flush();
        chunks.extend(packer.done.into_iter().map(|text| Chunk {
            page: page.number,
            heading_path: page.heading_path.clone(),
            text,
        }));
    }
    chunks
}

fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    for line in text.lines().chain([""]) {
        if line.trim().is_empty() {
            if !open.is_empty() {
                out.push(open.join(" ").split_whitespace().collect::<Vec<_>>().join(" "));
                open.clear();
            }
        } else {
            open.push(line);
        }
    }
    out
}

/// Whether `next` can go on with the paragraph that `passage` ends in. Only a paragraph that is longer than a passage is
/// cut, and each of its parts is a passage of its own.
pub(crate) fn goes_on(passage: &str, next: &str) -> bool {
    let word = next.split(' ').next().unwrap_or(next);
    let is_cut = passage.chars().count() + 1 + word.chars().count() > MAX_CHUNK_CHARS;
    is_cut && !word.is_empty() && !passage.contains('\n')
}

struct Packer {
    done: Vec<String>,
    open: String,
}

impl Packer {
    fn add(&mut self, paragraph: &str) {
        let len = paragraph.chars().count();
        if len > MAX_CHUNK_CHARS {
            self.flush();
            for word in paragraph.split(' ') {
                self.add_word(word);
            }
            self.flush();
        } else if self.open.chars().count() + 1 + len > MAX_CHUNK_CHARS {
            self.flush();
            self.open.push_str(paragraph);
        } else {
            if !self.open.is_empty() {
                self.open.push('\n');
            }
            self.open.push_str(paragraph);
        }
    }

    fn add_word(&mut self, word: &str) {
        let chars: Vec<char> = word.chars().collect();
        for piece in chars.chunks(MAX_CHUNK_CHARS) {
            if self.open.chars().count() + 1 + piece.len() > MAX_CHUNK_CHARS {
                self.flush();
            }
            if !self.open.is_empty() {
                self.open.push(' ');
            }
            self.open.extend(piece);
        }
    }

    fn flush(&mut self) {
        if !self.open.is_empty() {
            self.done.push(std::mem::take(&mut self.open));
        }
    }
}
