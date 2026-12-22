/// Escape a plain-text message body into the small HTML subset we store for
/// locally composed mail. Keeping this boring on purpose makes sent mail easy
/// to read in every client.
pub fn plain_to_html(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(normalized.len() + 32);
    let mut wrote_any = false;

    for paragraph in normalized.split("\n\n") {
        let trimmed = paragraph.trim();
        if trimmed.is_empty() {
            continue;
        }
        wrote_any = true;
        let escaped = html_escape::encode_text(trimmed);
        out.push_str("<p>");
        out.push_str(&escaped.replace('\n', "<br>"));
        out.push_str("</p>");
    }

    if if wrote_any {
        false
    } else {
        !normalized.trim().is_empty()
    } {
        let escaped = html_escape::encode_text(normalized.trim());
        out.push_str("<p>");
        out.push_str(&escaped.replace('\n', "<br>"));
        out.push_str("</p>");
    }

    out
}

/// A compact, single-line preview used by list rows and search results.
pub fn make_snippet(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.chars().count() <= 180 {
        return trimmed.to_string();
    }
    let mut short = String::new();
    for ch in trimmed.chars().take(177) {
        short.push(ch);
    }
    short.push_str("...");
    short
}

/// Turn HTML into readable plain text for indexing and `text/plain`
/// alternatives. This is intentionally not a full HTML parser; sanitisation
/// and rendering happen at the edges, while this only feeds the search index.
pub fn strip_html_text(html: &str) -> String {
    let html = &without_hidden_blocks(html);
    let mut without_tags = String::with_capacity(html.len());
    let mut inside_tag = false;

    for ch in html.chars() {
        match ch {
            '<' => {
                inside_tag = true;
                without_tags.push(' ');
            }
            '>' => inside_tag = false,
            _ if !inside_tag => without_tags.push(ch),
            _ => {}
        }
    }

    let decoded = html_escape::decode_html_entities(&without_tags);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Drop comments and the elements whose text is never shown, such as CSS.
fn without_hidden_blocks(html: &str) -> String {
    const BLOCKS: [(&str, &str); 4] = [
        ("<!--", "-->"),
        ("<style", "</style>"),
        ("<script", "</script>"),
        ("<title", "</title>"),
    ];
    // ASCII lowercasing keeps every byte offset.
    let lower = html.to_ascii_lowercase();
    let mut visible = String::with_capacity(html.len());
    let mut at = 0;
    while let Some((start, open, close)) = BLOCKS
        .iter()
        .filter_map(|(open, close)| lower[at..].find(open).map(|i| (at + i, *open, *close)))
        .min_by_key(|found| found.0)
    {
        visible.push_str(&html[at..start]);
        visible.push(' ');
        let inside = start + open.len();
        at = lower[inside..]
            .find(close)
            .map_or(html.len(), |end| inside + end + close.len());
    }
    visible.push_str(&html[at..]);
    visible
}

#[cfg(test)]
mod tests {
    #[test]
    fn styles_and_comments_are_not_part_of_the_text() {
        let text = strip_html_text(
            "<head><STYLE>/* note */ p { a: b }</STYLE></head><!-- hi --><p>Body</p><style>x",
        );
        assert_eq!(text, "Body");
    }

    use super::*;

    #[test]
    fn plain_text_is_escaped_and_split_into_paragraphs() {
        let html = plain_to_html("Hello <team>\n\nSecond & final line\nwith a break.");
        assert_eq!(
            html,
            "<p>Hello &lt;team&gt;</p><p>Second &amp; final line<br>with a break.</p>"
        );
    }

    #[test]
    fn snippets_collapse_whitespace() {
        assert_eq!(make_snippet("  one\n two\tthree  "), "one two three");
    }

    #[test]
    fn html_is_reduced_to_readable_text() {
        let text = strip_html_text("<p>Hello&nbsp;<strong>there</strong></p><p>Again</p>");
        assert!(text.contains("Hello"));
        assert!(text.contains("there"));
        assert!(text.contains("Again"));
        assert!(!text.contains('<'));
    }
}
