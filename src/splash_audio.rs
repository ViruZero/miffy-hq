// Lightweight splash-intro audio playback.
//
// The track is optional: if no file exists, playback is a silent no-op and the
// app keeps running. Put the audio next to the splash art in `assets/`:
//   assets/splash_audio.wav  (preferred)
//   assets/splash_audio.ogg / .mp3 / .m4a / .flac
// An intro video is also accepted: its audio track is decoded directly:
//   assets/splash_intro.mp4
//
// The splash starts the track at frame 0 and fades the volume out over the
// final half second of the full clip, so the wind whoosh and closing chime stay
// locked to the video. Skipping the splash uses a quick fade so it never clicks.

use rodio::{Decoder, MixerDeviceSink, Player};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const VOLUME: f32 = 0.85;
const FADE_STEP_MS: u64 = 20;
const TRACK_CANDIDATES: &[&str] = &[
    "assets/splash_audio.wav",
    "assets/splash_audio.ogg",
    "assets/splash_audio.mp3",
    "assets/splash_audio.m4a",
    "assets/splash_audio.flac",
    "assets/splash_intro.mp4",
];

enum Cmd {
    Play,
    FadeOut { duration: Duration, generation: u32 },
    Stop,
    Quit,
}

/// Handle for the splash intro track. Cheap to clone; all audio device work
/// happens on a private thread so the UI never blocks on the sound card.
#[derive(Clone)]
pub struct SplashAudio {
    inner: Arc<AudioHandle>,
}

/// Shared owner of the worker channel: the worker stops only when the last
/// handle goes away, not when one callback closure is dropped.
struct AudioHandle {
    tx: Sender<Cmd>,
    /// Bumped whenever playback is restarted or stopped, so an in-flight
    /// volume fade stops touching a newer sound.
    generation: Arc<AtomicU32>,
}

impl Drop for AudioHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
    }
}

impl SplashAudio {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let generation = Arc::new(AtomicU32::new(0));
        if resolve_track().is_none() {
            log_missing();
        }
        let worker_generation = generation.clone();
        let _ = thread::Builder::new()
            .name("splash-audio".to_string())
            .spawn(move || audio_worker(rx, worker_generation));
        Self {
            inner: Arc::new(AudioHandle { tx, generation }),
        }
    }

    /// Start the intro track from the beginning, or restart it on replay.
    pub fn play(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.inner.tx.send(Cmd::Play);
    }

    /// Ease the volume to zero over `duration`, then stop the player.
    /// A new fade (or Play/Stop) cancels a fade that is still running.
    pub fn fade_out(&self, duration: Duration) {
        let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.inner.tx.send(Cmd::FadeOut {
            duration,
            generation,
        });
    }

    /// Stop playback immediately and release the current track (safe to call
    /// at any time). Also cancels a fade that is still running.
    pub fn stop(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.inner.tx.send(Cmd::Stop);
    }
}

fn resolve_track() -> Option<PathBuf> {
    TRACK_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

fn abs_display(path: &Path) -> String {
    if path.is_absolute() {
        path.display().to_string()
    } else {
        std::env::current_dir()
            .unwrap_or_default()
            .join(path)
            .display()
            .to_string()
    }
}

fn log_missing() {
    let target = abs_display(Path::new(TRACK_CANDIDATES[0]));
    eprintln!(
        "[splash-audio] No intro audio found. Drop a track at {} (or .ogg/.mp3/.m4a/.flac in assets/), \
         or an intro video at assets/splash_intro.mp4. The splash runs silently until then.",
        target
    );
}

fn audio_worker(rx: Receiver<Cmd>, generation: Arc<AtomicU32>) {
    let mut device: Option<(MixerDeviceSink, Player)> = None;
    let mut printed_missing = resolve_track().is_none();

    // Open the output device before the splash needs it, so playing at frame 0
    // does not wait on the sound card and drift behind the video.
    if !printed_missing {
        if let Ok(handle) = rodio::DeviceSinkBuilder::open_default_sink() {
            let player = Player::connect_new(&handle.mixer());
            player.set_volume(VOLUME);
            device = Some((handle, player));
        }
    }

    loop {
        let cmd = match rx.recv() {
            Ok(c) => c,
            Err(_) => return,
        };
        match cmd {
            Cmd::Quit => {
                if let Some((_, player)) = device.as_ref() {
                    player.stop();
                }
                return;
            }
            Cmd::Stop => {
                if let Some((_, player)) = device.as_ref() {
                    player.stop();
                }
            }
            Cmd::FadeOut {
                duration,
                generation: fade_generation,
            } => {
                let Some((_, player)) = device.as_ref() else {
                    continue;
                };
                let total_ms = duration.as_millis().max(1) as u64;
                let mut elapsed_ms = 0u64;
                while elapsed_ms < total_ms {
                    if generation.load(Ordering::SeqCst) != fade_generation {
                        break;
                    }
                    let remaining = (total_ms - elapsed_ms) as f32 / total_ms as f32;
                    // Squared falloff: a gentle tail that reaches true silence.
                    player.set_volume(VOLUME * remaining * remaining);
                    let step = FADE_STEP_MS.min(total_ms - elapsed_ms);
                    thread::sleep(Duration::from_millis(step));
                    elapsed_ms += step;
                }
                // Never stop a track that a newer Play/Stop command owns.
                if generation.load(Ordering::SeqCst) == fade_generation {
                    player.set_volume(0.0);
                    player.stop();
                    player.set_volume(VOLUME);
                }
            }
            Cmd::Play => {
                let Some(path) = resolve_track() else {
                    if !printed_missing {
                        log_missing();
                        printed_missing = true;
                    }
                    continue;
                };

                if device.is_none() {
                    match rodio::DeviceSinkBuilder::open_default_sink() {
                        Ok(handle) => {
                            let player = Player::connect_new(&handle.mixer());
                            player.set_volume(VOLUME);
                            device = Some((handle, player));
                        }
                        Err(err) => {
                            eprintln!("[splash-audio] Could not open the audio output device: {}", err);
                            continue;
                        }
                    }
                }
                let Some((_, player)) = device.as_ref() else { continue };
                player.stop();
                player.set_volume(VOLUME);

                let opened = File::open(&path).map_err(|e| e.to_string()).and_then(|file| {
                    Decoder::try_from(file).map_err(|e| e.to_string())
                });
                match opened {
                    Ok(source) => {
                        let _ = player.append(source);
                    }
                    Err(err) => {
                        // Bad or unsupported file: keep the splash silent, never crash.
                        eprintln!(
                            "[splash-audio] Could not decode {}: {}",
                            abs_display(&path),
                            err
                        );
                    }
                }
            }
        }
    }
}
