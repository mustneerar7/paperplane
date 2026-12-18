# Step 03 — Rich text editor

## What
- A multi-line editor for the message body that supports headings, inline styles, lists, quotes and links.

## Why
- Users expect to structure mail with headings and lists, not only plain paragraphs.
- Editing a block-and-run model is simpler and safer than editing HTML directly.

## What we want
- Every format can be applied with a shortcut, from the format bar, or by typing its markdown prefix.
- Undo and redo step through edits the way they do in Apple Mail.

## Algorithm

### 1. Document model
- `Block { kind, runs: Vec<Run> }`, where `kind` is `Paragraph`, `Heading(1 | 2)`, `ListItem { ordered, depth }` or `Quote`.
- `Run { text, marks: Marks, link: Option<Url> }`, with `Marks` a bit set of bold, italic, underline and strike.
- Merge neighbouring runs whose marks and link are equal after every edit.
- A `Block` may carry a `signature` tag, which step 06 uses to find the signature region.
- Keep `RichDoc` and its edit operations in core, so they are tested without GPUI.

### 2. Selection
- Address text by byte offset into the document's plain text, the blocks joined by `\n`.
- Keep that plain text and the selection in step 01's `Editing`, and change it with every edit to the document.
- Reuse step 01's grapheme, word, UTF-16 and IME handling through that copy.

### 3. Formats and shortcuts
- Heading 1 is Cmd-Opt-1, Heading 2 is Cmd-Opt-2, and body text is Cmd-Opt-0.
- Bold is Cmd-B, italic Cmd-I, underline Cmd-U and strikethrough Cmd-Shift-X.
- A bulleted list is Cmd-Shift-8, a numbered list Cmd-Shift-7 and a quote Cmd-Shift-9.
- Cmd-K links the selection to the address on the clipboard, or to the selected text when it is an address.
- Cmd-K on a link removes it, and editing a link's address waits for the format bar in step 09.
- Cmd-\ clears every mark and link in the selection.

### 4. Typed shortcuts
- `# ` and `## ` at the start of a paragraph turn it into a heading.
- `- `, `* ` and `1. ` at the start of a paragraph turn it into a list item.
- `> ` at the start of a paragraph turns it into a quote.
- A pasted `http`, `https` or `mailto` URL becomes a link, and pasted over a selection it links that text.
- Paste takes plain text only for now.
- Cmd-Z right after a typed shortcut undoes only the conversion, leaving the typed characters.

### 5. Mark rules
- With a collapsed selection, a mark shortcut sets the marks for the next typed text.
- With a range, a mark shortcut adds the mark if any part lacks it, and removes it otherwise.

### 6. Block rules
- Enter splits the block, and a heading's next block is a paragraph.
- Enter at the start of a block adds an empty block above it, so a heading stays a heading.
- Enter on an empty list item or quote line turns it back into a paragraph.
- Tab and Shift-Tab change list depth, from 0 to 3, and outside a list they go on to the window.
- Backspace at the start of a list item, quote or heading turns it into a paragraph first.

### 7. Undo
- Group a burst of typing into one undo step, ending it after 1 second of pause or on any move.
- Group a burst of deleting the same way, apart from typing.
- Keep the last 200 steps, each a copy of the document and selection.
- Keep each format change, paste and typed-shortcut conversion as its own step.

### 8. Drawing
- Draw headings at 20px and 16px weight 600, and body text at 14px, from the theme's body font.
- Draw bullets and numbers in the `MARKER_WIDTH` gutter the HTML reader already uses.
- Draw a quote indented 14px with a 2px bar in the theme's border colour.
- Draw links in the theme's link colour, shared with the HTML reader, and underlined.
- Fill the space below the headers and scroll on its own, keeping the caret in view after each edit or move.
- Move by wrapped line with Up, Down, Cmd-Left and Cmd-Right, and to either end with Cmd-Up and Cmd-Down.
