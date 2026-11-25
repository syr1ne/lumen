//! Inboxes, lists, smart folders and public list pages.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use lumen_db::{
    SortOrder,
    collections::{
        FeedList, Inbox, InboxPatch, ListFeedsPatch, ListInput, NewInbox, SmartFolder,
        SmartFolderInput,
    },
    entries::EntryQuery,
};
use lumen_types::{EntrySummary, InboxItem};
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
};

// ── Inboxes ─────────────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/inboxes", tag = "collections", responses((status = 200, body = Vec<Inbox>)))]
pub async fn list_inboxes(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<Vec<Inbox>>> {
    Ok(Json(s.engine.db().inboxes(u.id).await?))
}

#[utoipa::path(post, path = "/api/inboxes", tag = "collections", request_body = NewInbox,
    responses((status = 201, body = Inbox), (status = 409, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn create_inbox(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(n): Json<NewInbox>,
) -> ApiResult<(StatusCode, Json<Inbox>)> {
    let inbox = s.engine.db().create_inbox(u.id, &n).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok((StatusCode::CREATED, Json(inbox)))
}

#[utoipa::path(patch, path = "/api/inboxes/{id}", tag = "collections", params(("id" = i64, Path)), request_body = InboxPatch,
    responses((status = 200, body = Inbox), (status = 404, body = ErrorBody)))]
pub async fn update_inbox(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(p): Json<InboxPatch>,
) -> ApiResult<Json<Inbox>> {
    u.owns(&s, "inboxes", id).await?;
    let inbox = s.engine.db().update_inbox(id, &p).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok(Json(inbox))
}

/// Replace the webhook secret (the old one stops working immediately).
#[utoipa::path(post, path = "/api/inboxes/{id}/secret", tag = "collections", params(("id" = i64, Path)),
    responses((status = 200, body = Inbox), (status = 404, body = ErrorBody)))]
pub async fn rotate_inbox_secret(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Inbox>> {
    u.owns(&s, "inboxes", id).await?;
    Ok(Json(s.engine.db().rotate_inbox_secret(id).await?))
}

/// Delete an inbox and every entry in it.
#[utoipa::path(delete, path = "/api/inboxes/{id}", tag = "collections", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_inbox(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "inboxes", id).await?;
    s.engine.db().delete_inbox(id).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct Received {
    /// Ids of entries that were new (repeated guids update in place).
    inserted: Vec<i64>,
}

#[derive(serde::Deserialize, ToSchema)]
#[serde(untagged)]
pub enum InboxPayload {
    One(Box<InboxItem>),
    Many(Vec<InboxItem>),
}

/// Push entries into an inbox. Send the inbox's secret in `X-Lumen-Secret`
/// (or `Authorization: Bearer …`). The body is one item or an array of up to
/// 100. This is the one endpoint meant to be reachable from other services.
#[utoipa::path(post, path = "/api/inboxes/{id}/webhook", tag = "collections", params(("id" = String, Path, description = "The inbox handle")),
    request_body = InboxItem,
    responses((status = 200, body = Received), (status = 401, body = ErrorBody), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn inbox_webhook(
    State(s): State<AppState>,
    Path(handle): Path<String>,
    headers: HeaderMap,
    Json(body): Json<InboxPayload>,
) -> ApiResult<Json<Received>> {
    let secret = headers
        .get("x-lumen-secret")
        .and_then(|v| v.to_str().ok())
        .map(String::from)
        .or_else(|| {
            headers
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .map(String::from)
        })
        .unwrap_or_default();
    let items = match body {
        InboxPayload::One(i) => vec![*i],
        InboxPayload::Many(v) => v,
    };
    let inserted = match s.engine.receive_inbox_items(&handle, &secret, &items).await {
        // Don't reveal which handles exist to callers without the secret.
        Err(lumen_core::EngineError::Db(lumen_db::DbError::NotFound)) => {
            return Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "wrong or missing secret",
            ));
        }
        r => r?,
    };
    Ok(Json(Received { inserted }))
}

/// Delete an inbox entry (feed entries can't be deleted; hide them with a rule).
#[utoipa::path(delete, path = "/api/entries/{id}", tag = "entries", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn delete_entry(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "entries", id).await?;
    s.engine.db().delete_inbox_entry(id).await?;
    u.emit(&s, lumen_core::Event::UnreadChanged);
    Ok(StatusCode::NO_CONTENT)
}

