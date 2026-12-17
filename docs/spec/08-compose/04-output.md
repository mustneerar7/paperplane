# Step 04 — HTML and plain-text output

## What
- Turning a `RichDoc` into the HTML and plain-text parts of the sent message.

## Why
- Most clients show the HTML part, but some readers and filters only read plain text.
- Mail clients strip much of HTML and CSS, so the output must use only what survives.

## What we want
- A message looks the same in Gmail, Outlook web and Apple Mail.
- The plain-text part reads naturally on its own.

## Algorithm

### 1. HTML
- Write `<h1>`, `<h2>`, `<p>`, `<ul>`, `<ol>`, `<li>`, `<blockquote>`, `<strong>`, `<em>`, `<u>`, `<s>` and `<a href>`.
- Put styles in inline `style` attributes only, since many clients drop `<style>` blocks.
- Use the system font stack at 14px with a 1.4 line height for body text.
- Style H1 at 20px weight 600 and H2 at 16px weight 600, with 12px of space above.
- Nest lists by depth, and give quotes a 3px left border in a neutral grey with 12px padding.
- Escape every text run, and write only `http`, `https` and `mailto` link targets.

### 2. Plain text
- Write headings and paragraphs as text, with a blank line between blocks.
- Write bullets as `- item` and numbered items as `1. item`, indented 2 spaces per depth.
- Write quote lines with a `> ` prefix.
- Write links as `text (url)`, or just the URL when the text is the URL.
- Wrap lines at 78 characters, and mark the part `format=flowed`.

### 3. Signature
- Put the `-- ` delimiter line (dash, dash, space) above the signature in plain text.
- Wrap the signature in `<div data-paperplane-signature>` in HTML.

### 4. Placement
- Keep both writers in core next to `RichDoc`, so step 07 calls them without the UI.
