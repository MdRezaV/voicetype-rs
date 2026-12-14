//! Audio capture: 16 kHz mono int16, bounded buffering, level metering.
//!
//! Two backends are available:
//!
//! * [`AudioCapture`] — the ALSA device directly (the original's PortAudio backend).
//! * [`PipeWireCapture`] — the `pw-cat` command line client of the PipeWire server.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::log::get_logger;

pub const SAMPLE_RATE: u32 = 16000;
pub const SAMPLE_WIDTH: usize = 2; // int16
pub const INT16_MAX: f64 = 32768.0;

/// The PipeWire capture tool, shipped by `pipewire-audio`.
pub const PIPEWIRE_TOOL: &str = "pw-cat";

/// A user-facing audio problem (no device, permission denied, …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioError(pub String);

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AudioError {}

/// Normalized RMS (0..1) of little-endian int16 mono PCM.
pub fn rms_level(pcm: &[u8]) -> f64 {
    let n = pcm.len() / SAMPLE_WIDTH;
    if n == 0 {
        return 0.0;
    }
    let mut acc: i64 = 0;
    for chunk in pcm[..n * SAMPLE_WIDTH].as_chunks::<2>().0 {
        let sample = i16::from_le_bytes([chunk[0], chunk[1]]) as i64;
        acc += sample * sample;
    }
    f64::min(1.0, (acc as f64 / n as f64).sqrt() / INT16_MAX)
}

/// A thread-safe FIFO of PCM chunks capped at `max_bytes`; drops the oldest data on overflow.
#[derive(Debug, Default)]
pub struct BoundedPcmBuffer {
    pub max_bytes: usize,
    chunks: Mutex<VecDeque<Vec<u8>>>,
    size: Mutex<usize>,
    dropped_bytes: Mutex<usize>,
}

impl BoundedPcmBuffer {
    pub fn new(max_bytes: usize) -> BoundedPcmBuffer {
        BoundedPcmBuffer {
            max_bytes,
            chunks: Mutex::new(VecDeque::new()),
            size: Mutex::new(0),
            dropped_bytes: Mutex::new(0),
        }
    }

    pub fn push(&self, chunk: Vec<u8>) {
        let mut chunks = self.chunks.lock().unwrap_or_else(|e| e.into_inner());
        let mut size = self.size.lock().unwrap_or_else(|e| e.into_inner());
        let mut dropped = self.dropped_bytes.lock().unwrap_or_else(|e| e.into_inner());
        chunks.push_back(chunk);
        *size += chunks.back().map(|c| c.len()).unwrap_or(0);
        while *size > self.max_bytes && chunks.len() > 1 {
            let old = chunks.pop_front().unwrap_or_default();
            *size -= old.len();
            *dropped += old.len();
        }
    }

    pub fn get_all(&self) -> Vec<u8> {
        let chunks = self.chunks.lock().unwrap_or_else(|e| e.into_inner());
        chunks.iter().flatten().copied().collect()
    }

    pub fn drain(&self) -> Vec<u8> {
        let mut chunks = self.chunks.lock().unwrap_or_else(|e| e.into_inner());
        let mut size = self.size.lock().unwrap_or_else(|e| e.into_inner());
        let data: Vec<u8> = chunks.drain(..).flatten().collect();
        *size = 0;
        data
    }

    pub fn len(&self) -> usize {
        *self.size.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn dropped_bytes(&self) -> usize {
        *self.dropped_bytes.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Write `pcm` as a mono 16-bit WAV file.
pub fn save_wav(path: &Path, pcm: &[u8], sample_rate: u32) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let data_len = pcm.len() as u32;
    let mut out: Vec<u8> = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm);
    let mut file = std::fs::File::create(path)?;
    file.write_all(&out)?;
    Ok(())
}

/// True when this session has a PipeWire server to talk to.
pub fn pipewire_available(env: &std::collections::BTreeMap<String, String>) -> bool {
    if env.get("PIPEWIRE_REMOTE").is_some_and(|v| !v.is_empty()) {
        return true;
    }
    let runtime = env
        .get("XDG_RUNTIME_DIR")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("/run/user/{}", unsafe { libc::getuid() }));
    Path::new(&runtime).join("pipewire-0").exists()
}

