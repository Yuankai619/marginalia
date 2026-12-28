//! The mock exam: answer like an online test, then check it to see mistakes, solutions and the agent's grading
//! (apps/web/src/components/exam/Quiz.tsx).

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _, IntoElement,
    ListAlignment, ListOffset, ListState, ParentElement as _, Render, SharedString, Styled as _, Subscription, Task,
    TestSupportExt as _, Window,
    assets::IconName,
    component::{
        Disableable as _, Icon, Selectable as _, Sizable as _,
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        menu::{DropdownMenu as _, PopupMenuItem},
        popover::Popover,
    },
    div, list,
    prelude::*,
    px,
};
use marginalia_client::{
    Answer, Answers, Attempt, AttemptSummary, ExamDetail, GradeRequest, Grading, Question, QuestionType, Quiz,
    ResultStatus, Submission,
};
use marginalia_core::images::ImageSource;

use super::GoSetup;
use crate::{
    accounts, clock,
    markdown::{Kind, Markdown},
    net,
    session::{self, Owner, Working, client, configure, session, settings, strings},
    settings::Draft,
    theme::tokens,
    ui::{self, Empty, Look as _},
};

/// A question with everything needed to show and answer it.
struct Card {
    /// In the whole exam, also while only mistakes are shown.
    number: usize,
    question: Question,
    prompt: Entity<Markdown>,
    options: Vec<Entity<Markdown>>,
    solution: Option<Entity<Markdown>>,
    blanks: Vec<Entity<InputState>>,
    /// The first option of a choice question, for jumping to it.
    first: FocusHandle,
    /// The written answer, or its rewrite while reviewing.
    text: Option<Entity<TextareaState>>,
    _subscriptions: Vec<Subscription>,
}

