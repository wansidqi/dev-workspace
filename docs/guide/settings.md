# Settings and data

Open **Settings** from the sidebar, with `Ctrl+,`, or from the palette. Changes apply at once and are remembered.

## Account

The **Account** section shows the Google account you are signed in with and a **Sign out** button. Signing out stops the terminals and run commands of that account, revokes this computer's session on the server, locks the credentials vault, clears what was loaded in memory and returns to the sign-in screen. Signing in with another Google account shows only that account's projects, tasks, notes, files, credentials and timesheet. See [Getting started](topic:getting-started).

Sign-in uses Google's OAuth with a **Desktop app** client: `google_client_id` and `google_client_secret` in `.env` or `storage.txt` (or the keychain accounts of the same names). Each device gets its own session token, stored only as a hash in the server's `sessions` table and kept on this computer in the system keychain as `session_token`. The app reaches the server at `api_url` (or `api_bind`, default `127.0.0.1:8787`). A static fallback token (`api_token` with `api_user`) still works for scripts and headless use; it is not a device session and cannot be revoked individually. Vault operations send your PIN in a header for that one request; the server derives the key and caches it for 30 minutes.

## Appearance

- **Theme.** Dark (the default), Light, or Follow system. Cycling it is also a palette command.
- **Transparency.** Normal or reduced. Reduced makes every surface opaque and turns off the window blur. It is also a palette command.
- **Motion.** Normal or reduced. Reduced turns the animations off. The app does not read the system setting, so this is manual.

## Terminal and IDE

- **Scrollback** is how many lines of output a new terminal keeps, from 100 to 100,000 (2,000 by default). A running terminal keeps the size it started with.
- **IDE command** is what **Open in IDE** runs, `code` by default. Write it like a command line; the project folder is added as one argument. See [Projects](topic:projects).

## Git

- **Background fetch** fetches every linked repository every 5 minutes. It is off by default.
- **GitHub** is off by default, and nothing contacts GitHub while it is off. Turn it on to see pull requests and CI status, and to sync issues as tasks (see [Tasks and subtasks](topic:tasks)). Sign in with GitHub's device flow (the app shows a code and opens GitHub's page) or paste a personal access token. The device flow needs an OAuth app with **Enable Device Flow** ticked: enter its client id here. The token is kept in your system keychain. **Sign out** removes it.

## Data

Your data is kept on servers you run:

- **MySQL 8** holds projects, tasks, links, credentials (encrypted) and the timesheet.
- **Object storage** holds note bodies and attached files. MySQL keeps only each object's key and size, never the file bytes. Inside the bucket, objects are grouped by project name, for example `abenson/notes/...` and `abenson/attachments/...`.

The DevSpace server connects to both, and the apps connect to the server, so all three must be running (or reachable) when you start the apps.

Settings → Data shows the local data folder, with a **Show in folder** button. Inside it:

- `storage.txt`: the server addresses and user names, as `key=value` lines. Edit it and restart the server (and the app) to use other servers. For the DevSpace server it also holds `api_bind` (listen address, default `127.0.0.1:8787`) and `api_url` (address the apps use to reach it, default `http://127.0.0.1:<port of api_bind>`). Optional fallback: `api_user` and `api_token`, a static token for scripts. A MySQL server that is not on this computer must use TLS with a certificate this computer trusts. If the connection is already encrypted by a VPN such as Tailscale, you can add `mysql_tls=off`. Never do that over the open internet or a shared network. Passwords, tokens and Google secrets are not in this file: unless `.env` gives them, they are read from your system keychain (service `devspace`, accounts `mysql`, `s3`, `s3_api_key`, `api_token`, `session_token`, `google_client_id` and `google_client_secret`). There is no screen for these server settings yet.
- `.env`: optional. Values here override `storage.txt` and the keychain, using names such as `MYSQL_HOST`, `MYSQL_USER`, `MYSQL_PASSWORD`, `S3_ENDPOINT`, `S3_BUCKET`, `S3_KEY_PREFIX`, `S3_API_KEY`, `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `GOOGLE_WEB_CLIENT_ID`, `GOOGLE_DEVICE_CLIENT_ID` and `GOOGLE_DEVICE_CLIENT_SECRET`. Blank lines are ignored. A password or token written here is stored as plain text, so the keychain is safer. When `s3_api_key` (or `S3_API_KEY`) is set, the server uses the HTTP object storage API with bucket `s3_bucket`; `s3_key_prefix` (for example `devspace` with bucket `documents`) is prepended to every object key so existing keys live under `documents/devspace/...`. Otherwise it uses the S3-compatible server configured by `s3_access_key` and the `s3` keychain secret. Normally the API is on `s3_endpoint` (the gateway admin API, e.g. `http://127.0.0.1:3001`); when the read host and API are different, add `s3_api_endpoint` for uploads and deletes. Reads go to `s3_endpoint` at `/<bucket>/<key>` when it differs from `s3_api_endpoint`, falling back to the authenticated API when public reads are disabled (all buckets are private by default in the gateway).
- `machine-id`: identifies this computer.
- `settings.txt`: the settings on this page. Clearing the saved project or task restores the default selection.
- `cache/`: copies of attachments you opened.

## Several computers

Accounts are shared through the server and its database: connect another computer or the phone to the same DevSpace server with its token and you see the same projects, tasks and notes. Each account's data is separate from other accounts using the same servers. A change made elsewhere shows when you next select the project. If two computers edit the same note, the last save wins.

- Repository paths and project folders belong to the server's data folder. A repository linked elsewhere shows as unreadable; there is no way yet to set its path without linking it again, which removes its commit mappings.
- Saved credentials open on every computer with your PIN. See [Credentials vault](topic:credentials).

## Phone companion

The companion phone app lives in the `mobile` folder of this project. It shows your projects, tasks, notes and timesheet on iOS and Android, with the vault in metadata-only form. It runs on sample data until pointed at the DevSpace server (run `cargo run -p devspace-server` from this project), the same server the desktop app uses. See [Mobile companion](topic:mobile).

## Backup, export and import

The app has no backup, export or import for now. Back up the MySQL database and the storage bucket with your server's own tools.
