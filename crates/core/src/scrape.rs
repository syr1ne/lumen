//! "HTML to RSS": turn a web page into feed entries with CSS selectors.

use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use lumen_db::NewEntry;
use lumen_types::ScrapeConfig;
use scraper::{ElementRef, Html, Selector};
use url::Url;

use crate::{
    parse::ParsedFeed,
    sanitize::{collapse_ws, html_to_text, sanitize_html, truncate},
};

/// Items taken from one page at most.
const MAX_ITEMS: usize = 200;

fn decode(body: &[u8], content_type: Option<&str>, label: &str) -> String {
    let from_label = |l: &str| encoding_rs::Encoding::for_label(l.trim().as_bytes());
    let declared = (!label.trim().is_empty())
        .then(|| from_label(label))
        .flatten()
        .or_else(|| {
            content_type
                .and_then(|ct| ct.split("charset=").nth(1))
                .and_then(|c| from_label(c.split(';').next().unwrap_or(c).trim_matches('"')))
        })
        .or_else(|| {
            // <meta charset="…"> near the top.
            let head = String::from_utf8_lossy(&body[..body.len().min(4096)]).to_ascii_lowercase();
            let i = head.find("charset=")?;
            let rest = head[i + 8..].trim_start_matches(['"', '\'']);
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(rest.len());
            from_label(&rest[..end])
        })
        .unwrap_or(encoding_rs::UTF_8);
    declared.decode(body).0.into_owned()
}

fn selector(s: &str, what: &str) -> Result<Option<Selector>, String> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    Selector::parse(s.trim())
        .map(Some)
        .map_err(|e| format!("the {what} selector “{s}” isn't valid CSS: {e}"))
}

fn pick(item: ElementRef, sel: &Option<Selector>, attr: &str) -> Option<String> {
    let el = match sel {
        Some(s) => item.select(s).next()?,
        None => item,
    };
    let v = if attr.trim().is_empty() {
        collapse_ws(&el.text().collect::<Vec<_>>().join(" "))
    } else {
        el.value().attr(attr.trim())?.trim().to_string()
    };
    (!v.is_empty()).then_some(v)
}

/// Dates in common formats: RFC 3339, RFC 2822, `2026-01-02 03:04`,
/// `2026-01-02`, `02/01/2026`… (assumed UTC).
pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.timestamp_millis());
    }
    if let Ok(d) = DateTime::parse_from_rfc2822(s) {
        return Some(d.timestamp_millis());
    }
    for f in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M:%S",
        "%Y/%m/%d %H:%M",
    ] {
        if let Ok(d) = NaiveDateTime::parse_from_str(s, f) {
            return Some(Utc.from_utc_datetime(&d).timestamp_millis());
        }
    }
    for f in [
        "%Y-%m-%d",
        "%Y/%m/%d",
        "%d.%m.%Y",
        "%B %d, %Y",
        "%b %d, %Y",
        "%d %B %Y",
        "%d %b %Y",
    ] {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            return Some(
                Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0)?)
                    .timestamp_millis(),
            );
        }
    }
    None
}

/// Run a scrape configuration over a page.
pub fn scrape(
    body: &[u8],
    content_type: Option<&str>,
    page_url: &str,
    cfg: &ScrapeConfig,
) -> Result<ParsedFeed, String> {
    let item_sel = selector(&cfg.item, "item")?.ok_or("set a selector for the items")?;
    let title_sel = selector(&cfg.title, "title")?;
    let link_sel = selector(&cfg.link, "link")?;
    let desc_sel = selector(&cfg.description, "description")?;
    let date_sel = selector(&cfg.date, "date")?;
    let content_sel = selector(&cfg.content, "content")?;
    let html = decode(body, content_type, &cfg.encoding);
    let doc = Html::parse_document(&html);
    let base = Url::parse(page_url).ok();
    let page_title = Selector::parse("title")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(|t| collapse_ws(&t.text().collect::<String>()))
        .filter(|t| !t.is_empty());
    let mut entries = vec![];
    for item in doc.select(&item_sel).take(MAX_ITEMS) {
        let title = pick(item, &title_sel, &cfg.title_attr).map(|t| truncate(&t, 300));
        let link_attr = if cfg.link_attr.trim().is_empty() {
            "href"
        } else {
            cfg.link_attr.as_str()
        };
        let url = pick(item, &link_sel, link_attr)
            .and_then(|l| match &base {
                Some(b) => b.join(&l).ok().map(|u| u.to_string()),
                None => Url::parse(&l).ok().map(|u| u.to_string()),
            })
            .filter(|u| u.starts_with("http"));
        let description = pick(item, &desc_sel, &cfg.description_attr)
            .filter(|_| desc_sel.is_some() || !cfg.description_attr.is_empty())
            .map(|d| truncate(&html_to_text(&d), 500));
        let published_at = pick(item, &date_sel, &cfg.date_attr)
            .filter(|_| date_sel.is_some() || !cfg.date_attr.is_empty())
            .and_then(|d| parse_date(&d));
        let content_html = content_sel
            .as_ref()
            .and_then(|s| item.select(s).next())
            .map(|el| sanitize_html(&el.inner_html(), base.as_ref()));
        if title.is_none() && url.is_none() {
            continue;
        }
        let guid = url.clone().unwrap_or_else(|| {
            format!(
                "scrape:{}",
                lumen_db::entries::dedupe_hash(None, title.as_deref())
            )
        });
        entries.push(NewEntry {
            guid,
            url,
            title,
            description,
            content_html,
            published_at,
            ..Default::default()
        });
    }
    if entries.is_empty() {
        return Err(
            "no items matched; check the item selector (it must match each entry's element)".into(),
        );
    }
    Ok(ParsedFeed {
        title: page_title,
        site_url: Some(page_url.to_string()),
        description: None,
        image: None,
        language: None,
        ttl: None,
        websub_hub: None,
        websub_self: None,
        entries,
    })
}

