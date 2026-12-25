# Attachments

You can attach files to a project, a task or a subtask at any depth: PDFs, images, documents, anything.

## Adding files

- On a task, open the **Attachments** tab. On the project, use the **Files** section of the side rail.
- **Add files** opens the system file picker. You can choose several files at once.
- Each file is uploaded to your object storage in the background. It stays available even if the original moves or is deleted.

## Preview and removing

- Click a file to preview it inside Devspace, without leaving the app:
  - **PDFs** show rendered pages (up to the first 25 pages). You can drag to select text, double-click a word, and copy the selection with `Ctrl+C` or the **Copy** button in the preview header. `Ctrl+A` selects all text in the PDF. Scanned pages without a text layer cannot be selected.
  - **Images** (PNG, JPEG, GIF, WebP, SVG, BMP, TIFF, ICO) show inline.
  - **Markdown** files render with headings, lists, tables and code blocks; you can select text and copy.
  - **Text and code** files (JSON, YAML, logs, CSV, source files and similar) show as monospaced text; you can select text and copy it the same way.
- Other formats (such as Word, Excel or archives) show a short message that no in-app preview is available for them.
- **Remove** deletes the stored file. Your original is never touched.
- Previewing a file downloads it into the local cache the first time. Press **Esc** or click outside the preview to close it. Attachments are kept on the server and are only previewed in the app; they are not opened by another program.
- The preview fills almost the whole window. PDFs and images are centered; use the **−** and **+** buttons in the preview header, `Ctrl` + mouse wheel, or `Ctrl+-` / `Ctrl+=` / `Ctrl+0` to zoom out, in, or back to 100%. Zoomed content and multi-page PDFs scroll with the mouse wheel (or trackpad) in both directions.

Files that could run code (programs, scripts, installers, shortcuts and files with no extension) are never launched. They are only previewed as text when possible, because an attachment is untrusted.

Deleting a task also deletes its stored files.

## Not available yet

Renaming an attachment and dropping files onto the page are not supported yet.
