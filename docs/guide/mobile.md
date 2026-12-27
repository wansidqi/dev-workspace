# Mobile companion

DevSpace has a companion app for phones, in the `mobile` folder of the project. It is built with [NitroUI](https://nitro-ui.com) (React and TypeScript, with real native iOS and Android views) and covers looking after your work away from your desk. The desktop app is still the full workspace; the phone covers triage and notes.

## What it does

- **Projects** — the project list, a dashboard with open, done and overdue counts, and per-project segments for tasks, notes, files, repositories and time. Tasks nest as a tree with collapse/expand and a tag filter, just like [Projects](topic:projects).
- **Tasks** — open a task to see its description (the rendered note), subtasks, linked commits and attachments. Tap a task's status dot to cycle its status, or open **Edit details** to change the title, priority, branch, due date and tags. This follows the same rules as [Tasks and subtasks](topic:tasks).
- **Focus** — open work across all active projects, grouped into Overdue, Due today/tomorrow, Blocked and Up next. The tab shows a badge with the overdue count.
- **Search** — one field across project names, task titles, tags and branches, note titles and bodies, and linked commit hashes, like the desktop palette in [Search, palette and shortcuts](topic:search).
- **Notes** — read the rendered preview or edit the markdown source, with the kind chip (note, todo, script, SQL), as in [Notes](topic:notes).
- **Vault** — credential metadata only, grouped by project. Secret values are never stored on the phone; when connected to a server, **Reveal** asks for your 6-digit vault PIN, fetches that one value for the screen and hides it again after 30 seconds. Credentials added on the phone are placeholders without a secret until one is set on desktop. Setting or replacing a secret stays on desktop — see [Credentials vault](topic:credentials).

## Demo data and connecting a server

With no server configured, the mobile app runs on sample data stored on the phone, so every screen works offline. Changes you make there persist across launches, and **Reset demo data** in the mobile Settings restores the sample.

To use your real workspace, run the DevSpace server from this project (`cargo run -p devspace-server`, documented in `mobile/README.md`) — it is the same server the desktop app connects to, so both show the same workspace. It needs a static access token and the account it acts as (`api_token` and `api_user`), and its listen address (`api_bind`) set for the phone to reach it on your network. Then point the mobile **Settings → Server connection** at the server's URL, enter the token, and press **Connect & sync**. Connecting replaces the phone's local data with your account's workspace and caches it for offline reading; edits made on the phone are sent to the server as you make them (last write wins if the same note is edited in two places).

The access token you enter is kept in memory for that session only and is never saved on the phone. See [Settings and data](topic:settings) for how the desktop servers fit together.

## What stays on desktop

Git changes and history, the terminal, run commands and launching your IDE need your machine's repositories and tools, so they are not on mobile. The phone's Repositories segment lists your linked repos and linked commit counts, and its Time segment shows the current month's [Timesheet](topic:timesheet) rows built on desktop — both read-only. Executable or script attachments are badged and never auto-opened on the phone.

## Appearance

The mobile app uses the same theme as desktop: dark by default, with light and follow-system options and a reduced-transparency setting, in the mobile Settings.