// ── Lists ───────────────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/lists", tag = "collections", responses((status = 200, body = Vec<FeedList>)))]
pub async fn list_lists(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<Vec<FeedList>>> {
    Ok(Json(s.engine.db().lists(u.id).await?))
}

#[utoipa::path(post, path = "/api/lists", tag = "collections", request_body = ListInput,
    responses((status = 201, body = FeedList), (status = 409, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn create_list(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(l): Json<ListInput>,
) -> ApiResult<(StatusCode, Json<FeedList>)> {
    let list = s.engine.db().create_list(u.id, &l).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok((StatusCode::CREATED, Json(list)))
}

#[utoipa::path(get, path = "/api/lists/{id}", tag = "collections", params(("id" = i64, Path)),
    responses((status = 200, body = FeedList), (status = 404, body = ErrorBody)))]
pub async fn get_list(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<FeedList>> {
    u.owns(&s, "lists", id).await?;
    Ok(Json(s.engine.db().list(id).await?))
}

#[utoipa::path(put, path = "/api/lists/{id}", tag = "collections", params(("id" = i64, Path)), request_body = ListInput,
    responses((status = 200, body = FeedList), (status = 404, body = ErrorBody), (status = 409, body = ErrorBody)))]
pub async fn update_list(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(l): Json<ListInput>,
) -> ApiResult<Json<FeedList>> {
    u.owns(&s, "lists", id).await?;
    let list = s.engine.db().update_list(id, &l).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok(Json(list))
}

/// Add or remove feeds.
#[utoipa::path(post, path = "/api/lists/{id}/feeds", tag = "collections", params(("id" = i64, Path)), request_body = ListFeedsPatch,
    responses((status = 200, body = FeedList), (status = 404, body = ErrorBody)))]
pub async fn patch_list_feeds(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(p): Json<ListFeedsPatch>,
) -> ApiResult<Json<FeedList>> {
    u.owns(&s, "lists", id).await?;
    let list = s.engine.db().patch_list_feeds(id, &p).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok(Json(list))
}

#[utoipa::path(delete, path = "/api/lists/{id}", tag = "collections", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_list(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "lists", id).await?;
    s.engine.db().delete_list(id).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok(StatusCode::NO_CONTENT)
}

// ── Smart folders ───────────────────────────────────────────────────────────

#[utoipa::path(get, path = "/api/smart-folders", tag = "collections", responses((status = 200, body = Vec<SmartFolder>)))]
pub async fn list_smart(
    State(s): State<AppState>,
    u: CurrentUser,
) -> ApiResult<Json<Vec<SmartFolder>>> {
    Ok(Json(s.engine.db().smart_folders(u.id).await?))
}

#[utoipa::path(post, path = "/api/smart-folders", tag = "collections", request_body = SmartFolderInput,
    responses((status = 201, body = SmartFolder), (status = 422, body = ErrorBody)))]
pub async fn create_smart(
    State(s): State<AppState>,
    u: CurrentUser,
    Json(i): Json<SmartFolderInput>,
) -> ApiResult<(StatusCode, Json<SmartFolder>)> {
    validate_smart(&i)?;
    let f = s.engine.db().create_smart_folder(u.id, &i).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok((StatusCode::CREATED, Json(f)))
}

#[utoipa::path(put, path = "/api/smart-folders/{id}", tag = "collections", params(("id" = i64, Path)), request_body = SmartFolderInput,
    responses((status = 200, body = SmartFolder), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn update_smart(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(i): Json<SmartFolderInput>,
) -> ApiResult<Json<SmartFolder>> {
    validate_smart(&i)?;
    u.owns(&s, "smart_folders", id).await?;
    let f = s.engine.db().update_smart_folder(id, &i).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok(Json(f))
}

#[utoipa::path(delete, path = "/api/smart-folders/{id}", tag = "collections", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_smart(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    u.owns(&s, "smart_folders", id).await?;
    s.engine.db().delete_smart_folder(id).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok(StatusCode::NO_CONTENT)
}

fn validate_smart(i: &SmartFolderInput) -> ApiResult<()> {
    lumen_core::rules::validate(&lumen_db::rules::RuleInput {
        name: i.name.clone(),
        conditions: i.query.conditions.clone(),
        // Smart folders don't act; a placeholder keeps the validator happy.
        operations: vec![lumen_types::Operation::Star],
        ..Default::default()
    })
    .map_err(|e| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", e))
}

// ── Public list pages ───────────────────────────────────────────────────────

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn rfc2822(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.to_rfc2822())
        .unwrap_or_default()
}

fn short_date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%e %b %Y").to_string().trim().to_string())
        .unwrap_or_default()
}

fn rfc3339(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.to_rfc3339())
        .unwrap_or_default()
}

