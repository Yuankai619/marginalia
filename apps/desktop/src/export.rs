//! Exporting a course as a read-only website (apps/web/src/components/course/ExportDialog.tsx). What would become
//! public is listed first, and the backend refuses to publish anything else than that list.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString,
    Styled as _, Subscription, Task, Window,
    component::{
        Disableable as _, Sizable as _, WindowExt as _,
        button::Button,
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
    px,
};
use marginalia_client::{Client, ExportContents, ExportExclude, ExportOffer, ExportOptions};

use crate::{
    clock,
    conflict::undo_note,
    net,
    session::{Working, client},
    theme::tokens,
    ui::{self, Look as _},
};

/// The site's path as `/` or `/<path>/`; a pasted address counts as its path. `None` when it cannot be one
/// (site_export.BASE).
fn base_path(text: &str) -> Option<String> {
    let text = text.trim();
    let path = match text.split_once("://") {
        Some(("http" | "https", rest)) => rest.split_once('/').map_or("", |(_, path)| path),
        _ => text,
    };
    let path = path.trim_matches('/');
    let plain = |part: &str| {
        !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'))
    };
    match path {
        "" => Some("/".into()),
        path if path.split('/').all(|part| plain(part) && part != "." && part != "..") => Some(format!("/{path}/")),
        _ => None,
    }
}

/// Empty, or an address a browser can play from.
fn video_address(text: &str) -> bool {
    let text = text.trim();
    let host = text.strip_prefix("https://").map(|rest| rest.split('/').next().unwrap_or_default());
    text.is_empty()
        || host.is_some_and(|host| host.trim_matches('.').contains('.')) && !text.contains(char::is_whitespace)
}

/// The parts that can be left out, by the key they are remembered under.
fn choices(contents: &ExportContents, without: &BTreeSet<String>) -> Vec<(String, String)> {
    let mut choices = Vec::new();
    let mut offer = |count: u32, key: &str, label: String| {
        if count > 0 {
            choices.push((key.to_owned(), label));
        }
    };
    offer(contents.transcripts, "transcripts", format!("逐字稿（{} 部錄影）", contents.transcripts));
    offer(contents.speaker_notes, "speakerNotes", format!("投影片裡的講者備註（{} 頁）", contents.speaker_notes));
    offer(contents.edited_notes, "edited", format!("你自己編輯過的筆記（{} 頁）", contents.edited_notes));
    let included = contents.exams.iter().filter(|exam| !without.contains(&format!("exam:{}", exam.id)));
    let own = included.map(|exam| exam.edited_sections).sum();
    offer(own, "editedSections", format!("你自己編輯過的講義（{own} 節）"));
    for exam in contents.exams.iter().filter(|exam| exam.sections + exam.questions > 0) {
        let left_out = if without.contains("editedSections") { exam.edited_sections } else { 0 };
        let mut parts = Vec::new();
        if exam.sections > left_out {
            parts.push(format!("{} 節講義", exam.sections - left_out));
        }
        if exam.questions > 0 {
            parts.push(format!("{} 題和解答", exam.questions));
        }
        let parts =
            if parts.is_empty() { "只剩你編輯過的講義，不會放上去".into() } else { parts.join("、") };
        choices.push((format!("exam:{}", exam.id), format!("考前複習「{}」（{parts}）", exam.title)));
    }
    choices
}

fn exclude(without: &BTreeSet<String>) -> ExportExclude {
    ExportExclude {
        transcripts: without.contains("transcripts"),
        speaker_notes: without.contains("speakerNotes"),
        edited: without.contains("edited"),
        edited_sections: without.contains("editedSections"),
        exams: without.iter().filter_map(|key| key.strip_prefix("exam:")).map(str::to_owned).collect(),
    }
}

#[derive(Debug)]
pub enum Refused {
    /// The course would publish something else by now.
    Changed,
    Failed(String),
}

