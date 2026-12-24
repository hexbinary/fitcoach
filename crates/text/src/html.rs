//! The words of a web page. Forgiving: an e-book's pages are often not quite
//! right, and what cannot be understood is skipped.

/// One step through a page.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Piece<'a> {
    /// Text between tags, with its entities still in it.
    Text(&'a str),
    /// A tag: its lowercase name without a prefix, whether it closes, and
    /// what stands behind the name.
    Tag {
        name: String,
        closes: bool,
        rest: &'a str,
    },
}

/// Walks through a page or an XML file.
#[derive(Debug)]
pub(crate) struct Pieces<'a>(pub(crate) &'a str);

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        loop {
            if self.0.is_empty() {
                return None;
            }
            // A lone `<`, as in `a < b`, is text.
            let tag = self.0.strip_prefix('<').filter(|inside| {
                inside.starts_with(|c: char| c.is_ascii_alphabetic() || "/!?".contains(c))
            });
            let Some(inside) = tag else {
                let from = usize::from(self.0.starts_with('<'));
                let end = self.0[from..]
                    .find('<')
                    .map_or(self.0.len(), |at| at + from);
                let (text, after) = self.0.split_at(end);
                self.0 = after;
                return Some(Piece::Text(text));
            };
            if let Some(cdata) = inside.strip_prefix("![CDATA[") {
                let (text, after) = cdata.split_once("]]>").unwrap_or((cdata, ""));
                self.0 = after;
                return Some(Piece::Text(text));
            }
            let end = if inside.starts_with("!--") {
                "-->"
            } else if inside.starts_with('?') {
                "?>"
            } else {
                ">"
            };
            let (tag, after) = inside.split_once(end).unwrap_or((inside, ""));
            self.0 = after;
            if tag.starts_with(['!', '?']) {
                continue;
            }
            let closes = tag.starts_with('/');
            let tag = tag.trim_start_matches('/');
            let name_end = tag
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(tag.len());
            let (name, rest) = tag.split_at(name_end);
            let name = name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase();
            return Some(Piece::Tag { name, closes, rest });
        }
    }
}

/// One attribute's value, from what stands behind a tag's name.
pub(crate) fn attribute(rest: &str, wanted: &str) -> Option<String> {
    let mut rest = rest;
    while let Some((name, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, next) = after[1..].split_once(quote)?;
        if name.trim() == wanted {
            return Some(entities(value));
        }
        rest = next;
    }
    None
}

/// A page's text, one blank line between paragraphs. Headings are written as
/// in Markdown, so a chapter can be cut at them.
pub(crate) fn text(page: &str) -> String {
    let mut out = Out::default();
    let mut hidden: Option<String> = None;
    for piece in Pieces(page) {
        match piece {
            Piece::Tag { name, closes, .. } if hidden.is_some() => {
                if closes && hidden.as_deref() == Some(name.as_str()) {
                    hidden = None;
                }
            }
            Piece::Text(_) if hidden.is_some() => {}
            Piece::Text(text) => out.words(&entities(text)),
            Piece::Tag { name, closes, rest } => match name.as_str() {
                "script" | "style" | "head" | "svg" if !closes && !rest.ends_with('/') => {
                    hidden = Some(name);
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    out.breaks(2);
                    if !closes {
                        let level = name.bytes().last().map_or(1, |b| usize::from(b - b'0'));
                        out.mark = Some("#".repeat(level) + " ");
                    }
                }
                "br" | "tr" | "dt" | "dd" | "figcaption" => out.breaks(1),
                "li" => {
                    out.breaks(1);
                    if !closes {
                        out.mark = Some("- ".to_owned());
                    }
                }
                "td" | "th" if !closes && !out.at_line_start() => out.words(" | "),
                "p" | "div" | "section" | "article" | "blockquote" | "table" | "ul" | "ol"
                | "dl" | "pre" | "hr" | "figure" | "aside" => out.breaks(2),
                _ => {}
            },
        }
    }
    out.text.trim().to_owned()
}

/// The text so far. Breaks and marks are only written once words follow.
#[derive(Debug, Default)]
struct Out {
    text: String,
    breaks: usize,
    space: bool,
    mark: Option<String>,
}

impl Out {
    fn breaks(&mut self, lines: usize) {
        self.breaks = self.breaks.max(lines);
        self.space = false;
        self.mark = None;
    }

    fn at_line_start(&self) -> bool {
        self.text.is_empty() || self.breaks > 0
    }

    fn words(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_whitespace() {
                self.space = true;
                continue;
            }
            // Soft hyphens and zero-width marks split words for no reader.
            if matches!(c, '\u{ad}' | '\u{200b}' | '\u{feff}') {
                continue;
            }
            if self.breaks > 0 {
                if !self.text.is_empty() {
                    self.text.push_str(&"\n".repeat(self.breaks));
                }
                self.breaks = 0;
                self.space = false;
            }
            if let Some(mark) = self.mark.take() {
                self.text.push_str(&mark);
                self.space = false;
            }
            if self.space && !self.text.is_empty() && !self.text.ends_with('\n') {
                self.text.push(' ');
            }
            self.space = false;
            self.text.push(c);
        }
    }
}

/// Replaces `&amp;`, `&#8217;` and the like. One that is not known stays as
/// it is.
pub(crate) fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = rest[1..]
            .find(';')
            .filter(|end| *end <= 10)
            .and_then(|end| Some((entity(&rest[1..=end])?, end + 2)));
        if let Some((c, length)) = found {
            out.push(c);
            rest = &rest[length..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "shy" => '\u{ad}',
        "ndash" => '–',
        "mdash" => '—',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "hellip" => '…',
        "bull" => '•',
        "deg" => '°',
        "times" => '×',
        "plusmn" => '±',
        "frac12" => '½',
        "le" => '≤',
        "ge" => '≥',
        "micro" => 'µ',
        "eacute" => 'é',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_becomes_paragraphs_headings_and_rows() {
        let page = "<?xml version='1.0'?><!DOCTYPE html><html><head><title>No</title>\
            <style>p { color: red }</style></head><body><!-- a > b --><h2 class=\"x\">Easy\n \
            <i>runs</i></h2><p>Run &amp; walk&#8217;s fine,<br/>up to 30&nbsp;min.</p>\
            <ul><li>One</li><li>Two</li></ul><table><tr><td>Week</td><td>Runs</td></tr>\
            <tr><td>1</td><td>3</td></tr></table></body></html>";
        assert_eq!(
            text(page),
            "## Easy runs\n\nRun & walk’s fine,\nup to 30 min.\n\n- One\n- Two\n\n\
             Week | Runs\n1 | 3"
        );
    }

    #[test]
    fn words_split_by_tags_or_soft_hyphens_stay_whole() {
        assert_eq!(text("<p>ten<b>don</b> load&shy;ing</p>"), "tendon loading");
    }

    #[test]
    fn a_broken_page_still_gives_its_words() {
        assert_eq!(text("a < b & c &nope; <p>end"), "a < b & c &nope;\n\nend");
        assert_eq!(text("<p>one<p>two</b> &#xZZ; <"), "one\n\ntwo &#xZZ; <");
        assert_eq!(text("<script>x"), "");
    }

    #[test]
    fn attributes_are_found_by_name() {
        let rest = " id = 'a' full-path=\"OPS/a&amp;b.opf\"";
        assert_eq!(attribute(rest, "id").as_deref(), Some("a"));
        assert_eq!(attribute(rest, "full-path").as_deref(), Some("OPS/a&b.opf"));
        assert_eq!(attribute(rest, "path"), None);
    }
}
