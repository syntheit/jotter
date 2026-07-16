# Jotter feature-parity analysis

Target: bring **Jotter** (native GTK4/libadwaita Memos client, `~/Projects/jotter`)
to feature parity with the best mobile Memos client, against a **Memos server
v0.29.1** backend.

> **Correction to the brief.** The brief calls MoeMemos an *Android* app. It is
> not — [MoeMemos](https://github.com/mudkipme/MoeMemos) is an **iOS / iPadOS /
> Mac Catalyst** app written in Swift/SwiftUI (requires iOS 18+). There is no
> Android build. It remains the right parity target (it is the reference
> third-party Memos client), so this document treats "the mobile client" as
> MoeMemos regardless of platform. If an *Android* reference is specifically
> wanted, the closest equivalent is the Memos PWA or community forks; none is as
> complete as MoeMemos.

Sources are listed at the bottom. All API facts are pinned to the `v0.29.1` tag
of `usememos/memos`.

---

## 1. Executive answers

**Does MoeMemos have 1:1 parity with the Memos web app?**
**No — MoeMemos is a curated *superset in some axes and a subset in others.**
It is *not* a 1:1 mirror of the web app.

- **Things MoeMemos has that the web app does not:** offline-first local store
  with two-way sync, a local (server-less) account, home/lock-screen widgets,
  Siri/Shortcuts App Intents, a share extension, document scanning, journaling
  suggestions, per-account draft autosave, ZIP export.
- **Things the web app has that MoeMemos omits or under-implements:**
  reactions (emoji), comments threads, memo relations/references UI, memo share
  links (public share tokens), the Shortcuts/saved-filters (`shortcut_service`)
  manager, CEL filter expressions, the notifications/inbox (comment & mention
  notifications), location/map, link-preview (OG) cards, AI transcription, admin
  instance settings, SSO/identity linking, webhooks, PAT management UI.

So neither is a strict superset. **For Jotter, the realistic bar is "match
MoeMemos' core note-taking surface," which is itself a subset of the web app's
total capability.** Matching MoeMemos gets you a great client without needing
the admin/instance/AI surface.

**Where Jotter stands today:** Jotter implements the *core CRUD spine only* —
connect, timeline (pinned-first, token-paginated), view, compose/edit Markdown,
visibility, pin, archive/unarchive, delete, and tags-as-badges (read-only,
parsed from content). Its own `DESIGN.md` lists attachments, comments,
reactions, relations, multi-account, offline, and search as explicit non-goals.
So the gap to MoeMemos is large but well-defined.

**Top gaps to reach MoeMemos parity (headline):**
1. **Search + tag filtering** (there is no way to filter the list at all today).
2. **Attachments/images** (upload, display, gallery) — the single biggest
   feature and the one with the largest API-rename risk.
3. **Archived-memos view** (Jotter can archive but can never *see* archived memos).
4. **Interactive task-list checkboxes** and real **Markdown rendering** (detail
   view currently shows raw monospace text).
5. **Tag sidebar + stats/heatmap**, then **comments/reactions/relations**,
   **share links**, and finally **multi-account / offline**.

**Key v0.29.1 API differences that already bite or will bite Jotter** (detail in §5):
- `resource_service` → **`attachment_service`** (the whole `/api/v1/resources/*`
  namespace is gone; it is `/api/v1/attachments/*` and the type is `Attachment`,
  not `Resource`). Any attachment work must target the new names.
- **`display_time` is removed/reserved** on `Memo` (field 6 is `reserved`). Jotter
  still deserializes `displayTime` — it will always be absent on 0.29.1 and fall
  back to `createTime`. Harmless today, but the field is dead.
- `order_by` is AIP-132 (`"pinned desc, create_time desc"`); valid fields are
  `pinned`, `create_time`, `update_time`, `name`. Jotter already uses a correct
  value. `display_time` as a sort key is gone (this is the break Jotter already hit).
- `filter` is a **CEL expression** now (not ad-hoc query params). Search/tag
  filtering should be built on it.
- Tags, comments, reactions, relations, shares are **sub-resources of
  `MemoService`**, not separate services.

---

## 2. MoeMemos feature inventory (parity target)

Grouped by screen/capability. (Sources: MoeMemos README, release notes v1.2–v2.0.4,
and source files `MemoEditor.swift`, `Route.swift`, `Sidebar.swift`, widget/intent files.)

**Accounts & login**
- Add Memos server account (host URL + Access Token; no username/password since v1.7.2)
- Auto-detect server API version (v0 vs v1) and warn on unsupported/newer-than-tested
- Local (on-device only) account (v2.0.0)
- Multiple accounts, switch between them (v1.6)
- Account detail (nickname, avatar, host, server version); sign out
- HTTP (non-HTTPS) allowed (v1.5.10)

**Main memo list**
- All active memos, pinned first
- Full-text search bar (client-side, case-insensitive)
- Filter by tag (from sidebar)
- Sync-status badge (# unsynced) + manual sync trigger
- Auto-reload on app active; empty state

**Memo card**
- Markdown-rendered content, relative/absolute timestamp, visibility icon, pin icon, sync icon
- Truncation with "View more"
- Ellipsis + long-press context menu: Pin/Unpin, Edit, Copy, Share, Archive, Delete (confirm)
- Interactive task-list checkbox toggling in-card

**Memo detail**
- Full rendered content, selectable text, action menu (same as card)

**Compose / edit**
- Full editor, "Any thoughts…" placeholder, Close/Save
- Per-account **draft autosave** across backgrounding
- **Visibility selector** (Private / Protected / Public; v1 adds Unlisted/Direct semantics)
- **Tag insertion toolbar** (lists server tags, inserts `#tag`)
- **To-do toggle** button (cycles `- [ ]`/`- [x]`/`*`/`-`), **auto-list continuation** on Enter
- **Attachments**: photo picker (multi), camera, VisionKit document scan → PDF, file picker
- Journaling suggestions (iOS 18)
- Attachment preview row with per-item remove; 1 GB/file limit; error toasts

**Archived list**
- List archived memos, search, restore, delete (permanent), copy

**Explore**
- Public memos from other users on the server (not for local accounts)
- Infinite scroll, pull-to-refresh; admin can edit others' memos

**Resources / attachments screen**
- Segmented Image vs Other; 2-col lazy image grid → QuickLook preview
- Other-files list → download/preview; swipe-to-delete

**Tags (sidebar)**
- Tag list from memos, **hierarchical** (`#a/b` nested, v1.6.1), tap to filter, delete tag (v1.5.5)

**Sidebar / navigation**
- Stats summary + activity heatmap; Memos / Explore / Resources / Archived / Tags / Settings

**Stats**
- Memo count, tag count, days since creation, **GitHub-style activity heatmap**

**Settings**
- Account list/switch/add; support (IAP); about (website, privacy, acknowledgements, report issue)

**Platform integrations** (largely iOS-specific, low relevance to a GTK phone app but listed for completeness)
- Home/lock-screen widgets (Memories, Pinned Memory, Graph, Quick Memo), Control Center button
- Siri/Shortcuts `SaveMemoIntent`; Share extension; deep links (`moememos://new-memo`)

**Cross-cutting**
- Offline-first SwiftData store, two-way sync, per-memo sync state
- Full Markdown (headings, lists, tables, code+highlight, bold/italic/links/quotes), task checkboxes
- 8 UI languages; Dynamic Type; Dark Mode; iPad multitasking; ZIP export; no telemetry

---

## 3. Memos web app feature inventory (v0.29.x)

(Sources: `web/src/pages/*` and `web/src/components/*` at `v0.29.1`.)

Pages: Home (feed), Explore (public feed), Archived, MemoDetail (with comments/relations
sidebar), UserProfile, **Attachments** (library), **Shortcuts** (saved CEL filters, new v0.29),
**Inboxes** (notifications, new v0.27), Setting, SignIn/SignUp/AdminSignIn, AuthCallback (SSO),
About, NotFound, PermissionDenied.

Component capabilities: markdown editor with slash commands, voice recording, attachment
upload, location, task lists; content renderer with KaTeX math, code blocks, task lists,
mentions, link previews; memo action menu (pin/archive/delete/share/edit); **emoji reactions**;
**comments**; **relations** (references) and outline sidebar; **share links** panel;
**activity heatmap** (create/update timestamps); **user memo map** (geo); attachment library
file manager; multi-panel settings (general, storage, AI, notifications, SSO, webhooks, PATs);
notification inbox (comments & mentions); statistics view; paged/infinite memo list.

---

## 4. Feature comparison table

Legend: ✓ full · ◐ partial · ✗ absent.

| Feature | Memos web (0.29) | MoeMemos (iOS) | Jotter (current) |
|---|:---:|:---:|:---:|
| Connect via URL + access token (PAT) | ✓ | ✓ | ✓ |
| Verify token on connect (`/auth/me`) | ✓ | ✓ | ✓ |
| Token stored securely (keyring) | n/a | ✓ (Keychain) | ✓ (Secret Service) |
| Timeline of memos, newest first | ✓ | ✓ | ✓ |
| Pinned memos on top | ✓ | ✓ | ✓ |
| Token/infinite pagination | ✓ | ✓ | ✓ |
| Compose memo (Markdown) | ✓ | ✓ | ✓ |
| Edit memo | ✓ | ✓ | ✓ |
| Delete memo (confirm) | ✓ | ✓ | ✓ |
| Set visibility (Private/Protected/Public) | ✓ | ✓ | ✓ |
| Pin / unpin | ✓ | ✓ | ✓ |
| Archive / unarchive | ✓ | ✓ | ◐ (can archive; **cannot view archived**) |
| Tags shown as badges (read-only) | ✓ | ✓ | ✓ |
| **View archived memos list** | ✓ | ✓ | ✗ |
| **Full-text search** | ✓ | ✓ | ✗ |
| **Filter by tag** | ✓ | ✓ | ✗ |
| **Tag sidebar / list** | ✓ | ✓ | ✗ |
| **Hierarchical tags** (`#a/b`) | ✓ | ✓ | ✗ |
| **Delete a tag** | ✓ | ✓ | ✗ |
| **Real Markdown rendering** (detail/card) | ✓ | ✓ | ✗ (raw monospace text) |
| **Interactive task-list checkboxes** | ✓ | ✓ | ✗ |
| **Tag-insertion helper in composer** | ✓ | ✓ | ✗ (type `#tag` manually) |
| **To-do toggle / auto-list continuation** | ✓ | ✓ | ✗ |
| **Attachments: upload (image/file)** | ✓ | ✓ | ✗ |
| **Attachments: display in memo** | ✓ | ✓ | ✗ |
| **Attachments library / gallery screen** | ✓ | ✓ | ✗ |
| **Camera / document scan** | ◐ (browser file) | ✓ | ✗ |
| **Copy memo text** | ✓ | ✓ | ✗ |
| **Share memo (system share sheet)** | ◐ (share link) | ✓ | ✗ |
| **Share links (public tokens)** | ✓ | ✗ | ✗ |
| **Comments on memos** | ✓ | ◐ | ✗ |
| **Emoji reactions** | ✓ | ◐ | ✗ |
| **Relations / references** | ✓ | ◐ | ✗ |
| **Link-preview (OG) cards** | ✓ | ✗ | ✗ |
| **Explore (public feed from others)** | ✓ | ✓ | ✗ |
| **Stats (counts) + activity heatmap** | ✓ | ✓ | ✗ |
| **Saved filters / shortcuts** | ✓ | ✗ | ✗ |
| **Notifications / inbox (comment/mention)** | ✓ | ✗ | ✗ |
| **Draft autosave** | ◐ | ✓ | ✗ |
| **Multiple accounts** | ✗ (single session) | ✓ | ✗ (single, disconnect/reconnect) |
| **Offline cache / two-way sync** | ✗ | ✓ | ✗ |
| **Local (server-less) account** | ✗ | ✓ | ✗ |
| **Export (ZIP)** | ◐ (admin) | ✓ | ✗ |
| Location / geo map | ✓ | ✗ | ✗ |
| AI transcription (voice→text) | ✓ | ✗ | ✗ |
| Admin / instance settings | ✓ | ✗ | ✗ |
| SSO / identity linking | ✓ | ◐ (login only) | ✗ |
| Webhooks / PAT management UI | ✓ | ✗ | ✗ |
| Widgets / Siri / share-extension | n/a | ✓ | ✗ (GTK; would be GNOME Shell integration) |
| Mobile-adaptive layout | ◐ (responsive web) | ✓ | ✓ |

**Reading of the table:** Jotter has the CRUD spine and adaptive layout but is
missing everything in the "read/organize/enrich" middle band that makes MoeMemos
usable day-to-day: search, tag filtering, archived view, attachments, and real
Markdown. Those five are the parity core.

---

## 5. Memos v0.29.1 API alignment notes (vs Jotter's 0.26.1 assumptions)

Jotter's `api.rs`/`DESIGN.md` target **v0.26.1**. Here is every place the
v0.29.1 surface diverges from what Jotter assumes, plus the endpoints Jotter
would need for the gap items.

### 5.1 Endpoints Jotter already uses — status on 0.29.1

| Jotter call | 0.29.1 status | Note |
|---|---|---|
| `GET /api/v1/auth/me` | ✓ unchanged | Still the current-user check. |
| `GET /api/v1/memos` (`pageSize`,`pageToken`,`state`,`orderBy`,`filter`) | ✓ works | `filter` is now **CEL**; `orderBy` fields are `pinned`/`create_time`/`update_time`/`name`. Jotter's `"pinned desc, create_time desc"` is valid. |
| `POST /api/v1/memos` | ✓ unchanged | Body `{content, visibility}` fine. |
| `PATCH /api/v1/memos/{id}` + `updateMask` | ✓ unchanged | `content`,`visibility`,`pinned`,`state` all still valid mask fields. |
| `DELETE /api/v1/memos/{id}` | ✓ unchanged | Optional `force` query param exists (permanent). |

**Net:** Jotter's current wire calls all still function on 0.29.1. The only live
concern is the dead `display_time` field (below).

### 5.2 Breaking differences that matter to Jotter

1. **`display_time` is gone.** On the `Memo` message, field 6 is
   `reserved "display_time"` in 0.29.1. Jotter's `WireMemo` still has
   `display_time: Option<String>` and falls back to `create_time`. On 0.29.1
   `displayTime` will **always be absent**, so `MemoView.display_time` is really
   `createTime`. Not a bug, but the field/label are misleading and
   `DESIGN.md`/comments should drop the `display_time` story. (This is the same
   family as the `order_by` break Jotter already hit.)

2. **Resources renamed to Attachments (v0.27).** There is **no
   `resource_service`** and **no `/api/v1/resources/*`** in 0.29.1. Anything
   attachment-related must use `attachment_service` / `/api/v1/attachments/*`
   and the `Attachment` type. If Jotter had copied any Anchorage/older-Memos
   resource assumptions, they are wrong now.

3. **No separate tag / comment / reaction / relation services.** Tags are
   derived server-side (exposed via `UserStats.tag_count`); comments, reactions,
   relations, shares are **sub-resources of `MemoService`** (see §5.4). Do not
   look for `tag_service.proto` / `comment_service.proto` — they don't exist.

4. **`filter` is CEL.** Search and tag filtering are done by passing a CEL
   expression to `ListMemos.filter` (e.g. content/tag/time predicates), the same
   syntax used by `Shortcut.filter`. This is the mechanism for the search/tag-filter
   gap items, not new query params.

5. **Role enum:** `HOST` → `ADMIN`/`USER` (v0.26). Only relevant if Jotter ever
   checks roles (it doesn't today).

### 5.3 Memo fields available on 0.29.1 that Jotter ignores (useful for gaps)

`Memo` also carries: `tags []string` (used), `attachments []Attachment`,
`relations []MemoRelation`, `reactions []Reaction`, `parent` (set on comments),
`snippet` (used), `location`, and a computed **`property`**:
`has_link`, `has_task_list`, `has_code`, `has_incomplete_tasks`, `title`
(extracted from first H1). `property.has_task_list`/`has_incomplete_tasks` are
handy for the task-checkbox feature; `title` is handy for nicer row/detail titles.

`update_time` is available and usable as an `order_by` key (for a "recently
edited" sort).

### 5.4 Endpoints the gap items need (all v0.29.1, under `/api/v1`)

**Attachments**
- `POST /attachments` — `CreateAttachment` (fields: `filename`, `content` bytes (INPUT_ONLY), `type` MIME, optional `external_link`, optional `memo`)
- `GET /attachments` — `ListAttachments` (filter: `filename`, `mime_type`, `create_time`, `memo`)
- `GET /attachments/{id}` — `GetAttachment` (metadata; blob served by the binary endpoint)
- `PATCH /attachments/{id}` — `UpdateAttachment`
- `DELETE /attachments/{id}` — `DeleteAttachment`; `POST /attachments:batchDelete`
- `PATCH /memos/{id}/attachments` — `SetMemoAttachments` (attach uploaded files to a memo)
- `GET /memos/{id}/attachments` — `ListMemoAttachments`
- `Attachment` fields: `name` (`attachments/{id}`), `filename`, `type`, `size`, `create_time`, `external_link`, optional `memo`, optional `motion_media` (Live/Motion Photo).

**Search / tag filter**
- `GET /memos?filter=<CEL>` — reuse `ListMemos.filter`. Tag filter and text
  search are both CEL predicates. No new endpoint.

**Tags**
- Read: `GET /users/{user}:getStats` (`GetUserStats`) → `UserStats.tag_count`
  (`map<string,int32>`) for the tag list + counts; `pinned_memos`,
  `memo_created_timestamps`, `memo_updated_timestamps`, `total_memo_count` for
  stats/heatmap.
- Delete a tag: done by renaming/removing across memos server-side; in 0.29.1
  this is handled via memo content edits (there is no standalone tag-delete RPC —
  MoeMemos' "delete tag" rewrites affected memos). Treat as bulk content edit.

**Archived view**
- `GET /memos?state=ARCHIVED` (already how Jotter's `list` could be parameterized;
  it currently hard-forces `NORMAL` in `MemoList::load`).

**Comments**
- `GET /memos/{id}/comments` — `ListMemoComments` (has `order_by`, `total_size`)
- `POST /memos/{id}/comments` — `CreateMemoComment`

**Reactions**
- `GET /memos/{id}/reactions` — `ListMemoReactions` (`total_size`)
- `POST /memos/{id}/reactions` — `UpsertMemoReaction` (`reaction_type` e.g. `"👍"`)
- `DELETE /memos/{id}/reactions/{rid}` — `DeleteMemoReaction`

**Relations**
- `GET /memos/{id}/relations` — `ListMemoRelations`
- `PATCH /memos/{id}/relations` — `SetMemoRelations` (`type` `REFERENCE`|`COMMENT`)

**Share links**
- `POST /memos/{id}/shares`, `GET /memos/{id}/shares`, `DELETE /memos/{id}/shares/{sid}`,
  `GET /shares/{share_id}` (unauthenticated resolve).

**Explore**
- `GET /memos` with a public/visibility CEL filter (public feed).

**Link previews (optional)**
- `GET /memos/-/linkMetadata` / `POST /memos/-/linkMetadata:batchGet` (new v0.29).

**Stats / heatmap**
- `GET /users/{user}:getStats` (per §Tags) or `GET /users:stats` (`ListAllUserStats`,
  gained `state`/`filter` in v0.29).

**Multi-account**
- No new API — it's a client-side concern: N credential sets in the keyring +
  an account switcher. `GET /auth/me` per account for identity/avatar.

---

## 6. Prioritized gap list (Jotter → MoeMemos parity)

Complexity: **S** ≈ hours, **M** ≈ a day or two, **L** ≈ multi-day / architectural.
"Testable" = has non-GUI logic worth unit-testing (Jotter already unit-tests
`api` serde + `models` helpers, so the pattern exists); "GUI" = mostly widget work.

### Tier 1 — core note-taking parity (do first)

1. **View archived memos** — *(S, testable-light)*
   Add an Archived view/toggle; the list must be able to request
   `state=ARCHIVED`. Today `MemoList::load` hard-codes `State::Normal`.
   API: `GET /memos?state=ARCHIVED` (already supported). Restore = existing
   `set_state(Normal)`. Mostly GUI plumbing (a second stack view or a filter
   toggle) + parameterizing the existing `list`.

2. **Full-text search** — *(M, testable)*
   Search bar over the timeline. Build a CEL `filter` (content contains term)
   and pass to `ListMemos.filter`; debounce input. The CEL-string builder is
   pure logic → **unit-testable**. GUI: an `AdwSearchBar`/entry + wiring.
   API: `GET /memos?filter=<CEL>`.

3. **Tag filtering + tag list** — *(M, testable)*
   Fetch tags via `GetUserStats.tag_count`; show a tag list (sidebar or a
   flap/menu); tapping a tag sets a CEL tag filter on the list. Tag→CEL builder
   and hierarchical-tag tree grouping (`#a/b`) are pure logic → **unit-testable**.
   API: `GET /users/{me}:getStats`, `GET /memos?filter=<tag CEL>`.

4. **Real Markdown rendering** — *(M/L, testable-light)*
   Replace the raw-monospace detail label (and ideally card preview) with
   rendered Markdown: headings, bold/italic, lists, code, links, quotes. Options:
   render to Pango markup (a parser you can unit-test) or embed a WebKitGTK view
   (heavier). The Markdown→Pango transform is **unit-testable**; the widget is GUI.
   No API change.

5. **Interactive task-list checkboxes** — *(M, testable)*
   Toggle `- [ ]` / `- [x]` in-place from card/detail. Logic: find the Nth task
   line, flip it, `PATCH` memo content with `updateMask=content`. The
   line-toggle transform is pure → **unit-testable**. `Memo.property.has_task_list`
   / `has_incomplete_tasks` can drive UI hints. API: existing `PATCH /memos/{id}`.

6. **Copy & share memo text** — *(S, GUI)*
   "Copy" (to clipboard) and "Share" from the card/detail action menu. Copy is a
   clipboard call; "share" on Linux = copy or an `xdg` share portal. No API.

### Tier 2 — attachments (biggest single feature)

7. **Attachment upload in composer** — *(L, testable)*
   File/image picker → `POST /attachments` (multipart or JSON `content` bytes) →
   `SetMemoAttachments` on save. Needs the **new `attachment_service`** names.
   Parts that are pure (MIME sniffing, building the attachment/memo link payload,
   size-limit checks) are **unit-testable**; picker + preview row are GUI.
   API: `POST /attachments`, `PATCH /memos/{id}/attachments`.

8. **Attachment display in memos** — *(M/L, GUI)*
   Render image attachments inline in detail/card; non-images as download chips.
   Fetch metadata via `ListMemoAttachments`; load blobs from the attachment
   binary URL (bearer auth). Mostly GUI + async image loading. API:
   `GET /memos/{id}/attachments`, attachment blob endpoint.

9. **Attachments library screen** — *(M, GUI)*
   A gallery/list of all attachments with delete. API: `GET /attachments`,
   `DELETE /attachments/{id}` / `:batchDelete`. GUI-heavy.

### Tier 3 — composer & organize polish

10. **Tag-insertion helper in composer** — *(S, testable)*
    A toolbar/menu of existing tags (from stats) that inserts `#tag` at the
    cursor. Insertion/cursor logic is testable; list is GUI. API: `GetUserStats`.

11. **To-do toggle + auto-list continuation in composer** — *(S/M, testable)*
    Buttons to cycle a line to `- [ ]`, and continue list prefixes on Enter. Pure
    text transforms → **unit-testable**. No API.

12. **Draft autosave** — *(S, testable)*
    Persist unsaved compose text (GSettings or a state file) keyed per server;
    restore on reopen; clear on save. Persistence keying is testable; wiring GUI.

13. **Stats + activity heatmap** — *(M, testable)*
    Show memo/tag counts and a GitHub-style heatmap from
    `UserStats.memo_created_timestamps` (and/or `memo_updated_timestamps`). The
    timestamps→per-day-bucket grid is pure → **unit-testable**; the heatmap
    widget is GUI. API: `GET /users/{me}:getStats`.

### Tier 4 — social / enrichment

14. **Comments** — *(M, testable)*
    List + add comments on a memo detail page. API: `GET`/`POST
    /memos/{id}/comments`. Rendering reuses Markdown work. Payload building
    testable; thread UI GUI.

15. **Emoji reactions** — *(M, GUI)*
    Show reaction chips, add/remove. API: `GET`/`POST /memos/{id}/reactions`,
    `DELETE .../reactions/{rid}`. Mostly GUI.

16. **Relations / references** — *(M, testable)*
    Show/attach memo references. API: `GET`/`PATCH /memos/{id}/relations`
    (`type=REFERENCE`). A memo-picker + link payload; payload logic testable.

17. **Explore (public feed)** — *(M, GUI)*
    A feed of others' public memos with infinite scroll. API: `GET /memos` with a
    public/visibility CEL filter. Read-only; GUI-heavy.

18. **Share links (public tokens)** — *(S/M, GUI)*
    Create/copy/revoke a share URL for a memo. Note MoeMemos itself under-implements
    this — it's more of a web-app feature. API: `POST`/`GET`/`DELETE
    /memos/{id}/shares`, `GET /shares/{share_id}`.

### Tier 5 — architectural

19. **Multiple accounts + switcher** — *(L, testable)*
    Store N credential sets in the keyring; account switcher UI; per-account
    identity via `/auth/me`. Keyring layout/selection logic is **unit-testable**;
    switcher is GUI. Jotter's `config.rs` currently stores exactly one item
    (fixed `app`/`kind` attrs) — this needs a per-account key scheme.

20. **Offline cache / local store** — *(L, testable)*
    A local memo store (SQLite) for offline reads and later two-way sync. This is
    the deepest change (a whole sync engine + conflict resolution). Sync/merge
    logic is highly **unit-testable**; large effort. Consider read-only cache
    first, full two-way sync later. MoeMemos also offers a **local-only account**
    on top of this (optional extension).

### Explicitly de-scope for a GTK phone client (low parity value)

- iOS widgets / Siri / Shortcuts / share-extension → the analogous work is
  GNOME Shell search-provider / `.desktop` share portal / a quick-note action;
  worth a *small* separate effort, not core parity.
- Location/map, AI transcription, admin/instance settings, SSO/webhooks/PAT
  management → web-app-only surface MoeMemos also skips; not needed for parity.

---

## 7. Suggested sequencing

A pragmatic order that front-loads daily-use value and defers the big rocks:
**1 (archived) → 6 (copy/share) → 2 (search) → 3 (tag filter+list) → 4 (markdown)
→ 5 (task checkboxes) → 10/11/12 (composer polish) → 7/8/9 (attachments) →
13 (stats) → 14/15/16 (comments/reactions/relations) → 17/18 (explore/share) →
19 (multi-account) → 20 (offline).**

Rationale: items 1–6 are S/M, unblock the "I can't even filter my notes"
complaints, and mostly reuse existing plumbing. Attachments (7–9) are the single
biggest lift and carry the `resource→attachment` rename risk, so they come after
the cheap wins. Offline (20) is last because it re-architects storage.

---

## Sources

- MoeMemos repository, README, and release notes v1.2–v2.0.4, and source files
  (`MemoEditor.swift`, `Route.swift`, `Sidebar.swift`, widget & App Intent files):
  https://github.com/mudkipme/MoeMemos
- Memos server v0.29.1 proto/API surface (`proto/api/v1/` at the `v0.29.1` tag:
  `memo_service.proto`, `attachment_service.proto`, `user_service.proto`,
  `auth_service.proto`, `shortcut_service.proto`, `common.proto`, etc.):
  https://github.com/usememos/memos/tree/v0.29.1/proto/api/v1
- Memos web app pages/components at `v0.29.1` (`web/src/pages`, `web/src/components`):
  https://github.com/usememos/memos/tree/v0.29.1/web/src
- Memos v0.26→v0.29 breaking changes (release notes v0.26.0, v0.27.0, v0.28.0,
  v0.29.0, v0.29.1): https://github.com/usememos/memos/releases
- Jotter source (read locally): `~/Projects/jotter/DESIGN.md`, `README.md`,
  `Cargo.toml`, `src/*.rs`, `src/ui/*.rs`, `data/io.matv.Jotter.gschema.xml`.

*Note on confidence:* MoeMemos and web-app feature lists are drawn from the repos'
READMEs, release notes, and source-file/route/component names. A few
finer-grained UI behaviors (exact context-menu ordering, some v1-API-only
visibility semantics like "Direct/Unlisted") are as described in those sources;
the v0.29.1 server itself exposes only `PRIVATE`/`PROTECTED`/`PUBLIC` visibility,
so those extra modes are client/older-API artifacts and are not parity items.