pub struct QuizView {
    course_id: String,
    exam_id: String,
    /// Seconds.
    limit: i64,
    /// Names the exam for its answers; `None`: they cannot be kept.
    key: Option<String>,
    /// The inner `None` is an exam without questions.
    quiz: Option<Result<Option<Quiz>, String>>,
    draft: Draft,
    attempt: Option<Attempt>,
    history: Vec<AttemptSummary>,
    cards: Vec<Card>,
    list: ListState,
    only_wrong: bool,
    /// The questions were regenerated after this page loaded them: the backend would refuse the answers.
    outdated: bool,
    /// Gradings whose answer is unfolded.
    unfolded: HashSet<String>,
    grading: HashMap<String, Task<()>>,
    submitting: bool,
    /// Lets a test decide when the answer to a submission arrives.
    #[cfg(test)]
    pub answer_after: Option<tokio::sync::oneshot::Receiver<()>>,
    loading: Option<Task<()>>,
    ticking: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<GoSetup> for QuizView {}

type Loaded = (marginalia_client::Result<Option<Quiz>>, marginalia_client::Result<Vec<AttemptSummary>>);

impl QuizView {
    pub fn new(
        course_id: String,
        owner: Option<Owner>,
        detail: ExamDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            course_id,
            key: owner.map(|exam| exam.key("exam/", "")),
            exam_id: detail.exam.id,
            limit: seconds(detail.exam.options.minutes),
            quiz: None,
            draft: Draft::default(),
            attempt: None,
            history: Vec::new(),
            cards: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(800.)),
            only_wrong: false,
            outdated: false,
            unfolded: HashSet::new(),
            grading: HashMap::new(),
            submitting: false,
            #[cfg(test)]
            answer_after: None,
            loading: None,
            ticking: None,
            _subscriptions: vec![
                cx.observe(&session(cx), |_, _, cx| cx.notify()),
                cx.subscribe_in(&session(cx), window, |view, _, event, window, cx| {
                    if let session::Event::HandedIn { key, from, sent, attempt } = event {
                        let own = *from == cx.entity_id();
                        if own || key.is_some() && *key == view.key {
                            view.handed_in(own, sent, attempt, window, cx);
                        }
                    }
                }),
                cx.observe(&accounts::accounts(cx), |_, _, cx| cx.notify()),
            ],
        };
        view.load(window, cx);
        view
    }

    pub fn submitting(&self) -> bool {
        self.submitting
    }

    pub fn set_limit(&mut self, minutes: Option<u32>, cx: &mut Context<Self>) {
        if self.limit != seconds(minutes) {
            self.limit = seconds(minutes);
            cx.notify();
        }
    }

    /// The exam page heard which questions there are now. With nothing answered yet, just show those.
    pub fn check(&mut self, hash: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let shown = match &self.quiz {
            Some(Ok(quiz)) => quiz.as_ref().map(|quiz| quiz.hash.as_str()),
            _ => return,
        };
        if shown == hash || hash.is_none() || self.submitting {
            return;
        }
        if self.answered() == 0 && self.attempt.is_none() {
            return self.load(window, cx);
        }
        self.outdated = true;
        self.list.remeasure();
        cx.notify();
    }

    #[cfg(test)]
    pub fn attempts(&self) -> usize {
        self.history.len()
    }

    #[cfg(test)]
    pub fn paper(&self) -> (&Draft, i64) {
        (&self.draft, self.limit)
    }

    /// An empty paper.
    fn fresh(quiz: &str) -> Draft {
        Draft { quiz: quiz.to_owned(), started_at: clock::now_iso(), ..Draft::default() }
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        self.quiz = None;
        self.attempt = None;
        self.outdated = false;
        let (course, exam) = (self.course_id.clone(), self.exam_id.clone());
        let work = async move { tokio::join!(client.quiz(&course, &exam), client.attempts(&course, &exam)) };
        self.loading = Some(net::load(window, cx, work, |view: &mut Self, (quiz, history): Loaded, window, cx| {
            view.history = history.unwrap_or_default();
            if let Ok(Some(quiz)) = &quiz {
                let kept = view.key.as_ref().and_then(|key| settings(cx).drafts.get(key));
                let kept = kept.filter(|draft| draft.quiz == quiz.hash).cloned();
                view.draft = kept.unwrap_or_else(|| Self::fresh(&quiz.hash));
            }
            view.quiz = Some(quiz.map_err(|error| error.to_string()));
            view.deal(window, cx);
            view.tick(cx);
        }));
        cx.notify();
    }

    fn quiz(&self) -> Option<&Quiz> {
        self.quiz.as_ref()?.as_ref().ok()?.as_ref()
    }

    /// A past attempt shows the questions it answered: regenerated quizzes reuse the ids q1, q2, ….
    fn questions(&self) -> &[Question] {
        let Some(quiz) = self.quiz() else { return &[] };
        match &self.attempt {
            Some(Attempt { questions: Some(questions), .. }) => questions,
            Some(attempt) if attempt.quiz_hash != quiz.hash => &[],
            _ => &quiz.questions,
        }
    }

    /// Makes the cards for what is to be shown now.
    fn deal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let images = ImageSource::Handout { course: self.course_id.clone(), exam: self.exam_id.clone() };
        let questions = self.questions().to_vec();
        let wrong = |question: &Question| {
            self.attempt.as_ref().is_some_and(|attempt| {
                attempt.results.get(&question.id).is_none_or(|result| result.status != ResultStatus::Correct)
            })
        };
        let shown: Vec<_> =
            questions.into_iter().enumerate().filter(|(_, question)| !self.only_wrong || wrong(question)).collect();
        self.cards =
            shown.into_iter().map(|(index, question)| self.card(index + 1, question, &images, window, cx)).collect();
        // The heading, the cards.
        self.list.reset(self.cards.len() + 1);
        cx.notify();
    }

    fn card(
        &self,
        number: usize,
        question: Question,
        images: &ImageSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Card {
        let markdown =
            |text: String, kind, cx: &mut Context<Self>| cx.new(|_| Markdown::new(kind, text).images(images.clone()));
        let prompt =
            if question.kind == QuestionType::Fill { show_blanks(&question.prompt) } else { question.prompt.clone() };
        let review = self.attempt.is_some();
        let answer = self.answers().get(&question.id).cloned();
        let mut subscriptions = Vec::new();
        let mut blanks = Vec::new();
        if question.kind == QuestionType::Fill && !review {
            for index in 0..question.blanks.len() {
                let value = answer.as_ref().and_then(|answer| answer.list().get(index)).cloned().unwrap_or_default();
                let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
                let id = question.id.clone();
                subscriptions.push(cx.subscribe(&input, move |view, _, event, cx| {
                    if let InputEvent::Change = event {
                        view.blanks_changed(&id, cx);
                    }
                }));
                blanks.push(input);
            }
        }
        let text = question.kind.subjective().then(|| {
            let latest = self
                .attempt
                .as_ref()
                .and_then(|attempt| attempt.gradings.get(&question.id)?.last())
                .map(|grading| &grading.answer);
            let value = latest
                .cloned()
                .unwrap_or_else(|| answer.as_ref().map(|answer| answer.text().to_owned()).unwrap_or_default());
            let rows = match question.kind {
                _ if review => 6,
                QuestionType::Essay => 9,
                QuestionType::Calc => 7,
                _ => 5,
            };
            let placeholder = strings(cx).answer_placeholder;
            let input =
                cx.new(|cx| TextareaState::new(window, cx).rows(rows).placeholder(placeholder).default_value(value));
            let id = question.id.clone();
            subscriptions.push(cx.subscribe(&input, move |view: &mut Self, input, event, cx| {
                if let InputEvent::Change = event {
                    if view.attempt.is_none() {
                        let text = input.read(cx).value().to_string();
                        view.answer(id.clone(), Answer::Text(text), cx);
                    }
                    cx.notify();
                }
            }));
            input
        });
        Card {
            first: cx.focus_handle().tab_stop(true),
            number,
            prompt: markdown(prompt, Kind::Note, cx),
            options: question.options.iter().map(|option| markdown(option.text.clone(), Kind::Chat, cx)).collect(),
            solution: (review && !question.solution.trim().is_empty())
                .then(|| markdown(question.solution.clone(), Kind::Note, cx)),
            blanks,
            text,
            question,
            _subscriptions: subscriptions,
        }
    }

    fn answers(&self) -> &Answers {
        self.attempt.as_ref().map_or(&self.draft.answers, |attempt| &attempt.answers)
    }

    fn blanks_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(card) = self.cards.iter().find(|card| card.question.id == id) else {
            return;
        };
        let values = card.blanks.iter().map(|input| input.read(cx).value().to_string()).collect();
        self.answer(id.to_owned(), Answer::List(values), cx);
    }

    fn answer(&mut self, id: String, answer: Answer, cx: &mut Context<Self>) {
        self.draft.answers.insert(id, answer);
        self.keep_draft(cx);
    }

    fn keep_draft(&self, cx: &mut Context<Self>) {
        if let Some(key) = self.key.clone() {
            configure(cx, |settings| drop(settings.drafts.insert(key, self.draft.clone())));
        }
        cx.notify();
    }

    fn choose(&mut self, question: &Question, option: &str, cx: &mut Context<Self>) {
        let picked = self.draft.answers.get(&question.id).map(|answer| answer.list().to_vec()).unwrap_or_default();
        self.answer(question.id.clone(), Answer::List(pick(picked, option, question.multiple)), cx);
    }

    fn done(&self, question: &Question) -> bool {
        self.draft.answers.get(&question.id).is_some_and(|answer| !answer.is_blank())
    }

    /// How many questions on the paper have an answer, also while an attempt is on screen.
    fn answered(&self) -> usize {
        self.quiz().map_or(0, |quiz| quiz.questions.iter().filter(|question| self.done(question)).count())
    }

    /// Brings a question to the top, ready to be answered.
    fn jump(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.cards.get(index) else { return };
        // The heading is the first row.
        self.list.scroll_to(ListOffset { item_ix: index + 1, offset_in_item: px(0.) });
        let field = card.blanks.first().map(|blank| blank.read(cx).focus_handle(cx));
        let field = field.or_else(|| card.text.as_ref().map(|text| text.read(cx).focus_handle(cx)));
        field.unwrap_or_else(|| card.first.clone()).focus(window, cx);
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let missing = self.questions().len() - self.answered();
        if missing == 0 {
            return self.submit_now(window, cx);
        }
        let s = strings(cx);
        let view = cx.entity();
        let ask = s.submit_confirm(missing);
        ui::confirm_or(ask, "", s.submit_anyway, s.back_to_answering, window, cx, move |window, cx| {
            view.update(cx, |view, cx| view.submit_now(window, cx));
        });
    }

    fn submit_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx).filter(|_| !self.submitting) else {
            return;
        };
        let (course, exam) = (self.course_id.clone(), self.exam_id.clone());
        let submission = Submission {
            quiz_hash: self.draft.quiz.clone(),
            answers: self.draft.answers.clone(),
            started_at: self.draft.started_at.clone(),
            duration_sec: clock::seconds_since(&self.draft.started_at),
        };
        // Leaving the page keeps the request going: the backend may have taken the answers already.
        let request = net::send(async move { client.submit_attempt(&course, &exam, &submission).await });
        self.submitting = true;
        let (key, from, sent) = (self.key.clone(), cx.entity_id(), self.draft.clone());
        let refused =
            |view: &mut Self, error: marginalia_client::Error, window: &mut Window, cx: &mut Context<Self>| {
                view.submitting = false;
                match error {
                    error if error.status() == Some(409) => {
                        view.outdated = true;
                        view.list.scroll_to(Default::default());
                    }
                    error => ui::notify_error(strings(cx).submit_failed, error, window, cx),
                }
                cx.notify();
            };
        #[cfg(test)]
        let wait = self.answer_after.take();
        cx.spawn_in(window, async move |view, cx| {
            let result = request.await;
            #[cfg(test)]
            if let Some(wait) = wait {
                let _ = wait.await;
            }
            let _ = match result {
                Ok(attempt) => cx.update(|_, cx| {
                    configure(cx, |settings| {
                        // Only what was handed in: something else may have been answered since.
                        settings.drafts.retain(|name, draft| Some(name) != key.as_ref() || !same_paper(draft, &sent));
                    });
                    session(cx).update(cx, |_, cx| cx.emit(session::Event::HandedIn { key, from, sent, attempt }));
                }),
                Err(error) => view.update_in(cx, |view, window, cx| refused(view, error, window, cx)),
            };
        })
        .detach();
        cx.notify();
    }

    /// `own`: on this page, and not on one of the same exam that was left since.
    fn handed_in(&mut self, own: bool, sent: &Draft, attempt: &Attempt, window: &mut Window, cx: &mut Context<Self>) {
        self.submitting &= !own;
        self.history.retain(|item| item.id != attempt.id);
        self.history.insert(0, AttemptSummary::from(attempt));
        if same_paper(&self.draft, sent) {
            // The next try starts from an empty paper, without a clock.
            self.draft = Self::fresh(&self.draft.quiz);
            self.tick(cx);
            if own {
                self.review(attempt.clone(), window, cx);
            } else if self.attempt.is_none() {
                self.deal(window, cx);
            }
        } else if self.answered() > 0 {
            // Answered on since: that is the next try, from now on.
            self.draft.started_at = clock::now_iso();
            self.keep_draft(cx);
            ui::notify_done(strings(cx).answers_stay, window, cx);
        }
        cx.notify();
    }

    fn review(&mut self, attempt: Attempt, window: &mut Window, cx: &mut Context<Self>) {
        self.attempt = Some(attempt);
        self.only_wrong = false;
        self.deal(window, cx);
    }

    fn open_attempt(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = client(cx) else { return };
        let (course, exam) = (self.course_id.clone(), self.exam_id.clone());
        let request = async move { client.attempt(&course, &exam, &id).await };
        self.loading = Some(net::load(window, cx, request, |view: &mut Self, attempt, window, cx| match attempt {
            Ok(attempt) => view.review(attempt, window, cx),
            Err(error) => ui::notify_error(strings(cx).attempt_failed, error, window, cx),
        }));
    }

    /// Back to the paper, with whatever was answered on it.
    fn answer_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.attempt = None;
        self.only_wrong = false;
        if self.answered() == 0 {
            if self.outdated {
                return self.load(window, cx);
            }
            self.draft = Self::fresh(&self.draft.quiz);
            self.tick(cx);
        }
        self.deal(window, cx);
    }

    /// Redraws every second while the clock is shown.
    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticking = self.draft.timer.then(|| {
            cx.spawn(async move |view, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if view.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            })
        });
    }

    fn grade(&mut self, question: String, answer: String, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(chosen), Some(attempt)) = (client(cx), accounts::chosen(cx), &self.attempt) else {
            return;
        };
        if self.grading.contains_key(&question) {
            return;
        }
        let (course, exam, attempt) = (self.course_id.clone(), self.exam_id.clone(), attempt.id.clone());
        let request = GradeRequest {
            question: question.clone(),
            answer,
            account: chosen.account.id,
            model: Some(chosen.model.id),
            effort: Some(chosen.effort).filter(|effort| !effort.is_empty()),
        };
        // Leaving the page keeps the request going: it is paid for, and the backend stores the result.
        let request = net::send(async move { client.grade(&course, &exam, &attempt, &request).await });
        let working = Working::start("助教批改", cx);
        let key = question.clone();
        let (sender, graded) = tokio::sync::oneshot::channel();
        cx.spawn(async move |_, cx| {
            let result = request.await;
            cx.update(|cx| working.finish(cx));
            let _ = sender.send(result);
        })
        .detach();
        let task = cx.spawn_in(window, async move |view, cx| {
            let Ok(result) = graded.await else { return };
            let _ = view.update_in(cx, |view, window, cx| {
                view.grading.remove(&key);
                match result {
                    Ok(attempt) => {
                        if let Some(item) = view.history.iter_mut().find(|item| item.id == attempt.id) {
                            *item = AttemptSummary::from(&attempt);
                        }
                        // Another attempt may have been opened meanwhile.
                        if view.attempt.as_ref().is_some_and(|shown| shown.id == attempt.id) {
                            view.attempt = Some(attempt);
                            view.list.remeasure();
                        }
                    }
                    Err(error) => ui::notify_error(strings(cx).grade_failed, error, window, cx),
                }
                cx.notify();
            });
        });
        self.grading.insert(question, task);
        cx.notify();
    }

    /// The attempt answered questions that no longer exist and were not kept with it.
    fn stale(&self) -> bool {
        let (Some(attempt), Some(quiz)) = (&self.attempt, self.quiz()) else {
            return false;
        };
        attempt.questions.is_none() && attempt.quiz_hash != quiz.hash
    }

    fn heading(&self, cx: &mut Context<Self>) -> AnyElement {
        let (t, s) = (*tokens(cx), strings(cx));
        let outdated = (self.outdated && self.attempt.is_none()).then(|| {
            ui::notice(cx).child(div().flex_1().min_w_0().child(s.quiz_outdated)).child(
                ui::primary("reload-quiz", s.reload_quiz)
                    .small()
                    .icon(Icon::new(IconName::RotateCcw))
                    .on_click(cx.listener(|view, _, window, cx| view.load(window, cx))),
            )
        });
        let questions = self.questions();
        let Some(attempt) = &self.attempt else {
            let points: f64 = questions.iter().map(|question| question.points).sum();
            let row = div()
                .flex()
                .items_center()
                .gap_4()
                .font_px(12.5)
                .quiet(cx)
                .child(s.questions(questions.len()))
                .child(s.points(points));
            let row = row.child(div().flex_1()).when(!self.history.is_empty(), |row| row.child(self.past(cx)));
            let unkept = self.key.is_none().then(|| ui::notice(cx).child(s.answers_unkept));
            return div().children(outdated).children(unkept).child(row).into_any_element();
        };
        let count = |status| {
            questions
                .iter()
                .filter(|question| attempt.results.get(&question.id).is_some_and(|r| r.status == status))
                .count()
        };
        let statuses = [
            ResultStatus::Correct,
            ResultStatus::Partial,
            ResultStatus::Incorrect,
            ResultStatus::Blank,
            ResultStatus::Pending,
        ];
        let tags = statuses
            .into_iter()
            .filter(|&status| count(status) > 0)
            .map(|status| ui::tag(format!("{} {}", s.status(status), count(status)), tone(status, cx), cx));
        div()
            .card(cx)
            .p_5()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap_4()
                    .child(
                        div().child(div().font_px(12.5).quiet(cx).child(s.score)).child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap_1p5()
                                .child(div().font_px(30.).strong().child(attempt.score.to_string()))
                                .child(div().font_px(16.).quiet(cx).child(format!("/ {}", attempt.max_score))),
                        ),
                    )
                    .child(div().flex().flex_wrap().gap_1p5().pb_1p5().children(tags))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(ui::outline("only-wrong", s.only_wrong).small().selected(self.only_wrong).on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.only_wrong = !view.only_wrong;
                                    view.deal(window, cx);
                                }),
                            ))
                            .child(
                                ui::outline("retry", if self.answered() > 0 { s.back_to_answering } else { s.retry })
                                    .small()
                                    .icon(Icon::new(IconName::RotateCcw))
                                    .on_click(cx.listener(|view, _, window, cx| view.answer_again(window, cx))),
                            ),
                    ),
            )
            .when(count(ResultStatus::Pending) > 0, |card| {
                card.child(div().mt_3().font_px(12.5).quiet(cx).child(s.pending_note))
            })
            .when(self.stale(), |card| {
                card.child(div().mt_3().font_px(12.5).text_color(t.warning).child(s.quiz_changed))
            })
            .into_any_element()
    }

    fn past(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = strings(cx);
        let (view, history) = (cx.entity(), self.history.clone());
        ui::ghost("history", format!("{} ({})", s.history, history.len()))
            .small()
            .icon(Icon::new(IconName::RotateCcwClock))
            .dropdown_menu(move |menu, _, _| {
                history.iter().fold(menu, |menu, item| {
                    let (view, id) = (view.clone(), item.id.clone());
                    let at = clock::date_time(&item.submitted_at).unwrap_or_default();
                    menu.item(PopupMenuItem::new(format!("{at}　　{} / {}", item.score, item.max_score)).on_click(
                        move |_, window, cx| {
                            view.update(cx, |view, cx| view.open_attempt(id.clone(), window, cx));
                        },
                    ))
                })
            })
    }

    fn question(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let (t, s) = (*tokens(cx), strings(cx));
        let question = &card.question;
        let result = self.attempt.as_ref().and_then(|attempt| attempt.results.get(&question.id));
        let past = question.origin == "past";
        let points = match result.and_then(|result| result.score) {
            Some(score) => format!("{score} / {}", s.points(question.points)),
            None => s.points(question.points),
        };
        let header = div()
            .flex()
            .items_center()
            .gap_1p5()
            .mb_2p5()
            .child(div().mr_1().font_px(14.).strong().child(format!("{}.", card.number)))
            .child(ui::tag(s.type_name(question.kind), t.muted_foreground, cx))
            .when(past, |header| header.child(ui::tag(s.past_tag, t.warning, cx)))
            .child(div().flex_1().min_w_0().truncate().ml_1().font_px(12.).quiet(cx).children(question.topic.clone()))
            .children(result.map(|result| {
                let color = tone(result.status, cx);
                let mark = match result.status {
                    ResultStatus::Correct => Some(IconName::CircleCheck),
                    ResultStatus::Incorrect => Some(IconName::CircleX),
                    _ => None,
                };
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(mark.map(|mark| Icon::new(mark).size(px(14.)).text_color(color)))
                    .child(ui::tag(s.status(result.status), color, cx))
            }))
            .child(div().flex_shrink_0().font_px(12.).quiet(cx).child(points));
        div()
            .card(cx)
            .border_color(match result.map(|result| result.status) {
                Some(ResultStatus::Incorrect | ResultStatus::Blank) => t.danger.opacity(0.4),
                Some(ResultStatus::Partial) => t.warning.opacity(0.5),
                _ => t.border,
            })
            .p_5()
            .child(header)
            .child(card.prompt.clone())
            .child(div().mt_3().child(self.answer_input(card, cx)))
            .children(self.attempt.as_ref().map(|attempt| self.solution(card, attempt, cx)))
            .into_any_element()
    }

    fn answer_input(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let (t, s) = (*tokens(cx), strings(cx));
        let question = &card.question;
        let review = self.attempt.is_some();
        let answer = self.answers().get(&question.id);
        match question.kind {
            QuestionType::Choice => {
                let picked = answer.map(Answer::list).unwrap_or_default();
                let options = question.options.iter().zip(&card.options).enumerate().map(|(n, (option, text))| {
                    let chosen = picked.contains(&option.id);
                    let right = review && question.answer.contains(&option.id);
                    let color = match () {
                        () if right => t.success,
                        () if review && chosen => t.danger,
                        () => t.brand,
                    };
                    let verdict = (right || review && chosen).then(|| {
                        let text = if right { s.correct_answer } else { s.your_pick };
                        div().flex_shrink_0().font_px(12.).medium().line_height(px(25.)).text_color(color).child(text)
                    });
                    let mark = div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .mt(px(5.))
                        .size(px(15.))
                        .map(|mark| if question.multiple { mark.rounded(px(4.)) } else { mark.rounded_full() })
                        .border_1()
                        .border_color(if chosen { color } else { t.muted_foreground })
                        .when(chosen, |mark| {
                            mark.bg(color).child(if question.multiple {
                                Icon::new(IconName::Check)
                                    .size(px(11.))
                                    .text_color(t.brand_foreground)
                                    .into_any_element()
                            } else {
                                div().size(px(5.)).rounded_full().bg(t.brand_foreground).into_any_element()
                            })
                        });
                    let id = SharedString::from(format!("option-{}-{n}", question.id));
                    let label = format!("{}. {}", option.id, option.text);
                    let row = if review {
                        div().id(id).test_support()
                    } else {
                        let (question, option) = (question.clone(), option.id.clone());
                        ui::pressable(
                            id,
                            label,
                            cx,
                            cx.listener(move |view, _, _, cx| view.choose(&question, &option, cx)),
                        )
                        .role(if card.question.multiple {
                            gpui_kit::Role::CheckBox
                        } else {
                            gpui_kit::Role::RadioButton
                        })
                        .aria_selected(chosen)
                        .when(n == 0, |row| row.track_focus(&card.first))
                        .when(!chosen, |row| row.hover(|style| style.bg(t.muted)))
                    };
                    row.flex()
                        .items_start()
                        .gap_2p5()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if chosen || right { color } else { t.border })
                        .when(chosen || right, |row| row.bg(if review { color.opacity(0.09) } else { t.brand_soft }))
                        .px_3()
                        .py_2()
                        .child(mark)
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_px(14.)
                                .medium()
                                .line_height(px(25.))
                                .child(format!("{}.", option.id)),
                        )
                        .child(div().flex_1().min_w_0().child(text.clone()))
                        .children(verdict)
                });
                let options: Vec<_> = options.collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .when(question.multiple, |list| list.child(div().font_px(12.).quiet(cx).child(s.choice_multiple)))
                    .children(options)
                    .into_any_element()
            }
            QuestionType::Fill => {
                let given = answer.map(Answer::list).unwrap_or_default();
                let blanks = (0..question.blanks.len()).map(|n| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .w(px(320.))
                        .child(div().w(px(28.)).flex_shrink_0().font_px(13.).medium().child(format!("({})", n + 1)))
                        .child(match card.blanks.get(n) {
                            Some(input) => div()
                                .flex_1()
                                .child(
                                    Input::new(input)
                                        .id(SharedString::from(format!("blank-{}-{n}", question.id)))
                                        .aria_label(format!("{} ({})", s.question_label(card.number), n + 1)),
                                )
                                .into_any_element(),
                            None => written(given.get(n).map(String::as_str).unwrap_or_default(), cx)
                                .flex_1()
                                .into_any_element(),
                        })
                });
                div().flex().flex_wrap().gap_x_4().gap_y_2().children(blanks).into_any_element()
            }
            _ if review => written(answer.map(Answer::text).unwrap_or_default(), cx).into_any_element(),
            _ => div()
                .children(
                    card.text
                        .as_ref()
                        .map(|input| Textarea::new(input).aria_label(s.question_label(card.number)).text_size(px(14.))),
                )
                .into_any_element(),
        }
    }

    fn solution(&self, card: &Card, attempt: &Attempt, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, s) = (*tokens(cx), strings(cx));
        let question = &card.question;
        let label = |text: &'static str| div().mb_1().font_px(12.5).medium().quiet(cx).child(text);
        let correct = (question.kind == QuestionType::Fill).then(|| {
            div()
                .flex()
                .gap_1()
                .font_px(13.5)
                .child(div().flex_shrink_0().medium().child(format!("{}：", s.correct_answer)))
                .child(div().flex_1().min_w_0().child(correct_answer(question)))
        });
        let solution = card.solution.clone().map(|solution| div().child(label(s.solution)).child(solution));
        let rubric = (!question.rubric.is_empty()).then(|| {
            div().child(label(s.rubric)).children(
                question.rubric.iter().map(|item| bullet(format!("{}（{}）", item.point, s.points(item.points)))),
            )
        });
        let grading = question.kind.subjective().then(|| self.gradings(card, attempt, cx));
        div()
            .mt_4()
            .pt_3()
            .border_t_1()
            .border_color(t.hairline)
            .flex()
            .flex_col()
            .gap_3()
            .children(correct)
            .children(solution)
            .children(rubric)
            .children(grading)
    }

    fn gradings(&self, card: &Card, attempt: &Attempt, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = strings(cx);
        let id = card.question.id.clone();
        let gradings = attempt.gradings.get(&id).map(Vec::as_slice).unwrap_or_default();
        let shown: Vec<_> = gradings
            .iter()
            .enumerate()
            .map(|(n, grading)| self.grading_card(grading, n + 1, cx).into_any_element())
            .collect();
        let box_ = div().flex().flex_col().gap_2().when(!shown.is_empty(), |list| {
            list.child(div().font_px(12.5).medium().quiet(cx).child(s.gradings)).children(shown)
        });
        if self.stale() {
            return box_;
        }
        let busy = self.grading.contains_key(&id);
        let text = card.text.as_ref().map(|text| text.read(cx).value().to_string()).unwrap_or_default();
        let empty = text.trim().is_empty();
        let asked = accounts::accounts(cx).read(cx).list.is_some();
        let menu = accounts::model_menu(busy, accounts::open_connect, cx);
        let again = !gradings.is_empty();
        box_.when(again, |list| {
            list.child(div().font_px(12.5).medium().child(s.rewrite))
                .children(card.text.as_ref().map(|text| Textarea::new(text).aria_label(s.rewrite).text_size(px(14.))))
        })
        .child(
            div().flex().items_center().gap_2().children(menu).child(div().flex_1()).child(
                ui::primary(
                    SharedString::from(format!("grade-{id}")),
                    match () {
                        _ if busy => s.grading,
                        _ if again => s.regrade,
                        _ => s.agent_grade,
                    },
                )
                .small()
                .loading(busy)
                .disabled(busy || empty || !asked)
                .on_click(cx.listener(move |view, _, window, cx| {
                    if accounts::chosen(cx).is_none() {
                        return accounts::open_connect(window, cx);
                    }
                    view.grade(id.clone(), text.clone(), window, cx)
                })),
            ),
        )
    }

    /// 「已作答 3 / 10」, which opens the numbers of all questions to jump to one.
    fn overview(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = strings(cx);
        let all = self.questions();
        let done: Vec<_> = all.iter().map(|question| self.done(question)).collect();
        let view = cx.entity().downgrade();
        Popover::new("questions")
            .anchor(Anchor::BottomLeft)
            .trigger(ui::outline("answered", s.answered(self.answered(), all.len())).small())
            .content(move |_, _, cx| {
                let (t, s, popover) = (*tokens(cx), strings(cx), cx.entity());
                let numbers = done.iter().enumerate().map(|(index, done)| {
                    let (view, popover) = (view.clone(), popover.clone());
                    ui::pressable(("go-to-question", index), s.question_state(index + 1, *done), cx, {
                        move |_, window, cx| {
                            popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                            // After the popover has given the focus back.
                            let view = view.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = view.update(cx, |view, cx| view.jump(index, window, cx));
                            });
                        }
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(32.))
                    .rounded(px(5.))
                    .border_1()
                    .font_px(12.5)
                    .map(|cell| match done {
                        true => cell.border_color(t.brand).bg(t.brand_soft).text_color(t.brand).medium(),
                        false => cell.border_color(t.border).hover(|style| style.bg(t.muted)),
                    })
                    .child((index + 1).to_string())
                });
                div().w(px(240.)).child(div().mb_2().font_px(12.5).medium().child(s.go_to_question)).child(
                    div()
                        .id("question-numbers")
                        .max_h(px(280.))
                        .overflow_y_scroll()
                        .child(div().grid().grid_cols(6).gap_1p5().children(numbers)),
                )
            })
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, s) = (*tokens(cx), strings(cx));
        let from = self.draft.timer_at.as_ref().unwrap_or(&self.draft.started_at);
        let left = self.limit - clock::seconds_since(from) as i64;
        let late = left < 0;
        div().flex_shrink_0().border_t_1().border_color(t.hairline).bg(t.background).child(
            div()
                .mx_auto()
                .w_full()
                .max_w(px(768.))
                .flex()
                .items_center()
                .gap_3()
                .px_6()
                .py_2p5()
                .child(self.overview(cx))
                .child(Checkbox::new("timer").label(s.timer).checked(self.draft.timer).on_change(cx.listener(
                    |view, on: &bool, _, cx| {
                        view.draft.timer = *on;
                        view.draft.timer_at = Some(clock::now_iso());
                        view.keep_draft(cx);
                        view.tick(cx);
                    },
                )))
                .when(self.draft.timer, |row| {
                    row.child(div().font_px(13.).medium().when(late, |text| text.text_color(t.danger)).child(format!(
                        "{} {}",
                        s.time_left,
                        countdown(left)
                    )))
                    .when(late, |row| row.child(div().font_px(12.).text_color(t.danger).child(s.time_up)))
                })
                .child(div().flex_1())
                .child(
                    ui::primary("submit-quiz", s.submit)
                        .loading(self.submitting)
                        .disabled(self.submitting || self.outdated)
                        .on_click(cx.listener(|view, _, window, cx| view.submit(window, cx))),
                ),
        )
    }
}

