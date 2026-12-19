use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, px,
};

use crate::theme::Theme;
use crate::views::components::tooltip::Tooltip;
use crate::views::components::{IconName, icon};
use crate::views::layout::h_flex;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Ghost,
    /// Like `Ghost`, but for lying on a `surface`, where its hover colour would not show.
    OnSurface,
    Attention,
    Destructive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ButtonSize {
    Small,
    #[default]
    Medium,
    Large,
}

struct Colors {
    fg: Hsla,
    bg: Option<Hsla>,
    hover: Hsla,
    pressed: Hsla,
}

impl ButtonVariant {
    fn colors(self, theme: &Theme) -> Colors {
        match self {
            Self::Primary => Colors {
                fg: theme.on_accent,
                bg: Some(theme.accent),
                hover: theme.accent.opacity(0.85),
                pressed: theme.accent.opacity(0.7),
            },
            Self::Secondary => Colors {
                fg: theme.text,
                bg: Some(theme.surface),
                hover: theme.surface_hover,
                pressed: theme.surface_active,
            },
            Self::Ghost => Colors {
                fg: theme.text,
                bg: None,
                hover: theme.surface,
                pressed: theme.surface_hover,
            },
            Self::OnSurface => Colors {
                fg: theme.text,
                bg: None,
                hover: theme.surface_hover,
                pressed: theme.surface_active,
            },
            Self::Attention => Colors {
                fg: theme.attention,
                bg: None,
                hover: theme.attention.opacity(0.12),
                pressed: theme.attention.opacity(0.2),
            },
            Self::Destructive => Colors {
                fg: theme.danger,
                bg: None,
                hover: theme.danger.opacity(0.08),
                pressed: theme.danger.opacity(0.16),
            },
        }
    }
}

impl ButtonSize {
    fn height(self) -> Pixels {
        match self {
            Self::Small => px(24.),
            Self::Medium => px(28.),
            Self::Large => px(44.),
        }
    }

    fn padding(self) -> Pixels {
        match self {
            Self::Small => px(8.),
            Self::Medium => px(10.),
            Self::Large => px(20.),
        }
    }

    fn text_size(self) -> Pixels {
        match self {
            Self::Small => px(12.),
            Self::Medium => px(13.),
            Self::Large => px(14.),
        }
    }

    fn icon_size(self) -> Pixels {
        match self {
            Self::Small => px(14.),
            Self::Medium => px(16.),
            Self::Large => px(20.),
        }
    }
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct Button {
    id: SharedString,
    label: Option<SharedString>,
    icon: Option<IconName>,
    variant: ButtonVariant,
    size: ButtonSize,
    pill: bool,
    selected: bool,
    disabled: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub(crate) fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: None,
            icon: None,
            variant: ButtonVariant::default(),
            size: ButtonSize::default(),
            pill: false,
            selected: false,
            disabled: false,
            tooltip: None,
            on_click: None,
        }
    }

    pub(crate) fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub(crate) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub(crate) fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub(crate) fn pill(mut self) -> Self {
        self.pill = true;
        self
    }

    /// For a button that turns something on: shows that it is on.
    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = self.variant.colors(Theme::get(cx));
        let height = self.size.height();
        let selector = self.id.to_string();
        let enabled = !self.disabled;

        h_flex()
            .id(self.id)
            .debug_selector(|| selector)
            .flex_none()
            .h(height)
            .justify_center()
            .gap_1p5()
            .text_size(self.size.text_size())
            .font_weight(FontWeight::MEDIUM)
            .text_color(colors.fg)
            .map(|this| match self.label {
                Some(_) => this.px(self.size.padding()),
                None => this.w(height),
            })
            .map(|this| {
                if self.pill {
                    this.rounded_full()
                } else {
                    this.rounded(px(6.))
                }
            })
            .when_some(
                self.selected.then_some(colors.pressed).or(colors.bg),
                |this, bg| this.bg(bg),
            )
            .when(enabled, |this| {
                this.hover(|style| style.bg(colors.hover))
                    .active(|style| style.bg(colors.pressed))
            })
            .when(self.disabled, |this| this.opacity(0.5))
            .when_some(self.on_click.filter(|_| enabled), |this, handler| {
                this.on_click(handler)
            })
            .when_some(self.tooltip, |this, text| {
                this.tooltip(move |_, cx| Tooltip::build(text.clone(), cx))
            })
            .when_some(self.icon, |this, name| {
                this.child(icon(name, self.size.icon_size(), colors.fg))
            })
            .when_some(self.label, |this, label| this.child(label))
    }
}
