//! One recipient field of the compose window (To, Cc or Bcc): the addresses added so far as
//! chips, then a `TextInput` for the next one, with suggestions below it while typing.
//!
//! Typed text becomes a chip on a comma, a semicolon, Enter, Tab or leaving the field, valid
//! or not. An address mail cannot go to is shown in red, so the user can fix it.
//!
//! The field knows only its own chips. `ComposeView` listens for `Changed` to drop addresses
//! that another field already has, and tells each field what is taken so that it does not
//! suggest them again.
//!
//! The `TextInput` has the focus and gets the keys first. Where a key means something else
//! here, such as Backspace with no text, this view handles the action in its capture phase,
//! before the `TextInput` sees it.

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, ClickEvent, Context, Entity, EventEmitter, Focusable, InteractiveElement,
    IntoElement, KeyBinding, MouseButton, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, actions, deferred, div, px,
    relative,
};
use paperplane_core::{AccountId, Address, Contact, CoreResult};

use super::text_input::{Backspace, Delete, Down, TextInput, TextInputEvent, Up};
use super::tooltip::Tooltip;
use crate::actions::Paste;
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::layout::{h_flex, v_flex};

const CONTEXT: &str = "RecipientInput";
const MAX_SUGGESTIONS: usize = 6;

actions!(recipient_input, [Accept, CloseSuggestions]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecipientInputEvent {
    /// Chips were added or removed.
    Changed,
}

pub(crate) struct RecipientInput {
    id: &'static str,
    input: Entity<TextInput>,
    /// Shown while there are no chips.
    placeholder: SharedString,
    chips: Vec<Address>,
    selected: Option<usize>,
    /// The sender, whose contacts are suggested.
    account: Option<AccountId>,
    /// The keys of the addresses in every field.
    taken: Vec<String>,
    suggestions: Vec<Contact>,
    highlighted: Option<usize>,
    /// The running search. Until it ends, `suggestions` are for older text.
    search: Option<Task<()>>,
    /// Enter or Tab was pressed before the search ended, and waits for it.
    submit_after_search: bool,
    scroll: ScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<RecipientInputEvent> for RecipientInput {}

impl RecipientInput {
    pub(crate) fn init(cx: &mut App) {
        let context = Some(CONTEXT);
        cx.bind_keys([
            KeyBinding::new("tab", Accept, context),
            KeyBinding::new("escape", CloseSuggestions, context),
        ]);
    }

    pub(crate) fn new(
        id: &'static str,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextInput::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe_in(&input, window, Self::on_input);
        Self {
            id,
            input,
            placeholder: placeholder.into(),
            chips: Vec::new(),
            selected: None,
            account: None,
            taken: Vec::new(),
            suggestions: Vec::new(),
            highlighted: None,
            search: None,
            submit_after_search: false,
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        }
    }

    pub(crate) fn chips(&self) -> &[Address] {
        &self.chips
    }

    /// The chips, and then what is still being typed.
    pub(crate) fn addresses(&self, cx: &App) -> Vec<Address> {
        let typed = Address::parse_list(&self.text(cx));
        self.chips.iter().cloned().chain(typed).collect()
    }

    /// Replaces the chips, without a `Changed` event.
    pub(crate) fn set_chips(&mut self, chips: Vec<Address>, cx: &mut Context<Self>) {
        if chips != self.chips {
            self.chips = chips;
            self.refresh_chips(cx);
        }
    }

    pub(crate) fn set_account(&mut self, account: Option<AccountId>, cx: &mut Context<Self>) {
        if account != self.account {
            self.account = account;
            self.close_suggestions(cx);
        }
    }

    pub(crate) fn set_taken(&mut self, taken: Vec<String>) {
        self.taken = taken;
    }

    fn text(&self, cx: &App) -> String {
        self.input.read(cx).text().trim().to_owned()
    }

    fn set_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_text(text, window, cx));
    }

    fn refresh_chips(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        let placeholder = if self.chips.is_empty() {
            self.placeholder.clone()
        } else {
            SharedString::default()
        };
        self.input
            .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        cx.notify();
    }

    fn chips_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_chips(cx);
        // The text goes after the last chip, so this keeps the caret in view.
        self.scroll.scroll_to_bottom();
        cx.emit(RecipientInputEvent::Changed);
    }

    fn on_input(
        &mut self,
        input: &Entity<TextInput>,
        event: &TextInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextInputEvent::Changed => {
                self.selected = None;
                self.submit_after_search = false;
                self.scroll.scroll_to_bottom();
                if !input.read(cx).is_composing() {
                    self.take_finished(window, cx);
                }
                self.suggest(window, cx);
            }
            TextInputEvent::Submitted => self.submit(window, cx),
            TextInputEvent::Blurred => {
                self.selected = None;
                self.close_suggestions(cx);
                // Switching to another app blurs the field too. Half an address stays text
                // then, as the user may have gone to copy the rest.
                if window.is_window_active() {
                    self.commit(window, cx);
                }
            }
        }
    }

    /// Turns the addresses that a comma or semicolon ends into chips.
    fn take_finished(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text().to_owned();
        let (finished, rest) = Address::split_typed(&text);
        if rest.len() == text.len() {
            return;
        }
        self.set_text(rest.trim_start().to_owned(), window, cx);
        if !finished.is_empty() {
            self.chips.extend(finished);
            self.chips_changed(cx);
        }
    }

    /// Turns all typed text into chips.
    pub(crate) fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = Address::parse_list(&self.text(cx));
        self.close_suggestions(cx);
        if !typed.is_empty() {
            self.set_text(String::new(), window, cx);
            self.chips.extend(typed);
            self.chips_changed(cx);
        }
    }

    fn suggest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.text(cx);
        let Some(account) = self.account.filter(|_| !query.is_empty()) else {
            self.close_suggestions(cx);
            return;
        };
        // Enough to fill the list after leaving out the addresses already added.
        let limit = u32::try_from(MAX_SUGGESTIONS + self.taken.len()).unwrap_or(u32::MAX);
        let found = AppStore::global(cx)
            .read(cx)
            .contacts(account, query.clone(), limit);
        self.search = Some(cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.show_suggestions(&query, found, window, cx);
            });
        }));
        cx.notify();
    }

    fn show_suggestions(
        &mut self,
        query: &str,
        found: CoreResult<Vec<Contact>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search = None;
        self.suggestions = found.unwrap_or_else(|error| {
            tracing::warn!(%error, "could not search contacts");
            Vec::new()
        });
        self.suggestions
            .retain(|contact| !self.taken.contains(&contact.address.key()));
        self.suggestions.truncate(MAX_SUGGESTIONS);
        // With a whole address typed, Enter must take that one and not a longer one that
        // starts the same, unless the user moves to it.
        let typed_whole = Address::new(None, query).is_valid();
        self.highlighted = (!self.suggestions.is_empty() && !typed_whole).then_some(0);
        if self.submit_after_search {
            self.submit(window, cx);
        }
        cx.notify();
    }

    fn close_suggestions(&mut self, cx: &mut Context<Self>) {
        self.suggestions.clear();
        self.highlighted = None;
        self.search = None;
        self.submit_after_search = false;
        cx.notify();
    }

    /// Adds the highlighted suggestion, or else what was typed.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() && !Address::new(None, &self.text(cx)).is_valid() {
            self.submit_after_search = true;
            return;
        }
        match self.highlighted.filter(|_| self.search.is_none()) {
            Some(index) => self.accept_suggestion(index, window, cx),
            None => self.commit(window, cx),
        }
    }

    fn accept_suggestion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(contact) = self.suggestions.get(index) else {
            return;
        };
        self.chips.push(contact.address.clone());
        self.set_text(String::new(), window, cx);
        self.close_suggestions(cx);
        self.chips_changed(cx);
    }

    /// With nothing typed, Tab goes on to the window, to move between fields.
    fn accept(&mut self, _: &Accept, window: &mut Window, cx: &mut Context<Self>) {
        if self.text(cx).is_empty() {
            cx.propagate();
        } else {
            self.submit(window, cx);
        }
    }

    fn escape(&mut self, _: &CloseSuggestions, _: &mut Window, cx: &mut Context<Self>) {
        if self.suggestions.is_empty() {
            cx.propagate();
        } else {
            self.close_suggestions(cx);
        }
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if !self.suggestions.is_empty() {
            self.highlighted = Some(self.highlighted.unwrap_or(0).saturating_sub(1));
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if !self.suggestions.is_empty() {
            let last = self.suggestions.len() - 1;
            self.highlighted = Some(self.highlighted.map_or(0, |i| (i + 1).min(last)));
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.remove_selected(cx) {
            return;
        }
        if self.input.read(cx).text().is_empty() && !self.chips.is_empty() {
            self.selected = Some(self.chips.len() - 1);
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        self.remove_selected(cx);
    }

    fn remove_selected(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.selected.take() else {
            return false;
        };
        self.chips.remove(index);
        self.chips_changed(cx);
        cx.stop_propagation();
        true
    }

    /// A pasted list becomes chips at once, also when it has one address per line. Any other
    /// text is pasted into the input.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if !self.input.read(cx).text().is_empty() {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let pasted = Address::parse_list(&text.replace(['\r', '\n'], ","));
        if pasted.iter().any(Address::is_valid) {
            self.close_suggestions(cx);
            self.set_text(String::new(), window, cx);
            self.chips.extend(pasted);
            self.chips_changed(cx);
            cx.stop_propagation();
        }
    }

    fn click_chip(
        &mut self,
        index: usize,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count() < 2 {
            self.selected = Some(index);
            cx.notify();
        } else if index < self.chips.len() {
            self.commit(window, cx);
            let address = self.chips.remove(index);
            self.set_text(address.to_string(), window, cx);
            self.chips_changed(cx);
        }
    }

    fn chip(
        &self,
        index: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let address = &self.chips[index];
        let selected = self.selected == Some(index);
        let valid = address.is_valid();
        let (text, background) = match (valid, selected) {
            (true, false) => (theme.text, theme.surface),
            (true, true) => (theme.on_accent, theme.accent),
            (false, false) => (theme.danger, theme.danger.opacity(0.12)),
            (false, true) => (theme.background, theme.danger),
        };
        let email = SharedString::from(address.email.clone());
        let shown = address.name.clone().map_or(email.clone(), Into::into);
        let selector = format!("{}-chip-{index}", self.id);
        div()
            .id((self.id, index))
            .debug_selector(|| selector)
            .max_w_full()
            .px_2()
            .rounded_full()
            .truncate()
            .text_size(px(13.))
            .line_height(px(22.))
            .text_color(text)
            .bg(background)
            .child(shown)
            .tooltip(move |_, cx| Tooltip::build(email.clone(), cx))
            .on_click(cx.listener(move |this, event, window, cx| {
                this.click_chip(index, event, window, cx);
            }))
    }

    fn suggestion(
        &self,
        index: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let address = &self.suggestions[index].address;
        let selector = format!("{}-suggestion-{index}", self.id);
        let surface = theme.surface;
        v_flex()
            .debug_selector(|| selector)
            .px_2()
            .py_1()
            .rounded(px(6.))
            .when(self.highlighted == Some(index), |this| this.bg(surface))
            .when_some(address.name.clone(), |this, name| {
                this.child(div().truncate().child(name))
            })
            .child(
                div()
                    .truncate()
                    .when(address.name.is_some(), |this| {
                        this.text_xs().text_color(theme.text_muted)
                    })
                    .child(address.email.clone()),
            )
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.highlighted != Some(index) {
                    this.highlighted = Some(index);
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.accept_suggestion(index, window, cx);
                    cx.stop_propagation();
                }),
            )
    }

    fn suggestion_list(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selector = format!("{}-suggestions", self.id);
        v_flex()
            .absolute()
            .top(relative(1.))
            .left_0()
            .w(px(320.))
            .p_1()
            .debug_selector(|| selector)
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_suggestions(cx)))
            .rounded(px(10.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .shadow_lg()
            .children((0..self.suggestions.len()).map(|index| self.suggestion(index, theme, cx)))
    }
}

impl Focusable for RecipientInput {
    fn focus_handle(&self, cx: &App) -> gpui::FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for RecipientInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let chips: Vec<_> = (0..self.chips.len())
            .map(|index| self.chip(index, &theme, cx))
            .collect();
        div()
            .relative()
            .w_full()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::accept))
            .on_action(cx.listener(Self::escape))
            .capture_action(cx.listener(Self::up))
            .capture_action(cx.listener(Self::down))
            .capture_action(cx.listener(Self::backspace))
            .capture_action(cx.listener(Self::delete))
            .capture_action(cx.listener(Self::paste))
            .child(
                h_flex()
                    .id(self.id)
                    .w_full()
                    .min_h(px(32.))
                    // Four rows of chips, so a long list leaves room for the body.
                    .max_h(px(112.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex_wrap()
                    .gap_1()
                    .py(px(5.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            window.focus(&this.input.focus_handle(cx), cx);
                        }),
                    )
                    .children(chips)
                    .child(div().flex_1().min_w(px(120.)).child(self.input.clone())),
            )
            .when(!self.suggestions.is_empty(), |this| {
                this.child(deferred(self.suggestion_list(&theme, cx)))
            })
    }
}

#[cfg(test)]
mod tests;
