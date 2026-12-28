//! The assistant beside the reader (apps/web/src/components/agent).

mod conversation;

use conversation::Question;
pub use conversation::SavedChat;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc, time::Instant};

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render, ScrollHandle,
    SharedString, Styled as _, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _, Icon, Selectable as _, Sizable as _,
        input::{InputEvent, Textarea, TextareaState},
        spinner::Spinner,
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    px, relative,
};
use marginalia_client::{ChatContext, ChatEvent, ChatRequest, ChatSummary, Region, Selection, SelectionSource};
use marginalia_core::images::ImageSource;

use crate::{
    accounts::{self, accounts, chosen},
    clock,
    markdown::{Kind, Markdown},
    net,
    session::{Working, client, settings},
    theme::tokens,
    ui::{self, Look as _},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[serde(rename = "qa")]
    Questions,
    Interview,
    Review,
}

impl Mode {
    const ALL: [Self; 3] = [Self::Questions, Self::Interview, Self::Review];

    fn id(self) -> &'static str {
        match self {
            Self::Questions => "qa",
            Self::Interview => "interview",
            Self::Review => "review",
        }
    }

    fn parse(id: Option<&str>) -> Self {
        Self::ALL.into_iter().find(|mode| Some(mode.id()) == id).unwrap_or(Self::Questions)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Questions => "問答",
            Self::Interview => "口試練習",
            Self::Review => "檢查筆記",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Questions => "問這門課的任何問題，助教會引用投影片和老師的講解回答",
            Self::Interview => "助教一次問一題，等你回答再追問、給回饋",
            Self::Review => "請助教找出這頁筆記的錯誤、缺漏和看不懂的地方",
        }
    }

    fn placeholder(self) -> &'static str {
        match self {
            Self::Questions => "問這一頁的任何問題…",
            Self::Interview => "回答助教的問題，或說「開始」…",
            Self::Review => "想請助教特別看哪裡？",
        }
    }
}

