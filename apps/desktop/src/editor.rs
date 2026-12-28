//! Markdown source with a live preview, for notes and exam handouts (apps/web/src/components/notes/NoteEditor.tsx).

pub mod keys;

use std::{ops::Range, path::PathBuf};

use gpui_kit::{
    App, AppContext as _, ClipboardEntry, ClipboardItem, Context, Entity, EventEmitter, ExternalPaths, HighlightStyle,
    InteractiveElement, IntoElement, KeyBinding, ParentElement as _, PathPromptOptions, Pixels, Point, Render,
    SharedString, Styled as _, StyledImage as _, Subscription, Task, TestSupportExt as _, Window,
    assets::IconName,
    component::{
        Disableable as _, ElementExt as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Editor, EditorState, Input, InputEvent, InputState, TextDecoration, TextDecorationCollection},
        menu::{DropdownMenu as _, PopupMenuItem},
        popover::Popover,
    },
    div,
    prelude::*,
    px,
};
use marginalia_client::{Client, UploadFile};
use marginalia_core::{
    edit::{self, Edit},
    images::{ImageSource, slide_image, uploaded},
    note::ALERTS,
    time::{VideoTime, timestamp_label, timestamp_link},
};

use crate::{
    images::course_image,
    markdown::Markdown,
    net, session,
    theme::tokens,
    ui::{self, Look as _},
};

gpui_kit::actions!(note_editor, [Bold, Mark, Save]);

pub const CONTEXT: &str = "NoteEditor";
const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "svg"];
/// Room for the source and the preview next to each other.
const WIDE: f32 = 720.;

pub enum Event {
    Changed,
    Save,
}

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Edit,
    Split,
    Preview,
}

/// A slide the toolbar can insert.
#[derive(Clone)]
pub struct SlidePick {
    pub deck: String,
    pub deck_title: String,
    pub index: u32,
    pub title: String,
    pub thumb: Option<String>,
}

/// An image on its way. It gets into the text only once it is there, in one step that undo takes back.
struct Upload {
    id: u64,
    /// Where it goes, and what it replaces; follows the text as it changes.
    at: Range<usize>,
    _task: Task<()>,
}

