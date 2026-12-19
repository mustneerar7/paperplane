//! The buttons that format what is selected in the body editor.

use gpui::{Div, Entity, Focusable, ParentElement, Styled, div, px};
use paperplane_core::{BlockKind, Marks};

use super::{Format, RichEditor};
use crate::views::components::{Button, ButtonVariant, IconName};
use crate::views::layout::h_flex;

struct Choice {
    selector: &'static str,
    tooltip: &'static str,
    icon: IconName,
    format: Format,
}

const fn choice(
    selector: &'static str,
    tooltip: &'static str,
    icon: IconName,
    format: Format,
) -> Choice {
    Choice {
        selector,
        tooltip,
        icon,
        format,
    }
}

const fn list(ordered: bool) -> Format {
    Format::Kind(BlockKind::ListItem { ordered, depth: 0 })
}

const GROUPS: [&[Choice]; 4] = [
    &[
        choice(
            "format-h1",
            "Heading 1 ⌥⌘1",
            IconName::TextHOne,
            Format::Kind(BlockKind::Heading1),
        ),
        choice(
            "format-h2",
            "Heading 2 ⌥⌘2",
            IconName::TextHTwo,
            Format::Kind(BlockKind::Heading2),
        ),
    ],
    &[
        choice(
            "format-bold",
            "Bold ⌘B",
            IconName::TextB,
            Format::Mark(Marks::BOLD),
        ),
        choice(
            "format-italic",
            "Italic ⌘I",
            IconName::TextItalic,
            Format::Mark(Marks::ITALIC),
        ),
        choice(
            "format-underline",
            "Underline ⌘U",
            IconName::TextUnderline,
            Format::Mark(Marks::UNDERLINE),
        ),
        choice(
            "format-strike",
            "Strikethrough ⇧⌘X",
            IconName::TextStrikethrough,
            Format::Mark(Marks::STRIKE),
        ),
    ],
    &[
        choice(
            "format-bullets",
            "Bulleted list ⇧⌘8",
            IconName::ListBullets,
            list(false),
        ),
        choice(
            "format-numbers",
            "Numbered list ⇧⌘7",
            IconName::ListNumbers,
            list(true),
        ),
        choice(
            "format-quote",
            "Quote ⇧⌘9",
            IconName::Quotes,
            Format::Kind(BlockKind::Quote),
        ),
    ],
    &[choice(
        "format-link",
        "Link the selection to the copied address ⌘K",
        IconName::LinkSimple,
        Format::Link,
    )],
];

/// A button for each format, lit while the caret or the whole selection has it.
pub(crate) fn format_bar(editor: &Entity<RichEditor>, cx: &gpui::App) -> Div {
    let groups = GROUPS.iter().map(|group| {
        let buttons = group.iter().map(|choice| {
            let editor = editor.clone();
            let format = choice.format;
            Button::new(choice.selector)
                .icon(choice.icon)
                .variant(ButtonVariant::OnSurface)
                .selected(editor.read(cx).has_format(format))
                .tooltip(choice.tooltip)
                .on_click(move |_, window, cx| {
                    window.focus(&editor.focus_handle(cx), cx);
                    editor.update(cx, |editor, cx| editor.toggle_format(format, window, cx));
                })
        });
        h_flex().children(buttons.collect::<Vec<_>>())
    });
    div()
        .flex()
        .flex_none()
        .gap(px(6.))
        .children(groups.collect::<Vec<_>>())
}
