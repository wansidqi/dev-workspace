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

**Connected mode.** Set a server base URL (and optional bearer token) in
Settings → Server connection. The app fetches the whole workspace cache,
then pushes local changes best-effort; failures surface in Settings
(`syncError`). There is no offline queue or conflict resolution yet —
last write wins, same as two desktop machines editing one note.

> There is **no sync server in this repo today**: the desktop app talks to
> MySQL + object storage directly. Connected mode needs a small server that
> implements the contract below against that same database. Until then every
> screen works against the local store, which is also how the UI is verified.

## Sync API contract

Base URL from Settings. JSON bodies.
`Authorization: Bearer <token>` when a token is set. **All ids are strings**
(desktop ids are MySQL `BIGINT`s; JSON numbers lose precision past 2^53).
Writes accept the client-generated id (desktop `new_id()` exists so several
machines can mint ids without colliding).

| Endpoint | Used for |
| --- | --- |
| `GET /health` | connection check |
| `GET /projects?includeArchived=true` | project list |
| `POST /projects`, `PATCH /projects/:id` | create / archive etc. |
| `GET /projects/:id/tasks` · `POST /tasks` · `PATCH /tasks/:id` · `DELETE /tasks/:id` | task tree (delete cascades to subtasks server-side, like `TaskRepo`) |
| `GET /projects/:id/notes` · `POST /notes` · `PATCH /notes/:id` | notes incl. `body` (markdown) |
| `GET /projects/:id/repos` | repos (name + desktop path, display only) |
| `GET /projects/:id/attachments` | file metadata (name, size, task) |
| `GET /projects/:id/credentials` | **metadata only** — never secret values |
| `POST /credentials` | add metadata (no secret field by design) |
| `GET /credentials/:id/secret` → `{ "value": "…" }` | the one reveal call; server should audit-log it |
| `GET /projects/:id/timesheet` | current-month rows |
| `GET /commit-links` | task ↔ commit mappings for the project set |

Field shapes mirror `crates/core` exactly (`status`: `todo|in_progress|blocked|done`,
priorities, note kinds, commit-link statuses, unix-second timestamps);
see `src/domain.ts` and `src/api.ts` (the client). A task's description is
its oldest note, as on desktop.

## Security model

- **Secrets are never stored on the device.** Vault screens show metadata
  only. Reveal fetches one value from the server, shows it for 30 s, then
  hides it; it is never copied to a store or clipboard by this app.
- The API token is **session-only** (memory): cleared on disconnect/relaunch.
  Use a revocable, short-lived token. (MMKV itself is unencrypted; it holds
  the workspace cache and settings, never secrets — a future version should
  move the token into a secure-storage Nitro module.)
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
  store.tsx      local-first store (MMKV-persisted, demo seed, API cache)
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
- Android: debug and release APKs build (`bun run android --build-only --release`);
  the release APK was installed on a Pixel 9 API 35 emulator and screens
  (Projects, Project detail, Task detail, Focus, Vault) checked in light and
  dark mode. Set `JAVA_HOME` to JDK 17 before building.
- iOS builds need a Mac with Xcode 27, so they are not verified from Windows.
