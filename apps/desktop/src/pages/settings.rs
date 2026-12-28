//! Settings, and the check of this computer that a first start opens with.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, Task, Window,
    assets::IconName,
    component::{Disableable as _, Icon, Sizable as _, checkbox::Checkbox},
    div,
    prelude::*,
    px, relative,
};
use marginalia_backend::tools::{self, Tool};
use marginalia_update::{CopyError, Need as Kept, copy_data};

use crate::{
    accounts, drafts, net,
    session::{Working, client, configure, name_of, session, settings},
    shell::{self, Route},
    theme::tokens,
    ui::{self, Look as _},
    updates::{self, State, updates},
};

/// How to get a program on this system.
struct Need {
    tool: Tool,
    name: &'static str,
    /// What does not work without it.
    why: &'static str,
    command: &'static str,
    page: &'static str,
}

/// macOS, Windows and Debian-like Linux.
const fn here(mac: &'static str, windows: &'static str, linux: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else if cfg!(windows) {
        windows
    } else {
        linux
    }
}

const NEEDS: [Need; 4] = [
    Need {
        tool: Tool::LibreOffice,
        name: "LibreOffice",
        why: "把 pptx 投影片轉成圖片。只用 pdf 的話可以不裝。",
        command: here(
            "brew install --cask libreoffice",
            "winget install TheDocumentFoundation.LibreOffice",
            "sudo apt install libreoffice-impress",
        ),
        page: "https://www.libreoffice.org/download/",
    },
    Need {
        tool: Tool::Poppler,
        name: "Poppler",
        why: "讀取 pdf 並轉成圖片。沒有它就不能處理投影片。",
        command: here(
            "brew install poppler",
            "winget install oschwartz10612.Poppler",
            "sudo apt install poppler-utils",
        ),
        page: "https://poppler.freedesktop.org/",
    },
    Need {
        tool: Tool::Ffmpeg,
        name: "FFmpeg",
        why: "處理和播放上課錄影。",
        command: here("brew install ffmpeg", "winget install Gyan.FFmpeg", "sudo apt install ffmpeg"),
        page: "https://ffmpeg.org/download.html",
    },
    Need {
        tool: Tool::Claude,
        name: "Claude Code",
        why: "產生筆記、檢查筆記和 AI 助教。裝好後還要登入，見下方的「帳號連線」。",
        command: here(
            "curl -fsSL https://claude.ai/install.sh | bash",
            "irm https://claude.ai/install.ps1 | iex",
            "curl -fsSL https://claude.ai/install.sh | bash",
        ),
        page: "https://claude.com/claude-code",
    },
];

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Installed,
    /// The backend brings its own copy.
    Included,
    Missing,
}