pub struct NoteEditor {
    state: Entity<EditorState>,
    marks: TextDecorationCollection,
    preview: Entity<Markdown>,
    /// Uploads go to the folder of this text's images.
    images: ImageSource,
    /// In the order they were added.
    uploads: Vec<Upload>,
    added: u64,
    /// How many uploads have failed.
    failed: u64,
    /// The text `Upload::at` is about.
    followed: String,
    layout: Layout,
    wide: bool,
    /// Where the lecture player is; the outer `None` hides the button.
    playback: Option<Option<VideoTime>>,
    picker: Option<Entity<SlidePicker>>,
    picking: bool,
    leaving: keys::Leaving,
    refresh: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Event> for NoteEditor {}

impl NoteEditor {
    pub fn new(
        text: &str,
        preview: Markdown,
        images: ImageSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(false)
                .folding(false)
                .soft_wrap(true)
                .placeholder("用 Markdown 寫筆記…")
                .default_value(text.to_owned())
        });
        let marks = state.update(cx, |state, cx| {
            state.focus(window, cx);
            state.create_decorations_collection(Vec::new(), cx)
        });
        let subscription = cx.subscribe_in(&state, window, |editor: &mut Self, _, event, window, cx| {
            if let InputEvent::Change = event {
                editor.changed(window, cx);
            }
        });
        let mut editor = Self {
            state,
            marks,
            preview: cx.new(|_| preview.images(images.clone())),
            images,
            uploads: Vec::new(),
            added: 0,
            failed: 0,
            followed: text.to_owned(),
            layout: Layout::Split,
            wide: false,
            playback: None,
            picker: None,
            picking: false,
            leaving: keys::Leaving::default(),
            refresh: None,
            _subscriptions: vec![subscription],
        };
        editor.mark(cx);
        editor
    }

    /// Offers these slides in the toolbar. `labels` name the button and its search field.
    pub fn set_slides(
        &mut self,
        slides: Vec<SlidePick>,
        labels: (&'static str, &'static str),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if slides.is_empty() {
            return;
        }
        let picker = cx.new(|cx| SlidePicker::new(slides, labels, window, cx));
        self._subscriptions.push(cx.subscribe_in(&picker, window, |editor, _, Picked(slide), window, cx| {
            let title = if slide.title.is_empty() {
                format!("{} {}", slide.deck_title, slide.index)
            } else {
                slide.title.clone()
            };
            editor.picking = false;
            editor.block(&slide_image(&title, &slide.deck, slide.index), None, window, cx);
        }));
        self.picker = Some(picker);
        cx.notify();
    }

    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).value().to_string()
    }

    /// Shows `text` instead, as one step that undo takes back. Uploads keep their place in it.
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (range, length) = edit::change(&self.text(cx), text);
        let new = text[range.start..range.start + length].to_owned();
        self.state.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(new, window, cx);
        });
    }

    #[cfg(test)]
    pub fn state(&self) -> Entity<EditorState> {
        self.state.clone()
    }

    pub fn failed_uploads(&self) -> u64 {
        self.failed
    }

    pub fn uploading(&self) -> bool {
        !self.uploads.is_empty()
    }

    pub fn set_playback(&mut self, at: Option<VideoTime>, cx: &mut Context<Self>) {
        if self.playback.as_ref() != Some(&at) {
            self.playback = Some(at);
            cx.notify();
        }
    }

    fn follow(&mut self, cx: &App) {
        let text = self.text(cx);
        if text != self.followed {
            let change = edit::change(&self.followed, &text);
            for upload in &mut self.uploads {
                upload.at = edit::moved(&upload.at, &change);
            }
            self.followed = text;
        }
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow(cx);
        self.mark(cx);
        cx.emit(Event::Changed);
        // Diagrams and formulas in the preview are not worth drawing for every keystroke.
        self.refresh = Some(cx.spawn_in(window, async move |editor, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
            let _ = editor.update(cx, |editor, cx| {
                let text = editor.text(cx);
                editor.preview.update(cx, |preview, cx| preview.set_text(text, cx));
            });
        }));
        cx.notify();
    }

    /// Paints `==highlights==` in the source.
    fn mark(&mut self, cx: &mut Context<Self>) {
        let color = tokens(cx).mark;
        let style = HighlightStyle { background_color: Some(color), ..Default::default() };
        let text = self.text(cx);
        self.marks.set(highlights(&text).into_iter().map(|range| TextDecoration::new(range, style)).collect(), cx);
    }

    fn apply(
        &mut self,
        make: impl FnOnce(&str, std::ops::Range<usize>) -> Edit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = make(&self.text(cx), self.state.read(cx).selected_range());
        self.write(edit, false, window, cx);
    }

    /// One step that undo takes back, with the selection as it was. `reversed` puts the cursor at the selection's start.
    fn write(&mut self, edit: Edit, reversed: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Half a character cannot be replaced.
        if self.text(cx).get(edit.range.clone()).is_none() {
            return;
        }
        self.state.update(cx, |state, cx| {
            state.begin_undo_group();
            state.set_selected_range(edit.range, cx);
            state.replace(edit.text, window, cx);
            state.set_selected_range_with_direction(edit.select, reversed, cx);
            state.end_undo_group();
            state.focus(window, cx);
        });
    }

    fn block(
        &mut self,
        text: &str,
        select: Option<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply(|doc, selection| edit::block(doc, selection, text, select), window, cx);
    }

    fn upload(&mut self, files: Vec<UploadFile>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = session::client(cx) else {
            return;
        };
        for file in files {
            let name = file.name();
            let known =
                name.rsplit_once('.').is_some_and(|(_, end)| IMAGES.contains(&end.to_ascii_lowercase().as_str()));
            if !known {
                ui::notify_error("只能插入 png、jpg、webp 或 svg 圖片", &name, window, cx);
                continue;
            }
            self.start_upload(name, net::send(send_image(client.clone(), self.images.clone(), file)), window, cx);
        }
    }

    /// Puts the image `request` resolves to where the cursor is now, however long that takes.
    pub(crate) fn start_upload<E: std::fmt::Display + 'static>(
        &mut self,
        name: String,
        request: impl Future<Output = Result<String, E>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.follow(cx);
        self.added += 1;
        let id = self.added;
        // What is typed meanwhile goes behind the image, and does not replace what the image will.
        let at = self.state.update(cx, |state, cx| {
            let selected = state.selected_range();
            state.set_selected_range(selected.end..selected.end, cx);
            selected
        });
        let task = cx.spawn_in(window, async move |editor, cx| {
            let result = request.await;
            // Changing the text would end what an input method is composing.
            while editor.read_with(cx, |editor, cx| editor.state.read(cx).is_composing()).unwrap_or(false) {
                cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
            }
            let _ = editor.update_in(cx, |editor, window, cx| {
                editor.follow(cx);
                match result {
                    Ok(path) => editor.place(id, uploaded(&name, &path), window, cx),
                    Err(error) => {
                        editor.failed += 1;
                        ui::notify_error("圖片上傳失敗", error, window, cx);
                    }
                }
                editor.uploads.retain(|upload| upload.id != id);
                cx.emit(Event::Changed);
                cx.notify();
            });
        });
        self.uploads.push(Upload { id, at, _task: task });
        cx.notify();
    }

    /// Writes the image of upload `id`. Its caption is selected to be typed over, unless the user went on elsewhere.
    fn place(&mut self, id: u64, image: (String, Range<usize>), window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.uploads.iter().find(|upload| upload.id == id).map(|upload| upload.at.clone()) else {
            return;
        };
        let (text, caption) = image;
        let change = (at.clone(), text.len());
        for upload in &mut self.uploads {
            upload.at = if upload.id > id && upload.at == (at.start..at.start) {
                let behind = at.start + text.len();
                behind..behind
            } else {
                edit::moved(&upload.at, &change)
            };
        }
        let last = self.uploads.len() == 1;
        self.state.update(cx, |state, cx| {
            let selection = state.selected_range();
            let behind = |offset: usize| match offset {
                offset if offset >= at.end => offset - at.len() + text.len(),
                offset if offset > at.start => at.start + text.len(),
                offset => offset,
            };
            let select = if last && selection == (at.end..at.end) {
                at.start + caption.start..at.start + caption.end
            } else {
                behind(selection.start)..behind(selection.end)
            };
            state.set_selected_range(at, cx);
            state.replace(text, window, cx);
            state.set_selected_range(select, cx);
        });
        self.followed = self.text(cx);
    }

    fn paste(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let files = pasted_images(item);
        if files.is_empty() {
            return self.paste_link(item, window, cx);
        }
        self.upload(files, window, cx);
        true
    }

    fn drop_files(&mut self, paths: &ExternalPaths, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let (at, _) = state.index_for_mouse_position(at);
            state.set_selected_range(at..at, cx);
        });
        self.upload(paths.paths().iter().cloned().map(UploadFile::Path).collect(), window, cx);
    }

    fn choose_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("插入".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |editor, cx| {
            let result = chosen.await;
            let _ = editor.update_in(cx, |editor, window, cx| match result {
                Ok(Ok(Some(paths))) => editor.upload(paths.into_iter().map(UploadFile::Path).collect(), window, cx),
                Ok(Err(error)) => ui::notify_error("無法開啟檔案視窗", error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn toolbar(&mut self, shown: Layout, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *tokens(cx);
        let modifier = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
        let this = cx.entity();
        let tool =
            |id: &'static str, icon: IconName, label: String, run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                ui::tool(id, icon, label).on_click(cx.listener(move |editor, _, window, cx| run(editor, window, cx)))
            };
        let alerts = Button::new("alerts")
            .ghost()
            .small()
            .icon(Icon::new(IconName::MessageSquareWarning))
            .tooltip("提示框")
            .accessibility_label("提示框")
            .dropdown_menu({
                let this = this.clone();
                move |menu, _, _| {
                    ALERTS.iter().fold(menu, |menu, (kind, label)| {
                        let this = this.clone();
                        menu.item(PopupMenuItem::new(*label).on_click(move |_, window, cx| {
                            let (text, select) = edit::alert(kind);
                            this.update(cx, |editor, cx| editor.block(&text, Some(select), window, cx));
                        }))
                    })
                }
            });
        let slides = self.picker.clone().map(|picker| {
            let label = picker.read(cx).labels.0;
            let this = this.clone();
            Popover::new("slide-picker")
                .open(self.picking)
                .on_open_change(move |open, _, cx| {
                    this.update(cx, |editor, cx| {
                        editor.picking = *open;
                        cx.notify();
                    });
                })
                .trigger(
                    Button::new("slides")
                        .ghost()
                        .small()
                        .icon(Icon::new(IconName::Presentation))
                        .tooltip(label)
                        .accessibility_label(label),
                )
                .content(move |_, _, _| picker.clone())
        });
        let time = self.playback.clone().map(|at| {
            let label =
                at.as_ref().map_or_else(|| "插入目前時間".into(), |at| format!("插入 {}", timestamp_label(at.time)));
            let hint = if at.is_some() {
                "把錄影目前播放到的時間插進筆記"
            } else {
                "先點筆記裡的時間點播放錄影，就能插入目前時間"
            };
            div().flex().items_center().child(div().mx_1().h(px(16.)).w(px(1.)).bg(t.border)).child(
                ui::ghost("insert-time", label)
                    .small()
                    .icon(Icon::new(IconName::Clock))
                    .tooltip(hint)
                    .disabled(at.is_none())
                    .on_click(cx.listener(move |editor, _, window, cx| {
                        if let Some(at) = &at {
                            let link = format!("{} ", timestamp_link(at));
                            editor.apply(|_, selection| edit::insert(selection, link), window, cx);
                        }
                    })),
            )
        });
        let mut layouts = vec![(Layout::Edit, "編輯", Some(IconName::PenLine))];
        if self.wide {
            layouts.push((Layout::Split, "並排", Some(IconName::Columns2)));
        }
        layouts.push((Layout::Preview, "預覽", Some(IconName::Eye)));
        div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .items_center()
            .gap(px(2.))
            .border_b_1()
            .border_color(t.hairline)
            .px_2()
            .py_1()
            .child(tool("bold", IconName::Bold, format!("粗體（{modifier}B）"), |editor, window, cx| {
                editor.apply(|doc, selection| edit::wrap(doc, selection, "**", "粗體"), window, cx)
            }))
            .child(tool(
                "mark",
                IconName::Highlighter,
                format!("螢光筆重點（{modifier}Shift+H）"),
                |editor, window, cx| {
                    editor.apply(|doc, selection| edit::wrap(doc, selection, "==", "重點"), window, cx)
                },
            ))
            .child(tool("heading", IconName::Heading2, "小標題".into(), |editor, window, cx| {
                editor.apply(|doc, selection| edit::prefix_lines(doc, selection, |_| "## ".into()), window, cx)
            }))
            .child(tool("list", IconName::List, "列點".into(), |editor, window, cx| {
                editor.apply(|doc, selection| edit::prefix_lines(doc, selection, |_| "- ".into()), window, cx)
            }))
            .child(tool("numbers", IconName::ListOrdered, "編號清單".into(), |editor, window, cx| {
                editor.apply(
                    |doc, selection| edit::prefix_lines(doc, selection, |n| format!("{}. ", n + 1)),
                    window,
                    cx,
                )
            }))
            .child(alerts)
            .child(tool("table", IconName::Table, "表格".into(), |editor, window, cx| {
                editor.block(edit::TABLE.0, Some(edit::TABLE.1), window, cx)
            }))
            .child(tool("diagram", IconName::Workflow, "流程圖（mermaid）".into(), |editor, window, cx| {
                editor.block(edit::DIAGRAM, None, window, cx)
            }))
            .child(tool("image", IconName::ImagePlus, "插入圖片（也可以直接貼上或拖進來）".into(), Self::choose_images))
            .children(slides)
            .children(time)
            .child(div().flex_1())
            .child(ui::segmented("layout", &layouts, shown, cx, move |layout, _, cx| {
                this.update(cx, |editor, cx| {
                    editor.layout = layout;
                    cx.notify();
                });
            }))
    }
}

async fn send_image(client: Client, images: ImageSource, file: UploadFile) -> marginalia_client::Result<String> {
    match images {
        ImageSource::Note { course, deck } => client.upload_note_asset(&course, &deck, file).await,
        ImageSource::Handout { course, exam } => client.upload_exam_asset(&course, &exam, file).await,
    }
}

/// Images and copied files on the clipboard.
pub fn pasted_images(item: &ClipboardItem) -> Vec<UploadFile> {
    use gpui_kit::ImageFormat;
    let mut files = Vec::new();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::Image(image) => {
                let end = match image.format {
                    ImageFormat::Png => "png",
                    ImageFormat::Jpeg => "jpg",
                    ImageFormat::Webp => "webp",
                    ImageFormat::Svg => "svg",
                    _ => continue,
                };
                files.push(UploadFile::Bytes { name: format!("image.{end}"), data: image.bytes.clone().into() });
            }
            ClipboardEntry::ExternalPaths(paths) => {
                files.extend(
                    paths
                        .paths()
                        .iter()
                        .filter(|path| path.is_file())
                        .cloned()
                        .map(|path: PathBuf| UploadFile::Path(path)),
                );
            }
            ClipboardEntry::String(_) => {}
        }
    }
    files
}

/// Byte ranges of `==text==`, delimiters included.
fn highlights(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find("==").map(|at| from + at) {
        let inner = start + 2;
        let Some(length) = text[inner..].find(['=', '\n']) else {
            break;
        };
        let end = inner + length;
        if length > 0 && text[end..].starts_with("==") {
            found.push(start..end + 2);
            from = end + 2;
        } else {
            from = end.max(inner);
        }
    }
    found
}

impl Render for NoteEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let shown = match (self.wide, self.layout) {
            (false, Layout::Split) => Layout::Edit,
            (_, layout) => layout,
        };
        let this = cx.entity();
        let source = (shown != Layout::Preview).then(|| {
            div()
                .id("source")
                .test_support()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(t.card)
                // GPUI 0.3 suppresses hover after typing, even on a native file drag.
                // Feed the first move back as mouse input so on_drop can hit-test it.
                .on_drag_move(|drag: &gpui_kit::DragMoveEvent<ExternalPaths>, window, cx| {
                    if window.last_input_was_keyboard() && drag.bounds.contains(&drag.event.position) {
                        let event = drag.event.clone();
                        window.defer(cx, move |window, cx| {
                            window.dispatch_event(gpui_kit::PlatformInput::MouseMove(event), cx);
                        });
                    }
                })
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(t.brand_soft))
                .on_drop(cx.listener(|editor, paths: &ExternalPaths, window, cx| {
                    editor.drop_files(paths, window.mouse_position(), window, cx);
                }))
                .child(
                    Editor::new(&self.state)
                        .appearance(false)
                        .aria_label("筆記內容（Markdown）")
                        .h_full()
                        .text_size(px(14.))
                        .on_paste(move |item, window, cx| this.update(cx, |editor, cx| editor.paste(item, window, cx))),
                )
        });
        let empty = self.state.read(cx).value().trim().is_empty();
        let preview = (shown != Layout::Edit).then(|| {
            div()
                .id("preview")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .px_5()
                .py_4()
                .when(shown == Layout::Split, |pane| pane.border_l_1().border_color(t.hairline))
                .child(if empty {
                    div().font_px(13.).quiet(cx).child("開始輸入後，這裡會即時顯示筆記的樣子。").into_any_element()
                } else {
                    self.preview.clone().into_any_element()
                })
        });
        let toolbar = self.toolbar(shown, cx);
        let measured = cx.weak_entity();
        keys::listen(div().key_context(CONTEXT), cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .on_action(cx.listener(|editor, _: &Bold, window, cx| {
                if !editor.state.read(cx).is_composing() {
                    editor.apply(|doc, selection| edit::wrap(doc, selection, "**", "粗體"), window, cx);
                }
            }))
            .on_action(cx.listener(|editor, _: &Mark, window, cx| {
                if !editor.state.read(cx).is_composing() {
                    editor.apply(|doc, selection| edit::wrap(doc, selection, "==", "重點"), window, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &Save, _, cx| cx.emit(Event::Save)))
            .on_prepaint(move |bounds, window, cx| {
                let wide = bounds.size.width >= px(WIDE);
                let _ = measured.update(cx, |editor, cx| {
                    if editor.wide != wide {
                        editor.wide = wide;
                        cx.defer_in(window, |_, _, cx| cx.notify());
                    }
                });
            })
            .child(toolbar)
            .child(div().flex().flex_1().min_h_0().children(source).children(preview))
    }
}

// ---- slides to insert ---------------------------------------------------------------------------------------------

struct Picked(SlidePick);

struct SlidePicker {
    slides: Vec<SlidePick>,
    labels: (&'static str, &'static str),
    query: Entity<InputState>,
    _subscription: Subscription,
}

impl EventEmitter<Picked> for SlidePicker {}

impl SlidePicker {
    fn new(
        slides: Vec<SlidePick>,
        labels: (&'static str, &'static str),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(labels.1));
        let subscription = cx.subscribe(&query, |_, _, event, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        });
        Self { slides, labels, query, _subscription: subscription }
    }
}

