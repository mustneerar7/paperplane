//! The Settings window. So far it has one page, for signatures: the list by account on the
//! left, and the selected one on the right. Every change is saved as it is made.

use std::collections::HashMap;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TaskExt as _, WeakEntity, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use paperplane_core::{Account, AccountId, MessageKind, RichDoc, Signature, SignatureId};

use crate::html;
use crate::store::{AppStore, StoreEvent};
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, Dropdown, IconName, RichEditor, RichEditorEvent, TextInput,
    TextInputEvent, choice, heading, menu_entry,
};
use crate::views::layout::{h_flex, v_flex};
use crate::window::{TITLE_BAR_HEIGHT, report_focus, titlebar};

const NO_SIGNATURE: &str = "No signature";
const NOTHING_TO_IMPORT: &str = "Gmail has no signature with text for this account.";

pub(crate) struct SettingsView {
    selected: Option<(AccountId, SignatureId)>,
    /// Just added, and selected once the store lists it.
    added: Option<SignatureId>,
    name: Entity<TextInput>,
    body: Entity<RichEditor>,
    for_new: Entity<Dropdown>,
    for_replies: Entity<Dropdown>,
    imports: HashMap<AccountId, Import>,
    error: Option<SharedString>,
    _subscriptions: [Subscription; 4],
}

