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
- Store a selection as an anchor and a head, each a block index and a byte offset in that block.
- Reuse the typing, movement and IME handling from step 01's `TextInput`.

### 3. Formats and shortcuts
- Heading 1 is Cmd-Opt-1, Heading 2 is Cmd-Opt-2, and body text is Cmd-Opt-0.
- Bold is Cmd-B, italic Cmd-I, underline Cmd-U and strikethrough Cmd-Shift-X.
- A bulleted list is Cmd-Shift-8, a numbered list Cmd-Shift-7 and a quote Cmd-Shift-9.
- Cmd-K adds or edits a link, and Cmd-\ clears every mark and link in the selection.

### 4. Typed shortcuts
- `# ` and `## ` at the start of a paragraph turn it into a heading.
- `- `, `* ` and `1. ` at the start of a paragraph turn it into a list item.
- `> ` at the start of a paragraph turns it into a quote.
- A pasted `http`, `https` or `mailto` URL becomes a link.
- Cmd-Z right after a typed shortcut undoes only the conversion, leaving the typed characters.

### 5. Mark rules
- With a collapsed selection, a mark shortcut sets the marks for the next typed text.
- With a range, a mark shortcut adds the mark if any part lacks it, and removes it otherwise.

### 6. Block rules
- Enter splits the block, and a heading's next block is a paragraph.
- Enter on an empty list item or quote line turns it back into a paragraph.
- Tab and Shift-Tab change list depth, from 0 to 3.
- Backspace at the start of a list item, quote or heading turns it into a paragraph first.

### 7. Undo
- Group a burst of typing into one undo step, ending it after 1 second of pause or on any move.
- Keep each format change, paste and typed-shortcut conversion as its own step.

### 8. Drawing
- Draw headings at 20px and 16px weight 600, and body text at 14px, from the theme's body font.
- Draw bullets and numbers in the `MARKER_WIDTH` gutter the HTML reader already uses.
