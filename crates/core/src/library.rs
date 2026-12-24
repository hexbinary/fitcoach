//! How documents are cut into passages and searched by their words
//! (ADR-0010 §4).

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
