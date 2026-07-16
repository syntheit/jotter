# Jotter design

Jotter is a native GTK4/libadwaita client for [Memos](https://usememos.com), the
self-hosted note/memo app. It is the Memos sibling of Anchorage (our Linkding
client) and is built the same way: Rust, gtk4-rs 0.11, libadwaita, an async
tokio/reqwest API layer, and the Secret Service (via oo7) for the access token.
It targets a Linux phone (GNOME Shell Mobile, aarch64) so every screen is
mobile-adaptive.

App id: `io.matv.Jotter`.

## Memos API

Target: Memos v0.26.1 (current stable), compatible back to v0.25.

Memos exposes a gRPC service through a gRPC-gateway REST facade under `/api/v1`.
Bodies and responses are proto3 JSON: field names are camelCase and enums are
serialized as their string names (`"PRIVATE"`, `"NORMAL"`).

Auth: a Personal Access Token (Settings -> My Account -> Access Tokens on the
server), sent as `Authorization: Bearer <token>`.

Endpoints we use:

| Action | Method + path | Notes |
| --- | --- | --- |
| Verify token | `GET /api/v1/auth/me` | Returns the current user; used on connect. |
| List memos | `GET /api/v1/memos` | Query: `pageSize`, `pageToken`, `state`, `filter`, `orderBy`. Response `{ memos: [...], nextPageToken }`. |
| Get memo | `GET /api/v1/memos/{id}` | `name` is `memos/{id}`. |
| Create memo | `POST /api/v1/memos` | Body is the Memo object: `{ content, visibility }`. |
| Update memo | `PATCH /api/v1/memos/{id}` | Body is the Memo object; `updateMask` query param lists changed fields. |
| Delete memo | `DELETE /api/v1/memos/{id}` | |
| User stats | `GET /api/v1/users/{id}:getStats` | `tagCount` (map) drives the tag list. |

Search and tag filtering pass a CEL expression in the `filter` query param (e.g.
`content.contains("x")`, `tag in ["work"]`) rather than ad-hoc params.

Memo object fields we care about:

- `name` (`memos/{id}`) - identity. We keep the short id for building paths.
- `content` - Markdown, required. Tags live inline as `#tag`.
- `visibility` - `PRIVATE` / `PROTECTED` / `PUBLIC`.
- `tags` - output only, parsed by the server from the content.
- `pinned` - bool.
- `state` - `NORMAL` / `ARCHIVED`.
- `createTime` - RFC3339 creation timestamp. (`displayTime` was removed in
  v0.27, so creation time is the timestamp we display.)
- `snippet` - server-computed plain-text preview.

Pagination is token based (`nextPageToken`), unlike Linkding's offset. Tags are
not set directly: you write `#tag` in the content and the server extracts them,
so the compose screen just edits Markdown. Archive/unarchive is an update of
`state` via `updateMask=state`. Pin/unpin is `updateMask=pinned`.

There is no Rust crate for Memos, so the API layer is a small hand-rolled
reqwest client (rustls). This mirrors Anchorage's `api.rs` role even though
Anchorage wraps the `linkding-rs` crate.

## Screens

Navigation is an `AdwNavigationView`. The shell mirrors Anchorage:

1. Loading page - spinner while the keyring is consulted.
2. Connect page (`onboarding`) - server URL + access token, verified against
   `/auth/me` before persisting. Shown on first run and after disconnect.
3. Main page - an `AdwViewStack` with two views:
   - Memos: the timeline (list of memos, newest first, pinned on top).
   - Settings: connected-server row, disconnect, about.
   On wide windows the switcher sits in the header; an `AdwBreakpoint` at 550px
   moves it to an `AdwViewSwitcherBar` at the bottom for phones.
4. Compose/edit sheet (`compose`) - an `adw::Dialog` (bottom sheet on narrow,
   centred dialog on wide). A multi-line Markdown `TextView` plus a visibility
   selector. Save creates (POST) or updates (PATCH).
5. Memo detail page - an `AdwNavigationPage` pushed onto the nav view showing the
   full rendered-ish content with edit / pin / archive / delete actions.

Timeline rows show the snippet (first lines of content), the relative date, a
visibility marker, a pin marker, and tag badges. Activating a row opens the
detail page. This follows MoeMemos' timeline-first, compose-in-a-sheet UX, and
Anchorage's row/badge styling.

## API client design

`api.rs` provides:

- `Client` - cloneable handle (`Arc` inside) holding a `reqwest::Client`, the
  base URL and the bearer token.
- `MemoView` - an owned, `Clone` view of a memo for the UI (id, content,
  visibility, tags, pinned, state, snippet, creation time). Mirrors Anchorage's
  `BookmarkView`.
- `MemoDraft` - the compose/edit payload (content + visibility).
- `Page` - `{ memos, next_page_token }` for token pagination.
- `ApiError` - a single human-string error mapped from HTTP status (401/403 ->
  auth, 404 -> not found, connect/timeout -> network), toast-ready.
- Methods: `verify`, `list`, `create`, `update`, `delete`, `set_state`,
  `set_pinned`.

All methods are `async` and `Send`; they run on the shared tokio runtime
(`runtime.rs`, copied from Anchorage) and marshal results back to the GTK thread.

## Config / secrets

`config.rs` is copied from Anchorage almost verbatim: the access token lives in
the Secret Service (oo7) keyed by app/kind, with the server URL stored as an
item attribute and mirrored into GSettings as a non-secret fallback. Load /
store / clear are async.

## Mobile-adaptive layout

Same approach as Anchorage: a narrow default window (420x720, min 300x400), an
`AdwBreakpoint` that swaps the header view switcher for a bottom bar under
550px, `adw::Dialog` sheets that adapt to bottom sheets on phones, and
`AdwNavigationView` push/pop for detail. Everything is touch-sized and scrolls.

## Non-goals (scope control)

Matching Anchorage's focus: no attachments/images, no comments/reactions, no
relations, no multi-account, no offline cache. Just connect, timeline, view,
compose, edit, delete, archive, pin, and tags-via-content.
