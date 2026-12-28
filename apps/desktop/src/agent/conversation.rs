//! Resume the last conversation without automatically sending an unfinished question.

use super::{AgentPanel, Item, Mode, View};
use crate::{
    net,
    session::{client, configure},
    ui,
};
use gpui_kit::{Context, Window};
use marginalia_client::{ChatContext, ChatMessage, SelectionSource};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedChat {
    pub(super) id: Option<String>,
    pub(super) pending: Option<Question>,
    pub(super) draft: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Question {
    pub text: String,
    pub context: ChatContext,
    pub label: String,
    pub mode: Mode,
    /// Absent in questions saved before we tracked their position in the conversation.
    pub message_count: Option<usize>,
}

impl Question {
    pub(super) fn new(text: String, context: ChatContext, page: &str, mode: Mode, message_count: usize) -> Self {
        let mut label = page.to_owned();
        if let Some(selection) = &context.selection {
            label.push_str(match selection.source {
                SelectionSource::Note => "，選取的筆記",
                SelectionSource::Transcript => "，選取的逐字稿",
            });
        }
        if context.region.is_some() {
            label.push_str("，投影片框選範圍");
        }
        Self { text, context, label, mode, message_count: Some(message_count) }
    }

    pub(super) fn item(&self) -> Item {
        Item::User { text: self.text.clone(), about: Some(self.label.clone()) }
    }

    fn already_saved(&self, messages: &[ChatMessage]) -> bool {
        let Some(before) = self.message_count else { return false };
        matches!(messages.get(before..), Some([user, answer, ..])
            if user.role == "user" && user.content == self.text && answer.role == "assistant")
    }
}

impl AgentPanel {
    pub(super) fn remember(&self, cx: &mut Context<Self>) {
        if let Some(key) = &self.key {
            configure(cx, |settings| {
                settings.chats.insert(key.clone(), self.saved.clone());
            });
        }
    }

    pub(super) fn load_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let course = self.course.clone();
        self.history = None;
        self.list =
            Some(net::load(window, cx, async move { client.chats(&course).await }, |panel: &mut Self, chats, _, _| {
                panel.history = Some(chats.map_err(|error| error.to_string()));
            }));
    }

    pub(super) fn show_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(question) = &self.saved.pending {
            self.items.push(question.item());
            self.items.push(Item::Error("可能是連線中斷了，問題還留著。".into()));
            self.set_mode_now(question.mode, window, cx);
        }
    }

    pub(super) fn open_chat(&mut self, id: String, restore: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.turn.is_none()) else {
            return;
        };
        let course = self.course.clone();
        let request = async move { client.conversation(&course, &id).await };
        self.opening = Some(net::load(window, cx, request, move |panel: &mut Self, chat, window, cx| {
            panel.opening = None;
            match chat {
                Ok(chat) => {
                    panel.saved.id = Some(chat.id);
                    panel.saved_messages = chat.messages.len();
                    // The backend may have finished before the connection dropped.
                    if !restore || panel.saved.pending.as_ref().is_some_and(|q| q.already_saved(&chat.messages)) {
                        panel.saved.pending = None;
                    }
                    panel.set_mode_now(Mode::parse(chat.mode.as_deref()), window, cx);
                    panel.items = chat
                        .messages
                        .into_iter()
                        .map(|message| {
                            if message.role == "user" {
                                Item::User { text: message.content, about: None }
                            } else {
                                panel.reply(message.content, cx)
                            }
                        })
                        .collect();
                    panel.copied = None;
                    panel.view = View::Chat;
                }
                Err(error) if restore => {
                    if error.status() == Some(404) {
                        panel.saved.id = None;
                        panel.saved_messages = 0;
                    }
                }
                Err(error) => return ui::notify_error("無法開啟對話", error, window, cx),
            }
            panel.show_pending(window, cx);
            panel.remember(cx);
            panel.scroll.scroll_to_bottom();
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use marginalia_client::{Region, Selection, SelectionSource};

    #[test]
    fn an_interrupted_question_keeps_its_context_but_not_the_model_choice() {
        let context = ChatContext {
            deck: "water".into(),
            slide: 2,
            selection: Some(Selection { source: SelectionSource::Transcript, text: "冷卻".into() }),
            region: Some(Region { x: 0.2, y: 0.1, w: 0.3, h: 0.4 }),
        };
        let question = Question::new("水蒸氣會怎麼變化？".into(), context, "第 2 頁", Mode::Interview, 2);
        assert_eq!(question.label, "第 2 頁，選取的逐字稿，投影片框選範圍");
        let saved =
            SavedChat { id: Some("chat".into()), pending: Some(question.clone()), draft: "下一個問題".into() };
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<SavedChat>(&json).unwrap(), saved);
        let mut history = vec![
            ChatMessage { role: "user".into(), content: question.text.clone() },
            ChatMessage { role: "assistant".into(), content: "上一個回答".into() },
        ];
        // A second question can repeat the first one verbatim.
        assert!(!question.already_saved(&history));
        history.push(ChatMessage { role: "user".into(), content: question.text.clone() });
        history.push(ChatMessage { role: "assistant".into(), content: "變成水滴".into() });
        assert!(question.already_saved(&history));
        let mut old = serde_json::to_value(&question).unwrap();
        old.as_object_mut().unwrap().remove("message_count");
        assert!(!serde_json::from_value::<Question>(old).unwrap().already_saved(&history));
    }
}
