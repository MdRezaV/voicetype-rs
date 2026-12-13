//! Segmented streaming for batch providers (Google free, Whisper, …).
//!
//! Those providers need a whole utterance per request, so they can't stream natively.
//! This wrapper makes them *feel* like streaming:
//!
//! * the live audio is split at pauses (simple adaptive VAD); every finished segment is sent
//!   immediately, in the background, and its text is committed in order;
//! * while you are still talking, the current segment is re-sent every `interim_seconds` so the
//!   overlay shows the sentence growing;
//! * on stop only the last (short) segment is left to transcribe, so the text lands almost instantly.
//!
//! Failed segments are retried at the end, and if the VAD never heard speech the whole recording is
//! transcribed as a fallback — streaming can only make the result arrive sooner, never lose audio.

use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

use super::base::{CancelToken, STTError, STTResult, StreamSession, SttBackend};
use super::chunking::transcribe_chunked;
use crate::audio::{rms_level, SAMPLE_RATE, SAMPLE_WIDTH};

pub const BYTES_PER_SECOND: usize = SAMPLE_RATE as usize * SAMPLE_WIDTH;
pub const CALIBRATION_CHUNKS: usize = 6;
pub const MIN_THRESHOLD: f64 = 2e-4;
/// If you start talking during calibration, don't mistake your voice for the noise floor.
pub const MAX_THRESHOLD: f64 = 0.03;
/// Seconds of new audio before an interim request is worth sending.
pub const MIN_INTERIM_GROWTH: f64 = 0.5;
/// Keep a little audio before speech starts so the first syllable isn't clipped.
pub const PREROLL_SECONDS: f64 = 0.3;