/// Whether the answers are the ones of `sent`; the clock may have been shown or hidden since.
fn same_paper(draft: &Draft, sent: &Draft) -> bool {
    (&draft.quiz, &draft.answers, &draft.started_at) == (&sent.quiz, &sent.answers, &sent.started_at)
}

fn tone(status: ResultStatus, cx: &App) -> gpui_kit::Hsla {
    let t = tokens(cx);
    match status {
        ResultStatus::Correct => t.success,
        ResultStatus::Partial => t.warning,
        ResultStatus::Incorrect => t.danger,
        ResultStatus::Blank => t.muted_foreground,
        ResultStatus::Pending => t.brand,
    }
}

/// An answer that can no longer be changed.
fn written(text: &str, cx: &App) -> gpui_kit::Div {
    let t = tokens(cx);
    let blank = text.trim().is_empty();
    div()
        .min_h(px(36.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.border)
        .bg(t.background)
        .px_3()
        .py_1p5()
        .font_px(14.)
        .when(blank, |cell| cell.quiet(cx))
        .child(if blank { strings(cx).status(ResultStatus::Blank).to_owned() } else { text.to_owned() })
}

fn bullet(text: String) -> gpui_kit::Div {
    div()
        .flex()
        .gap_2()
        .pl_2()
        .font_px(13.5)
        .child(div().flex_shrink_0().child("•"))
        .child(div().flex_1().min_w_0().child(text))
}

impl QuizView {
    fn grading_card(&self, grading: &Grading, n: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (id, open) = (grading.id.clone(), self.unfolded.contains(&grading.id));
        let (t, s) = (*tokens(cx), strings(cx));
        let label = |text: &'static str| div().mt_2().mb_1().font_px(12.).medium().quiet(cx).child(text);
        let issues = grading.issues.iter().map(|issue| {
            div()
                .rounded(px(6.))
                .bg(t.muted)
                .px_2p5()
                .py_2()
                .font_px(13.)
                .when(!issue.quote.is_empty(), |card| card.child(div().quiet(cx).child(format!("「{}」", issue.quote))))
                .child(div().child(issue.problem.clone()))
                .when(!issue.fix.is_empty(), |card| {
                    card.child(div().text_color(t.success).child(format!("{}：{}", s.fix, issue.fix)))
                })
        });
        div()
            .rounded(px(8.))
            .border_1()
            .border_color(t.border)
            .bg(t.background)
            .p_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_px(12.5)
                    .child(div().medium().child(s.grading_n(n)))
                    .child(ui::tag(s.status(grading.verdict), tone(grading.verdict, cx), cx))
                    .child(div().medium().child(format!("{} / {}", grading.score, grading.max_score)))
                    .child(div().flex_1())
                    .child(div().quiet(cx).children(clock::date_time(&grading.created_at))),
            )
            .when(!grading.summary.is_empty(), |card| {
                card.child(div().mt_2().font_px(13.5).child(grading.summary.clone()))
            })
            .when(!grading.issues.is_empty(), |card| {
                card.child(label(s.issues)).child(div().flex().flex_col().gap_1p5().children(issues))
            })
            .when(!grading.missing.is_empty(), |card| {
                card.child(label(s.missing)).children(grading.missing.iter().map(|item| bullet(item.clone())))
            })
            .child(
                div().mt_2().flex().child(
                    ui::ghost(SharedString::from(format!("answer-of-{id}")), s.your_answer)
                        .xsmall()
                        .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if !view.unfolded.remove(&id) {
                                view.unfolded.insert(id.clone());
                            }
                            view.list.remeasure();
                            cx.notify();
                        })),
                ),
            )
            .when(open, |card| card.child(div().mt_1().font_px(12.5).child(grading.answer.clone())))
    }
}