impl From<marginalia_client::Error> for Refused {
    fn from(error: marginalia_client::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

/// Has the backend make the site, which goes on as a job of the course. `listed`: the videos the user was asked an
/// address for; those of other videos stay as they are.
async fn start(client: Client, course: String, options: ExportOptions, listed: Vec<String>) -> Result<String, Refused> {
    let mut urls = client.course(&course).await?.info.video_urls;
    let before = urls.clone();
    urls.retain(|video, _| !listed.contains(video));
    urls.extend(options.video_urls.clone());
    if urls != before {
        client.set_video_urls(&course, &urls).await?;
    }
    match client.start_export(&course, &options).await {
        Err(error) if error.status() == Some(409) => Err(Refused::Changed),
        id => Ok(id?),
    }
}

/// Writes the ZIP of a finished export into `folder`, never over another file. It expires once the course no longer
/// matches what it published.
async fn save(client: Client, course: String, job: String, folder: PathBuf) -> Result<PathBuf, Refused> {
    if client.export_offer(&course).await?.latest.is_none_or(|latest| latest.job != job) {
        return Err(Refused::Changed);
    }
    let file = free_name(&folder, &course);
    client.download_export(&course, &job, &file).await?;
    Ok(file)
}

/// The button that saves a finished export where the user wants it.
pub fn download(course: &str, job: &str) -> Button {
    let (course, job) = (course.to_owned(), job.to_owned());
    ui::outline(SharedString::from(format!("download-{job}")), "下載網站（ZIP）").small().on_click(
        move |_, window, cx| {
            let (course, job) = (course.clone(), job.clone());
            let chosen = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("存在這裡".into()),
            });
            window
                .spawn(cx, async move |cx| {
                    let folder = match chosen.await {
                        Ok(Ok(Some(folders))) => folders.into_iter().next(),
                        Ok(Err(error)) => {
                            let _ = cx.update(|window, cx| ui::notify_error("無法開啟檔案視窗", error, window, cx));
                            return;
                        }
                        _ => None,
                    };
                    let Some(folder) = folder else { return };
                    let Ok(Some((client, working))) =
                        cx.update(|_, cx| client(cx).map(|client| (client, Working::start("匯出", cx))))
                    else {
                        return;
                    };
                    let result = net::send(save(client, course, job, folder)).await;
                    let _ = cx.update(|window, cx| {
                        working.finish(cx);
                        match result {
                            Ok(file) => saved(&file, window, cx),
                            Err(Refused::Changed) => {
                                let why = "匯出之後課程內容改過，請重新匯出。";
                                ui::notify_error("這份網站已經過期", why, window, cx)
                            }
                            Err(Refused::Failed(why)) => ui::notify_error("無法下載", why, window, cx),
                        }
                    });
                })
                .detach();
        },
    )
}

/// There is no browser's list of downloads here, so this says where the file is.
fn saved(file: &Path, window: &mut Window, cx: &mut App) {
    let folder = file.parent().unwrap_or(file).to_owned();
    let text = format!("已存到 {}", file.display());
    let note = undo_note(text, "打開資料夾", move |_, cx| cx.open_with_system(&folder));
    window.push_notification(note, cx);
}

/// `<folder>/<course>-site.zip`, with a number when that exists.
fn free_name(folder: &Path, course: &str) -> PathBuf {
    let numbered = (2..).map(|n| folder.join(format!("{course}-site-{n}.zip")));
    let mut names = std::iter::once(folder.join(format!("{course}-site.zip"))).chain(numbered);
    names.find(|name| name.symlink_metadata().is_err()).expect("the names do not end")
}

struct Form {
    course: String,
    offer: Option<Result<ExportOffer, String>>,
    loading: Option<Task<()>>,
    /// What the user took out: a part, or an exam as `exam:<id>`.
    without: BTreeSet<String>,
    base: Entity<InputState>,
    /// Where each video can be played by others: its id, title and address.
    urls: Vec<(String, SharedString, Entity<InputState>)>,
    starting: Option<Task<()>>,
    error: Option<SharedString>,
    subscriptions: Vec<Subscription>,
}

pub fn open(course: String, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| {
        let base = cx.new(|cx| InputState::new(window, cx).placeholder("/"));
        let mut form = Form {
            course,
            offer: None,
            loading: None,
            without: BTreeSet::new(),
            subscriptions: vec![follow(&base, window, cx)],
            base,
            urls: Vec::new(),
            starting: None,
            error: None,
        };
        form.look(window, cx);
        form
    });
    window.open_dialog(cx, move |dialog, _, _| ui::asking(dialog).title("匯出網站").w(px(520.)).child(form.clone()));
}

fn follow(input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Form>) -> Subscription {
    cx.subscribe_in(input, window, |form, _, event, window, cx| match event {
        InputEvent::Change => cx.notify(),
        InputEvent::PressEnter { .. } => form.start(window, cx),
        _ => {}
    })
}