/// A microphone stream.
pub trait Capture: Send + Sync {
    /// Start capturing; `on_chunk` runs on the capture thread.
    fn start(&self) -> Result<(), AudioError>;
    /// Stop capturing and return everything buffered.
    fn stop(&self) -> Vec<u8>;
    /// Whether the stream is running.
    fn running(&self) -> bool;
}

/// Streams the microphone through the PipeWire server.
///
/// PortAudio's ALSA backend opens the raw codec (`hw:0,0`) and keeps it open
/// exclusively.  PipeWire's own capture of the very same device then fails with
/// `EBUSY` and the microphone disappears from the whole desktop.  `pw-cat` is a
/// native PipeWire client: the server keeps owning the hardware, so every other
/// application can still record.
pub struct PipeWireCapture {
    on_chunk: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    on_error: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub device: String,
    pub blocksize: usize,
    pub buffer: Arc<BoundedPcmBuffer>,
    tool: String,
    process: Mutex<Option<std::process::Child>>,
    stopping: Arc<Mutex<bool>>,
    stderr: Arc<Mutex<Vec<String>>>,
}

impl PipeWireCapture {
    pub fn new(
        on_chunk: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
        on_error: Option<Arc<dyn Fn(String) + Send + Sync>>,
        device: &str,
        blocksize: usize,
        max_buffer_seconds: f64,
    ) -> PipeWireCapture {
        PipeWireCapture {
            on_chunk,
            on_error,
            device: device.to_string(),
            blocksize,
            buffer: Arc::new(BoundedPcmBuffer::new(
                (max_buffer_seconds * SAMPLE_RATE as f64) as usize * SAMPLE_WIDTH,
            )),
            tool: PIPEWIRE_TOOL.to_string(),
            process: Mutex::new(None),
            stopping: Arc::new(Mutex::new(false)),
            stderr: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// The command that captures the microphone.
    pub fn command(&self) -> Vec<String> {
        let mut cmd = vec![
            self.tool.clone(),
            "--record".into(),
            "--raw".into(),
            "--rate".into(),
            SAMPLE_RATE.to_string(),
            "--channels".into(),
            "1".into(),
            "--format".into(),
            "s16".into(),
        ];
        if !self.device.is_empty() {
            cmd.push("--target".into());
            cmd.push(self.device.clone());
        }
        cmd.push("-".into());
        cmd
    }
}

impl Capture for PipeWireCapture {
    fn start(&self) -> Result<(), AudioError> {
        let mut process = self.process.lock().unwrap_or_else(|e| e.into_inner());
        if process.is_some() {
            return Ok(());
        }
        self.buffer.drain();
        {
            let mut stderr = self.stderr.lock().unwrap_or_else(|e| e.into_inner());
            stderr.clear();
        }
        *self.stopping.lock().unwrap_or_else(|e| e.into_inner()) = false;
        let mut child = Command::new(&self.tool)
            .args(&self.command()[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    AudioError(format!(
                        "cannot open microphone: {} is not installed (pacman -S pipewire-audio)",
                        self.tool
                    ))
                } else {
                    AudioError(format!("cannot open microphone: {e}"))
                }
            })?;
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let buffer = Arc::clone(&self.buffer);
        let on_chunk = Arc::clone(&self.on_chunk);
        let blocksize = self.blocksize;
        let stderr_lines = Arc::clone(&self.stderr);
        let stopping = Arc::clone(&self.stopping);
        let on_error = self.on_error.clone();
        let tool = self.tool.clone();
        std::thread::spawn(move || {
            let mut stdout = match stdout.take() {
                Some(s) => s,
                None => return,
            };
            let mut pending: Vec<u8> = Vec::new();
            let mut chunk = vec![0u8; blocksize * SAMPLE_WIDTH];
            loop {
                let read = match stdout.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(_) => break,
                };
                pending.extend_from_slice(&chunk[..read]);
                let whole = pending.len() - (pending.len() % SAMPLE_WIDTH);
                if whole == 0 {
                    continue;
                }
                let ready: Vec<u8> = pending.drain(..whole).collect();
                buffer.push(ready.clone());
                on_chunk(ready);
            }
            if let Some(mut stderr) = stderr.take() {
                let mut raw = Vec::new();
                let _ = stderr.read_to_end(&mut raw);
                let text = String::from_utf8_lossy(&raw).to_string();
                let mut lines = stderr_lines.lock().unwrap_or_else(|e| e.into_inner());
                for line in text.lines() {
                    let line = line.trim();
                    if !line.is_empty() {
                        lines.push(line.to_string());
                    }
                }
            }
            // The capture ended on its own: report it, unless it was stopped.
            if !*stopping.lock().unwrap_or_else(|e| e.into_inner()) {
                let detail = stderr_lines
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .last()
                    .cloned()
                    .unwrap_or_else(|| format!("{} exited unexpectedly", tool));
                get_logger("audio")
                    .error(&format!("PipeWire capture ended unexpectedly: {detail}"));
                if let Some(callback) = &on_error {
                    callback(format!("Microphone unavailable: {detail}"));
                }
            }
        });
        *process = Some(child);
        Ok(())
    }