/// `{{n}}` blanks shown as numbered gaps; the inputs sit under the prompt.
fn show_blanks(prompt: &str) -> String {
    let mut out = String::new();
    let mut rest = prompt;
    while let Some(start) = rest.find("{{") {
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        match from[2..].split_once("}}") {
            Some((number, after)) if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) => {
                out.push_str(&format!(" **({number})** ＿＿＿ "));
                rest = after;
            }
            _ => {
                out.push_str("{{");
                rest = &from[2..];
            }
        }
    }
    out + rest
}

fn pick(mut picked: Vec<String>, option: &str, multiple: bool) -> Vec<String> {
    if !multiple {
        return vec![option.to_owned()];
    }
    match picked.iter().position(|id| id == option) {
        Some(at) => drop(picked.remove(at)),
        None => picked.push(option.to_owned()),
    }
    picked
}

fn correct_answer(question: &Question) -> String {
    match question.kind {
        QuestionType::Choice => question.answer.join("、"),
        QuestionType::Fill => {
            let blanks =
                question.blanks.iter().enumerate().map(|(n, accepted)| format!("({}) {}", n + 1, accepted.join(" / ")));
            blanks.collect::<Vec<_>>().join("　")
        }
        _ => String::new(),
    }
}

fn countdown(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (hours, minutes, seconds) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes:02}:{seconds:02}") }
}

