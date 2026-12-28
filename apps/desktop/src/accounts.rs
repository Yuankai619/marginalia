//! The logged-in Claude Code and Codex accounts, and the model the reader picked.
//! Shared by the assistant and exam grading (apps/web/src/components/agent/{use-chat,ModelMenu}).

use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, ParentElement as _, SharedString, Styled as _, Task, Window,
    assets::IconName,
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        popover::Popover,
    },
    div,
    prelude::*,
    px,
};
use marginalia_client::{Account, Model};

use crate::{
    net,
    session::{self, configure},
    settings::AgentChoice,
    theme::tokens,
    ui::{self, Look as _},
};

const EFFORTS: [(&str, &str); 5] =
    [("low", "快速"), ("medium", "標準"), ("high", "深入"), ("xhigh", "更深入"), ("max", "最深入")];

pub fn effort_name(id: &str) -> &str {
    EFFORTS.iter().find(|(known, _)| *known == id).map_or(id, |(_, name)| name)
}

pub fn provider_name(id: &str) -> &str {
    match id {
        "claude" => "Claude",
        "codex" => "Codex",
        other => other,
    }
}

/// The command that logs in, for the terminal.
pub fn login_command(provider: &str) -> &'static str {
    if provider == "codex" { "codex login" } else { "claude auth login" }
}

/// `None` until the backend answered.
#[derive(Default)]
pub struct Accounts {
    pub list: Option<Result<Vec<Account>, String>>,
    pub checking: bool,
    task: Option<Task<()>>,
}

struct Shared(Entity<Accounts>);
impl Global for Shared {}

pub fn init(cx: &mut App) {
    let accounts = cx.new(|cx| {
        cx.subscribe(&session::session(cx), |accounts: &mut Accounts, _, event, cx| {
            if let session::Event::Connected = event {
                accounts.reload(cx);
            }
        })
        .detach();
        Accounts::default()
    });
    cx.set_global(Shared(accounts));
}

pub fn accounts(cx: &App) -> Entity<Accounts> {
    cx.global::<Shared>().0.clone()
}

