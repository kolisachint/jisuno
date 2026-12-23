//! The speed table in Settings, Advanced: what `jisuno-bench` measured on this
//! computer, against the targets in `docs/design/jisuno.md` §6.1. It never
//! shows a number that was not measured.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use jisuno_ui::settings_model::{performance_rows, PerfRow};
use serde_json::Value;

use super::state::AppState;

pub(crate) struct Bench {
    /// The newest report, from this run or an earlier one.
    report: Option<Value>,
    pub(crate) running: bool,
    pub(crate) error: Option<String>,
    tx: mpsc::Sender<Result<Value, String>>,
    rx: mpsc::Receiver<Result<Value, String>>,
}

impl Bench {
    pub(crate) fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            report: cache_dir().and_then(|dir| newest_report(&dir)),
            running: false,
            error: None,
            tx,
            rx,
        }
    }

    pub(crate) fn rows(&self) -> Vec<PerfRow> {
        performance_rows(self.report.as_ref().map(measured).unwrap_or_default())
    }

    /// Run `jisuno-bench --json`, the program next to this one, on a thread.
    pub(crate) fn run(&mut self, model: String) {
        if self.running {
            return;
        }
        self.running = true;
        self.error = None;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(run_bench(&model));
        });
    }
}

impl AppState {
    pub(crate) fn drain_bench(&mut self) {
        while let Ok(result) = self.bench.rx.try_recv() {
            self.bench.running = false;
            match result {
                Ok(report) => {
                    self.bench.report = Some(report);
                    self.log("benchmark finished");
                }
                Err(e) => {
                    self.log(&format!("benchmark: {e}"));
                    self.bench.error = Some(e);
                }
            }
        }
    }
}

fn run_bench(model: &str) -> Result<Value, String> {
    let bench = jisuno_platform::program::path()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("jisuno-bench")))
        .filter(|path| path.is_file())
        .ok_or("The benchmark is not installed with this build")?;
    let output = std::process::Command::new(bench)
        .args(["--json", "--model", model])
        .output()
        .map_err(|e| format!("The benchmark did not start: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(stderr
            .lines()
            .last()
            .unwrap_or("The benchmark failed")
            .to_string());
    }
    let report =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("Unreadable result: {e}"))?;
    if let Some(dir) = cache_dir() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let saved = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join(format!("{now}.json")), &output.stdout));
        if let Err(e) = saved {
            eprintln!("jisuno app: benchmark result not kept: {e}");
        }
    }
    Ok(report)
}

fn cache_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(Path::new(&home).join(if cfg!(target_os = "macos") {
        "Library/Caches/jisuno/bench"
    } else {
        ".cache/jisuno/bench"
    }))
}

fn newest_report(dir: &Path) -> Option<Value> {
    let newest = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .max_by_key(|path| path.metadata().and_then(|meta| meta.modified()).ok())?;
    serde_json::from_str(&std::fs::read_to_string(newest).ok()?).ok()
}

/// The report's numbers in the order of [`performance_rows`].
fn measured(report: &Value) -> [Option<String>; 7] {
    let ms = |key: &str, target: f64| {
        let value = report.get(key)?.get("median_ms")?.as_f64()?;
        Some(format!("{value:.0} ms · {}", verdict(value, target)))
    };
    let bytes = |key: &str| report.get("memory")?.get(key)?.as_f64();
    [
        ms("keyup_5s_ms", 150.0),
        ms("flush_ms", 15.0),
        ms("decode_5s_ms", 100.0),
        ms("insert_ms", 10.0),
        report
            .get("cold_load_ms")
            .and_then(|value| value.get("median_ms")?.as_f64())
            .map(|ms| format!("{:.2} s · {}", ms / 1000.0, verdict(ms, 1500.0))),
        bytes("rss_warm_bytes").map(|b| format!("{:.2} GB · {}", b / 1e9, verdict(b, 1.2e9))),
        bytes("rss_unloaded_bytes").map(|b| format!("{:.0} MB · {}", b / 1e6, verdict(b, 60e6))),
    ]
}

fn verdict(value: f64, target: f64) -> &'static str {
    if value <= target {
        "PASS"
    } else {
        "FAIL"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_fills_only_what_it_measured() {
        let rows = measured(&serde_json::json!({
            "keyup_5s_ms": {"median_ms": 120.4},
            "cold_load_ms": {"median_ms": 1800.0},
            "memory": {"rss_unloaded_bytes": 48_000_000},
        }));
        assert_eq!(rows[0].as_deref(), Some("120 ms · PASS"));
        assert_eq!(rows[4].as_deref(), Some("1.80 s · FAIL"));
        assert_eq!(rows[6].as_deref(), Some("48 MB · PASS"));
        assert_eq!(rows.iter().flatten().count(), 3);
    }
}