impl Render for QuizView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = strings(cx);
        let page = div().flex().flex_col().size_full().min_h_0();
        match &self.quiz {
            None => return page.child(ui::loading(s.loading, cx)),
            Some(Err(error)) => {
                let again = ui::outline("retry-quiz", s.try_again)
                    .icon(IconName::RotateCw)
                    .on_click(cx.listener(|view, _, window, cx| view.load(window, cx)));
                return page.child(Empty::failed(s.quiz_failed, error.clone()).action(again).render(cx));
            }
            Some(Ok(None)) => {
                let setup = ui::primary("go-setup", s.go_setup).on_click(cx.listener(|_, _, _, cx| cx.emit(GoSetup)));
                return page.child(Empty::new(IconName::ClipboardList, s.no_quiz).action(setup).render(cx));
            }
            Some(Ok(Some(_))) => {}
        }
        let rows = cx.processor(|view: &mut Self, index: usize, _: &mut Window, cx: &mut Context<Self>| {
            let content = match index.checked_sub(1).and_then(|index| view.cards.get(index)) {
                Some(card) => view.question(card, cx),
                None => view.heading(cx),
            };
            let last = index == view.cards.len();
            let row = div().w_full().flex().justify_center().px_6().pt_4().when(last, |row| row.pb_8());
            row.child(div().w_full().max_w(px(720.)).child(content)).into_any_element()
        });
        page.child(list(self.list.clone(), rows).flex_1().w_full().min_h_0())
            .when(self.attempt.is_none(), |page| page.child(self.footer(cx)))
    }
}

