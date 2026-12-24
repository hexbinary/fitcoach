//! Takes the text out of documents, on this computer (ADR-0010).
//!
//! [`read`] turns a file into [`Part`]s: the pages of a PDF, the chapters of
//! a book, the sections of a Markdown file. The text is for finding a place;
//! the original decides what it says. [`draw`] makes an image of one page,
//! where a table keeps its rows.
//!
//! PDFs, images and Word files need macOS. The rest works everywhere.

mod epub;
mod html;
#[cfg(target_os = "macos")]
mod mac;
mod markdown;
mod zip;

use std::path::Path;

/// Raised when the same file would give other text, so that it is read
/// again.
const READER: u32 = 1;

/// The largest text file read: far more than any book.
const MOST_TEXT_BYTES: u64 = 64 << 20;

/// Which reader this is. Another system reads other files, so it counts as
/// another reader.
#[must_use]
pub fn reader() -> String {
    let system = if cfg!(target_os = "macos") {
        "macos"
    } else {
        "other"
    };
    format!("{READER}-{system}")
}

/// What kind of file it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// A PDF.
    Pdf,
    /// A photo or scan.
    Image,
    /// A Word file, old or new.
    Word,
    /// An e-book.
    Epub,
    /// Markdown.
    Markdown,
    /// Plain text.
    Plain,
}

impl Format {
    /// Every extension that is read, lowercase.
    pub const EXTENSIONS: [&str; 11] = [
        "pdf", "jpg", "jpeg", "png", "heic", "doc", "docx", "epub", "md", "markdown", "txt",
    ];

    /// The format of a file with this lowercase extension.
    #[must_use]
    pub fn of(ext: &str) -> Option<Self> {
        Some(match ext {
            "pdf" => Self::Pdf,
            "jpg" | "jpeg" | "png" | "heic" => Self::Image,
            "doc" | "docx" => Self::Word,
            "epub" => Self::Epub,
            "md" | "markdown" => Self::Markdown,
            "txt" => Self::Plain,
            _ => return None,
        })
    }

    /// What one of its parts is called.
    #[must_use]
    pub const fn part(self) -> &'static str {
        match self {
            Self::Pdf | Self::Image => "page",
            Self::Epub => "chapter",
            Self::Markdown => "section",
            Self::Word | Self::Plain => "part",
        }
    }
}

/// How a part's text was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The file holds it as text.
    Embedded,
    /// It was recognised from an image, so letters can be wrong.
    Recognised,
    /// Nothing was found.
    Nothing,
}

impl How {
    /// The name used in answers.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::Recognised => "recognised",
            Self::Nothing => "nothing",
        }
    }
}

/// One page, chapter or section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Its heading, if it has one.
    pub heading: Option<String>,
    /// Its text; empty when nothing was found.
    pub text: String,
    /// How it was read.
    pub how: How,
}

impl Part {
    fn embedded(heading: Option<String>, text: String) -> Self {
        let how = if text.trim().is_empty() {
            How::Nothing
        } else {
            How::Embedded
        };
        Self { heading, text, how }
    }
}

/// Why a file gave no text. Never says anything about its content.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TextError {
    /// The file system refused.
    #[error("the file could not be read: {0}")]
    Io(#[from] std::io::Error),
    /// Not a format that is read.
    #[error("this kind of file is not read")]
    Format,
    /// Only macOS can read this format.
    #[error("reading this kind of file needs a Mac")]
    NeedsMac,
    /// It has a password.
    #[error("the file is locked with a password")]
    Locked,
    /// It is damaged, or not what its extension says.
    #[error("the file is not a readable {0}")]
    Damaged(&'static str),
    /// It has no page with that number.
    #[error("there is no such page: it has {0}")]
    NoPage(usize),
    /// Only PDFs and images have pages to draw.
    #[error("only a PDF or an image has a page to draw")]
    NoImage,
}

/// Reads a file's text, part by part. `ext` is its lowercase extension.
///
/// # Errors
///
/// If the file cannot be read at all. A page without text is a [`Part`] that
/// says so, not an error.
pub fn read(path: &Path, ext: &str) -> Result<Vec<Part>, TextError> {
    match Format::of(ext).ok_or(TextError::Format)? {
        Format::Markdown => Ok(markdown::sections(&text_file(path)?)),
        Format::Plain => Ok(vec![plain(&text_file(path)?)]),
        Format::Epub => epub::chapters(path),
        #[cfg(target_os = "macos")]
        Format::Pdf => mac::pdf(path),
        #[cfg(target_os = "macos")]
        Format::Image => mac::image(path),
        #[cfg(target_os = "macos")]
        Format::Word => mac::word(path),
        #[cfg(not(target_os = "macos"))]
        Format::Pdf | Format::Image | Format::Word => {
            std::fs::File::open(path)?;
            Err(TextError::NeedsMac)
        }
    }
}

/// Draws one page, counted from 1, into a new PNG file. Returns its width
/// and height. Only the picture is written: none of a photo's location or
/// camera details.
///
/// # Errors
///
/// If the file has no such page, cannot be drawn here, or `to` exists.
pub fn draw(path: &Path, ext: &str, page: usize, to: &Path) -> Result<(usize, usize), TextError> {
    let format = Format::of(ext).ok_or(TextError::Format)?;
    if !matches!(format, Format::Pdf | Format::Image) {
        return Err(TextError::NoImage);
    }
    #[cfg(target_os = "macos")]
    return mac::draw(path, format, page, to);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, page, to);
        Err(TextError::NeedsMac)
    }
}

fn text_file(path: &Path) -> Result<String, TextError> {
    if std::fs::metadata(path)?.len() > MOST_TEXT_BYTES {
        return Err(TextError::Damaged("text file: it is too large"));
    }
    Ok(tidy(&String::from_utf8_lossy(&std::fs::read(path)?)))
}

/// One kind of line ending, and no invisible marks.
fn tidy(text: &str) -> String {
    text.trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace(['\r', '\u{c}'], "\n")
        .replace(['\0', '\u{ad}'], "")
}

/// A plain text file is one part. A short first line is its heading.
fn plain(text: &str) -> Part {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().filter(|l| l.chars().count() <= 100);
    let heading = first
        .filter(|_| lines.next().is_some())
        .map(|l| l.trim_start_matches('#').trim().to_owned());
    Part::embedded(heading, text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_extension_has_a_format() {
        for ext in Format::EXTENSIONS {
            assert!(Format::of(ext).is_some(), "{ext}");
        }
        assert_eq!(Format::of("exe"), None);
    }

    #[test]
    fn a_text_file_is_one_part_named_by_its_first_line() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.txt");
        std::fs::write(&path, "\u{feff}Chapter 2\r\n\r\nEasy runs.\r\n").unwrap();
        let parts = read(&path, "txt").unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].heading.as_deref(), Some("Chapter 2"));
        assert_eq!(parts[0].text, "Chapter 2\n\nEasy runs.\n");
        std::fs::write(&path, " \n").unwrap();
        assert_eq!(read(&path, "txt").unwrap()[0].how, How::Nothing);
    }

    #[test]
    fn only_pages_are_drawn() {
        let tmp = tempfile::tempdir().unwrap();
        let to = tmp.path().join("a.png");
        assert!(matches!(
            draw(Path::new("a.md"), "md", 1, &to),
            Err(TextError::NoImage)
        ));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn elsewhere_a_pdf_says_it_needs_a_mac() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.pdf");
        std::fs::write(&path, "%PDF-1.4").unwrap();
        assert!(matches!(read(&path, "pdf"), Err(TextError::NeedsMac)));
    }
}
