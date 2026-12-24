//! E-books: a zip of web pages, with a list that says their order.

use std::collections::BTreeMap;
use std::path::Path;

use crate::html::{self, Piece, Pieces, attribute};
use crate::zip::Zip;
use crate::{How, Part, TextError};

const DAMAGED: TextError = TextError::Damaged("e-book");

/// The chapters, in reading order. One without words, such as a cover, is
/// kept and says so, so the count matches the book.
pub(crate) fn chapters(path: &Path) -> Result<Vec<Part>, TextError> {
    let mut zip = Zip::open(path)?;
    let container = page(&mut zip, "META-INF/container.xml")?.ok_or(DAMAGED)?;
    let package = tags(&container, "rootfile")
        .find_map(|rest| attribute(rest, "full-path"))
        .ok_or(DAMAGED)?;
    let list = page(&mut zip, &package)?.ok_or(DAMAGED)?;
    let files: BTreeMap<String, String> = tags(&list, "item")
        .filter_map(|rest| Some((attribute(rest, "id")?, attribute(rest, "href")?)))
        .collect();
    let base = package.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut parts = Vec::new();
    for rest in tags(&list, "itemref") {
        let Some(href) = attribute(rest, "idref").and_then(|id| files.get(&id)) else {
            continue;
        };
        let text = page(&mut zip, &resolve(base, href))?
            .map(|page| html::text(&page))
            .unwrap_or_default();
        let heading = heading(&text);
        parts.push(Part::embedded(heading, text));
    }
    if parts.iter().all(|part| part.how == How::Nothing) {
        return Err(DAMAGED);
    }
    Ok(parts)
}

/// A chapter's first heading. With another right below it, as in "Chapter 8"
/// and its title, both.
fn heading(text: &str) -> Option<String> {
    let title = |line: &str| {
        let title = line.trim_start_matches('#');
        (title.len() < line.len()).then(|| title.trim().to_owned())
    };
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let first = lines.find_map(title)?;
    Some(match lines.next().and_then(title) {
        Some(second) => format!("{first} {second}"),
        None => first,
    })
}

/// What stands behind the name of each of these tags.
fn tags<'a>(xml: &'a str, wanted: &'a str) -> impl Iterator<Item = &'a str> {
    Pieces(xml).filter_map(move |piece| match piece {
        Piece::Tag {
            name,
            closes: false,
            rest,
        } if name == wanted => Some(rest),
        _ => None,
    })
}

/// One page as text; `None` if it is missing or, as in a book with copy
/// protection, not text at all.
fn page(zip: &mut Zip, name: &str) -> Result<Option<String>, TextError> {
    Ok(zip
        .get(name)?
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|text| crate::tidy(&text)))
}

/// A link in the list, from the list's own folder.
fn resolve(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href);
    let mut path: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                path.pop();
            }
            part => path.push(part),
        }
    }
    unescape(&path.join("/"))
}

/// `%20` and the like.
fn unescape(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(byte) = code {
            out.push(byte);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::tests::zipped;

    const CONTAINER: &str = "<container><rootfiles><rootfile full-path=\"OPS/book.opf\"/>\
        </rootfiles></container>";
    const LIST: &str = "<opf:package><opf:manifest>\
        <opf:item id=\"two\" href=\"text/ch%202.xhtml\"/><opf:item id=\"one\" href=\"ch1.xhtml\"/>\
        <opf:item id=\"cover\" href=\"cover.xhtml\"/><opf:item id=\"css\" href=\"a.css\"/>\
        </opf:manifest><opf:spine><opf:itemref idref=\"cover\"/><opf:itemref idref=\"one\"/>\
        <opf:itemref idref=\"two\"/></opf:spine></opf:package>";

    fn write(files: &[(&str, &str)]) -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("book.epub");
        std::fs::write(&path, zipped(files)).unwrap();
        (tmp, path)
    }

    #[test]
    fn chapters_come_in_reading_order() {
        let (_tmp, path) = write(&[
            ("META-INF/container.xml", CONTAINER),
            ("OPS/book.opf", LIST),
            (
                "OPS/text/ch 2.xhtml",
                "<h1>2</h1><h2>Hills</h2><p>Go up.</p><h2>More</h2>",
            ),
            ("OPS/ch1.xhtml", "<h1>Base</h1><p>Go easy.</p>"),
            ("OPS/cover.xhtml", "<img src='a.png'/>"),
        ]);
        let parts = crate::read(&path, "epub").unwrap();
        let headings: Vec<_> = parts.iter().map(|p| p.heading.as_deref()).collect();
        assert_eq!(headings, [None, Some("Base"), Some("2 Hills")]);
        assert_eq!(parts[0].how, How::Nothing);
        assert_eq!(parts[2].text, "# 2\n\n## Hills\n\nGo up.\n\n## More");
    }

    #[test]
    fn a_zip_that_is_no_book_is_an_error() {
        let (_tmp, path) = write(&[("a.txt", "hello")]);
        assert!(matches!(chapters(&path), Err(TextError::Damaged(_))));
        let (_tmp, path) = write(&[("META-INF/container.xml", CONTAINER), ("OPS/book.opf", "")]);
        assert!(matches!(chapters(&path), Err(TextError::Damaged(_))));
    }
}
