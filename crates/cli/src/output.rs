//! Plain-text formatting: aligned columns, truncation, HTML to text.

/// Columns separated by two spaces, padded to the widest cell. The last
/// column is not padded, and trailing spaces are trimmed.
pub fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let cols = headers.len();
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate().take(cols) {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }
    let line = |cells: &mut dyn Iterator<Item = &str>| {
        let mut s = String::new();
        for (i, cell) in cells.enumerate().take(cols) {
            if i > 0 {
                s.push_str("  ");
            }
            s.push_str(cell);
            if i + 1 < cols {
                let pad = widths[i].saturating_sub(cell.chars().count());
                s.extend(std::iter::repeat_n(' ', pad));
            }
        }
        s.trim_end().to_string()
    };
    let mut out = line(&mut headers.iter().copied());
    out.push('\n');
    for row in rows {
        out.push_str(&line(&mut row.iter().map(String::as_str)));
        out.push('\n');
    }
    out
}

/// At most `max` characters, ending in `…` when cut.
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

/// Collapse all whitespace (newlines, tabs, runs of spaces) to single spaces.
pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Crude tag stripper with the common entities decoded, for snippets.
pub fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

/// Entry HTML as Markdown-ish plain text for the terminal.
pub fn html_to_text(html: &str) -> String {
    let text = htmd::convert(html).unwrap_or_else(|_| strip_tags(html));
    // Squash runs of blank lines left by empty blocks.
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

/// A unix-milliseconds timestamp as local `YYYY-MM-DD HH:MM`.
pub fn date(ms: Option<i64>) -> String {
    ms.and_then(chrono::DateTime::from_timestamp_millis)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "-".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_aligns_columns() {
        let t = table(
            &["ID", "TITLE", "URL"],
            &[
                vec!["1".into(), "Rust".into(), "https://a".into()],
                vec!["120".into(), "A longer title".into(), "https://b".into()],
            ],
        );
        assert_eq!(
            t,
            "ID   TITLE           URL\n\
             1    Rust            https://a\n\
             120  A longer title  https://b\n"
        );
    }

    #[test]
    fn table_trims_trailing_space_and_counts_chars() {
        let t = table(
            &["A", "B"],
            &[vec!["ü€".into(), "".into()], vec!["x".into(), "y".into()]],
        );
        assert_eq!(t, "A   B\nü€\nx   y\n");
    }

    #[test]
    fn table_with_no_rows_is_just_the_header() {
        assert_eq!(table(&["ID", "NAME"], &[]), "ID  NAME\n");
    }

    #[test]
    fn truncate_by_chars() {
        assert_eq!(truncate("hello", 5), "hello");
        assert_eq!(truncate("hello world", 6), "hello…");
        assert_eq!(truncate("héllo wörld", 3), "hé…");
    }

    #[test]
    fn one_line_collapses_whitespace() {
        assert_eq!(one_line("  a\n\tb   c "), "a b c");
    }

    #[test]
    fn strip_tags_and_entities() {
        assert_eq!(
            strip_tags("<p>Fish &amp; <mark>chips</mark> &lt;3</p>"),
            "Fish & chips <3"
        );
    }

    #[test]
    fn html_becomes_markdown() {
        let t = html_to_text(
            "<h1>Title</h1><p>Some <strong>bold</strong> text.</p><p></p><p></p><ul><li>one</li></ul>",
        );
        assert!(t.starts_with("# Title"), "{t}");
        assert!(t.contains("**bold**"), "{t}");
        assert!(t.contains("one"), "{t}");
        assert!(!t.contains("\n\n\n"), "{t}");
    }

    #[test]
    fn missing_date_is_a_dash() {
        assert_eq!(date(None), "-");
        assert_eq!(date(Some(0)).len(), "1970-01-01 00:00".len());
    }
}