enum Ask {
    Draft,
    Quick(Mode, &'static str),
    Retry,
}

const QUICK: [(Mode, IconName, &str, &str); 3] = [
    (
        Mode::Questions,
        IconName::MessageCircleQuestionMark,
        "這頁在講什麼？",
        "用白話幫我整理這一頁在講什麼，重點是哪幾個？",
    ),
    (Mode::Interview, IconName::GraduationCap, "用口試考我這頁", "用這一頁的內容考我，一次問一題。"),
    (
        Mode::Review,
        IconName::ClipboardCheck,
        "檢查這頁筆記",
        "幫我檢查這一頁的筆記：有沒有錯、漏了什麼、哪裡寫得不好懂？",
    ),
];

#[derive(Clone, Debug, PartialEq)]
struct Tool {
    title: String,
    detail: String,
}

enum Item {
    User {
        text: String,
        about: Option<String>,
    },
    /// One stretch of the reply; tool calls split it.
    Reply {
        text: String,
        view: Entity<Markdown>,
    },
    Tools {
        tools: Vec<Tool>,
        open: bool,
    },
    Error(String),
    Finished {
        stopped: bool,
        seconds: u64,
    },
}

/// Remove the question together with its tools, partial answer and error.
fn replace_failed_turn(items: &mut Vec<Item>) {
    if let Some(index) = items.iter().rposition(|item| matches!(item, Item::User { .. })) {
        items.truncate(index);
    }
}

struct Turn {
    started: Instant,
    working: Working,
    _task: Task<()>,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Chat,
    History,
    Connect,
}

pub enum Event {
    Close,
    RegionCleared,
}

pub struct AgentPanel {
    course: String,
    images: ImageSource,
    playable: Arc<HashSet<String>>,
    page: String,
    context: ChatContext,
    mode: Mode,
    key: Option<String>,
    saved: SavedChat,
    saved_messages: usize,
    items: Vec<Item>,
    turn: Option<Turn>,
    history: Option<Result<Vec<ChatSummary>, String>>,
    view: View,
    input: Entity<TextareaState>,
    scroll: ScrollHandle,
    copied: Option<usize>,
    opening: Option<Task<()>>,
    list: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Event> for AgentPanel {}

impl AgentPanel {
    pub fn new(
        course: String,
        key: Option<String>,
        images: ImageSource,
        playable: Arc<HashSet<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(Mode::Questions.placeholder())
        });
        let saved = key.as_ref().and_then(|key| settings(cx).chats.get(key)).cloned().unwrap_or_default();
        if !saved.draft.is_empty() {
            input.update(cx, |input, cx| input.set_value(saved.draft.clone(), window, cx));
        }
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |panel: &mut Self, input, event, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => panel.send(Ask::Draft, window, cx),
                InputEvent::Change => {
                    panel.saved.draft = input.read(cx).value().to_string();
                    panel.remember(cx);
                    cx.notify();
                }
                _ => {}
            }),
            cx.observe(&accounts(cx), |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |panel, window, cx| {
                // Recheck on returning from the terminal, just while the login instructions are visible.
                if window.is_window_active()
                    && settings(cx).show_agent == Some(true)
                    && (panel.view == View::Connect || chosen(cx).is_none())
                {
                    accounts(cx).update(cx, |accounts, cx| accounts.reload(cx));
                }
            }),
            cx.observe(&crate::session::session(cx), |_, _, cx| cx.notify()),
            cx.on_release(|panel, cx| {
                if let Some(turn) = panel.turn.take() {
                    turn.working.finish(cx);
                }
            }),
        ];
        let mut panel = Self {
            course,
            images,
            playable,
            page: String::new(),
            context: ChatContext::default(),
            mode: Mode::Questions,
            key,
            saved_messages: saved.pending.as_ref().and_then(|q| q.message_count).unwrap_or_default(),
            saved,
            items: Vec::new(),
            turn: None,
            history: None,
            view: View::Chat,
            input,
            scroll: ScrollHandle::new(),
            copied: None,
            opening: None,
            list: None,
            _subscriptions: subscriptions,
        };
        panel.load_history(window, cx);
        if let Some(id) = panel.saved.id.clone() {
            panel.open_chat(id, true, window, cx);
        } else {
            panel.show_pending(window, cx);
        }
        panel
    }

    /// The page the reader is on; what was picked on the old one no longer applies.
    pub fn set_page(&mut self, deck: &str, slide: u32, label: String, cx: &mut Context<Self>) {
        if self.context.deck != deck || self.context.slide != slide {
            self.clear_region(cx);
            self.context = ChatContext { deck: deck.into(), slide, ..ChatContext::default() };
        }
        self.page = label;
        cx.notify();
    }

    pub fn set_playable(&mut self, videos: Arc<HashSet<String>>, cx: &mut Context<Self>) {
        for item in &self.items {
            if let Item::Reply { view, .. } = item {
                view.update(cx, |view, cx| view.set_playable(videos.clone(), cx));
            }
        }
        self.playable = videos;
    }

    pub fn ask_about(&mut self, selection: Selection, window: &mut Window, cx: &mut Context<Self>) {
        self.context.selection = Some(selection);
        self.focus(window, cx);
    }

    pub fn ask_region(&mut self, region: Region, window: &mut Window, cx: &mut Context<Self>) {
        self.context.region = Some(region);
        self.focus(window, cx);
    }

    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view = View::Chat;
        self.input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn reply(&self, text: String, cx: &mut Context<Self>) -> Item {
        let view = Markdown::new(Kind::Chat, text.clone()).images(self.images.clone()).playable(self.playable.clone());
        Item::Reply { text, view: cx.new(|_| view) }
    }

    fn new_chat(&mut self, cx: &mut Context<Self>) {
        if self.turn.is_none() {
            self.opening = None;
            self.saved.id = None;
            self.saved_messages = 0;
            self.saved.pending = None;
            self.remember(cx);
            self.copied = None;
            self.items.clear();
            cx.notify();
        }
    }

    fn set_mode_now(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode;
        self.input.update(cx, |input, cx| input.set_placeholder(mode.placeholder(), window, cx));
    }

    fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if mode == self.mode || self.turn.is_some() {
            return;
        }
        if !self.items.is_empty() {
            ui::notify_done(
                format!("已切換成「{}」並開始新的對話。剛才的對話在「對話紀錄」裡。", mode.label()),
                window,
                cx,
            );
        }
        self.set_mode_now(mode, window, cx);
        self.new_chat(cx);
    }

    fn clear_region(&mut self, cx: &mut Context<Self>) {
        if self.context.region.take().is_some() {
            cx.emit(Event::RegionCleared);
        }
    }

    fn question(&mut self, text: String, cx: &mut Context<Self>) -> Question {
        let question = Question::new(text, self.context.clone(), &self.page, self.mode, self.saved_messages);
        self.context.selection = None;
        self.clear_region(cx);
        question
    }

    fn send(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(now)) = (client(cx), chosen(cx)) else { return };
        if self.turn.is_some() || self.opening.is_some() {
            return;
        }
        let question = match ask {
            Ask::Retry => {
                let Some(mut question) = self.saved.pending.clone() else { return };
                if !matches!(self.items.last(), Some(Item::Error(_))) {
                    return;
                }
                replace_failed_turn(&mut self.items);
                question.message_count = Some(self.saved_messages);
                question
            }
            Ask::Draft => {
                let text = self.input.read(cx).value().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                // set_value does not emit InputEvent::Change.
                self.saved.draft.clear();
                self.input.update(cx, |input, cx| input.set_value("", window, cx));
                self.question(text, cx)
            }
            Ask::Quick(mode, prompt) => {
                if mode != self.mode {
                    self.set_mode_now(mode, window, cx);
                    self.new_chat(cx);
                }
                self.question(prompt.to_owned(), cx)
            }
        };
        let request = ChatRequest {
            course: self.course.clone(),
            chat_id: self.saved.id.clone(),
            mode: question.mode.id().into(),
            account: now.account.id,
            model: now.model.id,
            effort: now.effort,
            context: question.context.clone(),
            message: question.text.clone(),
        };
        self.items.push(question.item());
        self.copied = None;
        self.saved.pending = Some(question);
        self.remember(cx);
        self.scroll.scroll_to_bottom();

        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let reply = net::send(async move { client.chat(&request, |event| drop(sender.send(event))).await });
        let task = cx.spawn_in(window, async move |panel, cx| {
            while let Some(event) = receiver.recv().await {
                let mut events = vec![event];
                while let Ok(event) = receiver.try_recv() {
                    events.push(event);
                }
                let shown = panel.update(cx, |panel, cx| {
                    events.into_iter().for_each(|event| panel.show(event, cx));
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
            let result = reply.await;
            let _ = panel.update_in(cx, |panel, window, cx| {
                if let Err(error) = result
                    && !matches!(panel.items.last(), Some(Item::Error(_)))
                {
                    panel.items.push(Item::Error(error.to_string()));
                }
                panel.end_turn(false, window, cx);
            });
        });
        let working = Working::start("助教的回覆", cx);
        self.turn = Some(Turn { started: Instant::now(), working, _task: task });
        cx.notify();
    }

    fn show(&mut self, event: ChatEvent, cx: &mut Context<Self>) {
        // Follow the reply only while the reader is at the end of it.
        let at_end = self.at_end();
        match event {
            ChatEvent::Start { chat_id } => {
                self.saved.id = chat_id.or(self.saved.id.take());
                self.remember(cx);
            }
            ChatEvent::Done { chat_id } => {
                // The backend commits the question and answer together.
                self.saved_messages += 2;
                self.saved.id = chat_id.or(self.saved.id.take());
                self.saved.pending = None;
                self.remember(cx);
            }
            ChatEvent::Text { delta } if !delta.is_empty() => {
                if let Some(Item::Reply { text, view }) = self.items.last_mut() {
                    text.push_str(&delta);
                    let text = text.clone();
                    view.update(cx, |view, cx| view.set_text(text, cx));
                } else {
                    let reply = self.reply(delta, cx);
                    self.items.push(reply);
                }
            }
            ChatEvent::Tool { title, detail } => {
                let tool = describe(&title, &detail);
                if let Some(Item::Tools { tools, .. }) = self.items.last_mut() {
                    tools.push(tool);
                } else {
                    self.items.push(Item::Tools { tools: vec![tool], open: false });
                }
            }
            ChatEvent::Error { message } => {
                self.items.push(Item::Error(if message.is_empty() { "助教回覆失敗".into() } else { message }));
            }
            ChatEvent::Text { .. } | ChatEvent::Unknown => {}
        }
        if at_end {
            self.scroll.scroll_to_bottom();
        }
    }

    fn at_end(&self) -> bool {
        self.scroll.max_offset().y + self.scroll.offset().y < px(48.)
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_turn(true, window, cx);
    }

    fn end_turn(&mut self, stopped: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Dropping the turn closes the connection, and with it the agent.
        let Some(turn) = self.turn.take() else { return };
        let seconds = (turn.started.elapsed().as_secs_f64().round() as u64).max(1);
        turn.working.finish(cx);
        let at_end = self.at_end();
        if stopped || !matches!(self.items.last(), Some(Item::Error(_))) {
            self.items.push(Item::Finished { stopped, seconds });
        }
        if at_end {
            self.scroll.scroll_to_bottom();
        }
        self.load_history(window, cx);
        cx.notify();
    }

    /// Everything said between a question and the end of its turn, if `index` is the last part of it.
    fn whole_reply(&self, index: usize) -> Option<String> {
        let end = |item: &&Item| matches!(item, Item::User { .. } | Item::Finished { .. });
        let after = self.items[index + 1..].iter().take_while(|item| !end(item));
        if after.into_iter().any(|item| matches!(item, Item::Reply { .. })) {
            return None;
        }
        if self.turn.is_some() && !self.items[index + 1..].iter().any(|item| end(&item)) {
            return None;
        }
        let mut parts: Vec<&str> = self.items[..=index]
            .iter()
            .rev()
            .take_while(|item| !end(item))
            .filter_map(|item| match item {
                Item::Reply { text, .. } => Some(text.trim()),
                _ => None,
            })
            .collect();
        parts.reverse();
        Some(parts.join("\n\n")).filter(|text| !text.is_empty())
    }

    // ---- drawing --------------------------------------------------------------------------------------------------

    fn header(&self, connected: bool, connecting: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let back = |label: &'static str, cx: &mut Context<Self>| {
            ui::ghost("back-to-chat", label)
                .small()
                .icon(Icon::new(IconName::ChevronLeft))
                .on_click(cx.listener(|panel, _, _, cx| {
                    panel.view = View::Chat;
                    cx.notify();
                }))
                .into_any_element()
        };
        let left = if connecting && connected {
            back("回到對話", cx)
        } else if self.view == View::History {
            back("對話紀錄", cx)
        } else if connected {
            let panel = cx.entity();
            accounts::model_menu(
                self.turn.is_some(),
                move |_, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.view = View::Connect;
                        cx.notify();
                    });
                },
                cx,
            )
            .map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
        } else {
            div().px_2().font_px(13.).medium().child("AI 助教").into_any_element()
        };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .h(px(44.))
            .px_2()
            .border_b_1()
            .border_color(t.hairline)
            .child(div().flex().min_w_0().child(left))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .when(connected && !connecting, |buttons| {
                        buttons
                            .child(
                                ui::tool("history", IconName::RotateCcwClock, "對話紀錄")
                                    .selected(self.view == View::History)
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel.view =
                                            if panel.view == View::History { View::Chat } else { View::History };
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ui::tool("new-chat", IconName::Plus, "新對話").disabled(self.turn.is_some()).on_click(
                                    cx.listener(|panel, _, window, cx| {
                                        panel.new_chat(cx);
                                        panel.focus(window, cx);
                                    }),
                                ),
                            )
                    })
                    .child(
                        ui::tool("close", IconName::X, "收起助教")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close))),
                    ),
            )
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        div()
            .id("welcome")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .justify_end()
            .overflow_y_scroll()
            .px_4()
            .py_5()
            .child(div().font_px(15.).strong().child("有什麼想問的？"))
            .child(
                div()
                    .mt_1()
                    .font_px(12.5)
                    .line_height(relative(1.6))
                    .quiet(cx)
                    .child("框選投影片的一塊，或選取筆記和逐字稿的文字，可以針對那裡發問。"),
            )
            .child(div().mt_4().flex().flex_col().gap_1p5().children(QUICK.into_iter().map(
                |(mode, icon, label, prompt)| {
                    ui::pressable(
                        label,
                        label,
                        cx,
                        cx.listener(move |panel, _, window, cx| {
                            panel.send(Ask::Quick(mode, prompt), window, cx);
                        }),
                    )
                    .card(cx)
                    .flex()
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .hover(|style| style.bg(t.muted))
                    .items_center()
                    .child(ui::icon(icon).text_color(t.muted_foreground))
                    .child(div().min_w_0().font_px(13.).medium().child(label))
                },
            )))
    }

    fn history_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let history = match &self.history {
            None => return ui::loading("讀取對話紀錄", cx).into_any_element(),
            Some(Err(error)) => {
                return ui::Empty::failed("讀不到對話紀錄", error.clone())
                    .action(
                        ui::outline("retry-history", "再試一次")
                            .on_click(cx.listener(|panel, _, window, cx| panel.load_history(window, cx))),
                    )
                    .render(cx)
                    .into_any_element();
            }
            Some(Ok(history)) => history,
        };
        if history.is_empty() {
            return ui::Empty::new(IconName::MessageSquare, "還沒有對話紀錄")
                .description("之後可以從這裡回來接著問。")
                .render(cx)
                .into_any_element();
        }
        div()
            .id("history")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_2()
            .gap(px(1.))
            .child(div().px_2().pt_1().pb_1p5().font_px(12.).medium().quiet(cx).child("這門課的對話"))
            .children(history.iter().map(|chat| {
                let id = chat.id.clone();
                let title =
                    chat.title.clone().filter(|title| !title.is_empty()).unwrap_or_else(|| "未命名的對話".into());
                let active = self.saved.id.as_ref() == Some(&chat.id);
                ui::pressable(
                    SharedString::from(format!("chat-{id}")),
                    title.clone(),
                    cx,
                    cx.listener(move |panel, _, window, cx| {
                        panel.open_chat(id.clone(), false, window, cx);
                    }),
                )
                .rounded(px(6.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .px_2p5()
                .py_2()
                .hover(|style| style.bg(t.muted))
                .when(active, |row| row.bg(t.muted))
                .child(div().truncate().font_px(13.).medium().child(title))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .font_px(12.)
                        .quiet(cx)
                        .child(Mode::parse(chat.mode.as_deref()).label())
                        .children(chat.updated_at.as_deref().map(clock::ago)),
                )
            }))
            .into_any_element()
    }

    fn conversation(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let last = self.items.len().saturating_sub(1);
        let mut rows: Vec<AnyElement> = Vec::new();
        for (index, item) in self.items.iter().enumerate() {
            rows.push(match item {
                Item::User { text, about } => div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_1()
                    .children(about.as_ref().map(|about| {
                        div().max_w(relative(0.88)).truncate().font_px(12.).quiet(cx).child(about.clone())
                    }))
                    .child(
                        div()
                            .max_w(relative(0.88))
                            .rounded(px(10.))
                            .bg(t.muted)
                            .px_3()
                            .py_2()
                            .font_px(13.)
                            .line_height(relative(1.6))
                            .child(text.clone()),
                    )
                    .into_any_element(),
                Item::Reply { view, .. } => {
                    let copy = self.whole_reply(index).map(|text| {
                        let copied = self.copied == Some(index);
                        let label = if copied { "已複製" } else { "複製回覆" };
                        let icon = if copied { IconName::Check } else { IconName::Copy };
                        div().flex().child(ui::tool(("copy", index), icon, label).xsmall().on_click(cx.listener(
                            move |panel, _, _, cx| {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone()));
                                panel.copied = Some(index);
                                cx.notify();
                                cx.spawn(async move |panel, cx| {
                                    cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                                    let _ = panel.update(cx, |panel, cx| {
                                        if panel.copied == Some(index) {
                                            panel.copied = None;
                                            cx.notify();
                                        }
                                    });
                                })
                                .detach();
                            },
                        )))
                    });
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(view.clone())
                        .children(copy)
                        .into_any_element()
                }
                Item::Tools { tools, open } => {
                    self.tools(index, tools, *open, self.turn.is_some() && index == last, cx)
                }
                Item::Error(text) => div()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.danger.opacity(0.35))
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .font_px(12.5)
                            .medium()
                            .text_color(t.danger)
                            .child(ui::icon(IconName::CircleAlert))
                            .child("助教沒有完成回覆"),
                    )
                    .child(div().mt_1().font_px(12.5).child(text.clone()))
                    .when(index == last && self.turn.is_none() && self.saved.pending.is_some(), |error| {
                        error.child(
                            div().mt_2().child(
                                ui::outline("retry-question", "再問一次")
                                    .small()
                                    .icon(Icon::new(IconName::RotateCw))
                                    .on_click(cx.listener(|panel, _, window, cx| panel.send(Ask::Retry, window, cx))),
                            ),
                        )
                    })
                    .into_any_element(),
                Item::Finished { stopped, seconds } => div()
                    .font_px(12.)
                    .quiet(cx)
                    .child(format!("{}，{seconds} 秒", if *stopped { "已停止" } else { "完成" }))
                    .into_any_element(),
            });
        }
        if self.turn.is_some() && !matches!(self.items.last(), Some(Item::Reply { .. })) {
            let label =
                if matches!(self.items.last(), Some(Item::Tools { .. })) { "查資料中" } else { "思考中" };
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_px(12.5)
                    .quiet(cx)
                    .child(Spinner::new().xsmall())
                    .child(format!("{label}…"))
                    .into_any_element(),
            );
        }
        div()
            .id("conversation")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(div().flex().flex_col().gap(px(14.)).px_4().py_4().children(rows))
    }

    fn tools(&self, index: usize, tools: &[Tool], open: bool, live: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let row = |tool: &Tool| {
            div()
                .flex()
                .min_w_0()
                .gap_2()
                .font_px(12.)
                .quiet(cx)
                .child(div().flex_shrink_0().child(tool.title.clone()))
                .child(div().min_w_0().truncate().child(tool.detail.clone()))
        };
        if let [only] = tools {
            return row(only).into_any_element();
        }
        let shown: Vec<_> = if open {
            tools.iter().map(row).collect()
        } else {
            tools.last().filter(|_| live).map(row).into_iter().collect()
        };
        let label = format!("查閱了 {} 份課程資料", tools.len());
        div()
            .child(
                ui::pressable(
                    ("tools", index),
                    label.clone(),
                    cx,
                    cx.listener(move |panel, _, _, cx| {
                        if let Some(Item::Tools { open, .. }) = panel.items.get_mut(index) {
                            *open = !*open;
                            cx.notify();
                        }
                    }),
                )
                .aria_expanded(open)
                .flex()
                .items_center()
                .gap_1()
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .rounded(px(4.))
                .font_px(12.)
                .quiet(cx)
                .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(12.)))
                .child(label),
            )
            .when(!shown.is_empty(), |group| {
                group.child(div().ml(px(6.)).mt_0p5().pl_3().border_l_1().border_color(t.border).children(shown))
            })
            .into_any_element()
    }

    fn composer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let chip = |id: &'static str,
                    text: String,
                    remove: Option<fn(&mut Self, &mut Context<Self>)>,
                    cx: &mut Context<Self>| {
            let full = if remove.is_none() {
                SharedString::from("助教會以這一頁的投影片、筆記和老師的講解為主回答")
            } else {
                SharedString::from(text.clone())
            };
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_1()
                .max_w_full()
                .min_w_0()
                .h(px(24.))
                .rounded(px(5.))
                .border_1()
                .border_color(t.hairline)
                .bg(t.muted)
                .px_1p5()
                .font_px(12.)
                .quiet(cx)
                .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                .child(div().min_w_0().truncate().child(text))
                .children(remove.map(|remove| {
                    ui::tool((id, 1usize), IconName::X, "移除這段內容").xsmall().on_click(cx.listener(
                        move |panel, _, _, cx| {
                            remove(panel, cx);
                            cx.notify();
                        },
                    ))
                }))
        };
        let mut chips = vec![chip("chip-page", self.page.clone(), None, cx)];
        if let Some(selection) = &self.context.selection {
            let source = if selection.source == SelectionSource::Note { "筆記" } else { "逐字稿" };
            let text = format!("{source}：「{}」", selection.text.split_whitespace().collect::<Vec<_>>().join(" "));
            chips.push(chip("chip-selection", text, Some(|panel, _| panel.context.selection = None), cx));
        }
        if self.context.region.is_some() {
            chips.push(chip("chip-region", "投影片框選範圍".into(), Some(Self::clear_region), cx));
        }
        let running = self.turn.is_some();
        let modes = Mode::ALL.map(|mode| {
            ui::ghost(mode.id(), mode.label())
                .xsmall()
                .selected(self.mode == mode)
                .tooltip(mode.hint())
                .disabled(running)
                .on_click(cx.listener(move |panel, _, window, cx| panel.set_mode(mode, window, cx)))
        });
        let empty = self.input.read(cx).value().trim().is_empty();
        let service = chosen(cx).map_or("AI", |now| if now.account.provider == "codex" { "Codex" } else { "Claude" });
        let action = if running {
            ui::outline("stop", "停止回覆").small().on_click(cx.listener(|panel, _, window, cx| panel.stop(window, cx)))
        } else {
            ui::primary("send", "送出").small().disabled(empty).on_click(cx.listener(|panel, _, window, cx| {
                panel.send(Ask::Draft, window, cx);
            }))
        };
        div()
            .flex_shrink_0()
            .px_3()
            .pt_1()
            .pb_3()
            .child(div().mb_1p5().flex().flex_wrap().gap_1().min_w_0().children(chips))
            .child(
                div()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.background)
                    .child(Textarea::new(&self.input).appearance(false).aria_label("輸入問題").text_size(px(13.5)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_2()
                            .pb_2()
                            .child(div().flex().items_center().gap(px(2.)).children(modes))
                            .child(action),
                    ),
            )
            .child(
                div()
                    .mt_1p5()
                    .px_1()
                    .font_px(12.)
                    .quiet(cx)
                    .child(format!("Enter 送出，Shift＋Enter 換行。問題和相關課程內容會送到 {service}。")),
            )
    }
}