/// How the last import from Gmail went. One that worked leaves nothing behind.
enum Import {
    Running(#[expect(dead_code, reason = "dropping it cancels the import")] Task<()>),
    Failed(SharedString),
}

impl SettingsView {
    /// Opens the window, or brings forward the one that is open.
    pub(crate) fn open(cx: &mut App) {
        let mut windows = cx.windows().into_iter();
        if let Some(window) = windows.find_map(|window| window.downcast::<Self>()) {
            // Deferred, since the shortcut can come from that window, which is busy until then.
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            });
            return;
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(760.), px(520.)),
                cx,
            ))),
            window_min_size: Some(size(px(640.), px(420.))),
            titlebar: Some(titlebar("Settings")),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| cx.new(|cx| Self::new(window, cx)))
            .detach_and_log_err(cx);
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        report_focus(window, cx);
        let name = cx.new(|cx| TextInput::new(window, cx));
        let body = cx.new(|cx| RichEditor::new(window, cx));
        let this = cx.weak_entity();
        let for_new = cx.new(|cx| default_menu(&this, MessageKind::New, window, cx));
        let for_replies = cx.new(|cx| default_menu(&this, MessageKind::Reply, window, cx));
        let store = AppStore::global(cx);
        let subscriptions = [
            cx.subscribe(&name, |this, _, event, cx| {
                if *event == TextInputEvent::Changed {
                    this.save(cx);
                }
            }),
            cx.subscribe(&body, |this, _, event, cx| match event {
                RichEditorEvent::Changed => this.save(cx),
            }),
            cx.subscribe(&store, |this, _, event, cx| {
                if let StoreEvent::Error(message) = event {
                    this.error = Some(message.clone().into());
                    cx.notify();
                }
            }),
            cx.observe_in(&store, window, |this, _, window, cx| {
                this.check_selection(window, cx);
                cx.notify();
            }),
        ];
        let mut view = Self {
            selected: None,
            added: None,
            name,
            body,
            for_new,
            for_replies,
            imports: HashMap::new(),
            error: None,
            _subscriptions: subscriptions,
        };
        view.check_selection(window, cx);
        view
    }

    /// Selects a signature that was just added, or the first one when the selected one is
    /// gone. Otherwise the fields stay as they are, since they can be newer than the store.
    fn check_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = AppStore::global(cx);
        let store = store.read(cx);
        let listed: Vec<&Signature> = store
            .accounts()
            .iter()
            .flat_map(|account| signatures_of(store, account.id))
            .collect();
        let find = |id| listed.iter().find(|s| Some(s.id) == id).copied();
        if let Some(added) = find(self.added).cloned() {
            self.added = None;
            self.select(Some(&added), window, cx);
            window.focus(&self.name.focus_handle(cx), cx);
        } else if find(self.selected.map(|(_, id)| id)).is_none() {
            let first = listed.first().copied().cloned();
            if first.is_some() || self.selected.is_some() {
                self.select(first.as_ref(), window, cx);
            }
        }
    }

    fn select(
        &mut self,
        signature: Option<&Signature>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = signature.map(|s| (s.account, s.id));
        let (name, body) = signature
            .map(|s| (s.name.clone(), s.body.clone()))
            .unwrap_or_default();
        self.name
            .update(cx, |field, cx| field.set_text(name, window, cx));
        self.body
            .update(cx, |field, cx| field.set_doc(body, window, cx));
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some((_, id)) = self.selected else {
            return;
        };
        let name = self.name.read(cx).text().trim().to_owned();
        let body = self.body.read(cx).doc().clone();
        self.error = None;
        AppStore::global(cx).update(cx, |store, cx| store.save_signature(id, name, body, cx));
    }

    fn add(
        &mut self,
        account: AccountId,
        name: String,
        body: RichDoc,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let add = AppStore::global(cx)
            .read(cx)
            .add_signature(account, name, body);
        cx.spawn_in(window, async move |this, cx| {
            let result = add.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(id) => this.added = Some(id),
                    Err(e) => this.error = Some(e.user_message().into()),
                }
                this.check_selection(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn add_empty(&mut self, account: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        let store = AppStore::global(cx);
        let name = match signatures_of(store.read(cx), account).count() {
            0 => "Signature".to_owned(),
            others => format!("Signature {}", others + 1),
        };
        self.add(account, name, RichDoc::default(), window, cx);
    }

    fn import(&mut self, account: AccountId, window: &mut Window, cx: &mut Context<Self>) {
        let load = AppStore::global(cx).read(cx).provider_signature(account);
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = load.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let found = match result {
                    Ok(html) => html
                        .and_then(|html| html::to_rich_doc(&html))
                        .ok_or(NOTHING_TO_IMPORT),
                    Err(e) => Err(e.user_message()),
                };
                match found {
                    Ok(body) => {
                        this.imports.remove(&account);
                        this.add(account, "Gmail".to_owned(), body, window, cx);
                    }
                    Err(message) => {
                        this.imports.insert(account, Import::Failed(message.into()));
                    }
                }
                cx.notify();
            });
        });
        self.imports.insert(account, Import::Running(task));
        cx.notify();
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        if let Some((_, id)) = self.selected {
            AppStore::global(cx).update(cx, |store, cx| store.delete_signature(id, cx));
        }
    }

    fn account(&self, account: &Account, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = account.id;
        let store = AppStore::global(cx);
        let signatures: Vec<_> = signatures_of(store.read(cx), id).cloned().collect();
        let rows: Vec<_> = signatures
            .into_iter()
            .map(|signature| self.row(signature, theme, cx))
            .collect();
        let import = self.imports.get(&id);
        let importing = matches!(import, Some(Import::Running(_)));
        let failed = import.and_then(|import| match import {
            Import::Failed(message) => Some(message.clone()),
            Import::Running(_) => None,
        });
        let button = |name: &str, label: &'static str, icon: IconName| {
            Button::new(format!("{name}-{}", id.get()))
                .label(label)
                .icon(icon)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Small)
        };
        v_flex()
            .gap_0p5()
            .child(
                div()
                    .px_2()
                    .pb_1()
                    .truncate()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(SharedString::from(account.email.clone())),
            )
            .children(rows)
            .child(
                v_flex()
                    .items_start()
                    .child(
                        button("add-signature", "New signature", IconName::Plus).on_click(
                            cx.listener(move |this, _, window, cx| this.add_empty(id, window, cx)),
                        ),
                    )
                    .child(
                        button(
                            "import-signature",
                            if importing {
                                "Importing…"
                            } else {
                                "Import from Gmail"
                            },
                            IconName::TrayArrowDown,
                        )
                        .disabled(importing)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.import(id, window, cx)),
                        ),
                    ),
            )
            .children(failed.map(|message| {
                div()
                    .px_2()
                    .text_xs()
                    .text_color(theme.attention)
                    .child(message)
            }))
            .into_any_element()
    }

    fn row(&self, signature: Signature, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected.map(|(_, id)| id) == Some(signature.id);
        let selector = format!("signature-{}", signature.id.get());
        let hover = theme.surface;
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(|| selector)
            .px_2()
            .py_1()
            .rounded(px(6.))
            .truncate()
            .when(selected, |this| {
                this.bg(theme.surface).font_weight(FontWeight::MEDIUM)
            })
            .hover(move |style| style.bg(hover))
            .child(shown_name(&signature))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select(Some(&signature), window, cx);
            }))
            .into_any_element()
    }

    fn editor(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some((account, _)) = self.selected else {
            return v_flex()
                .flex_1()
                .justify_center()
                .items_center()
                .text_color(theme.text_muted)
                .child("Add a signature to have it at the end of your messages.")
                .into_any_element();
        };
        let store = AppStore::global(cx);
        let email = store
            .read(cx)
            .accounts()
            .iter()
            .find(|a| a.id == account)
            .map(|a| a.email.clone())
            .unwrap_or_default();
        let delete = Button::new("delete-signature")
            .icon(IconName::Trash)
            .variant(ButtonVariant::Ghost)
            .tooltip("Delete this signature")
            .on_click(cx.listener(|this, _, _, cx| this.delete(cx)));
        let default = |label: &'static str, menu: &Entity<Dropdown>| {
            h_flex()
                .gap_2()
                .child(div().text_color(theme.text_muted).child(label))
                .child(menu.clone())
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_3()
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .h(px(32.))
                            .px_3()
                            .rounded(px(8.))
                            .bg(theme.surface)
                            .child(self.name.clone()),
                    )
                    .child(delete),
            )
            .child(
                div()
                    .debug_selector(|| "signature-body".to_owned())
                    .flex_1()
                    .min_h_0()
                    .rounded(px(8.))
                    .bg(theme.surface)
                    .child(self.body.clone()),
            )
            .child(
                v_flex()
                    .flex_none()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("Added to mail from {email}")),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_x_6()
                            .child(default("New messages", &self.for_new))
                            .child(default("Replies and forwards", &self.for_replies)),
                    ),
            )
            .into_any_element()
    }
}

