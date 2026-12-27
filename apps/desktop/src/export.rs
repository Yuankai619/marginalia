//! Exporting a course as a read-only website: the packed web reader plus the backend's own export
//! (docs/desktop.md, Export). What gets published is decided by server/marginalia/export.py alone.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, PathPromptOptions, Render, Styled as _,
    Subscription, Window,
    assets::IconName,
    component::{
        Disableable as _, Icon, WindowExt as _,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
    px,
};
use marginalia_backend::{Runtime, tools};

use crate::{
    session::{Working, session},
    theme::tokens,
    ui::{self, Look as _},
};

/// Stands for the site's path in the packed reader (scripts/build-reader.mjs).
const PLACEHOLDER: &str = "/__marginalia_base__/";

pub struct Export {
    runtime: Runtime,
    courses: PathBuf,
    path: OsString,
    reader: PathBuf,
    course: String,
    /// `/` or `/<path>/`.
    base: String,
}

impl Export {
    /// Writes the site into a new folder inside `parent` and returns it. Blocks.
    fn run(&self, parent: &Path) -> Result<PathBuf, String> {
        if !self.reader.join("index.html").is_file() {
            return Err("這個版本沒有附上網站檔案".into());
        }
        // The backend refuses to write through links, and the folder the user picked may be behind one. Windows
        // would answer with a `\\?\` path, which other programs do not all take.
        let parent = if cfg!(unix) { parent.canonicalize() } else { Ok(parent.to_owned()) };
        let out = parent
            .and_then(|parent| fresh_folder(&parent, &self.course))
            .map_err(|error| format!("無法在這裡建立資料夾：{error}"))?;
        let result = self.fill(&out);
        if result.is_err()
            && let Err(error) = fs::remove_dir_all(&out)
        {
            log::warn!("could not remove {}: {error}", out.display());
        }
        result.map(|()| out)
    }

    fn fill(&self, out: &Path) -> Result<(), String> {
        copy_reader(&self.reader, out, &self.base).map_err(|error| format!("無法寫入檔案：{error}"))?;
        let output = self
            .runtime
            .command(&self.courses, &self.path)
            .args(["export", &self.course, "--out"])
            .arg(out)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            return Ok(());
        }
        let log = String::from_utf8_lossy(&output.stderr);
        log::error!("export failed: {log}");
        Err(log.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("匯出程式沒有說明原因").trim().to_owned())
    }
}

