# Getting started

Devspace is a workspace for developers. It keeps your projects, tasks, notes, files, credentials and git history in one place, and starts your own IDE and terminal. It does not replace your IDE: it is the layer around it.

Your data is kept on servers you run: a MySQL database and S3-compatible object storage, which can both be on this computer. The app needs those two servers to start. See [Settings and data](topic:settings).

## Signing in

Devspace signs in with Google. On first launch it shows a sign-in screen: click **Sign in with Google**, finish in your browser, and the app returns on its own. The account is remembered on this computer until you sign out from [Settings](topic:settings).

Each Google account has its own projects, tasks, notes, files, credentials, timesheet and vault PIN. Signing out hides everything from the previous account, and signing in with another Google account starts with that account's data only.

Google sign-in needs an OAuth **Desktop app** client from Google Cloud Console (APIs & Services → Credentials). Enter its client id and secret on the sign-in screen, or provide them in the data folder as `google_client_id` and `google_client_secret` in `storage.txt` or `.env`; credentials entered on the screen are kept in your system keychain. See [Settings and data](topic:settings).

## The window

- **Title bar.** The brand on the left, a search field in the middle that opens the [command palette](topic:search), and three small round window controls on the right (minimise, maximise, close).
- **Sidebar.** Your projects at the top. Under **Workspace**: Git, Run commands, Timesheet, Credentials, Settings and Documentation (this guide).
- **Canvas.** The page you are on: a project, a task, a note or one of the Workspace views.
- **Terminal.** A panel on the right with tabs, one set per project. Show or hide it with `` Ctrl+` ``. See [Terminal and run commands](topic:terminal).

## First steps

1. **Sign in with Google.** Use the sign-in screen; the app remembers the account on this computer.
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