impl Form {
    /// Asks what an export would publish now.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let course = self.course.clone();
        self.offer = None;
        let work = async move {
            let (offer, detail) = tokio::join!(client.export_offer(&course), client.course(&course));
            Ok::<_, marginalia_client::Error>((offer?, detail?.info.video_urls))
        };
        self.loading = Some(net::load(window, cx, work, |form: &mut Self, result, window, cx| {
            form.offer = Some(match result {
                Ok((offer, saved)) => {
                    form.ask_addresses(&offer.contents, &saved, window, cx);
                    Ok(offer)
                }
                Err(error) => Err(error.to_string()),
            });
        }));
        cx.notify();
    }

    /// A field for each video; what was typed already stays.
    fn ask_addresses(
        &mut self,
        contents: &ExportContents,
        saved: &BTreeMap<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut old = std::mem::take(&mut self.urls);
        for video in &contents.videos {
            let known = old.iter().position(|(id, ..)| *id == video.id).map(|at| old.swap_remove(at).2);
            let input = known.unwrap_or_else(|| {
                let address = saved.get(&video.id).cloned().unwrap_or_default();
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("https://").default_value(address));
                self.subscriptions.push(follow(&input, window, cx));
                input
            });
            self.urls.push((video.id.clone(), video.title.clone().into(), input));
        }
    }

    /// `None` while something is missing or wrong.
    fn options(&self, cx: &App) -> Option<ExportOptions> {
        let Some(Ok(offer)) = &self.offer else {
            return None;
        };
        let mut video_urls = BTreeMap::new();
        for (id, _, input) in &self.urls {
            let address = input.read(cx).value().trim().to_owned();
            if !video_address(&address) {
                return None;
            }
            if !address.is_empty() {
                video_urls.insert(id.clone(), address);
            }
        }
        Some(ExportOptions {
            version: offer.version.clone(),
            video_urls,
            base: base_path(&self.base.read(cx).value())?,
            exclude: exclude(&self.without),
        })
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Taken now: this is what the user has read and agreed to.
        let (Some(options), Some(client), None) = (self.options(cx), client(cx), &self.starting) else {
            return;
        };
        self.error = None;
        let listed = self.urls.iter().map(|(id, ..)| id.clone()).collect();
        let work = start(client, self.course.clone(), options, listed);
        self.starting = Some(net::load(window, cx, work, |form: &mut Self, result, window, cx| {
            form.starting = None;
            match result {
                Ok(_) => window.close_dialog(cx),
                Err(Refused::Changed) => {
                    form.error = Some("課程內容剛剛有變動，上面已經更新。請看過再開始匯出。".into());
                    form.look(window, cx);
                }
                Err(Refused::Failed(why)) => form.error = Some(format!("無法開始：{why}").into()),
            }
        }));
        cx.notify();
    }

    fn list(&self, contents: &ExportContents, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut what = format!("{} 份投影片（{} 頁）和 {} 頁筆記", contents.decks, contents.slides, contents.notes);
        if !contents.videos.is_empty() {
            what += &format!("，以及 {} 部錄影的名稱、日期和對應的頁面", contents.videos.len());
        }
        let boxes: Vec<_> = choices(contents, &self.without)
            .into_iter()
            .map(|(key, label)| {
                Checkbox::new(SharedString::from(format!("publish-{key}")))
                    .label(label)
                    .checked(!self.without.contains(&key))
                    .on_change(cx.listener(move |form, checked: &bool, _, cx| {
                        if *checked {
                            form.without.remove(&key);
                        } else {
                            form.without.insert(key.clone());
                        }
                        cx.notify();
                    }))
            })
            .collect();
        let withheld: Vec<_> =
            contents.exams.iter().filter(|exam| exam.withheld > 0).map(|exam| format!("「{}」", exam.title)).collect();
        div()
            .id("publishes")
            .flex()
            .flex_col()
            .gap_2()
            .max_h(px(240.))
            .overflow_y_scroll()
            .font_px(13.)
            .child(what)
            .children(boxes)
            .when(!contents.unconverted.is_empty(), |list| {
                list.child(format!("還沒轉換，這次不會放上去：{}", contents.unconverted.join("、")))
            })
            .when(!withheld.is_empty(), |list| {
                list.child(format!(
                    "{}有些講義或題目用到沒公開的投影片，或看不出用了哪些，那些部分不會放上去。",
                    withheld.join("、")
                ))
            })
    }
}