    fn stop(&self) -> Vec<u8> {
        let mut process = self.process.lock().unwrap_or_else(|e| e.into_inner());
        *self.stopping.lock().unwrap_or_else(|e| e.into_inner()) = true;
        if let Some(child) = process.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        *process = None;
        self.buffer.drain()
    }

    fn running(&self) -> bool {
        self.process
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }
}

/// Streams the microphone audio from the ALSA device.
///
/// The interface mirrors [`PipeWireCapture`].
pub struct AudioCapture {
    on_chunk: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    on_error: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub device: String,
    pub blocksize: usize,
    pub buffer: Arc<BoundedPcmBuffer>,
    running: Arc<Mutex<bool>>,
}

impl AudioCapture {
    pub fn new(
        on_chunk: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
        on_error: Option<Arc<dyn Fn(String) + Send + Sync>>,
        device: &str,
        blocksize: usize,
        max_buffer_seconds: f64,
    ) -> AudioCapture {
        AudioCapture {
            on_chunk,
            on_error,
            device: device.to_string(),
            blocksize,
            buffer: Arc::new(BoundedPcmBuffer::new(
                (max_buffer_seconds * SAMPLE_RATE as f64) as usize * SAMPLE_WIDTH,
            )),
            running: Arc::new(Mutex::new(false)),
        }
    }
}

