//! The exam pages in Traditional Chinese and English (apps/web/src/lib/i18n.ts). Exam material often mixes both, so
//! these pages carry a language switch; the rest of the app is zh-TW.

use marginalia_client::{QuestionType, ResultStatus};

pub struct Strings {
    pub exam_prep: &'static str,
    pub exam_prep_hint: &'static str,
    pub new_exam: &'static str,
    pub exam_title: &'static str,
    pub exam_title_placeholder: &'static str,
    pub create: &'static str,
    pub cancel: &'static str,
    pub no_exams: &'static str,
    pub no_exams_hint: &'static str,
    sections: &'static str,
    questions: &'static str,
    pub tab_setup: &'static str,
    pub tab_handout: &'static str,
    pub tab_quiz: &'static str,
    pub scope: &'static str,
    pub scope_hint: &'static str,
    selected_decks: &'static str,
    pub past_papers: &'static str,
    pub past_papers_hint: &'static str,
    pub choose_files: &'static str,
    pub paste_text: &'static str,
    pub paste_placeholder: &'static str,
    pub add_text: &'static str,
    pub remove: &'static str,
    pub no_uploads: &'static str,
    pub options: &'static str,
    pub question_count: &'static str,
    pub minutes: &'static str,
    pub types: &'static str,
    pub type_names: [&'static str; 5],
    pub save: &'static str,
    pub saved: &'static str,
    pub generate: &'static str,
    pub generate_handout: &'static str,
    pub generate_quiz: &'static str,
    pub generate_hint: &'static str,
    pub generating: &'static str,
    pub generated: &'static str,
    pub generate_failed: &'static str,
    pub contents: &'static str,
    pub no_handout: &'static str,
    pub no_handout_hint: &'static str,
    pub edit: &'static str,
    pub done: &'static str,
    pub saving: &'static str,
    pub save_failed: &'static str,
    pub unsaved_leave: &'static str,
    pub add_section: &'static str,
    pub insert_slide: &'static str,
    pub filter_slides: &'static str,
    pub no_quiz: &'static str,
    pub no_quiz_hint: &'static str,
    pub timer: &'static str,
    pub time_left: &'static str,
    pub time_up: &'static str,
    pub submit: &'static str,
    submit_confirm: &'static str,
    pub retry: &'static str,
    answered: &'static str,
    pub score: &'static str,
    pub pending_note: &'static str,
    pub only_wrong: &'static str,
    pub status: [&'static str; 5],
    pub your_answer: &'static str,
    pub correct_answer: &'static str,
    pub solution: &'static str,
    pub rubric: &'static str,
    points: &'static str,
    pub past_tag: &'static str,
    pub new_tag: &'static str,
    pub choice_multiple: &'static str,
    pub answer_placeholder: &'static str,
    pub agent_grade: &'static str,
    pub regrade: &'static str,
    pub grading: &'static str,
    pub grade_failed: &'static str,
    pub gradings: &'static str,
    grading_n: &'static str,
    pub issues: &'static str,
    pub missing: &'static str,
    pub fix: &'static str,
    pub rewrite: &'static str,
    pub history: &'static str,
    pub quiz_changed: &'static str,
    pub quiz_outdated: &'static str,
    pub reload_quiz: &'static str,
    slide: &'static str,
    pub language: &'static str,
    pub back_to_course: &'static str,
    pub not_found: &'static str,
    pub loading: &'static str,
}

fn fill(template: &str, n: impl std::fmt::Display) -> String {
    let n = n.to_string();
    template.replace("{0}", &n).replace("{s}", if n == "1" { "" } else { "s" })
}

impl Strings {
    pub fn sections(&self, n: impl std::fmt::Display) -> String {
        fill(self.sections, n)
    }

    pub fn questions(&self, n: impl std::fmt::Display) -> String {
        fill(self.questions, n)
    }

    pub fn selected_decks(&self, n: impl std::fmt::Display) -> String {
        fill(self.selected_decks, n)
    }

    pub fn submit_confirm(&self, n: impl std::fmt::Display) -> String {
        fill(self.submit_confirm, n)
    }

    pub fn points(&self, n: impl std::fmt::Display) -> String {
        fill(self.points, n)
    }

    pub fn grading_n(&self, n: impl std::fmt::Display) -> String {
        fill(self.grading_n, n)
    }

    pub fn slide(&self, n: impl std::fmt::Display) -> String {
        fill(self.slide, n)
    }

    pub fn answered(&self, done: usize, all: usize) -> String {
        self.answered.replace("{0}", &done.to_string()).replace("{1}", &all.to_string())
    }

    pub fn type_name(&self, kind: QuestionType) -> &'static str {
        self.type_names[kind as usize]
    }

    pub fn status(&self, status: ResultStatus) -> &'static str {
        self.status[status as usize]
    }
}

