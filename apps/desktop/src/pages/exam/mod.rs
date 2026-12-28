//! One exam: its setup, the cram handout and the mock exam (apps/web/src/pages/Exam.tsx).

mod handout;
pub mod quiz;
mod setup;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Task, Window, assets::IconName, component::Icon, div, prelude::*, px,
};
use marginalia_client::{CourseDetail, ExamDetail};

use self::{handout::Handout, quiz::QuizView, setup::Setup};
use crate::{
    images, net,
    session::{self, Owner, client, configure, session, strings},
    shell::{self, Crumb, Route},
    theme::tokens,
    ui::{self, Empty, Look as _},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Setup,
    Handout,
    Quiz,
}

impl Tab {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "setup" => Some(Self::Setup),
            "handout" => Some(Self::Handout),
            "quiz" => Some(Self::Quiz),
            _ => None,
        }
    }
}

type Loaded = (marginalia_client::Result<CourseDetail>, marginalia_client::Result<ExamDetail>);

pub struct ExamPage {
    course_id: String,
    exam_id: String,
    tab: Option<Tab>,
    owner: Option<Owner>,
    course: Option<CourseDetail>,
    detail: Option<Result<ExamDetail, String>>,
    pub setup: Option<Entity<Setup>>,
    handout: Option<Entity<Handout>>,
    pub quiz: Option<Entity<QuizView>>,
    loading: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl ExamPage {
    pub fn new(
        course_id: String,
        exam_id: String,
        tab: Option<Tab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            // The language is a setting.
            cx.observe(&session(cx), |_, _, cx| cx.notify()),
            cx.subscribe_in(&session(cx), window, |page: &mut Self, _, event, window, cx| {
                if let session::Event::Job(job) = event
                    && job.course == page.course_id
                    && job.state.finished()
                {
                    page.load(window, cx);
                }
            }),
        ];
        let mut page = Self {
            course_id,
            exam_id,
            tab,
            owner: None,
            course: None,
            detail: None,
            setup: None,
            handout: None,
            quiz: None,
            loading: None,
            _subscriptions: subscriptions,
        };
        page.load(window, cx);
        page
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let (course, exam) = (self.course_id.clone(), self.exam_id.clone());
        let folder = session(cx).read(cx).folder().to_owned();
        let work = async move { tokio::join!(client.course(&course), client.exam(&course, &exam)) };
        self.loading =
            Some(net::load(window, cx, work, move |page: &mut Self, (course, detail): Loaded, window, cx| {
                match course.and_then(|course| detail.map(|detail| (course, detail))) {
                    Ok((course, detail)) => {
                        images::loaded(&course.info, cx);
                        page.owner = Owner::new(folder, detail.exam.uid.clone());
                        let first = page.course.is_none();
                        let tab = page.tab.unwrap_or(if detail.handout.is_empty() { Tab::Setup } else { Tab::Handout });
                        if let Some(setup) = &page.setup {
                            setup.update(cx, |setup, cx| setup.refresh(detail.clone(), cx));
                        }
                        if let Some(handout) = &page.handout {
                            handout.update(cx, |handout, cx| handout.refresh(window, cx));
                        }
                        page.course = Some(course);
                        page.detail = Some(Ok(detail));
                        page.take_settings(cx);
                        if first {
                            page.open(tab, window, cx);
                        }
                    }
                    // What is on screen stays usable when only a refresh failed.
                    Err(error) if page.course.is_none() => page.detail = Some(Err(error.to_string())),
                    Err(error) => log::warn!("could not reload the exam: {error}"),
                }
            }));
    }

    /// The time limit changes in the setup, saved or not, and shows in the mock exam.
    fn take_settings(&mut self, cx: &mut Context<Self>) {
        let (Some(setup), Some(Ok(detail))) = (&self.setup, &mut self.detail) else {
            return;
        };
        let options = setup.read(cx).options();
        if detail.exam.options != *options {
            detail.exam.options = options.clone();
        }
        let minutes = options.minutes;
        if let Some(quiz) = &self.quiz {
            quiz.update(cx, |quiz, cx| quiz.set_limit(minutes, cx));
        }
    }

