# Jotter

A native GTK4/libadwaita client for [Memos](https://usememos.com), the self-hosted note-taking app.

The main target is a phone running GNOME Shell Mobile (aarch64, around 360-430 px wide), but it scales up to the desktop fine. It is the Memos counterpart to [Anchorage](https://github.com/syntheit/anchorage), our Linkding client, and is built the same way. UX borrows from MoeMemos. App id: `io.matv.Jotter`.

## What it does

On first launch you enter your Memos server URL and an access token (Memos, Settings, My Account, Access Tokens). The token is stored in your keyring via the Secret Service; the URL goes to GSettings. From there you get a timeline of your memos, newest first with pinned memos on top, showing a content preview, date, visibility and tag badges.

Tap a memo to open it, then edit, pin, archive or delete it. The plus button opens a composer where you write Markdown; tags are written inline as `#tag` and the server pulls them out. You can set a memo's visibility to private, protected or public.

Layout adapts with an `AdwBreakpoint` at 550 px: a bottom view switcher on phones, a header switcher on the desktop. The composer and dialogs turn into bottom sheets on narrow windows.

## Build and run

Everything is in the Nix flake, so you do not need a host Rust toolchain or GTK dev packages.

```sh
# Enter the dev shell (Rust toolchain, gtk4, libadwaita, pkg-config, ...).
# The shellHook compiles the GSettings schema and sets GSETTINGS_SCHEMA_DIR.
nix develop

cargo run
```

Or build the packaged binary:

```sh
nix build            # produces ./result/bin/jotter
./result/bin/jotter
```

If you run `cargo` outside the Nix shell you need to compile the GSettings schema yourself first (`glib-compile-schemas data` and `export GSETTINGS_SCHEMA_DIR=$PWD/data`), otherwise `gio::Settings` will abort on startup.

To build for aarch64 (for the phone):

```sh
nix build .#packages.aarch64-linux.jotter
```

## The Memos API

Jotter targets the Memos v0.26 API (it also works with v0.25). Memos exposes its gRPC service as a REST facade under `/api/v1`, with proto3 JSON bodies (camelCase fields, enum values as their string names like `PRIVATE` and `NORMAL`). Auth is a personal access token sent as a bearer token.

It uses these endpoints:

- `GET /api/v1/auth/me` to verify the token on connect
- `GET /api/v1/memos` to list, with `pageSize`, `pageToken`, `state` and `orderBy`
- `POST /api/v1/memos` to create
- `PATCH /api/v1/memos/{id}` to update (with an `updateMask` for the changed fields)
- `DELETE /api/v1/memos/{id}` to delete

There is no Memos crate, so `api.rs` is a small hand-rolled `reqwest` client that talks JSON directly.

## Internals (brief)

Plain gtk4-rs and libadwaita, no relm4. The app is small enough that builder-pattern Rust stays readable without `.ui` templates.

`reqwest` and `oo7` both need a tokio reactor that the GLib executor does not provide. `runtime::spawn` runs async work on a shared tokio runtime and delivers results back to the GTK thread via `async-channel` and `glib::spawn_future_local`. All network and keyring calls go through this path, and errors surface as toasts.

The UI never touches wire types directly. `api::MemoView` is the owned, cloneable view model that widgets store and pass around.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
