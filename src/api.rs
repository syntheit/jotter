//! API layer — a small hand-rolled async client for the Memos REST API.
//!
//! Memos has no Rust crate, so we talk to its gRPC-gateway JSON facade directly
//! with `reqwest`. This module gives the UI:
//!  * a cloneable [`Client`] handle shared across UI callbacks,
//!  * an owned, `Clone` [`MemoView`] decoupled from the wire types,
//!  * a [`MemoDraft`] for the compose/edit flows,
//!  * an [`ApiError`] with a `Display` string suitable for toasts, and
//!  * a [`Client::verify`] call used during onboarding to validate URL + token.
//!
//! Everything here is `async` and must run on the tokio runtime (see
//! [`crate::runtime`]); the returned futures are `Send`.
//!
//! ## API surface (Memos v0.26.x, gRPC-gateway REST under `/api/v1`)
//!
//! Bodies and responses are proto3 JSON: camelCase fields, enums as their
//! string names (`"PRIVATE"`, `"NORMAL"`). Auth is a Personal Access Token sent
//! as `Authorization: Bearer <token>`.
//!
//! | Action        | Method + path                    |
//! | ------------- | -------------------------------- |
//! | Verify token  | `GET /api/v1/auth/me`            |
//! | List memos    | `GET /api/v1/memos`              |
//! | Create memo   | `POST /api/v1/memos`            |
//! | Update memo   | `PATCH /api/v1/memos/{id}`      |
//! | Delete memo   | `DELETE /api/v1/memos/{id}`     |

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Default page size for list requests. The server caps this at 1000.
pub const PAGE_SIZE: i32 = 50;

/// Memo visibility. Serialized to/from the proto enum string names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Visibility {
    Private,
    Protected,
    Public,
    /// Fallback for `VISIBILITY_UNSPECIFIED` or anything unexpected.
    #[serde(other)]
    Unspecified,
}

impl Visibility {
    /// Short human label for the UI.
    pub fn label(self) -> &'static str {
        match self {
            Visibility::Private => "Private",
            Visibility::Protected => "Protected",
            Visibility::Public => "Public",
            Visibility::Unspecified => "Private",
        }
    }

    /// All user-selectable visibilities, in menu order.
    pub fn all() -> [Visibility; 3] {
        [
            Visibility::Private,
            Visibility::Protected,
            Visibility::Public,
        ]
    }
}

/// Whether a memo is active (`NORMAL`) or `ARCHIVED`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum State {
    Normal,
    Archived,
    #[serde(other)]
    Unspecified,
}

impl State {
    /// The `state` query-param value for `GET /api/v1/memos`. Anything that
    /// isn't explicitly archived lists the active (`NORMAL`) timeline.
    fn list_param(self) -> &'static str {
        match self {
            State::Archived => "ARCHIVED",
            _ => "NORMAL",
        }
    }
}

/// The wire representation of a memo. We deserialize only the fields we use;
/// unknown fields (attachments, relations, reactions, ...) are ignored.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMemo {
    /// Resource name, `memos/{id}`.
    name: String,
    #[serde(default)]
    content: String,
    #[serde(default = "default_visibility")]
    visibility: Visibility,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    pinned: bool,
    #[serde(default = "default_state")]
    state: State,
    #[serde(default)]
    snippet: String,
    /// Attachments (images/files) linked to the memo, inline on the Memo message
    /// since v0.27. Empty when the memo has none.
    #[serde(default)]
    attachments: Vec<WireAttachment>,
    /// Creation timestamp (RFC3339). (`display_time` was removed in v0.27; the
    /// server no longer sends it, so creation time is the timestamp we show.)
    #[serde(default)]
    create_time: Option<String>,
}

fn default_visibility() -> Visibility {
    Visibility::Private
}

fn default_state() -> State {
    State::Normal
}