impl Capture for AudioCapture {
    fn start(&self) -> Result<(), AudioError> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if *running {
            return Ok(());
        }
        self.buffer.drain();
        let device = self.device.clone();
        let blocksize = self.blocksize;
        let buffer = Arc::clone(&self.buffer);
        let on_chunk = Arc::clone(&self.on_chunk);
        let on_error = self.on_error.clone();
        let running_flag = Arc::clone(&self.running);
        *running = true;
        std::thread::spawn(move || {
            let result = alsa_capture(&device, blocksize, &buffer, &on_chunk);
            if let Err(e) = result {
                get_logger("audio").error(&format!("cannot open microphone: {e}"));
                if let Some(callback) = &on_error {
                    callback(format!("Microphone disconnected: {e}"));
                }
            }
            *running_flag.lock().unwrap_or_else(|e| e.into_inner()) = false;
        });
        Ok(())
    }

    fn stop(&self) -> Vec<u8> {
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.buffer.drain()
    }

    fn running(&self) -> bool {
        *self.running.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Capture from the ALSA device.
fn alsa_capture(
    device: &str,
    blocksize: usize,
    buffer: &Arc<BoundedPcmBuffer>,
    on_chunk: &Arc<dyn Fn(Vec<u8>) + Send + Sync>,
) -> Result<(), String> {
    use alsa::device_name::HintIter;
    use alsa::pcm::{Format, HwParams, PCM};
    use alsa::Direction;
    use alsa::ValueOr;

    let device_name = if device.is_empty() {
        "default".to_string()
    } else if device.chars().all(|c| c.is_ascii_digit()) {
        let index: usize = device.parse().unwrap_or(0);
        HintIter::new_str(None, "pcm")
            .map_err(|e| e.to_string())?
            .filter_map(|hint| hint.name)
            .nth(index)
            .ok_or_else(|| format!("no input device matching '{device}'"))?
    } else {
        let needle = device.to_lowercase();
        HintIter::new_str(None, "pcm")
            .map_err(|e| e.to_string())?
            .filter_map(|hint| hint.name)
            .find(|name| name.to_lowercase().contains(&needle))
            .ok_or_else(|| format!("no input device matching '{device}'"))?
    };

    let pcm = PCM::new(&device_name, Direction::Capture, false)
        .map_err(|e| format!("cannot open microphone: {e}"))?;
    let hwp = HwParams::any(&pcm).map_err(|e| e.to_string())?;
    hwp.set_channels(1).map_err(|e| e.to_string())?;
    hwp.set_rate(SAMPLE_RATE, ValueOr::Nearest)
        .map_err(|e| e.to_string())?;
    hwp.set_format(Format::s16()).map_err(|e| e.to_string())?;
    hwp.set_period_size_near(blocksize as alsa::pcm::Frames, ValueOr::Nearest)
        .map_err(|e| e.to_string())?;
    pcm.hw_params(&hwp).map_err(|e| e.to_string())?;

    let io = pcm.io_bytes();
    let mut samples: Vec<u8> = vec![0; blocksize * SAMPLE_WIDTH];
    loop {
        let read = io.readi(&mut samples).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        let bytes = samples[..read].to_vec();
        buffer.push(bytes.clone());
        on_chunk(bytes);
    }
    Ok(())
}

/// Pick the capture backend that fits this system.
///
/// `auto` prefers PipeWire when the session has one and the user did not pin a
/// device: the ALSA backend takes the codec away from the audio server, which
/// breaks the microphone for the entire desktop.
pub fn create_capture(
    on_chunk: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    on_error: Option<Arc<dyn Fn(String) + Send + Sync>>,
    device: &str,
    backend: &str,
    blocksize: usize,
    max_buffer_seconds: f64,
) -> Box<dyn Capture> {
    let mode = backend.trim().to_lowercase();
    let mode = if ["auto", "pipewire", "portaudio"].contains(&mode.as_str()) {
        mode
    } else {
        "auto".to_string()
    };
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    if mode == "pipewire" || (mode == "auto" && device.is_empty() && pipewire_available(&env)) {
        Box::new(PipeWireCapture::new(
            on_chunk,
            on_error,
            device,
            blocksize,
            max_buffer_seconds,
        ))
    } else {
        Box::new(AudioCapture::new(
            on_chunk,
            on_error,
            device,
            blocksize,
            max_buffer_seconds,
        ))
    }
}

impl crate::dispatcher::AudioSource for AudioSourceAdapter {
    fn start(&self) -> Result<(), String> {
        self.capture.start().map_err(|e| e.0)
    }

    fn stop(&self) -> Vec<u8> {
        self.capture.stop()
    }
}

/// The adapter that plugs a [`Capture`] into the dispatcher.
pub struct AudioSourceAdapter {
    capture: Arc<dyn Capture>,
}

impl AudioSourceAdapter {
    pub fn new(
        on_chunk: impl Fn(Vec<u8>) + Send + Sync + 'static,
        device: &str,
        backend: &str,
        blocksize: usize,
        max_buffer_seconds: f64,
    ) -> AudioSourceAdapter {
        let callback: Arc<dyn Fn(Vec<u8>) + Send + Sync> = Arc::new(on_chunk);
        let capture = create_capture(
            callback,
            None,
            device,
            backend,
            blocksize,
            max_buffer_seconds,
        );
        AudioSourceAdapter {
            capture: Arc::from(capture),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_of_silence_is_zero() {
        assert_eq!(rms_level(&[]), 0.0);
        assert_eq!(rms_level(&[0, 0, 0, 0]), 0.0);
    }

    #[test]
    fn the_level_of_full_scale_is_just_below_one() {
        let pcm: Vec<u8> = vec![0xff, 0x7f];
        assert!((rms_level(&pcm) - 32767.0 / 32768.0).abs() < 1e-12);
    }

    #[test]
    fn the_buffer_drops_the_oldest_data() {
        let buffer = BoundedPcmBuffer::new(4);
        buffer.push(vec![1, 2]);
        buffer.push(vec![3, 4]);
        buffer.push(vec![5, 6]);
        assert_eq!(buffer.len(), 4);
        assert_eq!(buffer.get_all(), vec![3, 4, 5, 6]);
        assert_eq!(buffer.dropped_bytes(), 2);
    }
}
