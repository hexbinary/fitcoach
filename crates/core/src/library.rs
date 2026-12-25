//! How documents are cut into passages and searched by their words
//! (ADR-0010 §4), and how what was found by words and by meaning becomes one
//! list (ADR-0012).

use std::collections::BTreeMap;

/// Raised when the same text would be cut into other passages.
pub const PASSAGES: u32 = 1;

/// A passage ends at the first paragraph that ends after this many words...
const ENOUGH_WORDS: usize = 150;
/// ...or at the end of a line after this many.
const MOST_WORDS: usize = 300;
/// More words than this in a question are left out.
const MOST_TERMS: usize = 32;

/// Words that are in nearly every passage and say nothing about which one is
/// meant.
const COMMON: [&str; 60] = [
    "a", "about", "after", "am", "an", "and", "any", "are", "as", "at", "be", "been", "by", "can",
    "did", "do", "does", "for", "from", "had", "has", "have", "how", "i", "if", "in", "into", "is",
    "it", "its", "me", "my", "of", "on", "or", "s", "say", "says", "should", "so", "t", "than",
    "that", "the", "their", "there", "these", "this", "to", "was", "were", "what", "when", "where",
    "which", "who", "why", "will", "with", "you",
];

/// A piece of a page, chapter or section, short enough to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    /// The heading above it inside the text, if there is one.
    pub heading: Option<String>,
    /// Its text.
    pub text: String,
}

/// Cuts a text at its headings, and at paragraphs where it is long. Every
/// word stays, in order.
#[must_use]
pub fn passages(text: &str) -> Vec<Passage> {
    let mut cut = Cut::default();
    for line in text.lines() {
        if let Some(title) = heading(line) {
            cut.end();
            cut.heading = Some(title.to_owned());
        }
        if line.trim().is_empty() && cut.words >= ENOUGH_WORDS {
            cut.end();
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() > MOST_WORDS {
            // One endless line, as some converters write.
            cut.end();
            for piece in words.chunks(MOST_WORDS) {
                cut.add(&piece.join(" "), piece.len());
                cut.end();
            }
            continue;
        }
        if cut.words + words.len() > MOST_WORDS {
            cut.end();
        }
        cut.add(line, words.len());
    }
    cut.end();
    cut.done
}

#[derive(Debug, Default)]
struct Cut {
    done: Vec<Passage>,
    heading: Option<String>,
    text: String,
    words: usize,
}

impl Cut {
    fn add(&mut self, line: &str, words: usize) {
        self.text.push_str(line);
        self.text.push('\n');
        self.words += words;
    }

    fn end(&mut self) {
        let text = std::mem::take(&mut self.text);
        self.words = 0;
        if text.chars().any(char::is_alphanumeric) {
            self.done.push(Passage {
                heading: self.heading.clone(),
                text: text.trim().to_owned(),
            });
        }
    }
}

fn heading(line: &str) -> Option<&str> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let title = line.get(level..)?.strip_prefix(' ')?.trim();
    ((1..=6).contains(&level) && !title.is_empty()).then_some(title)
}

/// A question, as `SQLite`'s FTS5 reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// Finds passages with all the words.
    pub all: String,
    /// Finds passages with some of them.
    pub any: String,
}

/// Turns what a person typed into a query. Every word is quoted, so nothing
/// typed is ever taken for a command. `None` if there is no word in it.
#[must_use]
pub fn query(typed: &str) -> Option<Query> {
    let mut words: Vec<String> = Vec::new();
    for word in typed.split(|c: char| !c.is_alphanumeric()) {
        let word = word.to_lowercase();
        if !word.is_empty() && !words.contains(&word) {
            words.push(word);
        }
    }
    let telling: Vec<String> = words
        .iter()
        .filter(|word| !COMMON.contains(&word.as_str()))
        .cloned()
        .collect();
    let words = if telling.is_empty() { words } else { telling };
    let quoted: Vec<String> = words
        .iter()
        .take(MOST_TERMS)
        .map(|word| format!("\"{word}\""))
        .collect();
    (!quoted.is_empty()).then(|| Query {
        all: quoted.join(" AND "),
        any: quoted.join(" OR "),
    })
}