fn signatures_of(store: &AppStore, account: AccountId) -> impl Iterator<Item = &Signature> {
    let all = store.signatures().unwrap_or_default();
    all.iter().filter(move |s| s.account == account)
}

pub(crate) fn shown_name(signature: &Signature) -> SharedString {
    if signature.name.is_empty() {
        "Untitled".into()
    } else {
        signature.name.clone().into()
    }
}

/// The menu that picks which signature the account's messages of one kind start with.
fn default_menu(
    settings: &WeakEntity<SettingsView>,
    kind: MessageKind,
    window: &mut Window,
    cx: &mut Context<Dropdown>,
) -> Dropdown {
    let id = match kind {
        MessageKind::New => "default-new",
        MessageKind::Reply => "default-reply",
    };
    let account = {
        let settings = settings.clone();
        move |cx: &App| settings.upgrade()?.read(cx).selected.map(|(id, _)| id)
    };
    let shown = account.clone();
    Dropdown::new(
        id,
        move |cx| {
            let store = AppStore::global(cx);
            let name = shown(cx).and_then(|account| {
                let mut found = signatures_of(store.read(cx), account);
                found.find(|s| s.is_default(kind)).map(shown_name)
            });
            choice(id, name.unwrap_or(NO_SIGNATURE.into()), Theme::get(cx)).into_any_element()
        },
        px(220.),
        move |cx| {
            let Some(account) = account(cx) else {
                return div().into_any_element();
            };
            let store = AppStore::global(cx);
            let mut choices: Vec<_> = signatures_of(store.read(cx), account)
                .map(|s| (Some(s.id), shown_name(s), s.is_default(kind)))
                .collect();
            let none = choices.iter().all(|(_, _, chosen)| !chosen);
            choices.push((None, NO_SIGNATURE.into(), none));
            let theme = *Theme::get(cx);
            let entries = choices.into_iter().map(|(signature, name, chosen)| {
                let selector = format!("{id}-{}", signature.map_or(0, SignatureId::get));
                menu_entry(selector, name, chosen, &theme).on_click(cx.listener(
                    move |menu, _, window, cx| {
                        AppStore::global(cx).update(cx, |store, cx| {
                            store.set_default_signature(account, kind, signature, cx);
                        });
                        menu.close(window, cx);
                    },
                ))
            });
            v_flex().p_1().children(entries).into_any_element()
        },
        window,
        cx,
    )
    .above()
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let store = AppStore::global(cx);
        let accounts = store.read(cx).accounts().to_vec();
        let groups: Vec<_> = accounts
            .iter()
            .map(|account| self.account(account, &theme, cx))
            .collect();
        let error = self.error.clone().map(|message| {
            div()
                .flex_none()
                .px_2()
                .text_xs()
                .text_color(theme.danger)
                .child(message)
        });
        h_flex()
            .items_start()
            .size_full()
            .pt(TITLE_BAR_HEIGHT)
            .px_4()
            .pb_4()
            .gap_4()
            .bg(theme.background)
            .font_family(BODY_FONT)
            .text_sm()
            .text_color(theme.text)
            .child(
                v_flex()
                    .flex_none()
                    .w(px(220.))
                    .h_full()
                    .gap_4()
                    .child(heading("Signatures").px_2())
                    .child(
                        v_flex()
                            .id("signatures")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .gap_5()
                            .children(groups),
                    )
                    .children(error),
            )
            .child(self.editor(&theme, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use futures::executor::block_on;
    use gpui::{TestAppContext, VisualTestContext};
    use paperplane_core::Core;
    use paperplane_core::test_support::FakeMailProvider;

    use super::*;
    use crate::actions::OpenSettings;
    use crate::test_support::{click, core_with_mail, inbox_message, start, wait_for_threads};

    async fn open(
        cx: &mut TestAppContext,
        emails: &[&str],
    ) -> (
        Core,
        Arc<FakeMailProvider>,
        Entity<SettingsView>,
        VisualTestContext,
    ) {
        let (core, provider) = core_with_mail(emails, vec![inbox_message("m1", "t1", "Hi")]);
        let store = start(cx, core.clone());
        wait_for_threads(cx, &store, 1).await;
        cx.update(|cx| cx.dispatch_action(&OpenSettings));
        cx.run_until_parked();
        let window = cx
            .update(|cx| cx.windows().last().copied())
            .and_then(|window| window.downcast::<SettingsView>())
            .unwrap();
        let view = window.root(cx).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (core, provider, view, cx)
    }

    fn stored(core: &Core) -> Vec<Signature> {
        block_on(core.compose().signatures()).unwrap()
    }

    /// Waits until what core has stored passes `check`.
    fn wait_until(
        core: &Core,
        cx: &mut VisualTestContext,
        check: impl Fn(&[Signature]) -> bool,
    ) -> Vec<Signature> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let signatures = stored(core);
            if check(&signatures) {
                cx.run_until_parked();
                return signatures;
            }
            assert!(Instant::now() < deadline, "still {signatures:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    async fn wait_for_selection(
        view: &Entity<SettingsView>,
        cx: &mut VisualTestContext,
        name: &'static str,
    ) {
        cx.condition(view, |view, cx| {
            view.selected.is_some() && view.name.read(cx).text() == name
        })
        .await;
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn a_new_signature_is_saved_as_it_is_typed(cx: &mut TestAppContext) {
        let (core, _provider, view, mut cx) = open(cx, &["ada@example.com"]).await;
        let cx = &mut cx;
        click(cx, "add-signature-1");
        wait_for_selection(&view, cx, "Signature").await;
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("Work");
        click(cx, "signature-body");
        cx.simulate_input("Ada Lovelace");
        cx.simulate_keystrokes("enter cmd-b");
        cx.simulate_input("Analyst");
        let saved = wait_until(&core, cx, |s| {
            s.len() == 1 && s[0].body.plain_text() == "Ada Lovelace\nAnalyst"
        });
        assert_eq!(saved[0].name, "Work");
        assert!(saved[0].default_new && saved[0].default_reply);
        // The list followed, and the fields kept what was typed.
        assert!(cx.debug_bounds("delete-signature").is_some());
        wait_for_selection(&view, cx, "Work").await;
    }

    #[gpui::test]
    async fn defaults_can_be_changed_and_a_signature_deleted(cx: &mut TestAppContext) {
        let (core, _provider, view, mut cx) = open(cx, &["ada@example.com"]).await;
        let cx = &mut cx;
        click(cx, "add-signature-1");
        wait_for_selection(&view, cx, "Signature").await;
        click(cx, "add-signature-1");
        wait_for_selection(&view, cx, "Signature 2").await;

        click(cx, "default-reply");
        click(cx, "default-reply-2");
        wait_until(&core, cx, |s| s[1].default_reply && !s[0].default_reply);
        click(cx, "default-new");
        click(cx, "default-new-0");
        wait_until(&core, cx, |s| s.iter().all(|s| !s.default_new));

        click(cx, "signature-1");
        click(cx, "delete-signature");
        let left = wait_until(&core, cx, |s| s.len() == 1);
        assert_eq!(left[0].name, "Signature 2");
        wait_for_selection(&view, cx, "Signature 2").await;
    }

    #[gpui::test]
    async fn a_gmail_signature_is_imported_for_its_account(cx: &mut TestAppContext) {
        let emails = ["ada@example.com", "work@example.com"];
        let (core, provider, view, mut cx) = open(cx, &emails).await;
        let cx = &mut cx;
        click(cx, "import-signature-2");
        let work = AccountId::new(2);
        cx.condition(&view, |view, _| {
            matches!(view.imports.get(&work), Some(Import::Failed(m)) if m == NOTHING_TO_IMPORT)
        })
        .await;

        provider.set_signature("<div><b>Ada</b><br>Analyst</div>");
        click(cx, "import-signature-2");
        let saved = wait_until(&core, cx, |s| s.len() == 1);
        assert_eq!(saved[0].account, work);
        assert_eq!(saved[0].body.plain_text(), "Ada\nAnalyst");
        wait_for_selection(&view, cx, "Gmail").await;
        view.read_with(cx, |view, _| assert!(view.imports.is_empty()));
    }

    #[gpui::test]
    async fn settings_opens_only_one_window(cx: &mut TestAppContext) {
        let (_core, _provider, _view, mut cx) = open(cx, &["ada@example.com"]).await;
        let windows = cx.update(|_, cx| cx.windows().len());
        cx.simulate_keystrokes("cmd-,");
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| cx.windows().len()), windows);
    }
}