/// Turn the `tag_count` histogram into a list sorted by count (descending) then
/// name (ascending), so the tag list has a stable, useful order. Pure.
fn sort_tags(tag_count: std::collections::HashMap<String, i32>) -> Vec<Tag> {
    let mut tags: Vec<Tag> = tag_count
        .into_iter()
        .map(|(name, count)| Tag { name, count })
        .collect();
    tags.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    tags
}

/// The response body of `GET /api/v1/memos`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireListResponse {
    #[serde(default)]
    memos: Vec<WireMemo>,
    #[serde(default)]
    next_page_token: String,
}

/// The current user, from `GET /api/v1/auth/me`. `name` is the user resource
/// name (`users/{id}`), used both to confirm the token and to build the
/// per-user stats path.
#[derive(Debug, Deserialize)]
struct WireUser {
    #[serde(default)]
    name: String,
}

/// User stats, from `GET /api/v1/users/{id}:getStats`. We only read the tag
/// histogram (`tag_count`), a map of tag name to memo count.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireUserStats {
    #[serde(default)]
    tag_count: std::collections::HashMap<String, i32>,
}

/// A tag and the number of memos carrying it, for the tag list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub count: i32,
}

/// Standard RFC 4648 base64 alphabet.
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode bytes as standard base64 (with `=` padding), the proto3-JSON encoding
/// for a `bytes` field. Pure and unit-tested; used to upload attachment content.
fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64[(triple >> 18 & 0x3f) as usize] as char);
        out.push(BASE64[(triple >> 12 & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64[(triple >> 6 & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Percent-encode a single URL path segment. RFC 3986 "unreserved" characters
/// and a few sub-delims safe in a path pass through; everything else (spaces,
/// `/`, `?`, `#`, `%`, non-ASCII, controls) is `%XX`-escaped. Pure and
/// unit-tested; used to place an attachment's filename into its blob URL safely.
fn encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for &byte in segment.as_bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'.'
            | b'_'
            | b'~'
            | b'!'
            | b'$'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b';'
            | b'=' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Build the server blob URL for an attachment: `{base}/file/attachments/{uid}/
/// {filename}` (filename percent-encoded), with `?thumbnail=true` when a
/// thumbnail is wanted. `base` must be the origin without a trailing slash. Pure.
fn attachment_blob_url(base: &str, uid: &str, filename: &str, thumbnail: bool) -> String {
    let mut url = format!(
        "{base}/file/attachments/{}/{}",
        encode_path_segment(uid),
        encode_path_segment(filename),
    );
    if thumbnail {
        url.push_str("?thumbnail=true");
    }
    url
}

/// The wire representation of an attachment (Memos ≥0.27; formerly "resource").
/// We keep only the fields the UI needs; `content`/`motionMedia`/etc. are
/// ignored. `name` is `attachments/{uid}`; `type` is the MIME type.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireAttachment {
    #[serde(default)]
    name: String,
    #[serde(default)]
    filename: String,
    /// MIME type. The proto field is literally `type`.
    #[serde(default, rename = "type")]
    mime_type: String,
    /// Set only for externally-stored attachments (S3 etc.); when present the
    /// blob lives at this absolute URL rather than the server's `/file` route.
    #[serde(default)]
    external_link: String,
}

/// An owned, cloneable view of an attachment for the UI layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    /// Attachment uid (the part after `attachments/`), used to build the blob URL.
    pub uid: String,
    pub filename: String,
    /// MIME type, e.g. `image/png`.
    pub mime_type: String,
    /// External URL when the attachment is stored off-server, else empty.
    pub external_link: String,
}

impl Attachment {
    /// Whether this attachment is a displayable image (its MIME type is
    /// `image/*`). Pure so it's unit-testable.
    pub fn is_image(&self) -> bool {
        self.mime_type.to_ascii_lowercase().starts_with("image/")
    }
}

impl From<WireAttachment> for Attachment {
    fn from(a: WireAttachment) -> Self {
        let uid = a
            .name
            .strip_prefix("attachments/")
            .unwrap_or(&a.name)
            .to_string();
        Attachment {
            uid,
            filename: a.filename,
            mime_type: a.mime_type,
            external_link: a.external_link,
        }
    }
}

/// An owned, cloneable view of a memo for the UI layer.
#[derive(Clone, Debug)]
pub struct MemoView {
    /// Short memo id (the part after `memos/`), used to build request paths.
    pub id: String,
    pub content: String,
    pub visibility: Visibility,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub state: State,
    pub snippet: String,
    /// Attachments linked to the memo (images/files).
    pub attachments: Vec<Attachment>,
    /// Creation timestamp (RFC3339), used for the row/detail date.
    pub created: String,
}

impl MemoView {
    /// The memo's image attachments, in order. Convenience for the row/detail
    /// gallery, which only shows images inline.
    pub fn image_attachments(&self) -> impl Iterator<Item = &Attachment> {
        self.attachments.iter().filter(|a| a.is_image())
    }
}

impl From<WireMemo> for MemoView {
    fn from(m: WireMemo) -> Self {
        // `name` is `memos/{id}`; keep just the id for path building.
        let id = m
            .name
            .strip_prefix("memos/")
            .unwrap_or(&m.name)
            .to_string();
        MemoView {
            id,
            content: m.content,
            visibility: m.visibility,
            tags: m.tags,
            pinned: m.pinned,
            state: m.state,
            snippet: m.snippet,
            attachments: m.attachments.into_iter().map(Attachment::from).collect(),
            created: m.create_time.unwrap_or_default(),
        }
    }
}

/// A page of memos plus the token for the next page (empty when exhausted).
#[derive(Clone, Debug)]
pub struct Page {
    pub memos: Vec<MemoView>,
    pub next_page_token: String,
}

/// A user-editable memo draft shared by the compose and edit flows.
#[derive(Clone, Debug)]
pub struct MemoDraft {
    pub content: String,
    pub visibility: Visibility,
}

/// The JSON body for create/update. Both send a partial Memo object; update
/// additionally passes an `updateMask` query param naming the changed fields.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MemoBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    visibility: Option<Visibility>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<State>,
}

/// A file the user picked to upload as a memo attachment: its bytes plus the
/// metadata the server needs. Built by the composer; consumed by
/// [`Client::create_attachment`].
#[derive(Clone, Debug)]
pub struct NewAttachment {
    pub filename: String,
    /// MIME type, e.g. `image/png`. Sniffed from the file extension.
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

impl NewAttachment {
    /// Guess a MIME type from a filename's extension, defaulting to
    /// `application/octet-stream`. Pure so it's unit-testable. Covers the common
    /// image types the composer offers plus a few generic ones.
    pub fn mime_for(filename: &str) -> &'static str {
        let ext = filename
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            "bmp" => "image/bmp",
            "heic" => "image/heic",
            "avif" => "image/avif",
            _ => "application/octet-stream",
        }
    }
}

/// The JSON body for `POST /attachments` (`CreateAttachment`). The gateway maps
/// this object straight onto the request's `attachment` field (`body:
/// "attachment"`), so it is the Attachment message itself. `content` is the
/// file bytes as base64; `memo` links it to a memo at create time.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateAttachmentBody {
    filename: String,
    #[serde(rename = "type")]
    mime_type: String,
    /// File bytes, base64-encoded (proto3-JSON `bytes` encoding).
    content: String,
    /// The owning memo resource name (`memos/{id}`), linking on create.
    memo: String,
}