type Job = Option<(&'static str, usize, Vec<u8>)>;

/// The shared state of a [`SegmentedStream`].
#[derive(Debug, Default)]
struct Shared {
    results: BTreeMap<usize, String>,
    failed: BTreeMap<usize, Vec<u8>>,
    errors: Vec<STTError>,
    interim: String,
    interim_seg: i64,
    interim_inflight: bool,
    aborted: bool,
    fatal: Option<String>,
    requests: usize,
    /// The id of the segment that is currently being recorded.
    segment: usize,
}

impl Shared {
    fn text(&self) -> String {
        let mut parts: Vec<String> = self
            .results
            .values()
            .filter(|text| !text.is_empty())
            .cloned()
            .collect();
        if !self.interim.is_empty() && self.interim_seg >= 0 {
            parts.push(self.interim.clone());
        }
        parts.join(" ")
    }
}

/// Segmented streaming for a batch backend.
pub struct SegmentedStream {
    backend: Arc<dyn SttBackend>,
    pub interim_seconds: f64,
    pub pause_seconds: f64,
    pub max_segment_seconds: f64,
    cancel: Option<CancelToken>,
    state: Arc<Mutex<Shared>>,
    buffer: Arc<Mutex<Vec<u8>>>,
    all: Arc<Mutex<Vec<u8>>>,
    heard: Arc<Mutex<bool>>,
    silent: Arc<Mutex<f64>>,
    calib: Arc<Mutex<Vec<f64>>>,
    threshold: Arc<Mutex<f64>>,
    last_interim_t: Arc<Mutex<f64>>,
    last_interim_len: Arc<Mutex<usize>>,
    sender: Sender<Job>,
    worker: Option<std::thread::JoinHandle<()>>,
    clock: Arc<dyn Fn() -> f64 + Send + Sync>,
    on_update: Option<crate::log::WarningCallback>,
}

impl SegmentedStream {
    /// The streaming session with the default settings.
    pub fn new(backend: Arc<dyn SttBackend>) -> SegmentedStream {
        SegmentedStream::with_options(backend, 1.5, 0.6, 12.0, None)
    }

    /// The streaming session with explicit settings.
    pub fn with_options(
        backend: Arc<dyn SttBackend>,
        interim_seconds: f64,
        pause_seconds: f64,
        max_segment_seconds: f64,
        cancel: Option<CancelToken>,
    ) -> SegmentedStream {
        let clock: Arc<dyn Fn() -> f64 + Send + Sync> = Arc::new(crate::clock::monotonic);
        let clock_now = clock();
        let (sender, receiver) = channel::<Job>();
        let state = Arc::new(Mutex::new(Shared {
            interim_seg: -1,
            ..Shared::default()
        }));
        let worker_state = Arc::clone(&state);
        let worker_backend = Arc::clone(&backend);
        let worker_cancel = cancel.clone();
        let worker = std::thread::spawn(move || {
            while let Ok(job) = receiver.recv() {
                let Some((kind, segment, audio)) = job else {
                    return;
                };
                if worker_state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .aborted
                {
                    continue;
                }
                process_job(
                    &worker_state,
                    worker_backend.as_ref(),
                    worker_cancel.as_ref(),
                    kind,
                    segment,
                    audio,
                );
            }
        });
        SegmentedStream {
            backend,
            interim_seconds,
            pause_seconds,
            max_segment_seconds,
            cancel,
            state,
            buffer: Arc::new(Mutex::new(Vec::new())),
            all: Arc::new(Mutex::new(Vec::new())),
            heard: Arc::new(Mutex::new(false)),
            silent: Arc::new(Mutex::new(0.0)),
            calib: Arc::new(Mutex::new(Vec::new())),
            threshold: Arc::new(Mutex::new(0.0)),
            last_interim_t: Arc::new(Mutex::new(clock_now)),
            last_interim_len: Arc::new(Mutex::new(0)),
            sender,
            worker: Some(worker),
            clock,
            on_update: None,
        }
    }

    /// The callback that receives the transcript after every new segment.
    pub fn on_update(&mut self, callback: Arc<dyn Fn(&str) + Send + Sync>) {
        self.on_update = Some(callback);
    }

    /// The transcript as it stands.
    pub fn text(&self) -> String {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).text()
    }

    /// How many backend calls were made.
    pub fn requests(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .requests
    }

    /// Feed audio; returns the current partial transcript.
    pub fn feed(&mut self, pcm: &[u8]) -> Result<String, STTError> {
        if self.state.lock().unwrap_or_else(|e| e.into_inner()).aborted {
            return Ok(String::new());
        }
        let level = rms_level(pcm);
        let seconds = pcm.len() as f64 / BYTES_PER_SECOND as f64;
        {
            let mut all = self.all.lock().unwrap_or_else(|e| e.into_inner());
            all.extend_from_slice(pcm);
            let mut buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
            buffer.extend_from_slice(pcm);
        }
        let threshold = *self.threshold.lock().unwrap_or_else(|e| e.into_inner());
        if threshold == 0.0 {
            let ready = {
                let mut calib = self.calib.lock().unwrap_or_else(|e| e.into_inner());
                calib.push(level);
                calib.len() >= CALIBRATION_CHUNKS
            };
            if ready {
                self.calibrate();
            }
            // Until calibrated nothing is trimmed or cut: you may already be talking.
            return Ok(self.text());
        }
        let speech = level >= threshold;
        if speech {
            *self.heard.lock().unwrap_or_else(|e| e.into_inner()) = true;
            *self.silent.lock().unwrap_or_else(|e| e.into_inner()) = 0.0;
        } else {
            let mut silent = self.silent.lock().unwrap_or_else(|e| e.into_inner());
            *silent += seconds;
        }
        let heard = *self.heard.lock().unwrap_or_else(|e| e.into_inner());
        let silent = *self.silent.lock().unwrap_or_else(|e| e.into_inner());
        let buffer_len = self.buffer.lock().unwrap_or_else(|e| e.into_inner()).len();
        if !heard {
            let keep = (PREROLL_SECONDS * BYTES_PER_SECOND as f64) as usize;
            let mut buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
            if buffer.len() > keep {
                let excess = buffer.len() - keep;
                buffer.drain(..excess);
            }
        } else if silent >= self.pause_seconds
            || buffer_len as f64 / BYTES_PER_SECOND as f64 >= self.max_segment_seconds
        {
            self.close_segment();
        } else {
            self.maybe_interim();
        }
        Ok(self.text())
    }

    /// Pick the noise threshold from the first chunks, then look back.
    fn calibrate(&self) {
        let calib = self.calib.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let minimum = calib.iter().copied().fold(f64::INFINITY, f64::min);
        let threshold = (minimum * 2.0).clamp(MIN_THRESHOLD, MAX_THRESHOLD);
        *self.threshold.lock().unwrap_or_else(|e| e.into_inner()) = threshold;
        let loud: Vec<usize> = calib
            .iter()
            .enumerate()
            .filter(|(_, level)| **level >= threshold)
            .map(|(index, _)| index)
            .collect();
        if let Some(&last) = loud.last() {
            *self.heard.lock().unwrap_or_else(|e| e.into_inner()) = true;
            *self.silent.lock().unwrap_or_else(|e| e.into_inner()) =
                (calib.len() - 1 - last) as f64 * 0.1;
        }
    }

    fn close_segment(&mut self) {
        let audio = {
            let mut buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *buffer)
        };
        let segment = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let current = state.segment;
            state.segment += 1;
            current
        };
        *self.heard.lock().unwrap_or_else(|e| e.into_inner()) = false;
        *self.silent.lock().unwrap_or_else(|e| e.into_inner()) = 0.0;
        *self
            .last_interim_len
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = 0;
        *self
            .last_interim_t
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = (self.clock)();
        self.submit(("final", segment, audio));
    }

    fn maybe_interim(&mut self) {
        if self.interim_seconds <= 0.0 {
            return;
        }
        if self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .interim_inflight
        {
            return;
        }
        let buffer_len = self.buffer.lock().unwrap_or_else(|e| e.into_inner()).len();
        let last_len = *self
            .last_interim_len
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let grown = (buffer_len as f64 - last_len as f64) / BYTES_PER_SECOND as f64;
        let last_t = *self
            .last_interim_t
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if (self.clock)() - last_t < self.interim_seconds || grown < MIN_INTERIM_GROWTH {
            return;
        }
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.interim_inflight = true;
        }
        *self
            .last_interim_t
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = (self.clock)();
        *self
            .last_interim_len
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = buffer_len;
        let segment = self.state.lock().unwrap_or_else(|e| e.into_inner()).segment;
        let audio = self
            .buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        self.submit(("interim", segment, audio));
    }

    fn submit(&self, job: (&'static str, usize, Vec<u8>)) {
        let _ = self.sender.send(Some(job));
    }

    /// Flush the stream and return the final transcript.
    pub fn finish(&mut self) -> Result<STTResult, STTError> {
        {
            let threshold = *self.threshold.lock().unwrap_or_else(|e| e.into_inner());
            let calib_empty = self
                .calib
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty();
            if threshold == 0.0 && !calib_empty {
                self.calibrate();
            }
            if *self.heard.lock().unwrap_or_else(|e| e.into_inner()) {
                self.close_segment();
            }
        }
        self.drain();
        let aborted = self.state.lock().unwrap_or_else(|e| e.into_inner()).aborted;
        if !aborted {
            self.retry_failed();
        }
        let (have_text, everything) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let have = state.results.values().any(|text| !text.is_empty());
            let all = self.all.lock().unwrap_or_else(|e| e.into_inner()).clone();
            (have, all)
        };
        let (aborted, error_count, fatal, segment) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (
                state.aborted,
                state.errors.len(),
                state.fatal.clone(),
                state.segment,
            )
        };
        if !have_text
            && segment == 0
            && !aborted
            && error_count == 0
            && fatal.is_none()
            && everything.len() > BYTES_PER_SECOND / 2
        {
            // The VAD never fired (very quiet mic?) — transcribe the whole recording.
            crate::log::get_logger("stt.segmenting")
                .info("no speech segments detected; transcribing the full recording");
            return transcribe_chunked(self.backend.as_ref(), &everything, self.cancel.as_ref());
        }
        if !have_text {
            if let Some(fatal) = fatal {
                return Err(STTError::Other(fatal));
            }
            let error = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if state.errors.is_empty() {
                    None
                } else {
                    Some(state.errors.remove(0))
                }
            };
            if let Some(error) = error {
                return Err(error);
            }
        }
        Ok(STTResult::final_text(self.text_final()))
    }

    /// The committed text, without the interim part.
    pub fn text_final(&self) -> String {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .results
            .values()
            .filter(|text| !text.is_empty())
            .cloned()
            .collect::<Vec<String>>()
            .join(" ")
    }

    /// Stop the stream without producing a result.
    pub fn abort(&mut self) {
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.aborted = true;
        }
        let _ = self.sender.send(None);
    }

    /// Wait until every queued segment has been processed.
    fn drain(&mut self) {
        let _ = self.sender.send(None);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }

    fn retry_failed(&mut self) {
        let failed: Vec<(usize, Vec<u8>)> = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.failed.iter().map(|(k, v)| (*k, v.clone())).collect()
        };
        for (segment, audio) in failed {
            {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                state.requests += 1;
            }
            let text = match self.backend.transcribe(&audio, self.cancel.as_ref()) {
                Ok(result) => result.text.trim().to_string(),
                Err(STTError::Cancelled(_)) => return,
                Err(STTError::Unintelligible(_)) => String::new(),
                Err(e) => {
                    crate::log::get_logger("stt.segmenting").warning(&format!(
                        "retry of segment {segment} failed: {}",
                        e.detail()
                    ));
                    continue;
                }
            };
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.results.insert(segment, text);
            state.failed.remove(&segment);
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.failed.is_empty() {
            state.errors.clear();
        }
    }
}