pub const ZH: Strings = Strings {
    exam_prep: "考前複習",
    exam_prep_hint: "選範圍、上傳考古題，產生衝刺講義與模擬考",
    new_exam: "新增考試",
    exam_title: "考試名稱",
    exam_title_placeholder: "例如：期中考",
    create: "建立",
    cancel: "取消",
    no_exams: "還沒有考試",
    no_exams_hint: "建立一份考試，選好範圍後就能產生講義與模擬考。",
    sections: "{0} 節講義",
    questions: "{0} 題",
    tab_setup: "準備",
    tab_handout: "講義",
    tab_quiz: "模擬考",
    scope: "範圍",
    scope_hint: "勾選這次考試涵蓋的投影片；全部不勾等於整門課。",
    selected_decks: "已選 {0} 份",
    past_papers: "考古題與練習題",
    past_papers_hint: "拖放考卷照片（png、jpg、webp，每張 10 MB 內）或文字檔，也可以直接貼上題目文字。",
    choose_files: "選擇檔案",
    paste_text: "貼上題目文字",
    paste_placeholder: "把考古題的文字貼在這裡…",
    add_text: "加入",
    remove: "移除",
    no_uploads: "還沒有上傳，沒有考古題也能出題。",
    options: "出題設定",
    question_count: "題數",
    minutes: "作答時間（分鐘）",
    types: "題型",
    type_names: ["選擇", "填空", "簡答", "問答", "計算"],
    save: "儲存設定",
    saved: "已儲存",
    generate: "產生講義與模擬考",
    generate_handout: "只產生講義",
    generate_quiz: "只產生題目",
    generate_hint: "會讀範圍內的投影片、筆記與逐字稿。已編輯過的講義段落不會被覆寫。",
    generating: "產生中",
    generated: "產生完成",
    generate_failed: "產生失敗",
    contents: "目錄",
    no_handout: "還沒有講義",
    no_handout_hint: "到「準備」分頁產生講義。",
    edit: "編輯",
    done: "完成",
    saving: "儲存中…",
    save_failed: "儲存失敗",
    unsaved_leave: "還有沒儲存的修改，確定要離開嗎？",
    add_section: "新增一節",
    insert_slide: "插入投影片截圖",
    filter_slides: "搜尋投影片標題",
    no_quiz: "還沒有題目",
    no_quiz_hint: "到「準備」分頁產生模擬考。",
    timer: "計時",
    time_left: "剩餘",
    time_up: "時間到，可以繼續作答或交卷。",
    submit: "交卷並對答案",
    submit_confirm: "還有 {0} 題沒作答，確定要交卷嗎？",
    retry: "重新作答",
    answered: "已作答 {0} / {1}",
    score: "得分",
    pending_note: "簡答、問答、計算題還沒計分：可以請 Agent 批改，或對照參考答案自評。",
    only_wrong: "只看錯題",
    status: ["答對", "部分正確", "答錯", "未作答", "待批改"],
    your_answer: "你的答案",
    correct_answer: "正確答案",
    solution: "解答與詳解",
    rubric: "評分要點",
    points: "{0} 分",
    past_tag: "考古題",
    new_tag: "新題",
    choice_multiple: "多選",
    answer_placeholder: "寫下你的答案…",
    agent_grade: "請 Agent 批改",
    regrade: "改寫後再批改",
    grading: "批改中…（約 30 秒）",
    grade_failed: "批改失敗",
    gradings: "批改紀錄",
    grading_n: "第 {0} 次批改",
    issues: "可能被扣分的地方",
    missing: "沒寫到的要點",
    fix: "建議",
    rewrite: "改寫答案",
    history: "作答紀錄",
    quiz_changed: "題目已重新產生，這份紀錄只能檢視。",
    quiz_outdated: "這份模擬考在你作答期間重新產生了，題目已經不同，答案無法交卷。請載入新題目重新開始。",
    reload_quiz: "載入新題目重新開始",
    slide: "第 {0} 頁",
    language: "English",
    back_to_course: "回到課程",
    not_found: "找不到這份考試",
    loading: "讀取中",
};