async fn public_entries(s: &AppState, owner: i64, list: &FeedList) -> ApiResult<Vec<EntrySummary>> {
    let page = s
        .engine
        .db()
        .list_entries(
            owner,
            &EntryQuery {
                list_id: Some(list.id),
                sort: SortOrder::Newest,
                limit: Some(50),
                ..Default::default()
            },
        )
        .await?;
    Ok(page.entries)
}

/// A public list: `/public/lists/{slug}` (HTML), `.rss`, `.json` (JSON Feed)
/// or `.opml`. Only lists marked public are served; read-only.
pub async fn public_list(
    State(s): State<AppState>,
    Path(file): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (slug, ext) = match file.rsplit_once('.') {
        Some((slug, ext @ ("rss" | "json" | "opml"))) => (slug.to_string(), ext),
        _ => (file.clone(), "html"),
    };
    let list = s.engine.db().public_list(&slug).await?;
    let owner = s
        .engine
        .db()
        .owner_of("lists", list.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("localhost");
    let base = format!("http://{host}/public/lists/{slug}");
    let tree = s.engine.db().tree(owner).await?;
    let mut feed_names = std::collections::HashMap::new();
    let mut feeds = vec![];
    fn walk(nodes: &[lumen_db::FolderNode], out: &mut Vec<lumen_db::Feed>) {
        for n in nodes {
            out.extend(n.feeds.iter().map(|f| f.feed.clone()));
            walk(&n.children, out);
        }
    }
    let mut all: Vec<lumen_db::Feed> = tree.feeds.iter().map(|f| f.feed.clone()).collect();
    walk(&tree.folders, &mut all);
    for f in all.into_iter().filter(|f| list.feed_ids.contains(&f.id)) {
        feed_names.insert(f.id, f.display_title().to_string());
        feeds.push(f);
    }
    if ext == "opml" {
        let mut body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\"><head><title>{}</title></head><body>\n",
            esc(&list.title)
        );
        for f in &feeds {
            body.push_str(&format!(
                "<outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\"{2}/>\n",
                esc(f.display_title()),
                esc(&f.url),
                f.site_url
                    .as_deref()
                    .map(|u| format!(" htmlUrl=\"{}\"", esc(u)))
                    .unwrap_or_default()
            ));
        }
        body.push_str("</body></opml>\n");
        return Ok(([(header::CONTENT_TYPE, "text/x-opml; charset=utf-8")], body).into_response());
    }
    let entries = public_entries(&s, owner, &list).await?;
    match ext {
        "rss" => {
            let mut body = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\"><channel><title>{}</title><link>{}</link><description>{}</description>\n",
                esc(&list.title),
                esc(&base),
                esc(list.description.as_deref().unwrap_or(""))
            );
            for e in &entries {
                body.push_str(&format!(
                    "<item><guid isPermaLink=\"false\">lumen-{}</guid><title>{}</title>{}<description>{}</description>{}<source>{}</source></item>\n",
                    e.id,
                    esc(e.title.as_deref().unwrap_or("Untitled")),
                    e.url.as_deref().map(|u| format!("<link>{}</link>", esc(u))).unwrap_or_default(),
                    esc(e.description.as_deref().unwrap_or("")),
                    e.published_at.map(|t| format!("<pubDate>{}</pubDate>", rfc2822(t))).unwrap_or_default(),
                    esc(e.feed_id.and_then(|f| feed_names.get(&f)).map(String::as_str).unwrap_or("")),
                ));
            }
            body.push_str("</channel></rss>\n");
            Ok((
                [(header::CONTENT_TYPE, "application/rss+xml; charset=utf-8")],
                body,
            )
                .into_response())
        }
        "json" => {
            let items: Vec<serde_json::Value> = entries
                .iter()
                .map(|e| {
                    serde_json::json!({
                        "id": format!("lumen-{}", e.id),
                        "url": e.url,
                        "title": e.title,
                        "summary": e.description,
                        "date_published": e.published_at.map(rfc3339),
                        "authors": e.author.as_ref().map(|a| vec![serde_json::json!({"name": a})]),
                    })
                })
                .collect();
            Ok(Json(serde_json::json!({
                "version": "https://jsonfeed.org/version/1.1",
                "title": list.title,
                "home_page_url": base,
                "feed_url": format!("{base}.json"),
                "description": list.description,
                "items": items,
            }))
            .into_response())
        }
        _ => Ok(Html(public_html(&list, &entries, &feeds, &feed_names, &base)).into_response()),
    }
}

