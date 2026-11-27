//! Lists: your collections of feeds, each with its own timeline
//! (`GET /api/v1/entries?list_id=…`) and an optional public link. Every route
//! acts on the signed-in user's lists only; anyone else's list is 404.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use lumen_store::{List, ListPatch, NewList, StoreError, lists::MAX_FEEDS_PER_LIST};
use serde::Deserialize;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult, ErrorBody},
    events::Event,
    library::double_option,
};

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewListBody {
    /// 1 to 200 characters.
    pub title: String,
    /// At most 2000 characters.
    #[serde(default)]
    pub description: String,
    /// 0 articles, 1 social, 2 pictures, 3 videos, 4 audio, 5 notifications.
    #[serde(default)]
    pub view_type: i16,
    /// Whether the public link works (default false).
    #[serde(default)]
    pub is_public: bool,
    /// A picture for the public page and its feeds: an `https` address.
    pub image_url: Option<String>,
}

/// A partial update; a missing field is left as it is.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ListPatchBody {
    pub title: Option<String>,
    pub description: Option<String>,
    pub view_type: Option<i16>,
    /// Turn the public link on or off.
    pub is_public: Option<bool>,
    /// Position among your lists.
    pub sort_order: Option<f64>,
    /// A picture for the public page (`https`); `null` or `""` removes it.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub image_url: Option<Option<String>>,
}

/// The address a list's owner chooses for its public page.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ListAddress {
    /// 3 to 40 lower-case letters, digits and single hyphens, not starting
    /// or ending with one (upper case is lowered); some words are reserved.
    /// `null` or `""` removes it (the random link keeps working).
    pub slug: Option<String>,
}

/// Longest list picture address, in characters.
pub const MAX_IMAGE_URL: usize = 2000;
/// Shortest and longest chosen address.
pub const ADDRESS_CHARS: std::ops::RangeInclusive<usize> = 3..=40;
/// Addresses nobody can choose: they would look official or clash with
/// pages and files the server has or may have.
pub const RESERVED_ADDRESSES: &[&str] = &[
    "about",
    "account",
    "admin",
    "administrator",
    "api",
    "app",
    "assets",
    "atom",
    "edit",
    "feed",
    "feeds",
    "help",
    "home",
    "index",
    "json",
    "list",
    "lists",
    "login",
    "logout",
    "lumen",
    "new",
    "null",
    "official",
    "opml",
    "privacy",
    "public",
    "root",
    "rss",
    "security",
    "settings",
    "signin",
    "signup",
    "static",
    "support",
    "system",
    "terms",
    "undefined",
    "user",
    "users",
    "www",
];

/// Why a chosen address can't be used, or the address as stored (lower
/// case, trimmed).
pub fn check_address(input: &str) -> Result<String, &'static str> {
    let slug = input.trim().to_ascii_lowercase();
    if !ADDRESS_CHARS.contains(&slug.chars().count()) {
        return Err("an address is 3 to 40 characters long");
    }
    if !slug
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("an address can only have letters a to z, digits and hyphens");
    }
    if slug.starts_with('-') || slug.ends_with('-') || slug.contains("--") {
        return Err("an address can't start or end with a hyphen, or have two in a row");
    }
    if RESERVED_ADDRESSES.contains(&slug.as_str()) {
        return Err("that address is reserved");
    }
    Ok(slug)
}

/// Whether `slug` could be a list's public address, random or chosen
/// (any case); anything else is "not found" without a database lookup.
pub fn plausible_address(slug: &str) -> bool {
    plausible_slug(slug) || check_address(slug).is_ok_and(|s| s.len() == slug.len())
}

/// A list picture: blank means none; otherwise an `https` address.
fn check_image(input: Option<&str>) -> ApiResult<Option<String>> {
    let Some(raw) = input.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if raw.chars().count() > MAX_IMAGE_URL {
        return Err(ApiError::invalid(format!(
            "a picture address can be at most {MAX_IMAGE_URL} characters"
        )));
    }
    match url::Url::parse(raw) {
        Ok(u) if u.scheme() == "https" && u.host().is_some() => Ok(Some(u.to_string())),
        _ => Err(ApiError::invalid(
            "the picture needs an https address (https://…)",
        )),
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ListFeeds {
    /// Feed ids (a subscription's `feed_id`).
    pub feed_ids: Vec<i64>,
}

/// A new share slug: 16 random bytes, URL-safe base64 (22 characters).
pub fn new_slug() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the OS random number generator works");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Whether `slug` could be one [`new_slug`] made; anything else is answered
/// "not found" without a database lookup.
pub fn plausible_slug(slug: &str) -> bool {
    slug.len() == 22
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn check_ids(ids: &[i64]) -> ApiResult<()> {
    if ids.len() as i64 > MAX_FEEDS_PER_LIST {
        return Err(ApiError::invalid(format!(
            "at most {MAX_FEEDS_PER_LIST} feeds at once"
        )));
    }
    Ok(())
}

/// Your lists, in order.
#[utoipa::path(get, path = "/api/v1/lists", tag = "lists",
    responses((status = 200, body = Vec<List>)))]
pub async fn list_lists(State(s): State<AppState>, me: CurrentUser) -> ApiResult<Json<Vec<List>>> {
    Ok(Json(s.store.lists(me.id).await?))
}

/// Create a list. It starts private, unless `is_public` is set.
#[utoipa::path(post, path = "/api/v1/lists", tag = "lists", request_body = NewListBody,
    responses((status = 201, body = List), (status = 422, body = ErrorBody)))]