    fn open(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(course), Some(Ok(detail))) = (self.course.clone(), self.detail.clone()) else {
            return;
        };
        let (id, owner) = (self.course_id.clone(), self.owner.clone());
        self.tab = Some(tab);
        match tab {
            Tab::Setup if self.setup.is_none() => {
                let setup = cx.new(|cx| Setup::new(id, course, detail, window, cx));
                self._subscriptions.push(cx.observe(&setup, |page, _, cx| page.take_settings(cx)));
                self.setup = Some(setup);
            }
            Tab::Handout if self.handout.is_none() => {
                self.handout = Some(cx.new(|cx| Handout::new(id, owner, course, detail, window, cx)));
            }
            // The answers so far are kept in the settings, so this only picks up regenerated questions.
            Tab::Quiz if self.quiz.as_ref().is_some_and(|quiz| quiz.read(cx).submitting()) => {}
            Tab::Quiz => self.quiz = Some(cx.new(|cx| QuizView::new(id, owner, detail, window, cx))),
            _ => {}
        }
        cx.notify();
    }

    pub fn crumbs(&self, cx: &App) -> Vec<Crumb> {
        let course = self.course.as_ref().map_or("課程".into(), |course| course.info.title.clone().into());
        let exam = match &self.detail {
            Some(Ok(detail)) => detail.exam.title.clone().into(),
            _ => strings(cx).exam_prep.into(),
        };
        vec![Crumb { label: course, to: Some(Route::Course(self.course_id.clone())) }, Crumb { label: exam, to: None }]
    }

    pub fn actions(&self, cx: &App) -> Vec<AnyElement> {
        let language = ui::ghost("language", strings(cx).language).icon(Icon::new(IconName::Languages));
        vec![
            language
                .on_click(|_, _, cx| configure(cx, |settings| settings.english_exams = !settings.english_exams))
                .into_any_element(),
        ]
    }

    pub fn route(&self) -> Route {
        Route::Exam { course: self.course_id.clone(), exam: self.exam_id.clone(), tab: self.tab }
    }

    #[cfg(test)]
    pub fn section_editor(&self, cx: &App) -> Option<Entity<crate::editor::NoteEditor>> {
        self.handout.as_ref()?.read(cx).open_editor()
    }

    pub fn unsaved(&self, cx: &App) -> bool {
        self.handout.as_ref().is_some_and(|handout| handout.read(cx).unsaved(cx))
            || self.setup.as_ref().is_some_and(|setup| setup.read(cx).unsaved())
    }

    pub fn unsaved_text(&self, cx: &App) -> &'static str {
        if self.handout.as_ref().is_some_and(|handout| handout.read(cx).unsaved(cx)) {
            "離開這份講義前，要先儲存剛剛的修改嗎？"
        } else {
            "離開前，要先儲存剛剛改的設定嗎？"
        }
    }

    pub fn discard(&self, window: &mut Window, cx: &mut App) {
        if let Some(handout) = &self.handout {
            handout.update(cx, |handout, cx| handout.discard(window, cx));
        }
        if let Some(setup) = &self.setup {
            setup.update(cx, |setup, cx| setup.discard(cx));
        }
    }

    pub fn reopen_draft(&self, window: &mut Window, cx: &mut App) {
        if let Some(handout) = &self.handout {
            handout.update(cx, |handout, cx| handout.reopen_draft(window, cx));
        }
    }

    pub fn save(&self, window: &mut Window, cx: &mut App) -> Task<bool> {
        let handout = self.handout.as_ref().filter(|handout| handout.read(cx).unsaved(cx)).cloned();
        let handout = handout.map(|handout| handout.update(cx, |handout, cx| handout.save(window, cx)));
        let setup = self.setup.as_ref().filter(|setup| setup.read(cx).unsaved()).cloned();
        let setup = setup.map(|setup| setup.update(cx, |setup, cx| setup.save_before_leaving(window, cx)));
        cx.spawn(async move |_| {
            let mut saved = true;
            for task in [handout, setup].into_iter().flatten() {
                saved &= task.await;
            }
            saved
        })
    }
}

impl Render for ExamPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, s) = (*tokens(cx), strings(cx));
        let page = div().flex().flex_col().size_full().min_h_0();
        match &self.detail {
            None => return page.child(ui::loading(s.loading, cx)),
            Some(Err(error)) => {
                let back = Route::Course(self.course_id.clone());
                let back = ui::outline("back-to-course", s.back_to_course)
                    .on_click(move |_, window, cx| shell::go(back.clone(), window, cx));
                return page.child(Empty::failed(s.not_found, error.clone()).action(back).render(cx));
            }
            Some(Ok(_)) => {}
        }
        let tabs = [(Tab::Setup, s.tab_setup), (Tab::Handout, s.tab_handout), (Tab::Quiz, s.tab_quiz)];
        let tabs = tabs.into_iter().enumerate().map(|(n, (tab, label))| {
            let chosen = self.tab == Some(tab);
            ui::pressable(
                ("tab", n),
                label,
                cx,
                cx.listener(move |page, _, window, cx| {
                    if page.tab != Some(tab) {
                        page.open(tab, window, cx);
                    }
                }),
            )
            .aria_selected(chosen)
            .mb(px(-1.))
            .border_b_2()
            .border_color(if chosen { t.brand } else { gpui_kit::transparent_black() })
            .px_3()
            .py_2p5()
            .font_px(13.5)
            .map(|tab| if chosen { tab.medium() } else { tab.quiet(cx).hover(|style| style.text_color(t.foreground)) })
            .child(label)
        });
        let body = match self.tab {
            Some(Tab::Setup) => self.setup.clone().map(IntoElement::into_any_element),
            Some(Tab::Handout) => self.handout.clone().map(IntoElement::into_any_element),
            Some(Tab::Quiz) => self.quiz.clone().map(IntoElement::into_any_element),
            None => None,
        };
        page.child(div().flex().flex_shrink_0().gap_1().px_6().border_b_1().border_color(t.hairline).children(tabs))
            .child(div().flex().flex_col().flex_1().min_h_0().children(body))
    }
}