fn public_html(
    list: &FeedList,
    entries: &[EntrySummary],
    feeds: &[lumen_db::Feed],
    names: &std::collections::HashMap<i64, String>,
    base: &str,
) -> String {
    let desc = list
        .description
        .as_deref()
        .unwrap_or("A list of feeds shared from Lumen.");
    let mut items = String::new();
    for e in entries {
        let title = esc(e.title.as_deref().unwrap_or("Untitled"));
        let title = match &e.url {
            Some(u) if u.starts_with("http") => format!(
                "<a href=\"{}\" rel=\"noopener nofollow\">{title}</a>",
                esc(u)
            ),
            _ => title,
        };
        items.push_str(&format!(
            "<li><h2>{title}</h2><p class=\"meta\">{}{}</p>{}</li>",
            esc(e
                .feed_id
                .and_then(|f| names.get(&f))
                .map(String::as_str)
                .unwrap_or("")),
            e.published_at
                .map(|t| format!(" · {}", short_date(t)))
                .unwrap_or_default(),
            e.description
                .as_deref()
                .map(|d| format!("<p>{}</p>", esc(d)))
                .unwrap_or_default(),
        ));
    }
    let feed_list: String = feeds
        .iter()
        .map(|f| {
            format!(
                "<li><a href=\"{}\" rel=\"noopener nofollow\">{}</a></li>",
                esc(&f.url),
                esc(f.display_title())
            )
        })
        .collect();
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title}</title><meta name="description" content="{desc}">
<meta property="og:type" content="website"><meta property="og:title" content="{title}"><meta property="og:description" content="{desc}">
{image}<link rel="alternate" type="application/rss+xml" title="{title}" href="{base}.rss">
<link rel="alternate" type="application/feed+json" title="{title}" href="{base}.json">
<style>
:root{{color-scheme:light dark;--bg:#f6f5f1;--ink:#1c1b19;--ink2:#6f6a61;--line:#e2ded5;--accent:#0b7560}}
@media (prefers-color-scheme:dark){{:root{{--bg:#121211;--ink:#ecebe6;--ink2:#908b82;--line:#2a2926;--accent:#45cfac}}}}
body{{margin:0;background:var(--bg);color:var(--ink);font:16px/1.55 ui-sans-serif,system-ui,sans-serif}}
main{{max-width:720px;margin:0 auto;padding:40px 18px 80px}}h1{{margin:0;font-size:30px}}a{{color:var(--accent)}}
.lead{{color:var(--ink2)}}.links{{display:flex;gap:14px;font-size:14px;margin:12px 0 28px}}
ul{{list-style:none;padding:0;margin:0}}li{{padding:14px 0;border-bottom:1px solid var(--line)}}h2{{font-size:17px;margin:0}}
.meta{{margin:2px 0;font-size:13px;color:var(--ink2)}}details{{margin-top:32px;color:var(--ink2);font-size:14px}}footer{{margin-top:40px;font-size:13px;color:var(--ink2)}}
</style></head><body><main>
<h1>{title}</h1><p class="lead">{desc}</p>
<p class="links"><a href="{base}.rss">RSS</a><a href="{base}.json">JSON Feed</a><a href="{base}.opml">OPML ({n} feeds)</a></p>
<ul>{items}</ul>
<details><summary>Feeds in this list</summary><ul>{feed_list}</ul></details>
<footer>Shared read-only from Lumen.</footer>
</main></body></html>"#,
        title = esc(&list.title),
        desc = esc(desc),
        image = list
            .image
            .as_deref()
            .map(|i| format!("<meta property=\"og:image\" content=\"{}\">", esc(i)))
            .unwrap_or_default(),
        base = esc(base),
        n = feeds.len(),
    )
}

/// Set up (or remove, with `imap: null`) an inbox's mailbox.
#[utoipa::path(put, path = "/api/inboxes/{id}/imap", tag = "collections", params(("id" = i64, Path)), request_body = lumen_types::ImapInput,
    responses((status = 200, body = Inbox), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn set_inbox_imap(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
    Json(i): Json<lumen_types::ImapInput>,
) -> ApiResult<Json<Inbox>> {
    u.owns(&s, "inboxes", id).await?;
    let inbox = s.engine.set_inbox_imap(id, &i).await?;
    u.emit(&s, lumen_core::Event::CollectionsChanged);
    Ok(Json(inbox))
}

#[derive(Serialize, ToSchema)]
pub struct MailChecked {
    added: usize,
}

/// Check an inbox's mailbox now.
#[utoipa::path(post, path = "/api/inboxes/{id}/imap/check", tag = "collections", params(("id" = i64, Path)),
    responses((status = 200, body = MailChecked), (status = 404, body = ErrorBody), (status = 422, body = ErrorBody)))]
pub async fn check_inbox_mail(
    State(s): State<AppState>,
    u: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<MailChecked>> {
    u.owns(&s, "inboxes", id).await?;
    Ok(Json(MailChecked {
        added: s.engine.check_inbox_mail(id).await?,
    }))
}
