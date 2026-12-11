use rodio::{Decoder, OutputStream, Sink};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{error, warn};

use crate::providers::ProviderError;

enum AudioCommand {
    PlayBytes(Vec<u8>, mpsc::SyncSender<Result<(), String>>),
    Pause,
    Resume,
    Stop,
    SetVolume(f32),
    Seek(Duration),
}

/// Low-latency native Rust audio playback engine powered by `rodio` + `symphonia`.
/// Runs on a dedicated OS thread so audio decoding never blocks Tokio or UI threads,
/// and reports decode errors synchronously back to the caller.
pub struct AudioEngine {
    tx: mpsc::Sender<AudioCommand>,
    is_playing: Arc<AtomicBool>,
    position_ms: Arc<AtomicU64>,
    volume_percent: Arc<AtomicU8>,
}

impl AudioEngine {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<AudioCommand>();
        let is_playing = Arc::new(AtomicBool::new(false));
        let position_ms = Arc::new(AtomicU64::new(0));
        let volume_percent = Arc::new(AtomicU8::new(80));

        let playing_flag = Arc::clone(&is_playing);
        let pos_atomic = Arc::clone(&position_ms);

        thread::Builder::new()
            .name("rodio-audio-engine".to_string())
            .spawn(move || {
                let Ok((_stream, stream_handle)) = OutputStream::try_default() else {
                    error!("Failed to initialize default audio output device");
                    return;
                };

                let Ok(sink) = Sink::try_new(&stream_handle) else {
                    error!("Failed to create rodio Sink");
                    return;
                };
                sink.set_volume(0.8);

                let mut play_started_at: Option<Instant> = None;
                let mut accumulated_ms: u64 = 0;

                loop {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(cmd) => match cmd {
                            AudioCommand::PlayBytes(bytes, reply) => {
                                sink.stop();
                                accumulated_ms = 0;
                                pos_atomic.store(0, Ordering::Relaxed);
                                match Decoder::new(Cursor::new(bytes)) {
                                    Ok(source) => {
                                        sink.append(source);
                                        sink.play();
                                        play_started_at = Some(Instant::now());
                                        playing_flag.store(true, Ordering::Relaxed);
                                        let _ = reply.send(Ok(()));
                                    }
                                    Err(err) => {
                                        let msg = format!("Audio decode failed: {}", err);
                                        warn!("{}", msg);
                                        playing_flag.store(false, Ordering::Relaxed);
                                        let _ = reply.send(Err(msg));
                                    }
                                }
                            }
                            AudioCommand::Pause => {
                                if let Some(started) = play_started_at.take() {
                                    accumulated_ms += started.elapsed().as_millis() as u64;
                                }
                                sink.pause();
                                playing_flag.store(false, Ordering::Relaxed);
                            }
                            AudioCommand::Resume => {
                                if !sink.empty() {
                                    sink.play();
                                    play_started_at = Some(Instant::now());
                                    playing_flag.store(true, Ordering::Relaxed);
                                }
                            }
                            AudioCommand::Stop => {
                                sink.stop();
                                play_started_at = None;
                                accumulated_ms = 0;
                                pos_atomic.store(0, Ordering::Relaxed);
                                playing_flag.store(false, Ordering::Relaxed);
                            }
                            AudioCommand::SetVolume(vol) => {
                                sink.set_volume(vol.clamp(0.0, 1.0));
                            }
                            AudioCommand::Seek(target) => {
                                if sink.try_seek(target).is_ok() {
                                    accumulated_ms = target.as_millis() as u64;
                                    pos_atomic.store(accumulated_ms, Ordering::Relaxed);
                                    if !sink.is_paused() && !sink.empty() {
                                        play_started_at = Some(Instant::now());
                                    }
                                }
                            }
                        },
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if sink.empty() {
                                if playing_flag.swap(false, Ordering::Relaxed) {
                                    play_started_at = None;
                                }
                            } else if let Some(started) = play_started_at {
                                let current = accumulated_ms + started.elapsed().as_millis() as u64;
                                pos_atomic.store(current, Ordering::Relaxed);
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .expect("Failed to spawn audio thread");

        Self {
            tx,
            is_playing,
            position_ms,
            volume_percent,
        }
    }

    pub fn play_bytes(&self, bytes: Vec<u8>) -> Result<(), ProviderError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(AudioCommand::PlayBytes(bytes, reply_tx))
            .map_err(|e| ProviderError::Audio(e.to_string()))?;

        match reply_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(msg)) => Err(ProviderError::Audio(msg)),
            Err(_) => Err(ProviderError::Audio("Audio engine timed out decoding stream".to_string())),
        }
    }

    pub fn pause(&self) -> Result<(), ProviderError> {
        self.tx
            .send(AudioCommand::Pause)
            .map_err(|e| ProviderError::Audio(e.to_string()))
    }

    pub fn resume(&self) -> Result<(), ProviderError> {
        self.tx
            .send(AudioCommand::Resume)
            .map_err(|e| ProviderError::Audio(e.to_string()))
    }

    pub fn stop(&self) -> Result<(), ProviderError> {
        self.tx
            .send(AudioCommand::Stop)
            .map_err(|e| ProviderError::Audio(e.to_string()))
    }

    pub fn set_volume(&self, percent: u8) -> Result<(), ProviderError> {
        let clamped = percent.min(100);
        self.volume_percent.store(clamped, Ordering::Relaxed);
        self.tx
            .send(AudioCommand::SetVolume(clamped as f32 / 100.0))
            .map_err(|e| ProviderError::Audio(e.to_string()))
    }

    pub fn seek(&self, position_ms: u64) -> Result<(), ProviderError> {
        self.tx
            .send(AudioCommand::Seek(Duration::from_millis(position_ms)))
            .map_err(|e| ProviderError::Audio(e.to_string()))
    }

    pub fn is_playing(&self) -> bool {
        self.is_playing.load(Ordering::Relaxed)
    }

    pub fn position_ms(&self) -> u64 {
        self.position_ms.load(Ordering::Relaxed)
    }

    pub fn volume_percent(&self) -> u8 {
        self.volume_percent.load(Ordering::Relaxed)
    }
}