/// A shareable Memos client handle. Cheap to clone (`Arc` inside).
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base_url: Arc<str>,
    token: Arc<str>,
}

/// Errors surfaced to the UI as a single human string (toast-ready).
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("{0}")]
    Message(String),
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        let msg = if let Some(status) = e.status() {
            match status.as_u16() {
                401 => "Authentication failed — check the access token".to_string(),
                403 => "Not allowed — check the access token's permissions".to_string(),
                404 => "Not found — check the server URL".to_string(),
                code => format!("Server returned HTTP {code}"),
            }
        } else if e.is_connect() || e.is_timeout() {
            "Could not reach the server — check the URL and your network".to_string()
        } else if e.is_decode() {
            "Unexpected response from the server — is this a Memos instance?".to_string()
        } else {
            format!("Request failed: {e}")
        };
        ApiError::Message(msg)
    }
}

impl Client {
    /// Build a client for `url` authenticated with `token`. Infallible — errors
    /// surface per request.
    pub fn new(url: &str, token: &str) -> Self {
        let trimmed = url.trim_end_matches('/');
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("Jotter/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("failed to build the HTTP client");
        Client {
            http,
            base_url: Arc::from(trimmed),
            token: Arc::from(token),
        }
    }

    /// The base server URL, for display.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Build a full URL for an `/api/v1` path.
    fn url(&self, path: &str) -> String {
        format!("{}/api/v1{}", self.base_url, path)
    }

    /// The URL for an attachment's raw bytes. Externally-stored attachments
    /// (`external_link` set) resolve to that URL directly; server-stored ones use
    /// the `/file/attachments/{uid}/{filename}` blob route, with `?thumbnail=true`
    /// for a server-generated image thumbnail. The blob endpoint honours the
    /// bearer token (see [`Client::fetch_bytes`]).
    pub fn attachment_url(&self, att: &Attachment, thumbnail: bool) -> String {
        if !att.external_link.is_empty() {
            return att.external_link.clone();
        }
        attachment_blob_url(&self.base_url, &att.uid, &att.filename, thumbnail)
    }

    /// Fetch raw bytes from a URL with the bearer token attached (used to load
    /// attachment images). External URLs still get the header — harmless to a
    /// third-party host and required for the server's own blob route.
    pub async fn fetch_bytes(&self, url: &str) -> Result<Vec<u8>, ApiError> {
        let resp = self.auth(self.http.get(url)).send().await?;
        let resp = Self::check(resp).await?;
        Ok(resp.bytes().await?.to_vec())
    }

    /// Attach the bearer token to a request builder.
    fn auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        req.bearer_auth(&*self.token)
    }

