# Getting started

Devspace is a workspace for developers. It keeps your projects, tasks, notes, files, credentials and git history in one place, and starts your own IDE and terminal. It does not replace your IDE: it is the layer around it.

Your data is kept on servers you run: a MySQL database and object storage, which can both be on this computer. A small DevSpace server (`devspace-server`, run from this project with `cargo run -p devspace-server`) sits in front of them, and the desktop app and the phone app both connect to it. See [Settings and data](topic:settings).

## Signing in

The desktop app signs in with Google through the DevSpace server. On first launch it shows a **Sign in to DevSpace** screen: click **Sign in with Google**, finish in your browser, and the app returns on its own (the server exchanges the Google sign-in for a session token for this computer). The session is remembered in your system keychain until you sign out from [Settings](topic:settings).

Each Google account has its own projects, tasks, notes, files, credentials, timesheet and vault PIN. Signing out revokes this computer's session and hides everything from the previous account. The phone app signs in with Google too — on Android through the system account picker, elsewhere with a short code at `google.com/device` — see [Mobile companion](topic:mobile).

The server address comes from `api_url` (or `api_bind`, default `127.0.0.1:8787`) in your data folder. Google sign-in needs a **Desktop app** OAuth client (`google_client_id` and `google_client_secret` in `.env` or `storage.txt`, or in your system keychain). If the server is not running or sign-in fails, the screen says why and lets you try again. A static `api_token` with `api_user` still works as a fallback for scripts and headless use. See [Settings and data](topic:settings).

## The window

- **Title bar.** The brand on the left, a search field in the middle that opens the [command palette](topic:search), and three small round window controls on the right (minimise, maximise, close).
- **Sidebar.** Your projects at the top. Under **Workspace**: Git, Run commands, Timesheet, Credentials, Settings and Documentation (this guide).
- **Canvas.** The page you are on: a project, a task, a note or one of the Workspace views.
- **Terminal.** A panel on the right with tabs, one set per project. Show or hide it with `` Ctrl+` ``. See [Terminal and run commands](topic:terminal).

## First steps

1. **Start the DevSpace server and sign in.** Run `cargo run -p devspace-server`, then click **Sign in with Google** in the app; the session is remembered on this computer.
2. **Create a project.** Press the plus beside **Projects** (or `Ctrl+Shift+N`), type a name and press Enter.
3. **Link a git repository.** On the project page, link one or more repositories in the side rail. See [Projects](topic:projects).
4. **Add tasks.** Use **New task** on the project page. Tasks can have subtasks at any depth. See [Tasks and subtasks](topic:tasks).
5. **Write notes.** Add a note to the project, or write a task's description. Notes are Markdown. See [Notes](topic:notes).
6. **Open your editor.** **Open in IDE** on the project page starts the IDE you chose in [Settings](topic:settings).

## This guide

Pick a topic on the left, or start here:

- [Projects](topic:projects): create, switch and archive projects, and link repositories.
- [Tasks and subtasks](topic:tasks): the task tree, status, priority, due dates, tags and GitHub issues.
- [Notes](topic:notes) and the [Markdown reference](topic:markdown): writing, references between notes and tasks, slash commands and alerts.
- [Attachments](topic:attachments): files on a project or task.
- [Credentials vault](topic:credentials): encrypted secrets for a project.
- [Git](topic:git): changes, history, branches, sync, rebase, and mapping commits to tasks.
- [Terminal and run commands](topic:terminal): the terminal panel and saved commands with a live log.
- [Timesheet](topic:timesheet): a monthly table of work built from your commits.
- [Search, palette and shortcuts](topic:search): the command palette and every shortcut.
- [Settings and data](topic:settings): appearance, IDE, GitHub, and where your data is kept.

## Finding your way

- `F1` opens this guide from anywhere.
- `Ctrl+K` (or `Ctrl+Shift+P`) opens the command palette. It finds commands, projects, tasks, notes and commits.
- Every shortcut is listed in [Search, palette and shortcuts](topic:search).

## Look and feel

The app is dark by default. In [Settings](topic:settings) you can switch to light or follow the system, make surfaces opaque (reduced transparency) and turn the animations off (reduced motion).