/// `<parent>/<course>-site`, with a number when that exists.
fn fresh_folder(parent: &Path, course: &str) -> io::Result<PathBuf> {
    for n in 1.. {
        let name = if n == 1 { format!("{course}-site") } else { format!("{course}-site-{n}") };
        let folder = parent.join(name);
        match fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && n < 1000 => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

fn copy_reader(from: &Path, to: &Path, base: &str) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            fs::create_dir(&target)?;
            copy_reader(&source, &target, base)?;
            continue;
        }
        let text = matches!(source.extension().and_then(|e| e.to_str()), Some("html" | "js" | "css" | "json"));
        if text {
            let content = fs::read_to_string(&source)?.replace(PLACEHOLDER, base);
            if entry.file_name() == "index.html" {
                // Static hosts answer unknown paths with it, which is how links into the site work.
                fs::write(to.join("404.html"), &content)?;
            }
            fs::write(&target, content)?;
        } else {
            fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

/// The site's path as `/` or `/<path>/`; `None` when it cannot be one.
fn base_path(text: &str) -> Option<String> {
    let parts: Vec<&str> = text.trim().split('/').filter(|part| !part.is_empty()).collect();
    let plain = |part: &&str| {
        *part != "."
            && *part != ".."
            && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'))
    };
    if !parts.iter().all(plain) {
        return None;
    }
    Some(if parts.is_empty() { "/".into() } else { format!("/{}/", parts.join("/")) })
}

struct Form {
    course: String,
    base: Entity<InputState>,
    busy: bool,
    done: Option<PathBuf>,
    _subscription: Subscription,
}

pub fn open(course: String, title: String, window: &mut Window, cx: &mut App) {
    let base = cx.new(|cx| InputState::new(window, cx).placeholder("/").default_value("/"));
    let form = cx.new(|cx| Form {
        course,
        busy: false,
        done: None,
        _subscription: cx.subscribe(&base, |_, _, event, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        }),
        base,
    });
    window
        .open_dialog(cx, move |dialog, _, _| dialog.title(format!("匯出「{title}」")).w(px(500.)).child(form.clone()));
}

impl Form {
    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions {
                files: false, directories: true, multiple: false, prompt: Some("匯出到這裡".into())
            };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |form, cx| {
            let result = chosen.await;
            let _ = form.update_in(cx, |form, window, cx| match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(parent) = paths.into_iter().next() {
                        form.run(parent, window, cx);
                    }
                }
                Ok(Err(error)) => ui::notify_error("無法開啟檔案視窗", error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn run(&mut self, parent: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(base) = base_path(&self.base.read(cx).value()) else {
            return;
        };
        let shared = session(cx);
        let shared = shared.read(cx);
        let export = Export {
            runtime: shared.paths.runtime(),
            courses: shared.courses(),
            path: tools::search_path(),
            reader: shared.paths.reader(),
            course: self.course.clone(),
            base,
        };
        self.busy = true;
        self.done = None;
        cx.notify();
        let working = Working::start("匯出", cx);
        let exported = cx.background_spawn(async move { export.run(&parent) });
        cx.spawn_in(window, async move |form, cx| {
            let result = exported.await;
            let _ = cx.update(|_, cx| working.finish(cx));
            let _ = form.update_in(cx, |form, window, cx| {
                form.busy = false;
                match result {
                    Ok(folder) => form.done = Some(folder),
                    Err(error) => ui::notify_error("匯出失敗", error, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let valid = base_path(&self.base.read(cx).value()).is_some();
        if let Some(folder) = self.done.clone() {
            let shown = folder.clone();
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .font_px(13.5)
                        .child(Icon::new(IconName::CircleCheck).size(px(16.)).text_color(t.success))
                        .child("匯出完成"),
                )
                .child(
                    div().rounded(px(6.)).bg(t.muted).px_3().py_2().font_px(12.5).child(folder.display().to_string()),
                )
                .child(div().font_px(12.5).quiet(cx).child(
                    "把整個資料夾放到靜態網站空間（例如 GitHub Pages）就能看；直接點開 index.html 不會顯示內容。",
                ))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(ui::ghost("close-export", "關閉").on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(
                            ui::primary("show-export", "打開資料夾")
                                .on_click(move |_, _, cx| cx.open_with_system(&shown)),
                        ),
                );
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_px(13.).child(
                "做出一個唯讀網站，包含沒有隱藏的投影片、完成的筆記、逐字稿、講義和模擬考。不包含原始教材、錄影、對話、作答紀錄和還沒完成的筆記。",
            ))
            .child(div().font_px(13.).child("網站放上網路後，拿到網址的人都看得到。公開前請先確認教材的授權。"))
            .child(
                div()
                    .child(div().mb_1p5().font_px(12.5).medium().child("網站的路徑"))
                    .child(Input::new(&self.base).aria_label("網站的路徑"))
                    .child(div().mt_1().font_px(12.).map(|hint| if valid { hint.quiet(cx) } else { hint.text_color(t.danger) }).child(
                        if valid { "放在網域根目錄就用 /；放在 example.github.io/os 就填 /os/。" } else { "路徑只能用英文、數字和 - _ . ~" },
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::ghost("cancel-export", "取消").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        ui::primary("choose-export", if self.busy { "匯出中…" } else { "選擇位置並匯出" })
                            .loading(self.busy)
                            .disabled(self.busy || !valid)
                            .on_click(cx.listener(|form, _, window, cx| form.choose(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_paths() {
        assert_eq!(base_path(" / "), Some("/".into()));
        assert_eq!(base_path("os"), Some("/os/".into()));
        assert_eq!(base_path("/a/b-1/"), Some("/a/b-1/".into()));
        for bad in ["/../x", "a b", "\"><script>", "課程"] {
            assert_eq!(base_path(bad), None, "{bad}");
        }
    }

    /// With this checkout's backend (`cd server && uv sync`), as crates/marginalia-backend's tests do.
    #[test]
    fn exports_through_the_backend_or_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let make = |parts: &[&str], text: &str| {
            let path = parts.iter().fold(dir.path().to_owned(), |path, part| path.join(part));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        make(&["reader", "index.html"], "/__marginalia_base__/");
        make(&["courses", "demo", "course.json"], r#"{"title": "合成課程"}"#);
        make(&["courses", "demo", "materials", "private.txt"], "stays here");
        let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../server");
        let export = |course: &str| Export {
            runtime: Runtime::checkout(&server),
            courses: dir.path().join("courses"),
            path: tools::search_path(),
            reader: dir.path().join("reader"),
            course: course.into(),
            base: "/x/".into(),
        };
        let out = export("demo").run(dir.path()).unwrap();
        assert!(fs::read_to_string(out.join("data/courses.json")).unwrap().contains("合成課程"));
        assert!(!out.join("files").exists() && fs::read_to_string(out.join("index.html")).unwrap() == "/x/");
        assert!(export("missing").run(dir.path()).is_err());
        assert!(!dir.path().join("missing-site").exists());
        #[cfg(unix)]
        {
            let (real, link) = (dir.path().join("real"), dir.path().join("link"));
            fs::create_dir(&real).unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();
            export("demo").run(&link).unwrap();
            assert!(real.join("demo-site/data/courses.json").is_file());
        }
    }

    #[test]
    fn the_reader_gets_its_address_and_nothing_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let reader = dir.path().join("reader");
        fs::create_dir_all(reader.join("assets")).unwrap();
        fs::write(reader.join("index.html"), "<script src=\"/__marginalia_base__/assets/a.js\">").unwrap();
        fs::write(reader.join("assets/a.js"), "const base=\"/__marginalia_base__/\"").unwrap();
        fs::write(reader.join("assets/font.woff2"), [0xff, 0]).unwrap();
        let first = fresh_folder(dir.path(), "os").unwrap();
        copy_reader(&reader, &first, "/os/").unwrap();
        assert_eq!(fs::read_to_string(first.join("404.html")).unwrap(), "<script src=\"/os/assets/a.js\">");
        assert_eq!(fs::read_to_string(first.join("assets/a.js")).unwrap(), "const base=\"/os/\"");
        assert_eq!(fs::read(first.join("assets/font.woff2")).unwrap(), [0xff, 0]);
        assert!(fresh_folder(dir.path(), "os").unwrap().ends_with("os-site-2"));
    }
}