impl Render for SlidePicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let needle = self.query.read(cx).value().trim().to_lowercase();
        let found = self.slides.iter().enumerate().filter(|(_, slide)| {
            needle.is_empty()
                || format!("{} {} {}", slide.deck_title, slide.index, slide.title).to_lowercase().contains(&needle)
        });
        let rows: Vec<_> = found
            .take(80)
            .map(|(index, slide)| {
                let picked = slide.clone();
                let title = if slide.title.is_empty() { slide.index.to_string() } else { slide.title.clone() };
                ui::pressable(
                    ("slide", index),
                    title.clone(),
                    cx,
                    cx.listener(move |_, _, _, cx| cx.emit(Picked(picked.clone()))),
                )
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(5.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .p_1()
                .font_px(12.)
                .hover(|style| style.bg(t.muted))
                .child(div().w(px(56.)).h(px(32.)).flex_shrink_0().rounded(px(3.)).bg(t.muted).children(
                    slide.thumb.clone().map(|url| {
                        course_image(url).size_full().rounded(px(3.)).object_fit(gpui_kit::ObjectFit::Cover)
                    }),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().medium().child(title))
                        .child(div().truncate().quiet(cx).child(format!("{}，{}", slide.deck_title, slide.index))),
                )
            })
            .collect();
        div()
            .w(px(320.))
            .flex()
            .flex_col()
            .gap_1()
            .child(Input::new(&self.query).small().aria_label(SharedString::from(self.labels.1)))
            .child(div().id("slides").max_h(px(288.)).overflow_y_scroll().children(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_highlights_in_the_source() {
        let text = "前==重點==後 == 不是\n==跨\n行 ====";
        let found: Vec<_> = highlights(text).into_iter().map(|range| &text[range]).collect();
        assert_eq!(found, ["==重點=="]);
    }
}
