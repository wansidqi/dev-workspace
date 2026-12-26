# Credentials vault

The vault keeps a project's passwords, tokens and keys, encrypted. Open it from **Credentials** in the sidebar (`Ctrl+Shift+L`). It needs a selected project, and each project has its own vault.

## How they are protected

- Every secret is encrypted with XChaCha20-Poly1305 and a fresh random nonce, and is tied to its project so a copied ciphertext does not open elsewhere.
- The key is made from your **6-digit PIN** (with Argon2id). Neither the PIN nor the key is stored anywhere, so the same PIN works on any computer that uses your database.
- Secrets are wiped from memory after use where possible, and are never written to logs or error messages.
- The vault is always drawn on an opaque surface, never see-through.

## The PIN

- The first time, choose a 6-digit PIN and type it twice.
- After that the app asks for it once each time it starts, when you first want your credentials. It stays unlocked until you close the app.
- **If you forget it, your saved secrets cannot be recovered.** There is no reset and no way to change the PIN yet.
- A secret saved before the PIN existed cannot be opened. Edit that credential and type the secret again.

## Using it

- **Add.** Press **New credential** at the top right to open a modal form. Enter a label, optionally a username and a host, then the secret, and choose the kind. The secret box shows one `*` per character and cannot be copied from. Press **Save credential** (or `Ctrl+S`); **Cancel**, **Esc**, the close button or a click outside the modal closes the form without saving.
- **Reveal.** Shows the value. It hides again by itself after 15 seconds, when you switch project and when you leave the view.
- **Copy.** Puts the value on the clipboard. The clipboard is cleared after 30 seconds if it still holds the secret.
- **Edit.** Change the label, username or host in place. To replace the secret, type the new value in the secret box and press **Replace**; an empty box keeps the old one.
- **Delete.** Click once, then confirm with a second click.

## Environment variables (.env)

The vault keeps several named `.env` blocks per project, each stored as its own encrypted entry. Use one per group, for example `frontend`, `backend` and `database`. There is also an unnamed default block. Blocks sit below the individual-credentials list and stay separate from it; press **Add .env block** in their header to open the editor as a modal. **Edit** opens the same modal with the block's name and rows, and the close button, **Cancel**, **Esc** or a click outside cancels the edit.

- **Add.** Press **Add .env block**, type a name (leave it empty for the default block), then fill the variables. Use the **One by one** / **Bulk text** toggle to choose how: One by one shows a key and value field per row with **Add variable** and a trash button, while Bulk text is a single multiline box of `KEY=value` lines (comments starting with `#` and blank lines are allowed there). If you switch from Bulk text to One by one, the text is checked first and each line becomes a row; comments and blank lines are dropped. Empty rows are ignored; a row without a key or with an invalid variable name is rejected, with the row or line number shown. Names are trimmed, unique per project ignoring case, up to 40 characters, and the name `Default` is kept for the unnamed block. Press **Save** (or `Ctrl+S`); **Cancel** (or `Esc`) discards the edit. A new block needs at least one row or line.
- **Reveal.** Each block has its own Reveal / Hide and shows one row per variable. Each row has a copy button for its value alone. It hides again by itself after 15 seconds, when you switch project and when you leave the view.
- **Copy.** The row's **Copy** button copies that block's whole contents in `KEY=value` lines to the clipboard. The clipboard is cleared after 30 seconds if it still holds the secret.
- **Edit.** Opens the block with its name and decrypted rows, so you can rename it and change or remove rows. Saving a block with no rows removes it.
- **Delete.** Click the trash button once, then confirm with the second click.

## Good to know

- The database holds only the encrypted form. A 6-digit PIN is convenient but not strong: someone who copies the database can try every PIN. Keep the database private.
- A secret can be up to 32 KiB and a label up to 100 characters. Each `.env` block can also be up to 32 KiB.
- Injecting a credential or a `.env` block into a terminal as environment variables is not available yet.
