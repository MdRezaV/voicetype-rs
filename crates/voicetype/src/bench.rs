//! STT benchmark: WER / CER and latency per provider over a folder of `*.wav` + `*.txt` pairs.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::config::PostprocessConfig;
use crate::metrics::{cer, wer};
use crate::postprocess::Pipeline;
use crate::stt::base::{STTError, SttBackend};

pub const LATENCY_TARGET_SECONDS: f64 = 1.5;

/// The result of one provider.
#[derive(Debug, Clone, Default)]
pub struct BenchResult {
    pub provider: String,
    pub n: usize,
    pub wer: f64,
    pub cer: f64,
    pub latencies: Vec<f64>,
    pub errors: usize,
    pub skipped_reason: String,
}

impl BenchResult {
    /// The median latency.
    pub fn p50(&self) -> f64 {
        if self.latencies.is_empty() {
            return 0.0;
        }
        let mut sorted = self.latencies.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let middle = sorted.len() / 2;
        if sorted.len().is_multiple_of(2) {
            (sorted[middle - 1] + sorted[middle]) / 2.0
        } else {
            sorted[middle]
        }
    }

    /// The 95th percentile of the latency.
    pub fn p95(&self) -> f64 {
        if self.latencies.is_empty() {
            return 0.0;
        }
        let mut sorted = self.latencies.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let index = std::cmp::min(
            sorted.len() - 1,
            crate::silence::py_round(0.95 * (sorted.len() - 1) as f64) as usize,
        );
        sorted[index]
    }
}

/// The WAV data of a file.
pub fn load_wav(path: &Path) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(format!(
            "{}: WAV must be 16 kHz mono int16",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    // The fmt chunk: the audio format is at offset 20.
    let channels = u16::from_le_bytes([data[22], data[23]]);
    let rate = u32::from_le_bytes([data[24], data[25], data[26], data[27]]);
    let width = u16::from_le_bytes([data[34], data[35]]);
    if (rate, channels, width) != (16000, 1, 2) {
        return Err(format!(
            "{}: WAV must be 16 kHz mono int16",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    // The data chunk: find its offset.
    let mut offset = 12usize;
    while offset + 8 <= data.len() {
        let id = &data[offset..offset + 4];
        let size = u32::from_le_bytes([
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ]) as usize;
        if id == b"data" {
            let start = offset + 8;
            let end = std::cmp::min(data.len(), start + size);
            return Ok(data[start..end].to_vec());
        }
        offset += 8 + size + (size % 2);
    }
    Err("the WAV file has no data chunk".into())
}

/// The `*.wav` + `*.txt` pairs of a folder.
pub fn load_corpus(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut items = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return items;
    };
    let mut wavs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "wav").unwrap_or(false))
        .collect();
    wavs.sort();
    for wav in wavs {
        let txt = wav.with_extension("txt");
        if txt.exists() {
            if let Ok(text) = std::fs::read_to_string(&txt) {
                items.push((wav, text.trim().to_string()));
            }
        }
    }
    items
}

/// Measure one provider over the corpus.
pub fn evaluate(
    name: &str,
    backend: &dyn SttBackend,
    items: &[(PathBuf, String)],
    pipeline: Option<&Pipeline>,
) -> BenchResult {
    let mut result = BenchResult {
        provider: name.to_string(),
        ..BenchResult::default()
    };
    let mut w_sum = 0.0;
    let mut c_sum = 0.0;
    for (wav, reference) in items {
        let pcm = match load_wav(wav) {
            Ok(pcm) => pcm,
            Err(_) => {
                result.errors += 1;
                continue;
            }
        };
        let start = Instant::now();
        let mut hypothesis = match backend.transcribe(&pcm, None) {
            Ok(result) => result.text,
            Err(STTError::Cancelled(_)) => String::new(),
            Err(_) => {
                result.errors += 1;
                String::new()
            }
        };
        if let Some(pipeline) = pipeline {
            if let Ok(text) = pipeline.apply(&hypothesis) {
                hypothesis = text;
            }
        }
        result.latencies.push(start.elapsed().as_secs_f64());
        w_sum += wer(reference, &hypothesis);
        c_sum += cer(reference, &hypothesis);
        result.n += 1;
    }
    if result.n > 0 {
        result.wer = w_sum / result.n as f64;
        result.cer = c_sum / result.n as f64;
    }
    result
}

/// The markdown table of the results.
pub fn render_markdown(results: &[BenchResult]) -> String {
    let mut lines = vec![
        "| Provider | n | WER | CER | latency p50 (s) | latency p95 (s) | errors | ≤1.5 s |"
            .to_string(),
        "|---|---|---|---|---|---|---|---|".to_string(),
    ];
    for result in results {
        if !result.skipped_reason.is_empty() {
            lines.push(format!(
                "| {} | – | – | – | – | – | – | skipped: {} |",
                result.provider, result.skipped_reason
            ));
            continue;
        }
        let ok = if result.p95() <= LATENCY_TARGET_SECONDS {
            "yes"
        } else {
            "no"
        };
        lines.push(format!(
            "| {} | {} | {:.3} | {:.3} | {:.2} | {:.2} | {} | {ok} |",
            result.provider,
            result.n,
            result.wer,
            result.cer,
            result.p50(),
            result.p95(),
            result.errors
        ));
    }
    lines.join("\n")
}

/// The benchmark of the command line.
pub fn main(argv: &[String]) -> i32 {
    let mut folder = "tests/corpus".to_string();
    let mut providers = "google_free,vosk,whisper".to_string();
    let mut out: Option<String> = None;
    let mut index = 0;
    while index < argv.len() {
        match argv[index].as_str() {
            "--providers" => {
                index += 1;
                providers = argv.get(index).cloned().unwrap_or_default();
            }
            "--out" => {
                index += 1;
                out = argv.get(index).cloned();
            }
            other if !other.starts_with("--") => folder = other.to_string(),
            _ => {}
        }
        index += 1;
    }
    let cfg = match crate::config::load_config(None, None) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("voicetype: {e}");
            return 2;
        }
    };
    if let Err(e) = crate::network::configure(&cfg.network.proxy, &cfg.network.no_proxy) {
        eprintln!("voicetype: {e}");
        return 2;
    }
    let items = load_corpus(Path::new(&folder));
    if items.is_empty() {
        eprintln!("no wav+txt pairs in {folder}");
        return 2;
    }
    let pipeline = Pipeline::new(PostprocessConfig {
        auto_punctuate: false,
        capitalize_first: false,
        ..PostprocessConfig::default()
    })
    .ok();
    let mut results: Vec<BenchResult> = Vec::new();
    for name in providers.split(',') {
        let name = name.trim();
        match crate::stt::registry::create(name, &crate::stt::registry::default_options()) {
            Ok(backend) => {
                let mut result = evaluate(name, backend.as_ref(), &items, pipeline.as_ref());
                result.provider = name.to_string();
                results.push(result);
            }
            Err(e) => results.push(BenchResult {
                provider: name.to_string(),
                skipped_reason: e.detail().to_string(),
                ..BenchResult::default()
            }),
        }
    }
    let table = render_markdown(&results);
    println!("{table}");
    if let Some(out) = out {
        let _ = std::fs::write(out, format!("{table}\n"));
    }
    0
}