/// A time limit; an hour unless it is set.
fn seconds(minutes: Option<u32>) -> i64 {
    i64::from(minutes.unwrap_or(60)) * 60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blanks_become_numbered_gaps() {
        assert_eq!(show_blanks("a {{1}} b {{2}}"), "a  **(1)** ＿＿＿  b  **(2)** ＿＿＿ ");
        assert_eq!(show_blanks("{{x}} {{ {{1"), "{{x}} {{ {{1");
    }

    #[test]
    fn picking_options() {
        let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        assert_eq!(pick(ids(&["A"]), "B", false), ids(&["B"]));
        assert_eq!(pick(ids(&["A"]), "B", true), ids(&["A", "B"]));
        assert_eq!(pick(ids(&["A", "B"]), "A", true), ids(&["B"]));
    }

    #[test]
    fn answers_are_written_out() {
        let fill = Question {
            kind: QuestionType::Fill,
            blanks: vec![vec!["a".into(), "b".into()], vec!["c".into()]],
            ..Default::default()
        };
        assert_eq!(correct_answer(&fill), "(1) a / b　(2) c");
    }

    #[test]
    fn the_clock_stops_at_zero() {
        assert_eq!((countdown(3725), countdown(65), countdown(-3)), ("1:02:05".into(), "01:05".into(), "00:00".into()));
    }
}
