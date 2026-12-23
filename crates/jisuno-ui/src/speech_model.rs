//! The speech models as the app names them: Setup, the panel and Settings all
//! read these names, sizes and descriptions.
//!
//! Pure: no GPUI dependency. The pinned sizes and licences come from the
//! registry in `jisuno_asr::setup` (see [`ModelFacts`]).

/// One speech model, in card order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModelId {
    NemotronStreamingInt8,
    V3,
    V2,
}

impl ModelId {
    /// Every model, in card order. The first one is the default.
    pub const ALL: [ModelId; 3] = [ModelId::NemotronStreamingInt8, ModelId::V3, ModelId::V2];

    /// The registry id: the `model` key in settings.json.
    pub fn file_id(self) -> &'static str {
        match self {
            ModelId::NemotronStreamingInt8 => "nemotron-speech-streaming-en-0.6b-int8",
            ModelId::V3 => "parakeet-tdt-0.6b-v3-int8",
            ModelId::V2 => "parakeet-tdt-0.6b-v2-int8",
        }
    }

    pub fn from_file_id(file_id: &str) -> Option<ModelId> {
        ModelId::ALL.into_iter().find(|id| id.file_id() == file_id)
    }

    /// The full name, on the Settings cards.
    pub fn name(self) -> &'static str {
        match self {
            ModelId::NemotronStreamingInt8 => "Nemotron Speech Streaming 0.6B",
            ModelId::V3 => "Parakeet TDT 0.6B v3",
            ModelId::V2 => "Parakeet TDT 0.6B v2",
        }
    }

    /// The short name, everywhere else.
    pub fn short_name(self) -> &'static str {
        match self {
            ModelId::NemotronStreamingInt8 => "Nemotron",
            ModelId::V3 => "Parakeet v3",
            ModelId::V2 => "Parakeet v2",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ModelId::NemotronStreamingInt8 => "Words appear while you speak. English.",
            ModelId::V3 => "Words appear in groups after short pauses. 25 languages.",
            ModelId::V2 => "Words appear in groups after short pauses. English.",
        }
    }

    /// Languages, as a card badge.
    pub fn languages(self) -> &'static str {
        match self {
            ModelId::V3 => "25 languages",
            ModelId::NemotronStreamingInt8 | ModelId::V2 => "English",
        }
    }
}

/// Registry facts for one model. The host reads them from
/// `jisuno_asr::setup` (`Model::total_size`, `ModelInfo::licence`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFacts {
    pub id: ModelId,
    /// Pinned download size in bytes.
    pub size_bytes: u64,
    /// Licence badge, e.g. `CC-BY-4.0`.
    pub licence: String,
}

impl ModelFacts {
    /// The registry values at the time of writing, for samples.
    pub fn samples() -> Vec<ModelFacts> {
        [
            (ModelId::NemotronStreamingInt8, 1_046_798_438, "NVIDIA OML"),
            (ModelId::V3, 670_619_706, "CC-BY-4.0"),
            (ModelId::V2, 661_331_448, "CC-BY-4.0"),
        ]
        .into_iter()
        .map(|(id, size_bytes, licence)| ModelFacts {
            id,
            size_bytes,
            licence: licence.into(),
        })
        .collect()
    }

    /// `671 MB`, or `1.05 GB` from a gigabyte. The space does not break.
    pub fn size_text(&self) -> String {
        if self.size_bytes >= 1_000_000_000 {
            format!("{:.2}\u{a0}GB", self.size_bytes as f64 / 1e9)
        } else {
            format!("{}\u{a0}MB", (self.size_bytes as f64 / 1e6).round() as u64)
        }
    }
}

/// The short name of a `ModelRef` string (`id`, or `id@ms`). An unknown id
/// shows as it is.
pub fn short_model_name(model_ref: &str) -> String {
    let id = model_ref.split_once('@').map_or(model_ref, |(id, _)| id);
    ModelId::from_file_id(id).map_or_else(|| id.to_string(), |id| id.short_name().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_ids_round_trip() {
        for id in ModelId::ALL {
            assert_eq!(ModelId::from_file_id(id.file_id()), Some(id));
        }
        assert_eq!(ModelId::from_file_id("nope"), None);
    }

    #[test]
    fn sizes_read_like_the_download_page() {
        let sizes: Vec<_> = ModelFacts::samples()
            .iter()
            .map(ModelFacts::size_text)
            .collect();
        assert_eq!(sizes, ["1.05\u{a0}GB", "671\u{a0}MB", "661\u{a0}MB"]);
    }

    #[test]
    fn model_refs_show_their_short_name() {
        assert_eq!(
            short_model_name("nemotron-speech-streaming-en-0.6b-int8@560"),
            "Nemotron"
        );
        assert_eq!(short_model_name("parakeet-tdt-0.6b-v3-int8"), "Parakeet v3");
        assert_eq!(short_model_name("nope@80"), "nope");
    }
}