    /// Turn a response into an error if the status is non-2xx, using the body
    /// text as the message when the server provides one.
    async fn check(resp: reqwest::Response) -> Result<reqwest::Response, ApiError> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        // Map common codes to friendly messages; otherwise fall back to the body.
        let friendly = match status.as_u16() {
            401 => Some("Authentication failed — check the access token"),
            403 => Some("Not allowed — check the access token's permissions"),
            404 => Some("Not found — check the server URL"),
            _ => None,
        };
        if let Some(msg) = friendly {
            return Err(ApiError::Message(msg.to_string()));
        }
        let body = resp.text().await.unwrap_or_default();
        let trimmed = body.trim();
        let msg = if trimmed.is_empty() {
            format!("Server returned HTTP {}", status.as_u16())
        } else {
            format!("Server returned HTTP {}: {}", status.as_u16(), trimmed)
        };
        Err(ApiError::Message(msg))
    }

    /// Fetch the current user (`GET /auth/me`). Parsing the body as a user
    /// object also guards against a login page returning 200 with HTML.
    async fn current_user(&self) -> Result<WireUser, ApiError> {
        let resp = self
            .auth(self.http.get(self.url("/auth/me")))
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        Ok(resp.json::<WireUser>().await?)
    }

    /// Validate the credentials by fetching the current user. Used by
    /// onboarding/settings before persisting.
    pub async fn verify(&self) -> Result<(), ApiError> {
        self.current_user().await?;
        Ok(())
    }

    /// Fetch the current user's tags with per-tag memo counts, sorted by count
    /// (descending) then name. Used for the tag list / filter.
    pub async fn tags(&self) -> Result<Vec<Tag>, ApiError> {
        let user = self.current_user().await?;
        let resp = self
            .auth(self.http.get(self.url(&format!("/{}:getStats", user.name))))
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let stats: WireUserStats = resp.json().await?;
        Ok(sort_tags(stats.tag_count))
    }

    /// List memos for `state`, one page. Pass the previous page's
    /// `next_page_token` to page forward (empty string for the first page).
    /// `filter` is an optional CEL expression (see [`crate::filter`]) for
    /// search / tag filtering. Results are ordered pinned-first then newest-first.
    pub async fn list(
        &self,
        state: State,
        filter: Option<&str>,
        page_token: &str,
    ) -> Result<Page, ApiError> {
        let mut query: Vec<(&str, String)> = vec![
            ("pageSize", PAGE_SIZE.to_string()),
            ("state", state.list_param().to_string()),
            ("orderBy", "pinned desc, create_time desc".to_string()),
        ];
        if let Some(cel) = filter {
            query.push(("filter", cel.to_string()));
        }
        if !page_token.is_empty() {
            query.push(("pageToken", page_token.to_string()));
        }

        let resp = self
            .auth(self.http.get(self.url("/memos")).query(&query))
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let body: WireListResponse = resp.json().await?;
        Ok(Page {
            memos: body.memos.into_iter().map(MemoView::from).collect(),
            next_page_token: body.next_page_token,
        })
    }

    /// Create a memo from a draft.
    pub async fn create(&self, draft: MemoDraft) -> Result<MemoView, ApiError> {
        let body = MemoBody {
            content: Some(draft.content),
            visibility: Some(draft.visibility),
            pinned: None,
            state: None,
        };
        let resp = self
            .auth(self.http.post(self.url("/memos")).json(&body))
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let memo: WireMemo = resp.json().await?;
        Ok(MemoView::from(memo))
    }

    /// Update a memo's content and visibility.
    pub async fn update(&self, id: &str, draft: MemoDraft) -> Result<MemoView, ApiError> {
        let body = MemoBody {
            content: Some(draft.content),
            visibility: Some(draft.visibility),
            pinned: None,
            state: None,
        };
        self.patch(id, &body, "content,visibility").await
    }

    /// Upload `file` as an attachment linked to memo `memo_id`
    /// (`CreateAttachment` with the `memo` field set, so no separate
    /// `SetMemoAttachments` call is needed). Returns the created attachment.
    pub async fn create_attachment(
        &self,
        memo_id: &str,
        file: NewAttachment,
    ) -> Result<Attachment, ApiError> {
        let body = CreateAttachmentBody {
            filename: file.filename,
            mime_type: file.mime_type,
            content: base64_encode(&file.bytes),
            memo: format!("memos/{memo_id}"),
        };
        let resp = self
            .auth(self.http.post(self.url("/attachments")).json(&body))
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let att: WireAttachment = resp.json().await?;
        Ok(Attachment::from(att))
    }

    /// Replace a memo's content only, leaving visibility and other fields
    /// untouched. Used by the task-list checkbox toggle.
    pub async fn set_content(&self, id: &str, content: String) -> Result<MemoView, ApiError> {
        let body = MemoBody {
            content: Some(content),
            visibility: None,
            pinned: None,
            state: None,
        };
        self.patch(id, &body, "content").await
    }

    /// Set a memo's pinned flag.
    pub async fn set_pinned(&self, id: &str, pinned: bool) -> Result<MemoView, ApiError> {
        let body = MemoBody {
            content: None,
            visibility: None,
            pinned: Some(pinned),
            state: None,
        };
        self.patch(id, &body, "pinned").await
    }

    /// Set a memo's state (archive / unarchive).
    pub async fn set_state(&self, id: &str, state: State) -> Result<MemoView, ApiError> {
        let body = MemoBody {
            content: None,
            visibility: None,
            pinned: None,
            state: Some(state),
        };
        self.patch(id, &body, "state").await
    }

    /// PATCH a memo with the given body and update mask.
    async fn patch(
        &self,
        id: &str,
        body: &MemoBody,
        update_mask: &str,
    ) -> Result<MemoView, ApiError> {
        let resp = self
            .auth(
                self.http
                    .patch(self.url(&format!("/memos/{id}")))
                    .query(&[("updateMask", update_mask)])
                    .json(body),
            )
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let memo: WireMemo = resp.json().await?;
        Ok(MemoView::from(memo))
    }

    /// Delete a memo by id.
    pub async fn delete(&self, id: &str) -> Result<(), ApiError> {
        let resp = self
            .auth(self.http.delete(self.url(&format!("/memos/{id}"))))
            .send()
            .await?;
        Self::check(resp).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_roundtrips_proto_names() {
        assert_eq!(
            serde_json::to_string(&Visibility::Private).unwrap(),
            "\"PRIVATE\""
        );
        assert_eq!(
            serde_json::from_str::<Visibility>("\"PUBLIC\"").unwrap(),
            Visibility::Public
        );
        // Unknown / unspecified maps to the fallback rather than erroring.
        assert_eq!(
            serde_json::from_str::<Visibility>("\"VISIBILITY_UNSPECIFIED\"").unwrap(),
            Visibility::Unspecified
        );
    }

    #[test]
    fn memo_name_becomes_short_id() {
        let wire: WireMemo = serde_json::from_str(
            r#"{"name":"memos/abc123","content":"hi #tag","visibility":"PROTECTED","state":"NORMAL"}"#,
        )
        .unwrap();
        let view = MemoView::from(wire);
        assert_eq!(view.id, "abc123");
        assert_eq!(view.visibility, Visibility::Protected);
        assert_eq!(view.content, "hi #tag");
    }

    #[test]
    fn state_list_param_maps_archived_and_active() {
        assert_eq!(State::Archived.list_param(), "ARCHIVED");
        assert_eq!(State::Normal.list_param(), "NORMAL");
        // The unspecified fallback must still list the active timeline, never
        // send an empty/invalid state.
        assert_eq!(State::Unspecified.list_param(), "NORMAL");
    }

    #[test]
    fn tags_sort_by_count_then_name() {
        let mut map = std::collections::HashMap::new();
        map.insert("work".to_string(), 3);
        map.insert("home".to_string(), 5);
        map.insert("art".to_string(), 3);
        let tags = sort_tags(map);
        assert_eq!(
            tags,
            vec![
                Tag { name: "home".into(), count: 5 },
                // Equal counts fall back to name order: art before work.
                Tag { name: "art".into(), count: 3 },
                Tag { name: "work".into(), count: 3 },
            ]
        );
    }

    #[test]
    fn user_stats_defaults_when_no_tags() {
        let stats: WireUserStats = serde_json::from_str("{}").unwrap();
        assert!(stats.tag_count.is_empty());
    }

    #[test]
    fn list_response_defaults_are_lenient() {
        // Empty object should not fail — server omits nextPageToken when done.
        let resp: WireListResponse = serde_json::from_str("{}").unwrap();
        assert!(resp.memos.is_empty());
        assert!(resp.next_page_token.is_empty());
    }

    // --- Attachments ---------------------------------------------------------

    #[test]
    fn attachment_parses_name_and_mime() {
        let wire: WireAttachment = serde_json::from_str(
            r#"{"name":"attachments/xyz","filename":"a.png","type":"image/png","size":"12"}"#,
        )
        .unwrap();
        let att = Attachment::from(wire);
        assert_eq!(att.uid, "xyz");
        assert_eq!(att.filename, "a.png");
        assert_eq!(att.mime_type, "image/png");
        assert!(att.external_link.is_empty());
        assert!(att.is_image());
    }

    #[test]
    fn is_image_matches_only_image_mime() {
        let img = |mime: &str| Attachment {
            uid: "x".into(),
            filename: "f".into(),
            mime_type: mime.into(),
            external_link: String::new(),
        };
        assert!(img("image/png").is_image());
        assert!(img("image/jpeg").is_image());
        // Case-insensitive.
        assert!(img("IMAGE/GIF").is_image());
        assert!(!img("application/pdf").is_image());
        assert!(!img("text/plain").is_image());
        assert!(!img("").is_image());
    }

    #[test]
    fn memo_carries_and_filters_image_attachments() {
        let wire: WireMemo = serde_json::from_str(
            r#"{"name":"memos/m1","attachments":[
                {"name":"attachments/a","filename":"pic.jpg","type":"image/jpeg","size":"1"},
                {"name":"attachments/b","filename":"doc.pdf","type":"application/pdf","size":"2"}
            ]}"#,
        )
        .unwrap();
        let view = MemoView::from(wire);
        assert_eq!(view.attachments.len(), 2);
        let images: Vec<&str> = view
            .image_attachments()
            .map(|a| a.filename.as_str())
            .collect();
        assert_eq!(images, vec!["pic.jpg"]);
    }

    #[test]
    fn memo_without_attachments_defaults_empty() {
        let wire: WireMemo =
            serde_json::from_str(r#"{"name":"memos/m1","content":"hi"}"#).unwrap();
        let view = MemoView::from(wire);
        assert!(view.attachments.is_empty());
    }

    #[test]
    fn blob_url_uses_file_attachments_route() {
        assert_eq!(
            attachment_blob_url("https://memos.example", "abc", "photo.png", false),
            "https://memos.example/file/attachments/abc/photo.png"
        );
    }

    #[test]
    fn blob_url_adds_thumbnail_param() {
        assert_eq!(
            attachment_blob_url("https://x", "id", "f.jpg", true),
            "https://x/file/attachments/id/f.jpg?thumbnail=true"
        );
    }

    #[test]
    fn blob_url_percent_encodes_filename() {
        // Spaces, slashes and other unsafe chars in a filename must not break the
        // path or escape the segment.
        assert_eq!(
            attachment_blob_url("https://x", "id", "my file/x?.png", false),
            "https://x/file/attachments/id/my%20file%2Fx%3F.png"
        );
    }

    #[test]
    fn encode_path_segment_leaves_safe_chars() {
        assert_eq!(encode_path_segment("A-b_c.1~"), "A-b_c.1~");
        assert_eq!(encode_path_segment("a b"), "a%20b");
        assert_eq!(encode_path_segment("%/#?"), "%25%2F%23%3F");
    }

    #[test]
    fn base64_encodes_with_padding() {
        // Classic RFC 4648 test vectors, plus padding boundaries.
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn base64_handles_high_bytes() {
        // Bytes with the high bit set must map through the standard alphabet
        // (`+` and `/` included), not corrupt.
        assert_eq!(base64_encode(&[0xff, 0xff, 0xff]), "////");
        assert_eq!(base64_encode(&[0xfb, 0xff, 0xfe]), "+//+");
    }

    #[test]
    fn mime_for_maps_common_image_extensions() {
        assert_eq!(NewAttachment::mime_for("a.png"), "image/png");
        assert_eq!(NewAttachment::mime_for("a.JPG"), "image/jpeg");
        assert_eq!(NewAttachment::mime_for("photo.jpeg"), "image/jpeg");
        assert_eq!(NewAttachment::mime_for("x.webp"), "image/webp");
        // Unknown / extensionless falls back to a generic binary type.
        assert_eq!(NewAttachment::mime_for("notes"), "application/octet-stream");
        assert_eq!(NewAttachment::mime_for("a.xyz"), "application/octet-stream");
    }

    #[test]
    fn attachment_url_prefers_external_link() {
        let client = Client::new("https://memos.example/", "tok");
        let external = Attachment {
            uid: "id".into(),
            filename: "f.png".into(),
            mime_type: "image/png".into(),
            external_link: "https://cdn.example/f.png".into(),
        };
        assert_eq!(
            client.attachment_url(&external, true),
            "https://cdn.example/f.png"
        );
        let local = Attachment {
            external_link: String::new(),
            ..external
        };
        assert_eq!(
            client.attachment_url(&local, false),
            "https://memos.example/file/attachments/id/f.png"
        );
    }
}