/// Tool calls name files; says what they are in course terms.
fn describe(title: &str, detail: &str) -> Tool {
    let title = match title {
        "Read" => "讀取",
        "Grep" => "搜尋",
        "Glob" => "尋找檔案",
        other => other,
    };
    let page = detail.split_once('.').and_then(|(number, kind)| {
        let number: u32 = (number.len() == 3).then(|| number.parse().ok()).flatten()?;
        let what = match kind {
            "md" => "筆記",
            "json" => "檢查紀錄",
            "webp" => "投影片",
            _ => return None,
        };
        Some(format!("第 {number} 頁{what}"))
    });
    let detail = page.unwrap_or_else(|| match detail {
        "transcript.json" => "逐字稿".into(),
        "slides.json" => "投影片文字".into(),
        other => other.into(),
    });
    Tool { title: title.into(), detail }
}

impl Render for AgentPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let loading = accounts(cx).read(cx).list.is_none();
        let connected = chosen(cx).is_some();
        let connecting = !loading && (!connected || self.view == View::Connect);
        let panel = div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(t.background)
            .child(self.header(connected, connecting, cx));
        if self.opening.is_some() {
            return panel.child(ui::loading("讀取上次的對話", cx));
        }
        if loading {
            return panel.child(ui::loading("檢查 AI 帳號", cx));
        }
        if connecting {
            return panel
                .child(div().id("connect").flex_1().min_h_0().overflow_y_scroll().child(accounts::connect_view(cx)));
        }
        if self.view == View::History {
            return panel.child(self.history_view(cx));
        }
        let body = if self.items.is_empty() {
            self.welcome(cx).into_any_element()
        } else {
            self.conversation(cx).into_any_element()
        };
        panel.child(body).child(self.composer(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_replaces_only_the_failed_turn_including_its_tools() {
        let user = |text: &str| Item::User { text: text.into(), about: None };
        let mut items = vec![user("first"), Item::Finished { stopped: false, seconds: 1 }];
        for _ in 0..2 {
            items.extend([
                user("again"),
                Item::Tools { tools: vec![describe("Read", "002.md")], open: true },
                Item::Error("offline".into()),
            ]);
            replace_failed_turn(&mut items);
            assert!(matches!(&items[..], [Item::User{text,..}, Item::Finished{..}] if text == "first"));
        }
    }

    #[test]
    fn tools_read_in_course_terms() {
        let tool = |title: &str, detail: &str| Tool { title: title.into(), detail: detail.into() };
        assert_eq!(describe("Read", "007.md"), tool("讀取", "第 7 頁筆記"));
        assert_eq!(describe("Read", "012.webp"), tool("讀取", "第 12 頁投影片"));
        assert_eq!(describe("Grep", "transcript.json"), tool("搜尋", "逐字稿"));
        assert_eq!(describe("Bash", "ab.md"), tool("Bash", "ab.md"));
    }
}