pub const EN: Strings = Strings {
    exam_prep: "Exam prep",
    exam_prep_hint: "Pick a scope, upload past papers, get a cram handout and a mock exam",
    new_exam: "New exam",
    exam_title: "Exam name",
    exam_title_placeholder: "e.g. Midterm",
    create: "Create",
    cancel: "Cancel",
    no_exams: "No exams yet",
    no_exams_hint: "Create an exam and pick its scope to generate a handout and a mock exam.",
    sections: "{0} section{s}",
    questions: "{0} question{s}",
    tab_setup: "Setup",
    tab_handout: "Handout",
    tab_quiz: "Mock exam",
    scope: "Scope",
    scope_hint: "Tick the decks this exam covers; none ticked means the whole course.",
    selected_decks: "{0} selected",
    past_papers: "Past papers & practice questions",
    past_papers_hint: "Drop photos of past papers (png, jpg, webp, up to 10 MB each) or text files, or paste the questions as text.",
    choose_files: "Choose files",
    paste_text: "Paste question text",
    paste_placeholder: "Paste past-paper text here…",
    add_text: "Add",
    remove: "Remove",
    no_uploads: "Nothing uploaded. Questions can be written without past papers.",
    options: "Question settings",
    question_count: "Questions",
    minutes: "Time limit (minutes)",
    types: "Types",
    type_names: ["Multiple choice", "Fill in", "Short answer", "Essay", "Calculation"],
    save: "Save settings",
    saved: "Saved",
    generate: "Generate handout and mock exam",
    generate_handout: "Handout only",
    generate_quiz: "Questions only",
    generate_hint: "Reads the slides, notes and transcripts in scope. Handout sections you edited are never overwritten.",
    generating: "Generating",
    generated: "Done",
    generate_failed: "Generation failed",
    contents: "Contents",
    no_handout: "No handout yet",
    no_handout_hint: "Generate one in the Setup tab.",
    edit: "Edit",
    done: "Done",
    saving: "Saving…",
    save_failed: "Save failed",
    unsaved_leave: "You have unsaved changes. Leave anyway?",
    add_section: "Add a section",
    insert_slide: "Insert slide image",
    filter_slides: "Search slide titles",
    no_quiz: "No questions yet",
    no_quiz_hint: "Generate the mock exam in the Setup tab.",
    timer: "Timer",
    time_left: "Left",
    time_up: "Time is up. You can keep answering or submit.",
    submit: "Submit and check",
    submit_confirm: "{0} unanswered. Submit anyway?",
    retry: "Try again",
    answered: "{0} / {1} answered",
    score: "Score",
    pending_note: "Short answer, essay and calculation questions are not scored yet: ask the agent to grade them or compare with the reference answer.",
    only_wrong: "Mistakes only",
    status: ["Correct", "Partly right", "Wrong", "Unanswered", "Not graded"],
    your_answer: "Your answer",
    correct_answer: "Correct answer",
    solution: "Solution",
    rubric: "Rubric",
    points: "{0} pt{s}",
    past_tag: "Past paper",
    new_tag: "New",
    choice_multiple: "Select all that apply",
    answer_placeholder: "Write your answer…",
    agent_grade: "Ask the agent to grade",
    regrade: "Grade the rewrite",
    grading: "Grading… (about 30 s)",
    grade_failed: "Grading failed",
    gradings: "Gradings",
    grading_n: "Grading {0}",
    issues: "Where you would lose points",
    missing: "Points you missed",
    fix: "Fix",
    rewrite: "Rewrite the answer",
    history: "Past attempts",
    quiz_changed: "The questions were regenerated; this attempt is view-only.",
    quiz_outdated: "This mock exam was regenerated while you were answering, so your answers no longer match its questions. Load the new questions and start again.",
    reload_quiz: "Load the new questions",
    slide: "slide {0}",
    language: "中文",
    back_to_course: "Back to course",
    not_found: "Exam not found",
    loading: "Loading",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_names() {
        assert_eq!(
            (EN.questions(1), EN.questions(2), ZH.questions(2)),
            ("1 question".into(), "2 questions".into(), "2 題".into())
        );
        assert_eq!(ZH.answered(3, 10), "已作答 3 / 10");
        assert_eq!((ZH.type_name(QuestionType::Calc), ZH.status(ResultStatus::Pending)), ("計算", "待批改"));
        assert_eq!(
            (EN.type_name(QuestionType::Choice), EN.status(ResultStatus::Correct)),
            ("Multiple choice", "Correct")
        );
    }
}
