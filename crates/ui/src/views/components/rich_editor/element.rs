//! Paints the body editor. It fills the room it is given and scrolls its content on its own.
//!
//! Each frame, `prepaint` lays the document out at the current width (see `layout.rs`),
//! scrolls so the caret stays in view after an edit or a move, and places the selection,
//! caret, quote bars and list markers. `paint` registers the editor as the window's input
//! target, draws it all clipped to its bounds, and saves the layout and bounds back on
//! `RichEditor` so mouse clicks, arrow keys and the input method can use them.

use std::rc::Rc;

use gpui::{
    App, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity, GlobalElementId,
    InspectorElementId, LayoutId, PaintQuad, Pixels, Point, Style, TextAlign, Window, fill, point,
    px, relative, size,
};

use super::RichEditor;
use super::layout::{Colors, Layout, PADDING_TOP, quote_bar};
use crate::theme::Theme;

const CARET_WIDTH: Pixels = px(1.5);

pub(super) struct EditorElement {
    pub(super) editor: Entity<RichEditor>,
}

pub(super) struct Prepainted {
    layout: Rc<Layout>,
    scroll_y: Pixels,
    quads: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
}

impl Element for EditorElement {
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
        style.size.height = relative(1.).into();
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
        let editor = self.editor.read(cx);
        let editing = editor.body.editing();
        let layout = Layout::new(
            editor.body.doc(),
            editing.marked(),
            bounds.size.width,
            &Colors::new(&theme),
            window,
        );

        let (caret, caret_height) = layout.caret(editing.caret());
        let mut scroll_y = editor.scroll_y;
        if editor.autoscroll {
            let top = caret.y - PADDING_TOP;
            let bottom = caret.y + caret_height + PADDING_TOP;
            if top < scroll_y {
                scroll_y = top;
            } else if bottom > scroll_y + bounds.size.height {
                scroll_y = bottom - bounds.size.height;
            }
        }
        scroll_y = scroll_y
            .min((layout.height - bounds.size.height).max(px(0.)))
            .max(px(0.));
        let origin = point(bounds.left(), bounds.top() - scroll_y);

        let mut quads: Vec<PaintQuad> = layout
            .selection(&editing.selection())
            .into_iter()
            .map(|rect| fill(moved(rect, origin), theme.selection))
            .collect();
        quads.extend(
            layout
                .blocks
                .iter()
                .filter(|block| block.quote)
                .map(|block| fill(moved(quote_bar(block), origin), theme.border)),
        );
        let focused = editor.focus_handle.is_focused(window) && window.is_window_active();
        let caret =
            (editing.selection().is_empty() && focused && editor.caret_visible).then(|| {
                fill(
                    Bounds::new(caret + origin, size(CARET_WIDTH, caret_height)),
                    theme.text,
                )
            });

        Prepainted {
            layout: Rc::new(layout),
            scroll_y,
            quads,
            caret,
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
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );

        let origin = point(bounds.left(), bounds.top() - prepainted.scroll_y);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in prepainted.quads.drain(..) {
                window.paint_quad(quad);
            }
            for block in &prepainted.layout.blocks {
                if let Some((marker, at)) = &block.marker {
                    let painted = marker.paint(
                        *at + origin,
                        block.line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    if let Err(error) = painted {
                        tracing::warn!(%error, "could not draw a list marker");
                    }
                }
                let Some(line) = &block.line else {
                    continue;
                };
                let at = point(block.left, block.top) + origin;
                if let Err(error) =
                    line.paint(at, block.line_height, TextAlign::Left, None, window, cx)
                {
                    tracing::warn!(%error, "could not draw a line of the body");
                }
            }
            if let Some(caret) = prepainted.caret.take() {
                window.paint_quad(caret);
            }
        });

        let layout = prepainted.layout.clone();
        let scroll_y = prepainted.scroll_y;
        self.editor.update(cx, |editor, _| {
            editor.last_layout = Some(layout);
            editor.last_bounds = Some(bounds);
            editor.scroll_y = scroll_y;
            editor.autoscroll = false;
        });
    }
}

fn moved(rect: Bounds<Pixels>, by: Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(rect.origin + by, rect.size)
}
