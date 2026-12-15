use gpui::{AnyElement, IntoElement, ParentElement, Styled, div};

use crate::theme::Theme;
use crate::views::components::{Button, ButtonSize, ButtonVariant, IconName};
use crate::views::layout::h_flex;

const COLUMNS: [&str; 7] = [
    "",
    "Label",
    "Icon + label",
    "Icon only",
    "Pill",
    "Small",
    "Disabled",
];

const ROWS: [(&str, ButtonVariant, &str, IconName); 4] = [
    (
        "Primary",
        ButtonVariant::Primary,
        "Send",
        IconName::PaperPlaneTilt,
    ),
    (
        "Secondary",
        ButtonVariant::Secondary,
        "Edit",
        IconName::NotePencil,
    ),
    ("Ghost", ButtonVariant::Ghost, "Archive", IconName::Tray),
    (
        "Destructive",
        ButtonVariant::Destructive,
        "Delete",
        IconName::Trash,
    ),
];

pub(crate) fn button_samples(theme: &Theme) -> impl IntoElement {
    let caption = |text: &'static str| {
        div()
            .text_xs()
            .text_color(theme.text_muted)
            .child(text)
            .into_any_element()
    };
    let cell = |button: Button| h_flex().child(button).into_any_element();

    let mut cells: Vec<AnyElement> = COLUMNS.into_iter().map(caption).collect();
    for (name, variant, label, icon) in ROWS {
        let id = |column: &str| format!("sample-{}-{column}", name.to_lowercase());
        let base = |column: &str| Button::new(id(column)).variant(variant);
        cells.push(caption(name));
        cells.push(cell(base("label").label(label)));
        cells.push(cell(base("icon-label").icon(icon).label(label)));
        cells.push(cell(base("icon").icon(icon)));
        cells.push(cell(base("pill").icon(icon).label(label).pill()));
        cells.push(cell(
            base("small")
                .icon(icon)
                .label(label)
                .size(ButtonSize::Small),
        ));
        cells.push(cell(
            base("disabled").icon(icon).label(label).disabled(true),
        ));
    }

    div()
        .grid()
        .grid_cols_max_content(COLUMNS.len() as u16)
        .items_center()
        .gap_x_6()
        .gap_y_4()
        .children(cells)
}
