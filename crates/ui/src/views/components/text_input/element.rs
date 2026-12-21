//! Paints the text field. GPUI's built-in `div` cannot draw a caret or a selection, so this is
//! a hand-written element.
//!
//! Each frame, `prepaint` shapes the text (or the placeholder when empty), works out how far
//! to scroll sideways so the caret stays in view, and places the selection and caret
//! rectangles. `paint` registers the field as the window's input target, draws those
//! pieces clipped to the field, and saves the shaped line and bounds back on `TextInput`
//! so mouse clicks and the input method can map screen positions to text positions.

use gpui::{
    App, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity, GlobalElementId,
    InspectorElementId, LayoutId, PaintQuad, Pixels, ShapedLine, Style, TextAlign, TextRun,
    UnderlineStyle, Window, fill, point, px, relative, size,
};

use super::TextInput;
use crate::theme::Theme;

const CARET_WIDTH: Pixels = px(1.5);
/// A quiet placeholder's size and opacity, against the text's.
const QUIET_PLACEHOLDER_SCALE: f32 = 0.85;
const QUIET_PLACEHOLDER_OPACITY: f32 = 0.6;

pub(super) struct TextElement {
    pub(super) input: Entity<TextInput>,
}

pub(super) struct Prepainted {
    line: ShapedLine,
    scroll_x: Pixels,
    selection: Option<PaintQuad>,
    caret: Option<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let theme = *Theme::get(cx);
        let input = self.input.read(cx);
        let editing = &input.editing;
        let style = window.text_style();

        let mut font_size = style.font_size.to_pixels(window.rem_size());
        let (shown, color) = if editing.text().is_empty() {
            let mut color = theme.text_muted;
            if input.quiet_placeholder {
                font_size *= QUIET_PLACEHOLDER_SCALE;
                color = color.opacity(QUIET_PLACEHOLDER_OPACITY);
            }
            (input.placeholder.clone(), color)
        } else {
            (editing.text().to_owned().into(), style.color)
        };
        let run = TextRun {
            len: shown.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match editing.marked() {
            Some(marked) => vec![
                TextRun {
                    len: marked.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked.len(),
                    underline: Some(UnderlineStyle {
                        color: Some(color),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: shown.len() - marked.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect(),
            None => vec![run],
        };
        let line = window
            .text_system()
            .shape_line(shown, font_size, &runs, None);

        let caret = if editing.text().is_empty() {
            0
        } else {
            editing.caret()
        };
        let caret_x = line.x_for_index(caret);
        let room = (bounds.size.width - CARET_WIDTH).max(px(0.));
        let mut scroll_x = input.scroll_x;
        if caret_x < scroll_x {
            scroll_x = caret_x;
        } else if caret_x > scroll_x + room {
            scroll_x = caret_x - room;
        }
        scroll_x = scroll_x.min((line.width - room).max(px(0.))).max(px(0.));

        let selection = editing.selection();
        let left = bounds.left() - scroll_x;
        let selection_quad = (!selection.is_empty()).then(|| {
            fill(
                Bounds::from_corners(
                    point(left + line.x_for_index(selection.start), bounds.top()),
                    point(left + line.x_for_index(selection.end), bounds.bottom()),
                ),
                theme.selection,
            )
        });
        let focused = input.focus_handle.is_focused(window) && window.is_window_active();
        let caret_quad = (selection.is_empty() && focused && input.caret_visible).then(|| {
            fill(
                Bounds::new(
                    point(left + caret_x, bounds.top()),
                    size(CARET_WIDTH, bounds.size.height),
                ),
                theme.text,
            )
        });

        Prepainted {
            line,
            scroll_x,
            selection: selection_quad,
            caret: caret_quad,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepainted: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        let line_height = window.line_height();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(selection) = prepainted.selection.take() {
                window.paint_quad(selection);
            }
            let origin = point(bounds.left() - prepainted.scroll_x, bounds.top());
            if let Err(error) =
                prepainted
                    .line
                    .paint(origin, line_height, TextAlign::Left, None, window, cx)
            {
                tracing::warn!(%error, "could not draw the text input's line");
            }
            if let Some(caret) = prepainted.caret.take() {
                window.paint_quad(caret);
            }
        });

        let line = prepainted.line.clone();
        let scroll_x = prepainted.scroll_x;
        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll_x;
        });
    }
}