pub struct SettingsPage {
    found: Option<[Status; NEEDS.len()]>,
    looking: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            cx.observe(&session(cx), |_, _, cx| cx.notify()),
            cx.observe(&accounts::accounts(cx), |_, _, cx| cx.notify()),
            cx.observe(&updates(cx), |_, _, cx| cx.notify()),
        ];
        let mut page = Self { found: None, looking: None, _subscriptions: subscriptions };
        page.look(false, window, cx);
        updates(cx).update(cx, |updates, cx| updates.look_at_versions(cx));
        page
    }

    fn look(&mut self, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        let bundled = session(cx).read(cx).ffmpeg.is_some();
        let looked = cx.background_spawn(async move {
            let path = tools::search_path();
            let found = NEEDS.each_ref().map(|need| match need.tool.installed(&path) {
                true => Status::Installed,
                false if need.tool == Tool::Ffmpeg && bundled => Status::Included,
                false => Status::Missing,
            });
            (path, found)
        });
        self.looking = Some(cx.spawn_in(window, async move |page, cx| {
            let (path, found) = looked.await;
            let _ = page.update_in(cx, |page, _, cx| {
                page.looking = None;
                page.found = Some(found);
                cx.notify();
                if asked {
                    accounts::accounts(cx).update(cx, |accounts, cx| accounts.reload(cx));
                    // The backend keeps the PATH and the FFmpeg it was started with.
                    session(cx).update(cx, |session, cx| {
                        let new_ffmpeg = session.ffmpeg.is_none()
                            && NEEDS
                                .iter()
                                .zip(found)
                                .any(|(need, status)| need.tool == Tool::Ffmpeg && status == Status::Installed);
                        if (session.path != path || new_ffmpeg) && session.busy().is_none() {
                            session.connect(cx);
                        }
                    });
                }
            });
        }));
        cx.notify();
    }

    fn computer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let rows = NEEDS.iter().enumerate().map(|(n, need)| {
            let status = self.found.map(|found| found[n]);
            let (label, color) = match status {
                None => ("檢查中", t.muted_foreground),
                Some(Status::Installed) => ("已安裝", t.success),
                Some(Status::Included) => ("使用內附版本", t.success),
                Some(Status::Missing) => ("沒有找到", t.warning),
            };
            div()
                .when(n > 0, |row| row.border_t_1().border_color(t.hairline))
                .py_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().font_px(13.5).medium().child(need.name))
                                .child(div().font_px(12.5).quiet(cx).child(need.why)),
                        )
                        .child(ui::tag(label, color, cx)),
                )
                .when(status == Some(Status::Missing), |row| {
                    row.child(div().mt_2().font_px(12.5).child(
                        if cfg!(target_os = "linux") && need.tool != Tool::Claude {
                            "在終端機執行（Debian、Ubuntu；其他發行版請用自己的套件工具）："
                        } else {
                            "在終端機執行："
                        },
                    ))
                    .child(
                        div()
                            .mt_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(ui::copyable(("command", n), need.command, cx).flex_1().min_w_0())
                            .child(
                                ui::ghost(("page", n), "官方網站")
                                    .small()
                                    .on_click(move |_, _, cx| cx.open_url(need.page)),
                            ),
                    )
                })
        });
        section("電腦檢查", Some("這些程式要另外安裝，Marginalia 會自動找到它們。"), cx)
            .children(rows.collect::<Vec<_>>())
            .child(
                div().mt_2().flex().child(
                    ui::outline("look-again", "重新檢查")
                        .small()
                        .icon(Icon::new(IconName::RotateCw))
                        .loading(self.looking.is_some())
                        .on_click(cx.listener(|page, _, window, cx| page.look(true, window, cx))),
                ),
            )
    }

    /// `then` gets the folder the user picks.
    fn pick_folder(
        prompt: &'static str,
        then: fn(PathBuf, &mut Window, &mut App),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options =
            PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(prompt.into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |_, cx| {
            let result = chosen.await;
            let _ = cx.update(|window, cx| match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(folder) = paths.into_iter().next() {
                        then(folder, window, cx);
                    }
                }
                Ok(Err(error)) => ui::notify_error("無法開啟檔案視窗", error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn storage(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let folder = session(cx).read(cx).courses();
        let shown = folder.clone();
        let fixed = std::env::var_os("MARGINALIA_COURSES").is_some();
        let own = settings(cx).courses.is_some();
        let trapped = courses_in_the_way(cx).map(|programs| {
            let why =
                format!("這個資料夾和程式的資料夾 {} 重疊，更新或移除程式時，課程可能跟著消失。", programs.display());
            let how = if fixed {
                "它是由環境變數 MARGINALIA_COURSES 指定的，請自己搬到別的地方，再改掉這個變數。"
            } else {
                "選一個新的位置，課程會複製過去，逐檔核對內容後才改用新的。原本的資料夾不會更動。"
            };
            ui::notice(cx).child(div().flex_1().min_w_0().child(why).child(div().mt_1().child(how))).when(
                !fixed,
                |row| {
                    row.child(ui::primary("move-courses", "搬出來").small().on_click(
                        cx.listener(|_, _, window, cx| Self::pick_folder("搬到這裡", move_courses, window, cx)),
                    ))
                },
            )
        });
        section("課程資料", Some("教材、錄影、逐字稿、筆記和作答紀錄都存在這個資料夾。只有產生筆記、考前複習和問助教時，相關內容會送到你選的 AI 服務。"), cx)
            .children(trapped)
            .child(div().rounded(px(6.)).bg(t.muted).px_3().py_2().font_px(12.5).child(folder.display().to_string()))
            .child(
                div()
                    .mt_2()
                    .flex()
                    .gap_2()
                    .child(ui::outline("open-courses", "打開資料夾").small().on_click(move |_, _, cx| cx.open_with_system(&shown)))
                    .child(
                        ui::outline("choose-courses", "換資料夾")
                            .small()
                            .disabled(fixed)
                            .on_click(cx.listener(|_, _, window, cx| {
                                let then = |folder, window: &mut Window, cx: &mut App| use_courses(Some(folder), window, cx);
                                Self::pick_folder("使用這個資料夾", then, window, cx)
                            })),
                    )
                    .when(own && !fixed, |row| {
                        row.child(ui::ghost("usual-courses", "用回預設位置").small().on_click(|_, window, cx| use_courses(None, window, cx)))
                    }),
            )
            .child(div().mt_2().font_px(12.5).quiet(cx).child("換資料夾不會搬動原本的課程；要一起帶走，請先自己複製過去。"))
    }

    fn agents(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div().card(cx).child(accounts::connect_view(cx).px_5())
    }

    fn versions(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let updates = updates(cx);
        let (can_look, _) = updates.read(cx).able();
        section("版本與更新", None, cx)
            .child(div().font_px(13.5).child(format!("目前是 {} 版", updates::version())))
            .map(|section| {
                if !can_look {
                    return section
                        .child(div().mt_1().font_px(12.5).quiet(cx).child("這是自行建置的版本，不會檢查更新。"));
                }
                section.child(div().mt_2().child(update_view(cx))).child(
                    div().mt_3().child(
                        Checkbox::new("check-updates")
                            .label("自動檢查新版本")
                            .checked(settings(cx).check_updates)
                            .on_change(|on: &bool, _, cx| configure(cx, |settings| settings.check_updates = *on)),
                    ),
                )
            })
            .children(self.downloaded(cx))
            .child(
                div().mt_2().flex().child(
                    ui::ghost("releases", "查看所有版本")
                        .small()
                        .on_click(|_, _, cx| cx.open_url(updates::releases_page())),
                ),
            )
    }
}

impl SettingsPage {
    /// The versions updates have left on this computer. Only the user removes any.
    fn downloaded(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let t = *tokens(cx);
        let entity = updates(cx);
        let news = entity.read(cx);
        let kept = news.kept.as_ref().filter(|kept| !kept.is_empty())?;
        let waiting = match &news.state {
            State::Ready(staged) => Some(staged.name.as_str()),
            _ => None,
        };
        let removing = news.removing.clone();
        let rows = kept.iter().enumerate().map(|(n, version)| {
            let status = match version.need {
                _ if waiting == Some(version.name.as_str()) => Some("等著更新"),
                Some(Kept::Current) => Some("使用中"),
                Some(Kept::Previous) => Some("可以回復"),
                Some(Kept::Running) => Some("正在執行"),
                None => None,
            };
            let refused = news.refused.as_ref().filter(|(name, ..)| *name == version.name).map(|(_, why, file)| {
                let folder = file.as_ref().and_then(|file| file.parent()).map(Path::to_owned);
                div()
                    .mt_1()
                    .font_px(12.5)
                    .child(div().text_color(t.danger).child(format!("沒有移除：{why}。")))
                    .children(file.as_ref().map(|file| div().child(file.display().to_string())))
                    .children(folder.map(|folder| {
                        div().mt_1().flex().child(
                            ui::outline(("open-version", n), "打開資料夾")
                                .small()
                                .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                        )
                    }))
            });
            let (name, number) = (version.name.clone(), version.version.to_string());
            let label = format!("移除 {number} 版");
            let busy = removing.as_ref() == Some(&version.name);
            div()
                .when(n > 0, |row| row.border_t_1().border_color(t.hairline))
                .py_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .font_px(13.)
                        .child(div().flex_1().min_w_0().child(format!("{number} 版")))
                        .child(div().quiet(cx).child(file_size(version.size)))
                        .child(div().w(px(72.)).flex().justify_end().map(|cell| {
                            match status {
                                Some(status) => cell.child(status),
                                None => cell.child(
                                    ui::outline(("remove-version", n), "移除")
                                        .small()
                                        .accessibility_label(label)
                                        .loading(busy)
                                        .disabled(removing.is_some())
                                        .on_click(move |_, window, cx| remove_version(&name, &number, window, cx)),
                                ),
                            }
                        })),
                )
                .children(refused)
        });
        Some(
            div()
                .mt_4()
                .child(div().font_px(13.).medium().child("下載過的版本"))
                .child(div().mt_1().children(rows.collect::<Vec<_>>())),
        )
    }
}

fn remove_version(name: &str, number: &str, window: &mut Window, cx: &mut App) {
    let name = name.to_owned();
    let text = format!("會刪除這台電腦上 {number} 版的程式。課程和設定不受影響。");
    ui::confirm("要移除這個版本嗎？", text, "移除", window, cx, move |_, cx| {
        updates(cx).update(cx, |updates, cx| updates.remove(name.clone(), cx));
    });
}

fn file_size(bytes: u64) -> String {
    let mega = bytes as f64 / 1e6;
    if mega >= 1000. { format!("{:.1} GB", mega / 1000.) } else { format!("{mega:.0} MB") }
}

fn update_view(cx: &App) -> AnyElement {
    let t = *tokens(cx);
    let entity = updates(cx);
    let (_, can_install) = entity.read(cx).able();
    let look = |busy: bool| {
        ui::outline("look-for-updates", "檢查更新")
            .small()
            .loading(busy)
            .disabled(busy)
            .on_click(|_, _, cx| updates(cx).update(cx, |updates, cx| updates.check(true, cx)))
    };
    let row = || div().flex().items_center().gap_3().font_px(13.);
    let offer = |label: &'static str| {
        if can_install {
            ui::primary("download-update", label)
                .small()
                .on_click(|_, _, cx| updates(cx).update(cx, |updates, cx| updates.download(cx)))
        } else {
            ui::primary("get-update", "到下載頁").small().on_click(|_, _, cx| cx.open_url(updates::releases_page()))
        }
    };
    match &entity.read(cx).state {
        State::Unknown => row().child(look(false)).into_any_element(),
        State::Checking => row().child(look(true)).into_any_element(),
        State::Newest => row().child("已經是最新版本").child(look(false)).into_any_element(),
        State::Available(release) => div()
            .child(row().child(format!("有新版本 {}", release.version)).child(offer("下載並更新")))
            .when(!release.notes.trim().is_empty(), |view| {
                view.child(
                    div()
                        .id("notes")
                        .mt_2()
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .rounded(px(6.))
                        .bg(t.muted)
                        .px_3()
                        .py_2()
                        .font_px(12.5)
                        .child(SharedString::from(release.notes.trim().to_owned())),
                )
            })
            .into_any_element(),
        State::Downloading(release, share) => div()
            .child(if *share < 1. {
                row().child(format!("正在下載 {}", release.version)).child(format!("{}%", (share * 100.).floor()))
            } else {
                row().child(format!("下載好 {} 了，正在檢查檔案", release.version))
            })
            .child(
                div()
                    .mt_2()
                    .h(px(4.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(t.muted)
                    .child(div().h_full().rounded_full().bg(t.brand).w(relative(share.max(0.02)))),
            )
            .into_any_element(),
        State::Ready(staged) => {
            let busy = session(cx).read(cx).busy();
            div()
                .child(
                    row().child(format!("{} 已經下載好", staged.version)).child(
                        ui::primary("restart-to-update", "重新啟動並更新")
                            .small()
                            .disabled(busy.is_some())
                            .on_click(|_, window, cx| shell::restart_to_update(window, cx)),
                    ),
                )
                .children(busy.map(|work| {
                    div().mt_1().font_px(12.5).quiet(cx).child(format!("{work}還在進行，完成後就能更新。"))
                }))
                .into_any_element()
        }
        State::Failed(why, release) => div()
            .child(div().mb_2().font_px(13.).text_color(t.danger).child(format!("{why}。目前的版本沒有受影響。")))
            .child(match release {
                Some(_) => row().child(offer("再下載一次")),
                None => row().child(look(false)),
            })
            .into_any_element(),
    }
}

/// Another folder means another backend: it holds one folder for its whole life.
pub fn use_courses(folder: Option<std::path::PathBuf>, window: &mut Window, cx: &mut App) {
    if let Some(work) = session(cx).read(cx).busy() {
        return ui::notify_error("現在不能換資料夾", format!("{work}還在進行，請等它完成。"), window, cx);
    }
    let paths = session(cx).read(cx).paths.clone();
    let wanted = folder.clone().unwrap_or_else(|| paths.default_courses());
    if let Some(programs) = paths.in_the_way(&wanted) {
        return refuse(&programs, window, cx);
    }
    configure(cx, |settings| settings.courses = folder);
    session(cx).update(cx, |session, cx| session.connect(cx));
}

fn refuse(programs: &Path, window: &mut Window, cx: &mut App) {
    let why = format!(
        "它和程式的資料夾 {} 重疊，更新或移除程式時，課程可能跟著消失。請選別的地方，例如「文件」裡的資料夾。",
        programs.display()
    );
    ui::notify_error("這個資料夾不能放課程", why, window, cx);
}

/// The programs' folder that the courses folder in use overlaps with, from before that was refused.
pub fn courses_in_the_way(cx: &App) -> Option<PathBuf> {
    let session = session(cx).read(cx);
    session.paths.in_the_way(&session.courses())
}

/// Copies the courses to `chosen` and uses that once the copy is known to be the same. The original stays as it is.
pub fn move_courses(chosen: PathBuf, window: &mut Window, cx: &mut App) {
    const FAILED: &str = "課程沒有搬動";
    let shared = session(cx);
    let (from, paths) = (shared.read(cx).courses(), shared.read(cx).paths.clone());
    if let Some(work) = shared.read(cx).busy() {
        return ui::notify_error(FAILED, format!("{work}還在進行，請等它完成。"), window, cx);
    }
    if let Some(programs) = paths.in_the_way(&chosen) {
        return refuse(&programs, window, cx);
    }
    let client = client(cx);
    let working = Working::start("課程資料的搬移", cx);
    shared.update(cx, |session, cx| {
        session.moving = true;
        cx.notify();
    });
    window
        .spawn(cx, async move |cx| {
            // From here on the backend begins nothing that would write to the folder.
            let paused = match client.clone() {
                Some(client) => net::send(async move { client.pause().await }).await.map_err(|error| error.to_string()),
                None => Ok(()),
            };
            let result = match &paused {
                Ok(()) => {
                    let from = from.clone();
                    cx.background_spawn(async move { copy_data(&from, &chosen) }).await.map_err(|error| {
                        log::error!("could not copy the courses: {error}");
                        match error {
                            CopyError::Overlap(_) => "新的位置在原本的資料夾裡，請選別的地方。",
                            CopyError::Differs => "核對時發現內容不一致，可能有別的程式正在改動。請再試一次。",
                            CopyError::Io(_) => "檔案複製到一半失敗，請確認新位置可以寫入，而且空間足夠。",
                        }
                        .to_owned()
                    })
                }
                Err(why) => Err(why.clone()),
            };
            if result.is_err()
                && paused.is_ok()
                && let Some(client) = client
                && let Err(error) = net::send(async move { client.resume().await }).await
            {
                log::error!("the backend stays paused: {error}");
            }
            let _ = cx.update(|window, cx| {
                working.finish(cx);
                let shared = session(cx);
                shared.update(cx, |session, cx| {
                    session.moving = false;
                    cx.notify();
                });
                match result {
                    Ok(to) => {
                        let name = |folder: &Path| format!("{}|", name_of(folder));
                        follow(&name(&from), &name(&to), cx);
                        configure(cx, |settings| settings.courses = Some(to.clone()));
                        shared.update(cx, |session, cx| session.connect(cx));
                        let text = format!(
                            "課程已經複製到 {}，內容核對過了。原本的資料夾還在 {}，確定不需要後可以自己刪除。",
                            to.display(),
                            from.display()
                        );
                        ui::confirm_or(
                            "搬好了",
                            text,
                            "打開新的資料夾",
                            "關閉",
                            window,
                            cx,
                            move |_, cx| cx.open_with_system(&to),
                        );
                    }
                    Err(why) => ui::notify_error(FAILED, format!("{why}原本的資料夾沒有更動。"), window, cx),
                }
            });
        })
        .detach();
}

/// Unsaved text, answers and places of the courses go on in their new folder.
fn follow(from: &str, to: &str, cx: &mut App) {
    drafts::rename(&session(cx).read(cx).paths.drafts(), from, to);
    fn moved<T: Clone>(map: &mut BTreeMap<String, T>, from: &str, to: &str) {
        let of_folder: Vec<_> = map.iter().filter(|(key, _)| key.starts_with(from)).collect();
        let new: Vec<_> =
            of_folder.into_iter().map(|(key, value)| (format!("{to}{}", &key[from.len()..]), value.clone())).collect();
        map.extend(new);
    }
    configure(cx, |settings| {
        moved(&mut settings.drafts, from, to);
        moved(&mut settings.places, from, to);
    });
}

fn section(title: &'static str, hint: Option<&'static str>, cx: &App) -> gpui_kit::Div {
    div()
        .card(cx)
        .p_5()
        .child(div().font_px(15.).strong().child(title))
        .children(hint.map(|hint| div().mt_1().font_px(12.5).quiet(cx).child(hint)))
        .child(div().h(px(10.)))
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let first = !settings(cx).welcomed;
        let news = !matches!(updates(cx).read(cx).state, State::Unknown | State::Checking | State::Newest);
        let start = first.then(|| {
            div().flex().justify_end().child(ui::primary("start", "開始使用").on_click(|_, window, cx| {
                configure(cx, |settings| settings.welcomed = true);
                shell::go(Route::Courses, window, cx);
            }))
        });
        let intro = first.then(|| {
            div()
                .mt_1p5()
                .font_px(14.)
                .quiet(cx)
                .child("確認需要的程式都裝好了。缺了也能先開始，之後在設定裡隨時可以再檢查。")
        });
        div().id("settings").size_full().overflow_y_scroll().child(
            div()
                .mx_auto()
                .w_full()
                .max_w(px(768.))
                .flex()
                .flex_col()
                .gap_5()
                .px_6()
                .py(px(36.))
                .child(
                    div()
                        .child(div().font_px(28.).strong().child(if first { "開始之前" } else { "設定" }))
                        .children(intro),
                )
                // The header's update button leads here: what it is about comes first.
                .when(!first && news, |page| page.child(self.versions(cx)))
                .child(self.computer(cx))
                .child(self.agents(cx))
                .child(self.storage(cx))
                .when(!first && !news, |page| page.child(self.versions(cx)))
                .children(start),
        )
    }
}
