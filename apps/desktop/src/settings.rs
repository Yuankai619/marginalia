//! What the app remembers between runs, in one JSON file (`desktop.json`).

use std::{
    collections::BTreeMap,
    io::Write as _,
    path::{Path, PathBuf},
};

use marginalia_client::Answers;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    Dark,
}

/// Which model answers. Empty fields mean the account's default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentChoice {
    pub account: String,
    pub model: String,
    pub effort: String,
}

/// Unfinished answers to a mock exam; they belong to the quiz with this hash only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Draft {
    pub quiz: String,
    pub answers: Answers,
    pub started_at: String,
    pub timer: bool,
    /// When the countdown was switched on.
    pub timer_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// `None` follows the system.
    pub appearance: Option<Appearance>,
    /// `None` uses the app's own data folder.
    pub courses: Option<PathBuf>,
    pub english_exams: bool,
    pub show_slides: bool,
    pub show_notes: bool,
    /// A first visit to the reader chooses a default for the window's width.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_agent: Option<bool>,
    pub note_width: f32,
    pub edit_width: f32,
    pub agent_width: f32,
    pub agent: AgentChoice,
    /// Current conversation and unsent text, scoped to the same folder and course as the notes.
    pub chats: BTreeMap<String, crate::agent::SavedChat>,
    /// Have new notes checked once they are written.
    pub review_after: bool,
    /// The page each deck was last open on, by `<folder>|<course uid>/<deck>`.
    pub places: BTreeMap<String, u32>,
    /// The lecture player's sound is off.
    pub muted: bool,
    pub player_left: bool,
    pub player_rate: f64,
    pub volume: u8,
    /// By `<folder>|exam/<uid>`.
    pub drafts: BTreeMap<String, Draft>,
    /// Text pasted into an exam's setup and not added yet, by `<folder>|paste/<uid>`.
    pub pasted: BTreeMap<String, String>,
    /// Finished jobs whose card was closed; the last few are enough.
    pub dismissed: Vec<String>,
    /// The first-start check was read and closed.
    pub welcomed: bool,
    /// How to leave the note editor with Tab was said once.
    pub tab_hint: bool,
    pub check_updates: bool,
    pub window: Option<[f32; 4]>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: None,
            courses: None,
            english_exams: false,
            show_slides: true,
            show_notes: true,
            show_agent: None,
            note_width: 480.,
            edit_width: 760.,
            agent_width: 380.,
            agent: AgentChoice::default(),
            chats: BTreeMap::new(),
            review_after: false,
            places: BTreeMap::new(),
            muted: false,
            player_left: false,
            player_rate: 1.,
            volume: 100,
            drafts: BTreeMap::new(),
            pasted: BTreeMap::new(),
            dismissed: Vec::new(),
            welcomed: false,
            tab_hint: false,
            check_updates: true,
            window: None,
        }
    }
}

impl Settings {
    /// Defaults when there is no file. An unreadable one is set aside, not overwritten.
    pub fn load(file: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(file) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|error| {
            log::error!("{} is damaged ({error}); starting with defaults", file.display());
            let _ = std::fs::rename(file, file.with_extension("json.damaged"));
            Self::default()
        })
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let folder = file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder)?;
        let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
        temporary.write_all(&serde_json::to_vec_pretty(self)?)?;
        temporary.as_file().sync_all()?;
        temporary.persist(file)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart_and_a_damaged_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new/desktop.json");
        assert_eq!(Settings::load(&file), Settings::default());
        let settings = Settings { appearance: Some(Appearance::Dark), note_width: 500., ..Settings::default() };
        settings.save(&file).unwrap();
        assert_eq!(Settings::load(&file), settings);

        std::fs::write(&file, r#"{"noteWidth": 400, "future": true}"#).unwrap();
        assert_eq!(Settings::load(&file).note_width, 400.);

        std::fs::write(&file, "{").unwrap();
        assert_eq!(Settings::load(&file), Settings::default());
        assert!(file.with_extension("json.damaged").exists());
    }
}
