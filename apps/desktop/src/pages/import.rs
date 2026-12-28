//! Adding slides and recordings to a course, and what became of each file
//! (apps/web/src/components/course/ImportZone.tsx).

use std::path::{Path, PathBuf};

use gpui_kit::{
    App, Context, ExternalPaths, IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _,
    WeakEntity, Window,
    assets::IconName,
    component::{Disableable as _, Icon, Sizable as _, spinner::Spinner},
    div,
    prelude::*,
    px,
};
use marginalia_client::{Rejected, UploadFile, Uploaded};

use super::course::CoursePage;
use crate::{
    net,
    session::{Working, client},
    theme::tokens,
    ui::{self, Look as _},
};

/// What to do again after a failure; the steps before it are done and must not be repeated.
#[derive(Clone)]
enum Again {
    Import(Vec<PathBuf>),
    Scan,
}

pub struct Import {
    course: String,
    page: WeakEntity<CoursePage>,
    busy: Option<&'static str>,
    failed: Option<(SharedString, Again)>,
    rejected: Vec<Rejected>,
}

/// The files whose name, without its ending, is already the title of something in the course.
fn repeated(paths: &[PathBuf], titles: &[String]) -> Vec<String> {
    let stem = |path: &Path| path.file_stem().map(|stem| stem.to_string_lossy().to_lowercase());
    let have = |path: &&PathBuf| stem(path).is_some_and(|stem| titles.iter().any(|title| title.to_lowercase() == stem));
    paths.iter().filter(have).filter_map(|path| Some(path.file_name()?.to_string_lossy().into_owned())).collect()
}

fn unchanged(uploaded: &Uploaded) -> Option<String> {
    let count = uploaded.unchanged.len();
    (count > 0).then(|| format!("{count} 個檔案課程裡已經有了，沒有重複加入"))
}