pub async fn create_list(
    State(s): State<AppState>,
    me: CurrentUser,
    Json(body): Json<NewListBody>,
) -> ApiResult<(StatusCode, Json<List>)> {
    let new = NewList {
        title: body.title,
        description: body.description,
        view_type: body.view_type,
        is_public: body.is_public,
        image_url: check_image(body.image_url.as_deref())?,
    };
    // A slug collision is practically impossible; retry anyway.
    let mut attempt = 0;
    let list = loop {
        match s.store.create_list(me.id, &new, &new_slug()).await {
            Err(StoreError::Conflict(_)) if attempt < 3 => attempt += 1,
            other => break other?,
        }
    };
    s.events.send(me.id, Event::LibraryChanged);
    Ok((StatusCode::CREATED, Json(list)))
}

#[utoipa::path(get, path = "/api/v1/lists/{id}", tag = "lists", params(("id" = i64, Path)),
    responses((status = 200, body = List), (status = 404, body = ErrorBody)))]
pub async fn get_list(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<List>> {
    Ok(Json(s.store.list(me.id, id).await?))
}

/// Rename, describe, reorder, picture, or make a list public or private.
#[utoipa::path(patch, path = "/api/v1/lists/{id}", tag = "lists", params(("id" = i64, Path)),
    request_body = ListPatchBody,
    responses((status = 200, body = List), (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody)))]
pub async fn update_list(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<ListPatchBody>,
) -> ApiResult<Json<List>> {
    let patch = ListPatch {
        title: body.title,
        description: body.description,
        view_type: body.view_type,
        is_public: body.is_public,
        sort_order: body.sort_order,
        image_url: body
            .image_url
            .map(|url| check_image(url.as_deref()))
            .transpose()?,
    };
    let list = s.store.update_list(me.id, id, &patch).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(Json(list))
}

/// Delete a list. Its feeds and your subscriptions stay.
#[utoipa::path(delete, path = "/api/v1/lists/{id}", tag = "lists", params(("id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn delete_list(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    s.store.delete_list(me.id, id).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(StatusCode::NO_CONTENT)
}

/// Give the list a new public link; the old one stops working at once.
#[utoipa::path(post, path = "/api/v1/lists/{id}/slug", tag = "lists",
    params(("id" = i64, Path)),
    responses((status = 200, body = List), (status = 404, body = ErrorBody)))]
pub async fn regenerate_slug(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<List>> {
    let mut attempt = 0;
    let list = loop {
        match s.store.set_list_slug(me.id, id, &new_slug()).await {
            Err(StoreError::Conflict(_)) if attempt < 3 => attempt += 1,
            other => break other?,
        }
    };
    s.events.send(me.id, Event::LibraryChanged);
    Ok(Json(list))
}

/// Choose the list's public address (`/l/{slug}`), or remove it with
/// `null`. The random link keeps working; a previous chosen address stops
/// working at once. 409 when another list has it.
#[utoipa::path(put, path = "/api/v1/lists/{id}/address", tag = "lists",
    params(("id" = i64, Path)), request_body = ListAddress,
    responses((status = 200, body = List), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Another list has this address"),
        (status = 422, body = ErrorBody)))]
pub async fn set_address(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<ListAddress>,
) -> ApiResult<Json<List>> {
    let slug = match body
        .slug
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(check_address(raw).map_err(ApiError::invalid)?),
        None => None,
    };
    let list = match s
        .store
        .set_list_custom_slug(me.id, id, slug.as_deref())
        .await
    {
        Err(StoreError::Conflict(_)) => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "address_taken",
                "another list already has this address",
            ));
        }
        other => other?,
    };
    s.events.send(me.id, Event::LibraryChanged);
    Ok(Json(list))
}

