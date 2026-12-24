//! Markdown, cut at its headings.

use crate::{How, Part};

/// The file's sections, each named by the headings above it. A heading with
/// nothing under it only names the sections below.
pub(crate) fn sections(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut path: Vec<(usize, String)> = Vec::new();
    let mut body = String::new();
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let start = line.trim_start();
        if let Some(mark) = ["```", "~~~"].into_iter().find(|m| start.starts_with(m)) {
            match fence {
                None => fence = Some(mark),
                Some(open) if open == mark => fence = None,
                Some(_) => {}
            }
        }
        if let Some((level, title)) = heading(line).filter(|_| fence.is_none()) {
            push(&mut parts, &path, &mut body);
            path.retain(|(above, _)| *above < level);
            path.push((level, title.to_owned()));
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    push(&mut parts, &path, &mut body);
    if parts.is_empty() {
        // Only headings, or nothing at all: still one part, so it can be
        // listed and shown.
        let how = if text.trim().is_empty() {
            How::Nothing
        } else {
            How::Embedded
        };
        parts.push(Part {
            heading: None,
            text: text.to_owned(),
            how,
        });
    }
    parts
}

/// The level and words of a heading such as `## Dose`.
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let title = line.get(level..)?.strip_prefix(' ')?;
    let title = title.trim().trim_end_matches('#').trim_end();
    ((1..=6).contains(&level) && !title.is_empty()).then_some((level, title))
}

fn push(parts: &mut Vec<Part>, path: &[(usize, String)], body: &mut String) {
    let text = std::mem::take(body);
    let text = text.trim();
    // A line of dashes between sections says nothing.
    if !text.chars().any(char::is_alphanumeric) {
        return;
    }
    let titles: Vec<&str> = path.iter().map(|(_, title)| title.as_str()).collect();
    let heading = (!titles.is_empty()).then(|| titles.join(" › "));
    parts.push(Part::embedded(heading, text.to_owned()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_is_named_by_the_headings_above_it() {
        let parts = sections(
            "Intro.\n# Paper\n## Findings\n### Sprints\nFaster.\n### Endurance\nNo change.\n\
             ## Dose\nFive grams.\n---\n",
        );
        let told: Vec<_> = parts
            .iter()
            .map(|p| (p.heading.as_deref(), p.text.as_str()))
            .collect();
        assert_eq!(
            told,
            [
                (None, "Intro."),
                (Some("Paper › Findings › Sprints"), "Faster."),
                (Some("Paper › Findings › Endurance"), "No change."),
                (Some("Paper › Dose"), "Five grams.\n---"),
            ]
        );
    }

    #[test]
    fn a_comment_in_code_is_not_a_heading() {
        let parts = sections("# Setup\n```\n# not a heading\n```\n#hashtag\n");
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].heading.as_deref(), Some("Setup"));
    }

    #[test]
    fn a_file_without_sections_is_one_part() {
        assert_eq!(sections("")[0].how, How::Nothing);
        assert_eq!(sections("# Only a title\n")[0].how, How::Embedded);
    }
}
