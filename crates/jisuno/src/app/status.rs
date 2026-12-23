//! The one answer to "can I dictate now?", for the bar item, the panel, Setup
//! and Settings, and what other programs read over the socket.

use jisuno_logic::keybindings::{Command, Key};
use jisuno_platform::status_item::{BarNeed, BarView, IconState};
use jisuno_ui::hud_model::word_level;
use jisuno_ui::popover_model::RecentItem;
use jisuno_ui::speech_model::{short_model_name, ModelFacts, ModelId};
use jisuno_ui::status_model::{ModelPresence, Status};

use super::access::system;
use super::model::{latency_of, model_id_part, ModelState};
use super::socket::{state_name, SocketSnapshot};
use super::state::AppState;
use crate::ipc::{RecentLine, RecentWord};

impl AppState {
    pub(crate) fn ui_status(&self) -> Status {
        Status {
            system: system(),
            needs: self.access.needs.clone(),
            updated_to: self.access.updated_to.clone(),
            key_paused_by: self.secure_input.clone(),
            model: self.model_presence(),
            model_name: short_model_name(self.active_model()),
            model_size: ModelId::from_file_id(model_id_part(&self.model_name))
                .and_then(|id| model_facts().into_iter().find(|facts| facts.id == id))
                .map(|facts| facts.size_text())
                .unwrap_or_default(),
            dictate_key: self.key_of(Command::Dictate).as_ref().map(Key::display),
        }
    }

    /// Bring the bar item and the socket's answers up to date.
    pub(crate) fn refresh_bar(&mut self) {
        let icon = if self.listening.is_some() {
            IconState::Listening
        } else if self.pending.is_some() || matches!(self.model_state, ModelState::Loading { .. }) {
            IconState::Working
        } else if self.model_state == ModelState::Warm {
            IconState::Ready
        } else {
            IconState::NotLoaded
        };
        self.status.update(&bar_view(&self.ui_status(), icon));

        let mut shared = self
            .socket_snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *shared = SocketSnapshot {
            model: model_id_part(self.active_model()).to_string(),
            latency_ms: latency_of(self.active_model()),
            state: state_name(&self.model_state).to_string(),
            rss_mb: self.child_rss_mb,
            busy: !self.can_unload(),
            recent: std::mem::take(&mut shared.recent),
        };
    }

    /// Give the socket the last dictations after one came in.
    pub(crate) fn share_recent(&self) {
        let recent = self.recent.iter().map(recent_line).collect();
        self.socket_snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recent = recent;
    }
}

/// The models on offer, in card order, with what the registry says of each.
pub(crate) fn model_facts() -> Vec<ModelFacts> {
    ModelId::ALL
        .into_iter()
        .filter_map(|id| {
            let model = jisuno_asr::setup::Model::parse(id.file_id()).ok()?;
            Some(ModelFacts {
                id,
                size_bytes: model.total_size(),
                licence: licence_badge(model.info().licence.name).to_string(),
            })
        })
        .collect()
}

/// The short form of a registry licence name.
fn licence_badge(name: &str) -> &str {
    match name {
        "NVIDIA Open Model License" => "NVIDIA OML",
        other => other,
    }
}

/// What the bar item shows. A missing model counts as a need there: the panel
/// has a button for it.
fn bar_view(status: &Status, icon: IconState) -> BarView {
    let need = match (status.need_card(), status.needs.first()) {
        (Some(card), Some(need)) => Some(BarNeed {
            title: card.title,
            text: card.text,
            button: need.fix().label().into(),
            fix: need.fix().id().into(),
        }),
        _ if status.needs_attention() => {
            let (_, headline) = status.headline();
            let fix = jisuno_ui::status_model::Fix::DownloadModel;
            Some(BarNeed {
                title: headline,
                text: status.detail(),
                button: fix.label().into(),
                fix: fix.id().into(),
            })
        }
        _ => None,
    };
    BarView {
        icon,
        need,
        key_paused: status.key_paused_by.is_some(),
        headline: status.headline().1,
        detail: status.detail(),
        model: status.model_name.clone(),
        key: status.dictate_key.clone().unwrap_or_default(),
        model_loaded: matches!(status.model, ModelPresence::Warm | ModelPresence::Loading),
        model_present: status.model.downloaded(),
    }
}

fn recent_line(item: &RecentItem) -> RecentLine {
    let mut scores = item.word_confidence.iter();
    RecentLine {
        words: item
            .text
            .split_whitespace()
            .map(|word| RecentWord {
                text: word.to_string(),
                level: scores
                    .next()
                    .map_or("sure", |score| word_level(*score).id())
                    .to_string(),
            })
            .collect(),
        not_inserted: item.not_inserted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jisuno_ui::status_model::{Need, System};

    #[test]
    fn a_ready_app_asks_for_nothing() {
        let view = bar_view(&Status::sample(System::Omarchy), IconState::Ready);
        assert_eq!(view.need, None);
        assert_eq!(view.headline, "Ready");
        assert!(view.model_loaded && view.model_present);
    }

    #[test]
    fn the_bar_offers_the_same_fix_as_the_panel() {
        let mut status = Status::sample(System::Omarchy);
        status.model = ModelPresence::NotDownloaded;
        let need = bar_view(&status, IconState::NotLoaded).need.unwrap();
        assert_eq!(need.fix, "download-model");
        // The key comes first: without it the model is no use.
        status.needs = vec![Need::DictationKey {
            other: Some("Superwhisper".into()),
        }];
        let need = bar_view(&status, IconState::NotLoaded).need.unwrap();
        assert_eq!(need.fix, "connect-key");
        assert_eq!(need.title, "Superwhisper has the dictation key");
    }

    #[test]
    fn recent_words_carry_their_level() {
        let line = recent_line(&RecentItem {
            text: "Send it to Priya".into(),
            word_confidence: vec![0.95, 0.9, 0.6, 0.3],
            not_inserted: false,
        });
        let levels: Vec<&str> = line.words.iter().map(|w| w.level.as_str()).collect();
        assert_eq!(levels, ["sure", "sure", "unsure", "very-unsure"]);
    }

    #[test]
    fn the_registry_and_the_screens_name_the_same_models() {
        assert_eq!(model_facts(), ModelFacts::samples());
    }
}