impl Accounts {
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(client) = session::client(cx) else {
            return;
        };
        self.checking = true;
        let request = net::send(async move { client.accounts().await });
        self.task = Some(cx.spawn(async move |accounts, cx| {
            let result = request.await;
            let _ = accounts.update(cx, |accounts, cx| {
                accounts.list = Some(result.map_err(|error| error.to_string()));
                accounts.checking = false;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn all(&self) -> &[Account] {
        match &self.list {
            Some(Ok(list)) => list,
            _ => &[],
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.list.as_ref()?.as_ref().err().map(String::as_str)
    }
}

/// What the next request uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    pub account: Account,
    pub model: Model,
    pub effort: String,
}

/// The stored choice as far as it still exists, else sensible defaults.
pub fn choose(list: &[Account], stored: &AgentChoice) -> Option<Chosen> {
    let ready = || list.iter().filter(|account| account.logged_in);
    let account = ready().find(|account| account.id == stored.account).or_else(|| ready().next())?.clone();
    let same = account.id == stored.account;
    let find = |id: &str| account.models.iter().find(|model| model.id == id);
    let model = same
        .then(|| find(&stored.model))
        .flatten()
        .or_else(|| find("sonnet"))
        .or_else(|| account.models.first())?
        .clone();
    let has = |effort: &str| account.efforts.iter().any(|known| known == effort);
    let effort = if same && has(&stored.effort) {
        stored.effort.clone()
    } else if has("medium") {
        "medium".into()
    } else {
        account.efforts.first().cloned().unwrap_or_default()
    };
    Some(Chosen { account, model, effort })
}

pub fn chosen(cx: &App) -> Option<Chosen> {
    choose(accounts(cx).read(cx).all(), &session::settings(cx).agent)
}

fn store(chosen: &Chosen, cx: &mut App) {
    let choice = AgentChoice {
        account: chosen.account.id.clone(),
        model: chosen.model.id.clone(),
        effort: chosen.effort.clone(),
    };
    configure(cx, |settings| settings.agent = choice);
}

fn detail(account: &Account) -> String {
    match (account.provider.as_str(), &account.plan) {
        ("claude", Some(plan)) => format!("{plan} 方案"),
        ("claude", None) => String::new(),
        _ => account.label.clone(),
    }
}

/// The button naming the model in use; opens the choice of account, model and effort.
pub fn model_menu(disabled: bool, manage: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> Option<Popover> {
    let now = chosen(cx)?;
    let model =
        if now.account.provider == "claude" { format!("Claude {}", now.model.label) } else { now.model.label.clone() };
    let label = if now.effort.is_empty() { model } else { format!("{model}　{}", effort_name(&now.effort)) };
    let manage = std::rc::Rc::new(manage);
    Some(
        Popover::new("model-menu")
            .trigger(
                Button::new("model")
                    .ghost()
                    .small()
                    .label(label)
                    .dropdown_caret(true)
                    .accessibility_label("選擇模型")
                    .disabled(disabled),
            )
            .content(move |_, _, cx| {
                let manage = manage.clone();
                let popover = cx.entity();
                menu(cx).child(
                    row("manage", cx, move |window, cx| {
                        popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                        manage(window, cx);
                    })
                    .quiet(cx)
                    .child(ui::icon(IconName::Settings2))
                    .child("管理帳號連線"),
                )
            }),
    )
}

fn row(id: impl Into<gpui_kit::ElementId>, cx: &App, run: impl Fn(&mut Window, &mut App) + 'static) -> ui::Surface {
    let t = *tokens(cx);
    ui::pressable(id, "", cx, move |_, window, cx| run(window, cx))
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(28.))
        .px_2()
        .rounded(px(5.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .font_px(12.5)
        .hover(|style| style.bg(t.muted))
}

fn menu(cx: &App) -> gpui_kit::Div {
    let t = *tokens(cx);
    let menu = div().w(px(280.)).flex().flex_col().gap(px(1.));
    let Some(now) = chosen(cx) else { return menu };
    let list = accounts(cx).read(cx).all().to_vec();
    let ready: Vec<_> = list.into_iter().filter(|account| account.logged_in).collect();
    let heading = |text: &'static str| div().px_2().pt_1p5().pb_1().font_px(12.).medium().quiet(cx).child(text);
    let line = || div().my_1().h(px(1.)).bg(t.hairline);
    let check = |yes: bool| yes.then(|| Icon::new(IconName::Check).size(px(13.)));
    let mut menu = menu;
    if ready.len() > 1 {
        menu = menu.child(heading("帳號"));
        for account in &ready {
            let next = choose(&ready, &AgentChoice { account: account.id.clone(), ..Default::default() });
            menu = menu.child(
                row(SharedString::from(format!("account-{}", account.id)), cx, move |_, cx| {
                    if let Some(next) = &next {
                        store(next, cx);
                    }
                })
                .aria_label(SharedString::from(format!("{} {}", provider_name(&account.provider), detail(account))))
                .child(provider_name(&account.provider).to_owned())
                .child(div().flex_1().min_w_0().truncate().quiet(cx).child(detail(account)))
                .children(check(account.id == now.account.id)),
            );
        }
        menu = menu.child(line());
    }
    menu = menu.child(heading("模型"));
    for model in &now.account.models {
        let next = Chosen { model: model.clone(), ..now.clone() };
        menu = menu.child(
            row(SharedString::from(format!("model-{}", model.id)), cx, move |_, cx| store(&next, cx))
                .aria_label(SharedString::from(model.label.clone()))
                .child(div().flex_1().min_w_0().truncate().child(model.label.clone()))
                .children(check(model.id == now.model.id)),
        );
    }
    if !now.account.efforts.is_empty() {
        menu = menu.child(line()).child(heading("思考深度")).child(div().flex().flex_wrap().gap_1().px_1().children(
            now.account.efforts.iter().map(|effort| {
                let next = Chosen { effort: effort.clone(), ..now.clone() };
                let on = *effort == now.effort;
                row(SharedString::from(format!("effort-{effort}")), cx, move |_, cx| store(&next, cx))
                    .aria_label(SharedString::from(effort_name(effort).to_owned()))
                    .when(on, |chip| chip.bg(t.muted).medium())
                    .child(effort_name(effort).to_owned())
            }),
        ));
        menu = menu
            .child(div().px_2().py_1().font_px(12.).quiet(cx).child("越深入回答越仔細，但比較慢、用掉比較多額度。"));
    }
    menu.child(line())
}

/// Whether Claude, which writes the notes, can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claude {
    /// The accounts have not answered yet.
    Asking,
    Ready,
    Missing,
    Unknown,
}

pub fn claude(cx: &App) -> Claude {
    let accounts = accounts(cx).read(cx);
    match &accounts.list {
        None => Claude::Asking,
        Some(Err(_)) if accounts.checking => Claude::Asking,
        Some(Err(_)) => Claude::Unknown,
        Some(Ok(list)) if list.iter().any(|account| account.provider == "claude" && account.logged_in) => Claude::Ready,
        Some(Ok(_)) => Claude::Missing,
    }
}

/// Before work that needs Claude when nobody is logged in, instead of letting the job fail later.
pub fn claude_notice(cx: &App) -> Option<gpui_kit::Div> {
    let t = *tokens(cx);
    let state = accounts(cx).read(cx);
    let (text, action) = match claude(cx) {
        Claude::Asking | Claude::Ready => return None,
        Claude::Unknown => (
            format!("還無法確認 Claude 帳號：{}", state.error().unwrap_or_default()),
            ui::outline("recheck-claude", "重新檢查")
                .on_click(|_, _, cx| accounts(cx).update(cx, |accounts, cx| accounts.reload(cx))),
        ),
        Claude::Missing => (
            "寫筆記要用你的 Claude 帳號，這台電腦還沒登入。".into(),
            ui::outline("connect-claude", "連上 Claude").on_click(|_, window, cx| open_connect(window, cx)),
        ),
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(8.))
            .bg(crate::theme::mix(t.warning, t.background, 0.1))
            .px_3()
            .py_2p5()
            .font_px(13.)
            .child(Icon::new(IconName::CircleAlert).size(px(16.)).text_color(t.warning))
            .child(div().flex_1().min_w_0().child(text))
            .child(action.small()),
    )
}

struct Connect(gpui_kit::Subscription);

impl gpui_kit::Render for Connect {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.0;
        connect_view(cx)
    }
}

/// The account connection steps, for pages without the assistant panel.
pub fn open_connect(window: &mut Window, cx: &mut App) {
    use gpui_kit::component::WindowExt as _;
    let view = cx.new(|cx| Connect(cx.observe(&accounts(cx), |_, _, cx| cx.notify())));
    window.open_dialog(cx, move |dialog, _, _| ui::asking(dialog).w(px(440.)).child(view.clone()));
}

/// How to connect: which accounts are logged in and how to log in to the others.
pub fn connect_view(cx: &App) -> gpui_kit::Div {
    let t = *tokens(cx);
    let accounts_entity = accounts(cx);
    let state = accounts_entity.read(cx);
    let mut list = state.all().to_vec();
    if list.is_empty() {
        list = ["claude", "codex"]
            .map(|provider| Account { id: provider.into(), provider: provider.into(), ..Account::default() })
            .to_vec();
    }
    let none = !list.iter().any(|account| account.logged_in);
    let checking = state.checking;
    div()
        .flex()
        .flex_col()
        .gap_4()
        .px_4()
        .py_5()
        .child(
            div()
                .child(div().font_px(15.).strong().child(if none {
                    "先連上你的 AI 帳號"
                } else {
                    "帳號連線"
                }))
                .child(div().mt_1p5().font_px(12.5).quiet(cx).child(
                    "這裡用的是這台電腦上已登入的 Claude Code 或 Codex，不需要 API 金鑰，費用算在你自己的訂閱方案裡。\
                     你的問題和相關的課程內容會送到你選的那個服務。",
                )),
        )
        .children(state.error().map(|error| {
            div()
                .rounded(px(6.))
                .bg(t.danger.opacity(0.08))
                .px_3()
                .py_2()
                .font_px(12.5)
                .text_color(t.danger)
                .child(format!("讀取帳號失敗：{error}"))
        }))
        .children(list.iter().map(|account| {
            let command = login_command(&account.provider);
            let status = if account.logged_in { ("已連線", t.success) } else { ("未登入", t.muted_foreground) };
            div()
                .card(cx)
                .p_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .child(div().font_px(13.).strong().child(provider_name(&account.provider).to_owned()))
                                .child(div().truncate().font_px(12.).quiet(cx).child(detail(account))),
                        )
                        .child(ui::tag(status.0, status.1, cx)),
                )
                .when(!account.logged_in, |card| {
                    card.child(div().mt_2().font_px(12.).quiet(cx).child("在終端機執行，登入後按「重新檢查」："))
                        .child(ui::copyable(SharedString::from(format!("login-{}", account.id)), command, cx).mt_1())
                })
        }))
        .child(
            div().flex().child(
                ui::outline("recheck", "重新檢查")
                    .small()
                    .icon(Icon::new(IconName::RotateCw))
                    .loading(checking)
                    .on_click(|_, _, cx| accounts(cx).update(cx, |accounts, cx| accounts.reload(cx))),
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, logged_in: bool, models: &[&str]) -> Account {
        Account {
            id: id.into(),
            provider: id.into(),
            logged_in,
            models: models.iter().map(|id| Model { id: (*id).into(), label: (*id).into() }).collect(),
            efforts: vec!["low".into(), "medium".into()],
            ..Account::default()
        }
    }

    #[test]
    fn a_stored_choice_is_used_only_while_it_exists() {
        let list = [account("claude", true, &["opus", "sonnet"]), account("codex", true, &["gpt"])];
        let stored = |account: &str, model: &str, effort: &str| AgentChoice {
            account: account.into(),
            model: model.into(),
            effort: effort.into(),
        };
        let pick = |list: &[Account], stored: &AgentChoice| {
            choose(list, stored).map(|now| (now.account.id, now.model.id, now.effort))
        };
        let own = |a: &str, b: &str, c: &str| Some((a.to_owned(), b.to_owned(), c.to_owned()));
        assert_eq!(pick(&list, &stored("", "", "")), own("claude", "sonnet", "medium"));
        assert_eq!(pick(&list, &stored("claude", "opus", "low")), own("claude", "opus", "low"));
        assert_eq!(pick(&list, &stored("codex", "opus", "max")), own("codex", "gpt", "medium"));
        assert_eq!(pick(&[account("claude", false, &["opus"])], &stored("claude", "opus", "low")), None);
    }
}
