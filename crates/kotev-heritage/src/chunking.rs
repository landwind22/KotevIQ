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
    /// The text is a part of a paragraph that is longer than a chunk, and the next chunk has the next part.
    pub goes_on: bool,
}

/// Chunks every page. Empty pages give no chunk.
pub fn chunk_document(doc: &ParsedDocument) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    for page in &doc.pages {
        chunks.extend(packed(&page.text).into_iter().map(|(text, goes_on)| Chunk {
            page: page.number,
            heading_path: page.heading_path.clone(),
            text,
            goes_on,
        }));
    }
    chunks
}

/// The passages of one text, in its order.
pub fn passages(text: &str) -> Vec<String> {
    packed(text).into_iter().map(|(passage, _)| passage).collect()
}

/// Each passage with whether its paragraph goes on in the next one.
fn packed(text: &str) -> Vec<(String, bool)> {
    let mut packer = Packer { done: Vec::new(), open: String::new() };
    for paragraph in paragraphs(text) {
        packer.add(&paragraph);
    }
    packer.flush(false);
    packer.done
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

struct Packer {
    /// Each with whether its paragraph goes on in the next one.
    done: Vec<(String, bool)>,
    open: String,
}

impl Packer {
    fn add(&mut self, paragraph: &str) {
        let len = paragraph.chars().count();
        if len > MAX_CHUNK_CHARS {
            self.flush(false);
            for word in paragraph.split(' ') {
                self.add_word(word);
            }
            self.flush(false);
        } else if self.open.chars().count() + 1 + len > MAX_CHUNK_CHARS {
            self.flush(false);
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
                self.flush(true);
            }
            if !self.open.is_empty() {
                self.open.push(' ');
            }
            self.open.extend(piece);
        }
    }

    fn flush(&mut self, goes_on: bool) {
        if !self.open.is_empty() {
            self.done.push((std::mem::take(&mut self.open), goes_on));
        }
    }
}
