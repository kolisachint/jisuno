//! Scratch: dump final texts per fixture and latency (tail experiments).
use std::io::Write;
use std::path::PathBuf;
use jisuno_asr::setup::Model;
use jisuno_asr::transcribe::{load_session, LoadOptions};

#[test]
#[ignore]
fn dump_texts() {
    let out = PathBuf::from(std::env::var("JISUNO_DUMP").expect("JISUNO_DUMP"));
    let dir = PathBuf::from(std::env::var("JISUNO_FIXTURES").expect("fixtures"));
    let mut wavs: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "wav")).collect();
    wavs.sort();
    let mut f = std::fs::File::create(&out).unwrap();
    for ms in [80u32, 160, 560, 1120] {
        let opts = LoadOptions { latency_ms: Some(ms), ..Default::default() };
        let mut s = load_session(Model::NemotronStreamingEnInt8, &opts).unwrap();
        for w in &wavs {
            let pcm = jisuno_audio::audio::load_wav_16k_mono(w).unwrap();
            let text = s.transcribe(&pcm, &mut |_: &str| {}).unwrap().text;
            let name = w.file_name().unwrap().to_string_lossy().into_owned();
            writeln!(f, "{ms}\t{name}\t{text}").unwrap();
        }
    }
}