impl Import {
    pub fn new(course: String, page: WeakEntity<CoursePage>) -> Self {
        Self { course, page, busy: None, failed: None, rejected: Vec::new() }
    }

    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("匯入".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |import, cx| {
            let result = chosen.await;
            let _ = import.update_in(cx, |import, window, cx| match result {
                Ok(Ok(Some(paths))) => import.add(paths, window, cx),
                Ok(Err(error)) => ui::notify_error("無法開啟檔案視窗", error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn add(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() || self.busy.is_some() {
            return;
        }
        let titles = self.page.read_with(cx, |page, _| page.titles()).unwrap_or_default();
        let names = repeated(&paths, &titles);
        if names.is_empty() {
            return self.upload(paths, window, cx);
        }
        let import = cx.entity();
        ui::confirm_or(
            "這門課已經有同名的檔案",
            format!("{}。內容一樣的檔案不會重複加入；內容不同會多出一份，原本的筆記不會跟著過去。", names.join("、")),
            "仍然匯入",
            "不匯入",
            window,
            cx,
            move |window, cx| import.update(cx, |import, cx| import.upload(paths.clone(), window, cx)),
        );
    }

    fn begin(&mut self, what: &'static str, cx: &mut Context<Self>) {
        self.busy = Some(what);
        self.failed = None;
        self.rejected.clear();
        cx.notify();
    }

    fn upload(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.busy.is_none()) else {
            return;
        };
        self.begin("正在匯入檔案", cx);
        let working = Working::start("匯入教材", cx);
        let (course, files) = (self.course.clone(), paths.iter().cloned().map(UploadFile::Path).collect());
        let request = net::send(async move { client.upload_materials(&course, files).await });
        // Goes on when the page is left: a recording takes minutes to copy.
        cx.spawn_in(window, async move |import, cx| {
            let result = request.await;
            let _ = cx.update(|window, cx| {
                working.finish(cx);
                match &result {
                    Ok(uploaded) => {
                        let same = unchanged(uploaded);
                        if !uploaded.saved.is_empty() {
                            let done = format!("已匯入 {} 個檔案", uploaded.saved.len());
                            ui::notify_done(same.map_or(done.clone(), |same| format!("{done}。{same}")), window, cx);
                        } else if let Some(same) = same {
                            ui::notify_done(same, window, cx);
                        }
                    }
                    Err(error) if import.upgrade().is_none() => ui::notify_error("沒有匯入", error, window, cx),
                    Err(_) => {}
                }
            });
            let _ = import.update_in(cx, |import, window, cx| {
                import.busy = None;
                match result {
                    Ok(uploaded) => {
                        import.rejected = uploaded.rejected;
                        if uploaded.scan_failed {
                            let what = "檔案已經存好，但整理時出了問題，還沒有出現在課程裡。";
                            import.failed = Some((what.into(), Again::Scan));
                        }
                        import.show(window, cx);
                    }
                    Err(error) => import.failed = Some((format!("沒有匯入：{error}").into(), Again::Import(paths))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| self.busy.is_none()) else {
            return;
        };
        self.begin("正在掃描資料夾", cx);
        let course = self.course.clone();
        net::load(window, cx, async move { client.scan(&course).await }, |import: &mut Self, result, window, cx| {
            import.busy = None;
            match result {
                Ok(()) => {
                    ui::notify_done("已重新掃描資料夾", window, cx);
                    import.show(window, cx);
                }
                Err(error) => import.failed = Some((format!("掃描失敗：{error}").into(), Again::Scan)),
            }
        })
        .detach();
    }

    /// The course page has something new to read.
    fn show(&self, window: &mut Window, cx: &mut App) {
        let page = self.page.clone();
        window.defer(cx, move |window, cx| {
            let _ = page.update(cx, |page, cx| page.refresh(window, cx));
        });
    }
}

impl Render for Import {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let busy = self.busy.is_some();
        let failed = self.failed.clone().map(|(message, again)| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .font_px(13.)
                .text_color(t.danger)
                .child(Icon::new(IconName::CircleAlert).size(px(16.)))
                .child(div().flex_1().min_w_0().child(message))
                .child(ui::outline("import-again", "再試一次").small().disabled(busy).on_click(cx.listener(
                    move |import, _, window, cx| match again.clone() {
                        Again::Import(paths) => import.upload(paths, window, cx),
                        Again::Scan => import.scan(window, cx),
                    },
                )))
        });
        let rejected = (!self.rejected.is_empty()).then(|| {
            let files = self.rejected.iter().map(|file| div().child(format!("{}：{}", file.name, file.reason)));
            div()
                .flex()
                .items_start()
                .gap_2()
                .rounded(px(8.))
                .bg(crate::theme::mix(t.warning, t.background, 0.1))
                .px_3()
                .py_2()
                .font_px(13.)
                .child(Icon::new(IconName::CircleAlert).size(px(16.)).text_color(t.warning))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().medium().child(format!("{} 個檔案沒有匯入", self.rejected.len())))
                        .children(files),
                )
                .child(ui::tool("close-rejected", IconName::X, "關閉這則訊息").on_click(cx.listener(
                    |import, _, _, cx| {
                        import.rejected.clear();
                        cx.notify();
                    },
                )))
        });
        let icon = match busy {
            true => Spinner::new().small().color(t.brand).into_any_element(),
            false => Icon::new(IconName::FileUp).size(px(20.)).text_color(t.muted_foreground).into_any_element(),
        };
        let hint = match busy {
            true => "錄影比較大，可能要幾分鐘。離開這一頁也會繼續。",
            false => "可以拖放到這裡：PowerPoint、PDF、影片、錄音或 ZIP",
        };
        div()
            .id("import")
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(10.))
            .border_1()
            .border_dashed()
            .border_color(t.border)
            .px_4()
            .py_3p5()
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(t.brand).bg(t.brand_soft))
            .on_drop(
                cx.listener(|import, paths: &ExternalPaths, window, cx| import.add(paths.paths().to_vec(), window, cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_px(13.).medium().child(self.busy.unwrap_or("加入投影片或錄影")))
                            .child(div().font_px(12.).quiet(cx).child(hint)),
                    )
                    .child(
                        ui::outline("choose", "選擇檔案")
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(|import, _, window, cx| import.choose_files(window, cx))),
                    )
                    .child(
                        ui::ghost("scan", "重新掃描資料夾")
                            .small()
                            .icon(IconName::FolderSearch)
                            .tooltip("直接把檔案放進課程資料夾時，用這個讓它們出現")
                            .disabled(busy)
                            .on_click(cx.listener(|import, _, window, cx| import.scan(window, cx))),
                    ),
            )
            .children(failed)
            .children(rejected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_named_like_something_in_the_course() {
        let paths = [PathBuf::from("/a/CH1.pdf"), PathBuf::from("/a/ch2.v2.pptx"), PathBuf::from("/a/new.mp4")];
        let titles = ["ch1".to_owned(), "Ch2.v2".into(), "new one".into()];
        assert_eq!(repeated(&paths, &titles), ["CH1.pdf", "ch2.v2.pptx"]);
    }
}
