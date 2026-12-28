//! Marginalia for the desktop (docs/desktop.md): the web reader's features drawn with GPUI, over a local backend
//! this app starts and stops itself.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod accounts;
mod agent;
mod clock;
mod conflict;
mod drafting;
mod drafts;
mod editor;
mod export;
mod images;
mod instance;
mod jobs;
mod logging;
mod markdown;
mod net;
mod pages;
mod paths;
mod player;
mod session;
mod settings;
mod shell;
mod theme;
mod ui;
#[cfg(test)]
mod ui_test;
mod updates;

use gpui_kit::{
    App, AppContext as _, Bounds, KeyBinding, TaskExt as _, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions, component::input::Redo, point, px, size,
};

use marginalia_update::install::Instead;

use crate::{pages::reader, paths::Paths, settings::Settings, shell::Shell};

gpui_kit::actions!(marginalia, [Quit, GoBack, ToggleTheme]);

fn main() -> std::process::ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }
    let paths = Paths::find();
    logging::init(&paths.log("app.log"));
    // `--installed`: this version, whatever has been downloaded since.
    let newest = std::env::args().nth(1).as_deref() != Some("--installed");
    let instead = newest.then(|| updates::start_newest(&paths)).flatten();
    let _hold = updates::hold(&paths);
    let _lock = match instance::claim(&paths.data) {
        Ok(lock) => lock,
        Err(error) => {
            // A second backend on the same courses would mark the first one's running jobs as failed.
            eprintln!("marginalia: {error}");
            log::error!("{error}");
            updates::open_already(&paths);
            say_already_running();
            return std::process::ExitCode::FAILURE;
        }
    };
    let settings = Settings::load(&paths.settings());
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx: &mut App| {
        start(paths, settings, instead, cx);
        gpui_kit::open_window(window_options(cx), cx, |window, cx| cx.new(|cx| Shell::new(window, cx)))
            .detach_and_log_err(cx);
        cx.activate(true);
    });
    std::process::ExitCode::SUCCESS
}

/// Everything but the window.
fn start(paths: Paths, settings: Settings, instead: Option<Instead>, cx: &mut App) {
    gpui_kit::init(cx);
    gpui_kit::component::set_locale("zh-TW");
    theme::apply(settings.appearance, None, cx);
    images::init(cx);
    let session = session::init(paths, settings, cx);
    markdown::init(cx);
    accounts::init(cx);
    updates::init(instead, cx);
    updates::report_when_ready(cx);
    session.update(cx, |session, cx| session.connect(cx));
    bind_keys(cx);
    cx.on_app_quit(move |cx| {
        session.update(cx, |session, _| session.shut_down());
        async {}
    })
    .detach();
}

/// Someone who opened the app from a menu sees no terminal.
fn say_already_running() {
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(|cx: &mut App| {
        gpui_kit::init(cx);
        theme::apply(None, None, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(420.), px(170.)), cx))),
            is_resizable: false,
            app_id: Some("marginalia".into()),
            titlebar: Some(TitlebarOptions { title: Some("Marginalia".into()), ..Default::default() }),
            window_decorations: Some(WindowDecorations::Server),
            ..Default::default()
        };
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| ui::AlreadyRunning)).detach_and_log_err(cx);
        cx.activate(true);
    });
}

fn bind_keys(cx: &mut App) {
    /// The platform's main modifier with a key.
    macro_rules! main {
        ($key:literal) => {
            if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
        };
    }
    cx.bind_keys([
        KeyBinding::new(main!("q"), Quit, None),
        KeyBinding::new(main!("shift-d"), ToggleTheme, None),
        KeyBinding::new(if cfg!(target_os = "macos") { "cmd-[" } else { "alt-left" }, GoBack, None),
        KeyBinding::new("left", reader::PreviousSlide, Some(reader::CONTEXT)),
        KeyBinding::new("right", reader::NextSlide, Some(reader::CONTEXT)),
        KeyBinding::new("space", player::TogglePlay, Some(player::CONTEXT)),
        KeyBinding::new("left", player::Back, Some(player::CONTEXT)),
        KeyBinding::new("right", player::Forward, Some(player::CONTEXT)),
        KeyBinding::new(main!("s"), editor::Save, Some(editor::CONTEXT)),
        // Next to the editor's own Ctrl+Y, as on the web.
        KeyBinding::new(main!("shift-z"), Redo, Some(editor::CONTEXT)),
        KeyBinding::new(main!("s"), editor::Save, Some(reader::CONTEXT)),
        KeyBinding::new(main!("b"), editor::Bold, Some(editor::CONTEXT)),
        KeyBinding::new(main!("shift-h"), editor::Mark, Some(editor::CONTEXT)),
    ]);
}

fn window_options(cx: &App) -> WindowOptions {
    let bounds = match session::settings(cx).window {
        Some([x, y, width, height]) if width >= 640. && height >= 480. => {
            let saved = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
            // The screen it was on may be gone.
            let visible = cx.displays().iter().any(|display| display.bounds().intersects(&saved));
            if visible { saved } else { Bounds::centered(None, saved.size, cx) }
        }
        _ => Bounds::centered(None, size(px(1280.), px(820.)), cx),
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(760.), px(520.))),
        app_id: Some("marginalia".into()),
        titlebar: Some(TitlebarOptions { title: Some("Marginalia".into()), ..Default::default() }),
        window_decorations: Some(WindowDecorations::Server),
        ..Default::default()
    }
}
