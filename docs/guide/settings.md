# Settings and data

Open **Settings** from the sidebar, with `Ctrl+,`, or from the palette. Changes apply at once and are remembered.

## Account

The **Account** section shows the Google account you are signed in with and a **Sign out** button. Signing out stops the terminals and run commands of that account, locks the credentials vault, clears what was loaded in memory and returns to the sign-in screen. Signing in with another Google account shows only that account's projects, tasks, notes, files, credentials and timesheet. See [Getting started](topic:getting-started).

Google sign-in uses an OAuth **Desktop app** client. Enter its client id and secret on the sign-in screen (they are saved to your system keychain), or set `google_client_id` and `google_client_secret` in `.env` or `storage.txt`. Values in `.env` take priority over `storage.txt` and the keychain. The app opens a loopback address (`http://127.0.0.1:<port>`) for Google's redirect; no separate redirect URI needs to be registered for a Desktop app client.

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

Both must be running when you start the app, or it will not open.

Settings → Data shows the local data folder, with a **Show in folder** button. Inside it:

- `storage.txt`: the server addresses and user names, as `key=value` lines. Edit it and restart the app to use other servers. A MySQL server that is not on this computer must use TLS with a certificate this computer trusts. If the connection is already encrypted by a VPN such as Tailscale, you can add `mysql_tls=off`. Never do that over the open internet or a shared network. Passwords are not in this file: unless `.env` gives them, they are read from your system keychain (service `devspace`, accounts `mysql`, `s3` and `s3_api_key`). Google OAuth values may also be set here as `google_client_id` and `google_client_secret`. There is no screen for these server settings yet.
- `.env`: optional. Values here override `storage.txt` and the keychain, using names such as `MYSQL_HOST`, `MYSQL_USER`, `MYSQL_PASSWORD`, `S3_ENDPOINT`, `S3_BUCKET`, `S3_KEY_PREFIX` and `S3_API_KEY`. Blank lines are ignored. A password written here is stored as plain text, so the keychain is safer. When `s3_api_key` (or `S3_API_KEY`) is set, the app uses the HTTP object storage API with bucket `s3_bucket`; `s3_key_prefix` (for example `devspace` with bucket `documents`) is prepended to every object key so existing keys live under `documents/devspace/...`. Otherwise it uses the S3-compatible server configured by `s3_access_key` and the `s3` keychain secret. Normally the API is on `s3_endpoint` (the gateway admin API, e.g. `http://127.0.0.1:3001`); when the read host and API are different, add `s3_api_endpoint` for uploads and deletes. Reads go to `s3_endpoint` at `/<bucket>/<key>` when it differs from `s3_api_endpoint`, falling back to the authenticated API when public reads are disabled (all buckets are private by default in the gateway).
- `machine-id`: identifies this computer.
- `settings.txt`: the settings on this page, including the Google account remembered on this computer (`google_sub`). Clearing that value or clicking **Sign out** asks you to sign in again.
- `cache/`: copies of attachments you opened.

## Several computers

Accounts are shared through the database: sign in with the same Google account on another computer and you see the same projects, tasks and notes. Each account's data is separate from other Google accounts using the same servers. A change made elsewhere shows when you next select the project. If two computers edit the same note, the last save wins.

- Repository paths and project folders belong to each computer. A repository linked elsewhere shows as unreadable; there is no way yet to set its path without linking it again, which removes its commit mappings.
- Saved credentials open on every computer with your PIN. See [Credentials vault](topic:credentials).

## Phone companion

The companion phone app lives in the `mobile` folder of this project. It shows your projects, tasks, notes and timesheet on iOS and Android, with the vault in metadata-only form. It runs on sample data until pointed at the DevSpace HTTP server (run `cargo run -p devspace-server` from this project), which shares the same MySQL database and object storage as the desktop app. See [Mobile companion](topic:mobile).

## Backup, export and import

The app has no backup, export or import for now. Back up the MySQL database and the storage bucket with your server's own tools.