fn field(label: SharedString, input: &Entity<InputState>, wrong: Option<&'static str>, cx: &App) -> gpui_kit::Div {
    div()
        .child(div().mb_1p5().font_px(12.5).medium().child(label.clone()))
        .child(Input::new(input).aria_label(label))
        .children(wrong.map(|wrong| div().mt_1().font_px(12.).text_color(tokens(cx).danger).child(wrong)))
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let (ready, starting) = (self.options(cx).is_some(), self.starting.is_some());
        let contents = match &self.offer {
            None => div().font_px(13.).child("正在整理會公開的內容…").into_any_element(),
            Some(Ok(offer)) => {
                let contents = offer.contents.clone();
                self.list(&contents, cx).into_any_element()
            }
            Some(Err(error)) => div()
                .flex()
                .items_center()
                .gap_2()
                .font_px(13.)
                .text_color(t.danger)
                .child(div().flex_1().min_w_0().child(format!("讀不到這次會公開的內容：{error}")))
                .child(
                    ui::outline("look-again", "再試一次")
                        .small()
                        .on_click(cx.listener(|form, _, window, cx| form.look(window, cx))),
                )
                .into_any_element(),
        };
        let latest = self.offer.iter().flatten().find_map(|offer| offer.latest.clone()).map(|latest| {
            let when = clock::date_time(&latest.created_at).unwrap_or_default();
            div()
                .flex()
                .items_center()
                .gap_2()
                .font_px(13.)
                .child(div().flex_1().min_w_0().child(format!("上次匯出：{when}")))
                .child(download(&self.course, &latest.job))
        });
        let bad_base = base_path(&self.base.read(cx).value()).is_none();
        let addresses: Vec<_> = self
            .urls
            .iter()
            .map(|(_, title, input)| {
                let wrong = (!video_address(&input.read(cx).value())).then_some("請貼上 https:// 開頭的網址");
                field(title.clone(), input, wrong, cx)
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .font_px(13.)
                    .child("做成一份只能閱讀的網站（ZIP），解壓縮後放到任何網頁空間就能分享。不含錄影檔。"),
            )
            .children(latest)
            .child(div().child(div().mb_2().font_px(12.5).medium().child("拿到網址的人都看得到")).child(contents))
            .child(
                field(
                    "網站會放在哪個路徑".into(),
                    &self.base,
                    bad_base.then_some("只能用英文字母、數字和 - _ . 組成的路徑"),
                    cx,
                )
                .when(!bad_base, |field| {
                    field.child(
                        div()
                            .mt_1()
                            .font_px(12.)
                            .quiet(cx)
                            .child("放在網域最上層就留空；GitHub Pages 請填專案名稱，例如 /my-notes/"),
                    )
                }),
            )
            .when(!addresses.is_empty(), |form| {
                form.child(
                    div()
                        .child(div().font_px(12.5).medium().child("錄影的公開網址（選填）"))
                        .child(div().mb_2().font_px(12.).quiet(cx).child("填了，筆記裡的時間點才能在網站上播放。"))
                        .child(
                            div()
                                .id("addresses")
                                .flex()
                                .flex_col()
                                .gap_3()
                                .max_h(px(200.))
                                .overflow_y_scroll()
                                .children(addresses),
                        ),
                )
            })
            .children(self.error.clone().map(|error| div().font_px(13.).text_color(t.danger).child(error)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::ghost("cancel-export", "取消").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        ui::primary("start-export", if starting { "開始中…" } else { "開始匯出" })
                            .disabled(starting || !ready)
                            .on_click(cx.listener(|form, _, window, cx| form.start(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use marginalia_backend::{Backend, Launch, Runtime, tools};
    use marginalia_client::{ExportedExam, JobState};

    use super::*;

    /// With this checkout's backend (`cd server && uv sync`), as crates/marginalia-backend's tests do.
    #[tokio::test]
    async fn publishes_what_was_agreed_to_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("reader")).unwrap();
        std::fs::write(dir.path().join("reader/index.html"), "/__MARGINALIA_BASE__/").unwrap();
        std::fs::write(dir.path().join("reader/files.json"), r#"{"files":["index.html"]}"#).unwrap();
        let backend = Backend::start(&Launch {
            runtime: Runtime::checkout(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../server")),
            courses: dir.path().join("courses"),
            path: tools::search_path(),
            log: dir.path().join("backend.log"),
            reader: dir.path().join("reader"),
        })
        .unwrap();
        let client = Client::new(backend.port, backend.token.clone());
        let course = client.create_course("合成課程").await.unwrap().id;
        let known = |video: &str| (video.to_owned(), format!("https://example.org/{video}.mp4"));
        client.set_video_urls(&course, &BTreeMap::from([known("gone"), known("old")])).await.unwrap();
        let options = |version: String| ExportOptions { version, base: "/x/".into(), ..Default::default() };
        let listed = vec!["old".to_owned()];

        let version = client.export_offer(&course).await.unwrap().version;
        let folder = dir.path().to_owned();
        let run = async |version| {
            let job = start(client.clone(), course.clone(), options(version), listed.clone()).await?;
            loop {
                let jobs = client.jobs().await?;
                let made = jobs.into_iter().find(|made| made.id == job).unwrap();
                if made.state.finished() {
                    assert_eq!(made.state, JobState::Done, "{:?}", made.error);
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            save(client.clone(), course.clone(), job, folder.clone()).await
        };
        let file = run(version.clone()).await.unwrap();
        assert!(std::fs::read(&file).unwrap().starts_with(b"PK"));
        // 「old」was listed and left empty; the address of a video not listed is kept, for when it is restored.
        let saved = client.course(&course).await.unwrap().info.video_urls;
        assert_eq!(saved.into_keys().collect::<Vec<_>>(), ["gone"]);

        let made = client.export_offer(&course).await.unwrap().latest.expect("nothing changed since").job;
        let old = made.clone();
        let again = save(client.clone(), course.clone(), made, folder.clone()).await.unwrap();
        assert_ne!(again, file);
        assert_eq!(std::fs::read(&again).unwrap(), std::fs::read(&file).unwrap());

        client.rename_course(&course, "改了名字", "").await.unwrap();
        assert!(matches!(run(version).await, Err(Refused::Changed)));
        let offer = client.export_offer(&course).await.unwrap();
        assert_eq!(offer.latest, None, "the last export is not what the course would publish now");
        assert!(matches!(save(client.clone(), course.clone(), old, folder.clone()).await, Err(Refused::Changed)));
        let version = offer.version;
        assert_ne!(run(version).await.unwrap(), file, "an earlier export is not replaced");
    }

    #[test]
    fn site_paths_and_video_addresses() {
        for root in ["", " / ", "https://example.org", "https://example.org/"] {
            assert_eq!(base_path(root), Some("/".into()), "{root}");
        }
        assert_eq!(base_path("os"), Some("/os/".into()));
        assert_eq!(base_path("/a/b-1/"), Some("/a/b-1/".into()));
        assert_eq!(base_path("https://example.org/os"), Some("/os/".into()));
        for bad in ["/../x", "a b", "a//b", "\"><script>", "課程"] {
            assert_eq!(base_path(bad), None, "{bad}");
        }
        for good in ["", "https://example.org/v.mp4", " https://example.org "] {
            assert!(video_address(good), "{good}");
        }
        for bad in ["http://example.org/v.mp4", "https://", "https://x", "https://a b.org", "javascript:alert(1)"] {
            assert!(!video_address(bad), "{bad}");
        }
    }

    #[test]
    fn the_list_follows_what_is_left_out() {
        let exam = ExportedExam {
            id: "mid".into(),
            title: "期中".into(),
            sections: 3,
            edited_sections: 1,
            questions: 5,
            withheld: 0,
        };
        let contents = ExportContents { transcripts: 2, exams: vec![exam], ..Default::default() };
        let labels = |without: &BTreeSet<String>| {
            choices(&contents, without).into_iter().map(|(_, label)| label).collect::<Vec<_>>()
        };
        let mut without = BTreeSet::new();
        assert_eq!(
            labels(&without),
            ["逐字稿（2 部錄影）", "你自己編輯過的講義（1 節）", "考前複習「期中」（3 節講義、5 題和解答）"]
        );
        without.insert("editedSections".into());
        assert_eq!(labels(&without)[2], "考前複習「期中」（2 節講義、5 題和解答）");
        without.insert("exam:mid".into());
        assert_eq!(labels(&without).len(), 2, "no own sections are left to ask about");
        let left_out = exclude(&without);
        assert!(left_out.edited_sections && !left_out.transcripts);
        assert_eq!(left_out.exams, ["mid"]);
    }

    #[test]
    fn an_earlier_export_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        assert!(free_name(dir.path(), "os").ends_with("os-site.zip"));
        std::fs::write(dir.path().join("os-site.zip"), "").unwrap();
        assert!(free_name(dir.path(), "os").ends_with("os-site-2.zip"));
    }
}
