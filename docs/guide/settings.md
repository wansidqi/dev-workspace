# Settings and data

Open **Settings** from the sidebar, with `Ctrl+,`, or from the palette. Changes apply at once and are remembered.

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
- **Object storage** (S3-compatible) holds note bodies and attached files.

Both must be running when you start the app, or it will not open.

Settings → Data shows the local data folder, with a **Show in folder** button. Inside it:

- `storage.txt`: the server addresses and user names, as `key=value` lines. Edit it and restart the app to use other servers. A MySQL server that is not on this computer must use TLS with a certificate this computer trusts. If the connection is already encrypted by a VPN such as Tailscale, you can add `mysql_tls=off`. Never do that over the open internet or a shared network. Passwords are not in this file: unless `.env` gives them, they are read from your system keychain (service `devspace`, accounts `mysql` and `s3`). There is no screen for these settings yet.
- `.env`: optional. Values here override `storage.txt` and the keychain, using names such as `MYSQL_HOST`, `MYSQL_USER` and `MYSQL_PASSWORD`. Blank lines are ignored. A password written here is stored as plain text, so the keychain is safer.
- `machine-id`: identifies this computer.
- `settings.txt`: the settings on this page.
- `cache/`: copies of attachments you opened.

## Several computers

Computers that use the same database share projects, tasks and notes. A change made elsewhere shows when you next select the project. If two computers edit the same note, the last save wins.

- Repository paths and project folders belong to each computer. A repository linked elsewhere shows as unreadable; there is no way yet to set its path without linking it again, which removes its commit mappings.
- Saved credentials open on every computer with your master passphrase. See [Credentials vault](topic:credentials).

## Backup, export and import

The app has no backup, export or import for now. Back up the MySQL database and the storage bucket with your server's own tools.