/// Add feeds to the end of a list. Each must be a feed you follow; feeds
/// already in the list are skipped.
#[utoipa::path(post, path = "/api/v1/lists/{id}/feeds", tag = "lists",
    params(("id" = i64, Path)), request_body = ListFeeds,
    responses((status = 200, body = List), (status = 404, body = ErrorBody),
        (status = 422, body = ErrorBody, description = "A feed you don't follow, or the list is full")))]
pub async fn add_feeds(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<ListFeeds>,
) -> ApiResult<Json<List>> {
    check_ids(&body.feed_ids)?;
    let list = s.store.add_list_feeds(me.id, id, &body.feed_ids).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(Json(list))
}

/// Take a feed out of a list (your subscription stays).
#[utoipa::path(delete, path = "/api/v1/lists/{id}/feeds/{feed_id}", tag = "lists",
    params(("id" = i64, Path), ("feed_id" = i64, Path)),
    responses((status = 204), (status = 404, body = ErrorBody)))]
pub async fn remove_feed(
    State(s): State<AppState>,
    me: CurrentUser,
    Path((id, feed_id)): Path<(i64, i64)>,
) -> ApiResult<StatusCode> {
    s.store.remove_list_feed(me.id, id, feed_id).await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(StatusCode::NO_CONTENT)
}

/// Reorder a list's feeds: the feeds named come first, in that order; the
/// rest follow as they were. Ids not in the list are ignored.
#[utoipa::path(put, path = "/api/v1/lists/{id}/feeds/order", tag = "lists",
    params(("id" = i64, Path)), request_body = ListFeeds,
    responses((status = 200, body = List), (status = 404, body = ErrorBody)))]
pub async fn reorder_feeds(
    State(s): State<AppState>,
    me: CurrentUser,
    Path(id): Path<i64>,
    Json(body): Json<ListFeeds>,
) -> ApiResult<Json<List>> {
    check_ids(&body.feed_ids)?;
    let list = s
        .store
        .reorder_list_feeds(me.id, id, &body.feed_ids)
        .await?;
    s.events.send(me.id, Event::LibraryChanged);
    Ok(Json(list))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_random_and_recognisable() {
        let a = new_slug();
        let b = new_slug();
        assert_ne!(a, b);
        assert!(plausible_slug(&a), "{a}");
        for bad in [
            "",
            "short",
            "../../../../../../../xx",
            &"a".repeat(23),
            "aaaaaaaaaaaaaaaaaaaaa%",
        ] {
            assert!(!plausible_slug(bad), "{bad}");
        }
    }

    #[test]
    fn chosen_addresses() {
        assert_eq!(check_address(" My-Picks ").as_deref(), Ok("my-picks"));
        assert_eq!(check_address("abc").as_deref(), Ok("abc"));
        assert_eq!(check_address("2026-reads").as_deref(), Ok("2026-reads"));
        assert!(check_address(&"a".repeat(40)).is_ok());
        for bad in [
            "",
            "ab",
            &"a".repeat(41),
            "my picks",
            "my_picks",
            "café",
            "../etc",
            "-abc",
            "abc-",
            "a--b",
            "%61bc",
        ] {
            assert!(check_address(bad).is_err(), "{bad}");
        }
        for word in RESERVED_ADDRESSES {
            assert_eq!(check_address(word), Err("that address is reserved"));
        }
        assert!(check_address("Admin").is_err(), "reserved in any case");
        // Every reserved word is otherwise a valid address (or it needn't be
        // listed).
        assert!(
            RESERVED_ADDRESSES
                .iter()
                .all(|w| ADDRESS_CHARS.contains(&w.len()))
        );

        // Public lookups take random links and chosen addresses, nothing else.
        assert!(plausible_address(&new_slug()));
        assert!(plausible_address("my-picks"));
        assert!(plausible_address("My-Picks"));
        assert!(!plausible_address(" my-picks"), "no trimming in a path");
        assert!(!plausible_address("a/b"));
        assert!(!plausible_address("ab"));
    }

    #[test]
    fn pictures_need_https() {
        assert_eq!(check_image(None).unwrap(), None);
        assert_eq!(check_image(Some("  ")).unwrap(), None);
        assert_eq!(
            check_image(Some(" https://img.example/a b.png "))
                .unwrap()
                .as_deref(),
            Some("https://img.example/a%20b.png")
        );
        for bad in [
            "http://img.example/a.png",
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "/relative.png",
            "https://",
        ] {
            assert!(check_image(Some(bad)).is_err(), "{bad}");
        }
        let long = format!("https://img.example/{}", "a".repeat(MAX_IMAGE_URL));
        assert!(check_image(Some(&long)).is_err());
    }
}
