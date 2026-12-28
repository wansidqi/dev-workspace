# Mobile companion

DevSpace has a companion app for phones, in the `mobile` folder of the project. It is built with [NitroUI](https://nitro-ui.com) (React and TypeScript, with real native iOS and Android views) and covers looking after your work away from your desk. The desktop app is still the full workspace; the phone covers triage and notes.

## What it does

- **Projects** — the project list, a dashboard with open, done and overdue counts, and per-project segments for tasks, notes, files, repositories and time. Tasks nest as a tree with collapse/expand and a tag filter, just like [Projects](topic:projects).
- **Tasks** — open a task to see its description (the rendered note), subtasks, linked commits and attachments. Tap a task's status dot to cycle its status, or open **Edit details** to change the title, priority, branch, due date and tags. This follows the same rules as [Tasks and subtasks](topic:tasks).
- **Focus** — open work across all active projects, grouped into Overdue, Due today/tomorrow, Blocked and Up next. The tab shows a badge with the overdue count.
- **Search** — one field across project names, task titles, tags and branches, note titles and bodies, and linked commit hashes, like the desktop palette in [Search, palette and shortcuts](topic:search).
- **Notes** — read the rendered preview or edit the markdown source, with the kind chip (note, todo, script, SQL), as in [Notes](topic:notes).
- **Vault** — credential metadata only, grouped by project. Secret values are never stored on the phone; when connected to a server, **Reveal** asks for your 6-digit vault PIN, fetches that one value for the screen and hides it again after 30 seconds. Credentials added on the phone are placeholders without a secret until one is set on desktop. Setting or replacing a secret stays on desktop — see [Credentials vault](topic:credentials).

## Signing in to your workspace

The app opens on a **Sign in to DevSpace** screen: no sample or demo data is shown, and the workspace appears only after Google sign-in. Run the DevSpace server from this project (`cargo run -p devspace-server`, documented in `mobile/README.md`) — it is the same server the desktop app connects to, so both show the same workspace. Set its listen address (`api_bind`) so the phone can reach it on your network, and give the server a Google **Web application** OAuth client ID (`google_web_client_id` in `.env` or `storage.txt`), plus an **Android** OAuth client registered for the app's package and signing key so Android can mint sign-in tokens. Then enter the server's URL and tap **Sign in with Google**: on Android, Google's account picker opens, you choose your account, and the phone finishes connecting on its own. (Older setups with a **TVs and Limited Input devices** client still work through a short code at `google.com/device`.) The server's workspace is cached on the phone for offline reading; edits made on the phone are sent to the server as you make them (last write wins if the same note is edited in two places).

Each phone gets its own session token, kept on the phone so you stay signed in between launches. **Sign out** in Settings revokes it on the server and clears the cached workspace, returning to the sign-in screen. A static fallback `api_token` can still be entered on the sign-in screen under **Or connect with an access token** if your server has one configured. See [Settings and data](topic:settings) for how the desktop servers fit together.

## What stays on desktop

Git changes and history, the terminal, run commands and launching your IDE need your machine's repositories and tools, so they are not on mobile. The phone's Repositories segment lists your linked repos and linked commit counts, and its Time segment shows the current month's [Timesheet](topic:timesheet) rows built on desktop — both read-only. Executable or script attachments are badged and never auto-opened on the phone.

## Appearance

The mobile app uses the same visual language as desktop: cool graphite glass chrome with one phosphor-lime accent, the same type scale, rounded corners and 4px spacing rhythm, and status icons that carry a shape as well as a colour. Lists sit on flat hairline rows; cards frame forms, notices and reading areas. Note previews, task descriptions and the credential reveal screen use opaque surfaces so text and secrets stay readable over any wallpaper, and the active bottom tab is marked with the accent. Dark is the default, with light and follow-system options and a reduced-transparency switch in mobile Settings.
