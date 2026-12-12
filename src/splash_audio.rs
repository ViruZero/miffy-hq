// Lightweight splash-intro audio playback.
//
// The track is optional: if no file exists, playback is a silent no-op and the
// app keeps running. Put the audio next to the splash art in `assets/`:
//   assets/splash_audio.wav  (preferred)
//   assets/splash_audio.ogg / .mp3 / .m4a / .flac
// An intro video is also accepted: its audio track is decoded directly:
//   assets/splash_intro.mp4

use rodio::{Decoder, MixerDeviceSink, Player};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread;

const VOLUME: f32 = 0.85;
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
}

impl Drop for AudioHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
    }
}

impl SplashAudio {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        if resolve_track().is_none() {
            log_missing();
        }
        let _ = thread::Builder::new()
            .name("splash-audio".to_string())
            .spawn(move || audio_worker(rx));
        Self { inner: Arc::new(AudioHandle { tx }) }
    }

    /// Start the intro track from the beginning, or restart it on replay.
    pub fn play(&self) {
        let _ = self.inner.tx.send(Cmd::Play);
    }

    /// Stop playback and release the current track (safe to call at any time).
    pub fn stop(&self) {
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

fn audio_worker(rx: Receiver<Cmd>) {
    let mut device: Option<(MixerDeviceSink, Player)> = None;
    let mut printed_missing = resolve_track().is_none();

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