impl crate::Engine {
    /// Fetch a page and show what a scrape configuration would produce.
    pub async fn scrape_preview(
        &self,
        url: &str,
        cfg: &ScrapeConfig,
    ) -> crate::EngineResult<lumen_types::ScrapePreview> {
        let u = crate::discover::normalize_input(url)
            .map_err(|e| crate::EngineError::Invalid(e.to_string()))?;
        let (_, client) = self.client().await?;
        let crate::fetch::FetchOutcome::Fetched(f) =
            crate::fetch::fetch(&client, u.as_str(), None, None).await?
        else {
            return Err(crate::EngineError::Invalid(
                "the page answered 304 to a plain request".into(),
            ));
        };
        let cfg = cfg.clone();
        let parsed = tokio::task::spawn_blocking(move || {
            scrape(&f.body, f.content_type.as_deref(), &f.final_url, &cfg)
        })
        .await
        .map_err(|e| crate::EngineError::Other(e.into()))?
        .map_err(crate::EngineError::Invalid)?;
        Ok(lumen_types::ScrapePreview {
            title: parsed.title,
            items: parsed
                .entries
                .into_iter()
                .take(30)
                .map(|e| lumen_types::PreviewEntry {
                    title: e.title,
                    url: e.url,
                    published_at: e.published_at,
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><head><title>Blog news</title></head><body>
        <ul class="posts">
          <li class="post"><a class="t" href="/p/1">First <b>post</b></a><time datetime="2026-01-02T10:00:00Z">Jan 2</time><p class="sum">Hello <i>there</i></p></li>
          <li class="post"><a class="t" href="https://other.test/2">Second</a><span class="d">2026-01-01</span></li>
          <li class="post"><span>no link or title selector match</span></li>
        </ul></body></html>"#;

    fn cfg() -> ScrapeConfig {
        ScrapeConfig {
            item: "li.post".into(),
            title: "a.t".into(),
            link: "a.t".into(),
            description: "p.sum".into(),
            date: "time".into(),
            date_attr: "datetime".into(),
            ..Default::default()
        }
    }

    #[test]
    fn scrapes_items() {
        let f = scrape(
            PAGE.as_bytes(),
            Some("text/html"),
            "https://blog.test/news",
            &cfg(),
        )
        .unwrap();
        assert_eq!(f.title.as_deref(), Some("Blog news"));
        assert_eq!(
            f.entries.len(),
            2,
            "items without title and link are skipped"
        );
        let a = &f.entries[0];
        assert_eq!(a.title.as_deref(), Some("First post"));
        assert_eq!(a.url.as_deref(), Some("https://blog.test/p/1"));
        assert_eq!(a.description.as_deref(), Some("Hello there"));
        assert_eq!(a.published_at, Some(1_767_348_000_000));
        assert_eq!(f.entries[1].url.as_deref(), Some("https://other.test/2"));
        assert_eq!(
            f.entries[1].published_at, None,
            "the date selector doesn't match the second item"
        );
    }

    #[test]
    fn errors_are_helpful() {
        let bad = ScrapeConfig {
            item: "li[".into(),
            ..Default::default()
        };
        assert!(
            scrape(PAGE.as_bytes(), None, "https://x.test", &bad)
                .unwrap_err()
                .contains("isn't valid CSS")
        );
        let none = ScrapeConfig {
            item: "article".into(),
            ..Default::default()
        };
        assert!(
            scrape(PAGE.as_bytes(), None, "https://x.test", &none)
                .unwrap_err()
                .contains("no items")
        );
    }

    #[test]
    fn decodes_declared_charsets() {
        let (bytes, _, _) = encoding_rs::SHIFT_JIS
            .encode("<li class='post'><a class='t' href='/a'>日本語</a></li>");
        let f = scrape(
            &bytes,
            Some("text/html; charset=shift_jis"),
            "https://x.test",
            &cfg(),
        )
        .unwrap();
        assert_eq!(f.entries[0].title.as_deref(), Some("日本語"));
        assert_eq!(parse_date("March 5, 2026"), Some(1_772_668_800_000));
    }
}