/// Process one job of the worker.
fn process_job(
    state: &Arc<Mutex<Shared>>,
    backend: &dyn SttBackend,
    cancel: Option<&CancelToken>,
    kind: &str,
    segment: usize,
    audio: Vec<u8>,
) {
    if kind == "interim" {
        let stale = {
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            let stale = segment != guard.segment;
            if stale {
                guard.interim_inflight = false;
            }
            stale
        };
        if stale {
            return;
        }
    }
    {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        guard.requests += 1;
    }
    let text = match backend.transcribe(&audio, cancel) {
        Ok(result) => result.text.trim().to_string(),
        Err(STTError::Cancelled(_)) => return,
        Err(STTError::Unintelligible(_)) => String::new(),
        Err(e) => {
            {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                if kind == "final" {
                    guard.failed.insert(segment, audio);
                    guard.errors.push(e.clone());
                } else {
                    guard.interim_inflight = false;
                }
            }
            crate::log::get_logger("stt.segmenting").warning(&format!(
                "segment {segment} ({kind}) failed: {}",
                e.detail()
            ));
            return;
        }
    };
    {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        if kind == "final" {
            guard.results.insert(segment, text);
            if guard.interim_seg == segment as i64 {
                guard.interim = String::new();
                guard.interim_seg = -1;
            }
        } else {
            guard.interim_inflight = false;
            if segment == guard.segment {
                guard.interim = text;
                guard.interim_seg = segment as i64;
            }
        }
    }
}

impl StreamSession for SegmentedStream {
    fn feed(&mut self, pcm: &[u8]) -> Result<String, STTError> {
        SegmentedStream::feed(self, pcm)
    }

    fn finish(&mut self) -> Result<STTResult, STTError> {
        SegmentedStream::finish(self)
    }

    fn abort(&mut self) {
        SegmentedStream::abort(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;

    impl SttBackend for Echo {
        fn name(&self) -> &str {
            "echo"
        }
        fn transcribe(
            &self,
            pcm: &[u8],
            _cancel: Option<&CancelToken>,
        ) -> Result<STTResult, STTError> {
            Ok(STTResult::final_text(format!("{}", pcm.len())))
        }
    }

    #[test]
    fn the_stream_commits_its_segments() {
        let backend = Arc::new(Echo);
        let mut stream = SegmentedStream::with_options(backend, 1.5, 0.1, 12.0, None);
        // Six quiet chunks calibrate the noise floor.
        for _ in 0..6 {
            stream.feed(&vec![0u8; 3200]).unwrap();
        }
        stream.feed(&vec![0xffu8; 3200]).unwrap();
        let result = stream.finish().unwrap();
        assert!(!result.text.is_empty());
    }
}
