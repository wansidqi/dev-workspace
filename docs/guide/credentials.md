# Credentials vault

The vault keeps a project's passwords, tokens and keys, encrypted. Open it from **Credentials** in the sidebar (`Ctrl+Shift+L`). It needs a selected project, and each project has its own vault.

## How they are protected

- Every secret is encrypted with XChaCha20-Poly1305 and a fresh random nonce, and is tied to its project so a copied ciphertext does not open elsewhere.
- The key is made from your **master passphrase** (with Argon2id). Neither the passphrase nor the key is stored anywhere, so the same passphrase works on any computer that uses your database.
- Secrets are wiped from memory after use where possible, and are never written to logs or error messages.
- The vault is always drawn on an opaque surface, never see-through.

## The master passphrase

- The first time, choose a passphrase of at least 12 characters and type it twice.
- After that the app asks for it once each time it starts, when you first want your credentials. It stays unlocked until you close the app.
- **If you forget it, your saved secrets cannot be recovered.** There is no reset and no way to change the passphrase yet.
- A secret saved before the passphrase existed cannot be opened. Edit that credential and type the secret again.

## Using it

- **Add.** Enter a label, choose the kind, optionally a username and a host, then the secret. The secret box shows one `*` per character and cannot be copied from.
- **Reveal.** Shows the value. It hides again by itself after 15 seconds, when you switch project and when you leave the view.
- **Copy.** Puts the value on the clipboard. The clipboard is cleared after 30 seconds if it still holds the secret.
- **Edit.** Change the label, username or host in place. To replace the secret, type the new value in the secret box and press **Replace**; an empty box keeps the old one.
- **Delete.** Click once, then confirm with a second click.

## Good to know

- The database holds only the encrypted form. A short or common passphrase can be guessed by someone who copies the database, so use a long one.
- A secret can be up to 32 KiB and a label up to 100 characters.
- Injecting a credential into a terminal as an environment variable is not available yet.