/// How many results each list gives when they share `most` places: in turns,
/// so a long list never pushes out a short one.
#[must_use]
pub fn shares(found: &[usize], most: usize) -> Vec<usize> {
    let mut given = vec![0; found.len()];
    let mut left = most;
    while left > 0 {
        let before = left;
        for (given, found) in given.iter_mut().zip(found) {
            if left > 0 && *given < *found {
                *given += 1;
                left -= 1;
            }
        }
        if left == before {
            break;
        }
    }
    given
}

/// What a model reads of a passage: where it stands, then what it says.
#[must_use]
pub fn whole(title: &str, heading: Option<&str>, text: &str) -> String {
    format!("{title}\n{}\n{text}", heading.unwrap_or_default())
}

/// The passages whose vectors are most like the question's, best first.
///
/// All vectors have length 1, so the sum of the products says how alike two
/// are. One of another length is from another model, and is left out.
#[must_use]
pub fn nearest(question: &[f32], vectors: &[(i64, Vec<f32>)]) -> Vec<i64> {
    let mut alike: Vec<(f32, i64)> = vectors
        .iter()
        .filter(|(_, vector)| vector.len() == question.len())
        .map(|(passage, vector)| {
            let sum = question.iter().zip(vector).map(|(a, b)| a * b).sum();
            (sum, *passage)
        })
        .collect();
    alike.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    alike.into_iter().map(|(_, passage)| passage).collect()
}

/// How far down a list a place still counts.
const COUNTED: usize = 50;
/// Softens the difference between the first places. The usual value.
const SOFTEN: f64 = 60.0;

/// One list from several, by the places in each and not by their scores,
/// which cannot be compared.
#[must_use]
pub fn merge(lists: &[Vec<i64>]) -> Vec<i64> {
    let mut points: BTreeMap<i64, f64> = BTreeMap::new();
    for list in lists {
        for (passage, place) in list.iter().take(COUNTED).zip(0_u32..) {
            *points.entry(*passage).or_default() += 1.0 / (SOFTEN + f64::from(place));
        }
    }
    let mut merged: Vec<(i64, f64)> = points.into_iter().collect();
    merged.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    merged.into_iter().map(|(passage, _)| passage).collect()
}

/// The first `most` of a list, with at most `each` from one document.
#[must_use]
pub fn pick<T, D: Ord>(
    list: impl IntoIterator<Item = T>,
    document: impl Fn(&T) -> D,
    most: usize,
    each: usize,
) -> Vec<T> {
    let mut from: BTreeMap<D, usize> = BTreeMap::new();
    list.into_iter()
        .filter(|passage| {
            let count = from.entry(document(passage)).or_default();
            *count += 1;
            *count <= each
        })
        .take(most)
        .collect()
}

/// How well a passage belongs to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// It is on the subject.
    Close,
    /// Perhaps on the subject. Other words may find something better.
    Loose,
}

impl Match {
    /// Below this, nothing in the tests was ever about the question. The
    /// lowest passage that was had 3.4.
    const SHOWN_FROM: f32 = 2.5;
    /// Every question put in the words of its field had a right passage above
    /// this. So did a few questions the library had no answer to.
    const CLOSE_FROM: f32 = 8.0;

    /// What the second model's score says; `None` is too far off to show.
    /// Measured with `ettin-reranker-32m-v1`: another model needs other lines.
    #[must_use]
    pub fn of(score: f32) -> Option<Self> {
        if score >= Self::CLOSE_FROM {
            Some(Self::Close)
        } else if score >= Self::SHOWN_FROM {
            Some(Self::Loose)
        } else {
            None
        }
    }

    /// The name answers use.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Close => "close",
            Self::Loose => "loose",
        }
    }
}
