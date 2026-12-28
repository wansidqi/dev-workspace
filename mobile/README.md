# DevSpace Mobile

A NitroUI (React + TypeScript, native iOS/Android views) companion for the
DevSpace desktop app in `../crates`. It covers triage on the go: projects,
the task tree, focus (overdue/due work), notes, search, vault metadata and
the timesheet — with the same graphite + phosphor-lime theme tokens as
desktop (`src/theme.ts` mirrors `crates/app/src/theme.rs`).

## Run it

Prerequisites are in the [NitroUI installation guide](https://nitro-ui.com/docs/installation)
(Bun; Xcode 27 on Apple Silicon for iOS; JDK 17 + Android SDK 36 + NDK 29 for Android).

```sh
cd mobile
bun install          # prepares the native projects (postinstall)
bun run typecheck
bun run start        # dev server; press i (iOS) or a (Android)
bun run android      # build + open on an Android emulator/device
bun run ios          # build + open on an iOS simulator (Mac only)
```

App identity: display name **DevSpace**, Android applicationId and iOS bundle
id `com.devspace.mobile` (change signing/bundle settings in `android/` and
`ios/` before publishing — those folders are yours, per NitroUI's model).

## Two modes

**Demo / local mode (default).** With no server URL configured the app runs
on a seeded workspace stored on-device in MMKV (`src/demo.ts`, `src/store.tsx`).
Everything works offline: create projects/tasks/notes, cycle statuses, edit
descriptions, search. "Reset demo data" in Settings restores the sample.

**Connected mode.** Enter the server base URL in Settings → Server & sign-in
and tap **Sign in with Google**: on Android the native Credential Manager
picker returns a Google ID token and the server verifies it (signature,
audience and a one-time nonce) and returns a per-device session token stored
in MMKV so the phone stays signed in until Sign out, which revokes it. Native
sign-in uses `nitro-google-signin` (Credential Manager on Android, Google
Sign-In SDK on iOS); the server verifies the ID token locally against
Google's keys, audience and a one-time nonce. Where native sign-in is
unavailable (a server without a Web client configured) the app falls back
to Google's device flow brokered by the server (a short code at
`google.com/device`). The server is `crates/server`
(`cargo run -p devspace-server`), which exposes the same MySQL 8 database and
object storage the desktop app uses — see "Running the server" below.
A static fallback token can still be pasted in Settings if the server has
`api_token` configured. Connecting fetches
workspace metadata first (notes come without bodies, so it is fast), then
hydrates note bodies a few at a time in the background; opening a note whose
body is not loaded yet fetches just that note and shows "Loading note…" until
it arrives. Note search matches every title immediately and bodies as they
finish loading. Local changes are pushed best-effort; failures surface in
Settings (`syncError`). The workspace cache is written to MMKV shortly after
changes settle (debounced), not on every state update. There is no offline
queue or conflict resolution yet — last write wins, same as two desktop
machines editing one note.

## Running the server

```sh
# once: desktop data dir already has storage.txt / .env, and you have signed
# in once in the desktop app so a users row exists
cargo run -p devspace-server
```

The desktop app connects to the same server (`crates/api`), so both show the
same workspace. Server settings live beside the desktop settings in the data
directory:

- `api_bind` — listen address, default `127.0.0.1:8787`. Use `0.0.0.0:8787`
  to reach it from your phone on the same network.
- `api_url` — address the apps use to reach the server; defaults to
  `http://127.0.0.1:<port of api_bind>`. Set it when the phone reaches the
  server at a LAN IP or through a proxy.
- `google_client_id` / `google_client_secret` — the **Desktop app** Google
  OAuth client used for desktop sign-in (also `GOOGLE_CLIENT_ID` /
  `GOOGLE_CLIENT_SECRET` in `.env` or the keychain).
- `google_web_client_id` — a **Web application** Google OAuth client ID
  (`GOOGLE_WEB_CLIENT_ID` in `.env` or the keychain): the audience Android
  native sign-in ID tokens are issued to. Only the public ID is configured;
  verification needs no secret. Android native sign-in also requires an
  **Android** OAuth client registered in the same Google Cloud project for
  package `com.devspace.mobile` and your signing key's SHA-1 (the debug
  keystore's today, since release builds are signed with it; register your
  own keystore's SHA-1 too if you ever sign releases differently) so Play
  services will mint tokens for the app.
- `google_device_client_id` / `google_device_client_secret` — a Google OAuth
  client of type **TVs and Limited Input devices** used for the phone's
  device-flow fallback sign-in (also `GOOGLE_DEVICE_CLIENT_ID` /
  `GOOGLE_DEVICE_CLIENT_SECRET`). Create it in Google Cloud Console →
  Credentials; no redirect URI is needed.
- Optional static fallback: `api_user` (email or Google subject id) and
  `api_token` (also keychain account `api_token`). Only used when both are
  set; scripts and headless clients can send it as a bearer token.

Sign-in endpoints (public): `POST /auth/google/desktop` (code + PKCE verifier
from the desktop loopback flow), `GET /auth/google/android` +
`POST /auth/google/android` (Web client ID + one-time nonce, then the ID
token), `POST /auth/google/device/start`, `POST /auth/google/device/poll`.
Each successful sign-in creates a row in the
`sessions` table (migration 4; only the SHA-256 hash of the token is stored)
and returns the bearer token once. `POST /auth/signout` (authenticated)
revokes the calling session. The server caches token → account in memory so
auth adds no database round trip per request; the cache is rebuilt lazily
after a restart.

The server runs migrations on start, logs only method/path/status (never
headers, tokens, PINs, sign-in codes or secret values), and requires
`Authorization: Bearer <token>` on every route except `GET /health` and the
sign-in routes.

## Sync API (implemented in `crates/server`)

Base URL from Settings. JSON bodies. `Authorization: Bearer <session token>`
on every route except the public ones. **All ids are strings** (desktop ids
are MySQL `BIGINT`s; JSON numbers lose precision past 2^53); the mobile app
generates client ids as decimal strings within the safe-integer range. Errors
are `{"error": "..."}`.

| Endpoint | Used for |
| --- | --- |
| `GET /health` | connection check (no auth) |
| `GET /auth/google/android`, `POST /auth/google/android` | Android native sign-in config (Web client ID + nonce) and ID-token exchange (no auth) |
| `POST /auth/google/device/start`, `POST /auth/google/device/poll`, `POST /auth/signout` | Google device sign-in fallback and sign-out (no auth for the first two) |
| `GET /projects?includeArchived=true` | project list |
| `POST /projects`, `PATCH /projects/:id` | create / archive / rename etc. |
| `GET /projects/:id/tasks` · `POST /tasks` · `PATCH /tasks/:id` · `DELETE /tasks/:id` | task tree (delete cascades to subtasks and removes their note/attachment objects) |
| `GET /projects/:id/notes?bodies=false` · `GET /notes/:id` · `POST /notes` · `PATCH /notes/:id` | note metadata (no bodies) · one note incl. `body` (markdown, stored in object storage) · create · edit |
| `GET /projects/:id/repos` | repos (name + desktop path, display only) |
| `GET /projects/:id/attachments` | file metadata (name, size, task) |
| `GET /projects/:id/credentials` | **metadata only** — never secret values |
| `POST /credentials` | add metadata only; no secret field by design |
| `GET /credentials/:id/secret` + `X-Vault-Pin` header → `{ "value": "…" }` | the one reveal call; PIN sent in a header, never in the URL |
| `GET /projects/:id/timesheet` (`?month=YYYY-MM`, default current UTC month) | month rows |
| `GET /commit-links` | task ↔ commit mappings for the project set |

Field shapes mirror `crates/core` exactly (`status`: `todo|in_progress|blocked|done`,
priorities, note kinds, commit-link statuses, unix-second timestamps);
see `src/domain.ts` and `src/api.ts` (the client). A task's description is
its oldest note, as on desktop. Task tags follow the same rules (≤32 chars,
no commas, unique ignoring case, first spelling kept).

## Security model

- **Secrets are never stored on the device.** Vault screens show metadata
  only. Reveal asks for the vault PIN, sends it in `X-Vault-Pin` for that one
  request, and the server derives the key per request (nothing cached); the
  value is shown for 30 s, then hidden; it is never copied to a store or
  clipboard by this app. Credentials added from the phone are metadata-only
  placeholders until a secret is set on desktop.
- The bearer token is this device's **revocable Google sign-in session**,
  stored in MMKV so the phone stays signed in until **Sign out** (which
  revokes it on the server). The server keeps only its SHA-256 hash. Never
  sign in with a Google password in the app, and treat the phone as holding a
  session credential: anyone with the unlocked device can act as the account
  until Sign out. MMKV is unencrypted; a future version can move the token to
  a secure-storage Nitro module. Use HTTPS or a trusted LAN for the server
  connection. Because the server is self-hosted, the Android build permits
  cleartext HTTP to whatever base URL is configured
  (`res/xml/network_security_config.xml`); without it Android blocks LAN
  servers entirely. iOS permits local networking via `NSAllowsLocalNetworking`.
- Attachments with risky extensions (the `core::is_launch_risky` list) are
  badged and never auto-opened.
- Credential *setting* stays on desktop, where the PIN-derived vault key is.

## Deliberately not on mobile

Git changes/history, terminal, run commands, IDE launch, credential editing
and PDF rendering need your machine's repos and tools; they stay in the
desktop app and are labelled as such in the UI. The mobile `Repos` and
`Time` segments are read-only views of desktop data.

## Layout

```
src/
  App.tsx        root stack + custom tab bar (Projects/Focus/Search/Vault/Settings)
  store.tsx      local-first store (MMKV-persisted with debounced writes, demo seed, API cache, note-body hydration)
  api.ts         sync API client (contract above)
  domain.ts      types + rules mirrored from crates/core (tags, risky files, trees)
  theme.ts       GlassTheme tokens (dark first, light, reduced transparency)
  markdown.tsx   note preview renderer (headings, checklists, code, tables)
  ui.tsx         primitives: Pressable/Button/Chip/Segmented/Card/TextField
  screens/       Projects, ProjectDetail, TaskDetail, Note, Focus, Search,
                 Vault, CredentialDetail, Settings
android/ ios/    native projects created by create-nitro-ui (SDK 0.8.0)
```

## Verification status

- `bun run typecheck` passes.
- The server (`devspace-server`) has DB-backed tests: `cargo test -p devspace-server`
  (needs `DEVSPACE_TEST_MYSQL`, like the storage tests). Connected mode was
  verified against those tests; end-to-end on a phone needs your server token.
- Android: debug and release APKs build (`bun run android --build-only --release`);
  the release APK was installed on a Pixel 9 API 35 emulator and screens
  (Projects, Project detail, Task detail, Focus, Vault) checked in light and
  dark mode. Set `JAVA_HOME` to JDK 17 before building.
- iOS builds need a Mac with Xcode 27, so they are not verified from Windows.
