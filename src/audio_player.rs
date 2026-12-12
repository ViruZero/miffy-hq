// Focus-audio engine for the Study/Timer tab.
//
// Two independent rodio players share one output device, so lofi music and
// ambient rain can play together and each has its own volume. Built-in music
// is generated locally as seamless WAV loops; custom files are read from
// assets/music, and saved links are downloaded before they are decoded.
// Playback never depends on a browser, Windows Media Foundation, or a
// temporary YouTube stream URL.

use rodio::{Decoder, MixerDeviceSink, Player};
use std::f32::consts::PI;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Music,
    Ambient,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChannelSnapshot {
    pub playing: bool,
    pub paused: bool,
    pub loading: bool,
    pub volume_pct: i32,
    pub title: String,
    pub error: Option<String>,
}

struct ChannelState {
    volume: f32,
    playing: bool,
    paused: bool,
    loading: bool,
    title: String,
    error: Option<String>,
    path: Option<PathBuf>,
    started: Instant,
}

impl ChannelState {
    fn new(volume: f32) -> Self {
        Self {
            volume,
            playing: false,
            paused: false,
            loading: false,
            title: String::new(),
            error: None,
            path: None,
            started: Instant::now(),
        }
    }
}

struct Device {
    // Kept alive for as long as either player exists.
    _sink: MixerDeviceSink,
    music: Player,
    ambient: Player,
}

pub struct AudioPlayer {
    device: Option<Device>,
    music: ChannelState,
    ambient: ChannelState,
    looping: bool,
}

impl AudioPlayer {
    pub fn new(audio_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&audio_dir);
        Self {
            device: None,
            music: ChannelState::new(0.60),
            ambient: ChannelState::new(0.32),
            looping: true,
        }
    }

    pub fn is_looping(&self) -> bool {
        self.looping
    }

    pub fn toggle_loop(&mut self) {
        self.looping = !self.looping;
        // Decoders are built with the current mode, so restart any live track
        // to make Loop ON/OFF take effect now instead of on the next track.
        let restarts: Vec<(Channel, PathBuf, String, bool)> = [Channel::Music, Channel::Ambient]
            .into_iter()
            .filter_map(|channel| {
                let state = self.state(channel);
                if !state.playing || state.loading {
                    return None;
                }
                state
                    .path
                    .clone()
                    .map(|path| (channel, path, state.title.clone(), state.paused))
            })
            .collect();
        for (channel, path, title, was_paused) in restarts {
            if self.play(channel, &path, &title).is_ok() && was_paused {
                self.toggle_pause(channel);
            }
        }
    }

    pub fn set_volume(&mut self, channel: Channel, value: f32) {
        let value = value.clamp(0.0, 1.0);
        self.state_mut(channel).volume = value;
        if let Some(player) = self.player(channel) {
            player.set_volume(value);
        }
    }

    pub fn adjust_volume(&mut self, channel: Channel, delta: f32) {
        let value = self.state(channel).volume + delta;
        self.set_volume(channel, value);
    }

    /// Stop the current track and mark the channel as preparing a new one.
    /// A slow network download never leaves the old track playing under a
    /// "Loading..." label.
    pub fn begin_load(&mut self, channel: Channel, title: &str) {
        if let Some(player) = self.player(channel) {
            player.stop();
        }
        let state = self.state_mut(channel);
        state.playing = false;
        state.paused = false;
        state.loading = true;
        state.title = title.to_string();
        state.error = None;
        state.path = None;
        state.started = Instant::now();
    }

    pub fn fail(&mut self, channel: Channel, message: &str) {
        let state = self.state_mut(channel);
        state.playing = false;
        state.paused = false;
        state.loading = false;
        state.error = Some(message.to_string());
        state.path = None;
    }

    pub fn play(&mut self, channel: Channel, path: &Path, title: &str) -> Result<(), String> {
        if let Err(err) = self.ensure_device() {
            self.fail(channel, &err);
            return Err(err);
        }

        let volume = self.state(channel).volume;
        if let Some(player) = self.player(channel) {
            player.stop();
            player.set_volume(volume);
        }

        let file = match File::open(path) {
            Ok(file) => file,
            Err(_) => {
                let message = format!("Missing audio: {}", path.display());
                self.fail(channel, &message);
                return Err(message);
            }
        };

        if self.looping {
            match Decoder::new_looped(file) {
                Ok(source) => {
                    if let Some(player) = self.player(channel) {
                        player.append(source);
                    }
                }
                Err(err) => {
                    let message = format!("Cannot decode {}: {}", path.display(), err);
                    self.fail(channel, &message);
                    return Err(message);
                }
            }
        } else {
            match Decoder::try_from(file) {
                Ok(source) => {
                    if let Some(player) = self.player(channel) {
                        player.append(source);
                    }
                }
                Err(err) => {
                    let message = format!("Cannot decode {}: {}", path.display(), err);
                    self.fail(channel, &message);
                    return Err(message);
                }
            }
        }

        let state = self.state_mut(channel);
        state.playing = true;
        state.paused = false;
        state.loading = false;
        state.title = title.to_string();
        state.error = None;
        state.path = Some(path.to_path_buf());
        state.started = Instant::now();
        Ok(())
    }

    pub fn toggle_pause(&mut self, channel: Channel) {
        let (playing, paused) = {
            let state = self.state(channel);
            (state.playing, state.paused)
        };
        if !playing {
            return;
        }
        if let Some(player) = self.player(channel) {
            if paused {
                player.play();
            } else {
                player.pause();
            }
        }
        self.state_mut(channel).paused = !paused;
    }

    pub fn stop(&mut self, channel: Channel) {
        if let Some(player) = self.player(channel) {
            player.stop();
        }
        let state = self.state_mut(channel);
        state.playing = false;
        state.paused = false;
        state.loading = false;
        state.title.clear();
        state.error = None;
        state.path = None;
    }

    pub fn stop_all(&mut self) {
        self.stop(Channel::Music);
        self.stop(Channel::Ambient);
    }

    pub fn snapshot(&mut self, channel: Channel) -> ChannelSnapshot {
        let empty = self.player(channel).map(|p| p.empty()).unwrap_or(true);
        let state = self.state_mut(channel);
        // A non-looping track reaches the end of the queue by itself.
        if state.playing
            && !state.paused
            && !state.loading
            && state.started.elapsed() > Duration::from_millis(300)
            && empty
        {
            state.playing = false;
            state.paused = false;
        }
        ChannelSnapshot {
            playing: state.playing,
            paused: state.paused,
            loading: state.loading,
            volume_pct: (state.volume * 100.0).round() as i32,
            title: state.title.clone(),
            error: state.error.clone(),
        }
    }

    pub fn shutdown(&mut self) {
        self.stop_all();
        // Dropping the sink closes the output stream. The players stop first
        // so no callback can touch a released device during exit.
        self.device = None;
    }

    fn ensure_device(&mut self) -> Result<(), String> {
        if self.device.is_some() {
            return Ok(());
        }
        let sink = rodio::DeviceSinkBuilder::open_default_sink()
            .map_err(|err| format!("Audio output unavailable: {}", err))?;
        let music = Player::connect_new(&sink.mixer());
        let ambient = Player::connect_new(&sink.mixer());
        music.set_volume(self.music.volume);
        ambient.set_volume(self.ambient.volume);
        self.device = Some(Device {
            _sink: sink,
            music,
            ambient,
        });
        Ok(())
    }

    fn player(&self, channel: Channel) -> Option<&Player> {
        self.device.as_ref().map(|device| match channel {
            Channel::Music => &device.music,
            Channel::Ambient => &device.ambient,
        })
    }

    fn state(&self, channel: Channel) -> &ChannelState {
        match channel {
            Channel::Music => &self.music,
            Channel::Ambient => &self.ambient,
        }
    }

    fn state_mut(&mut self, channel: Channel) -> &mut ChannelState {
        match channel {
            Channel::Music => &mut self.music,
            Channel::Ambient => &mut self.ambient,
        }
    }

    /// Resolve a saved track source to a local file. Built-in tracks are
    /// synthesized, YouTube links are downloaded with yt-dlp, direct links are
    /// downloaded with ureq, and plain paths are checked on disk.
    pub fn resolve_source_path(audio_dir: &Path, source: &str) -> Result<PathBuf, String> {
        let source = source.trim();
        if source.is_empty() {
            return Err("No audio source set for this track".to_string());
        }
        if let Some(kind) = source.strip_prefix("synth://") {
            return ensure_synth_wav(audio_dir, kind);
        }
        if source.to_lowercase().contains("spotify.com") || source.starts_with("spotify:") {
            return Err("Spotify uses DRM; use a local file or a direct audio link".to_string());
        }
        if source.starts_with("ytsearch")
            || source.to_lowercase().contains("youtube.com")
            || source.to_lowercase().contains("youtu.be")
        {
            return download_youtube_audio(audio_dir, source);
        }
        if source.starts_with("http://") || source.starts_with("https://") {
            return download_stream(audio_dir, source);
        }
        let path = PathBuf::from(source);
        if path.is_file() {
            Ok(path)
        } else {
            Err(format!("Missing audio file: {}", source))
        }
    }
}

fn find_ytdlp_bin() -> PathBuf {
    let local = PathBuf::from("data").join("tools").join("yt-dlp.exe");
    if local.is_file() {
        return local;
    }
    PathBuf::from("yt-dlp")
}

fn download_youtube_audio(audio_dir: &Path, source: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(audio_dir)
        .map_err(|err| format!("Cannot create audio cache: {}", err))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = audio_dir.join(format!("yt_{}.m4a", stamp));

    let bin = find_ytdlp_bin();
    let mut cmd = Command::new(&bin);
    cmd.args([
        "-f",
        "140/bestaudio[ext=m4a]/bestaudio",
        "--no-playlist",
        "--no-warnings",
        "--force-overwrites",
        "-o",
    ]);
    cmd.arg(&path);
    if source.starts_with("ytsearch") {
        cmd.args(["--match-filter", "!is_live"]);
    }
    cmd.arg(source);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|_| {
        "YouTube music needs data/tools/yt-dlp.exe or yt-dlp on PATH".to_string()
    })?;
    if !out.status.success() || !path.is_file() {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("YouTube download failed");
        return Err(format!("YouTube music failed: {}", line.trim()));
    }
    Ok(path)
}

fn download_stream(audio_dir: &Path, url: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(audio_dir)
        .map_err(|err| format!("Cannot create audio cache: {}", err))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = audio_dir.join(format!("stream_{}.audio", stamp));

    let response = ureq::get(url)
        .set("User-Agent", "MiffyHQ/0.1")
        .timeout(Duration::from_secs(30))
        .call()
        .map_err(|err| format!("Could not open audio link: {}", err))?;
    // A live radio stream never ends. Cap the download so the player can still
    // start with a long local buffer instead of hanging forever.
    let mut reader = response.into_reader().take(160 * 1024 * 1024);
    let mut file = File::create(&path)
        .map_err(|err| format!("Cannot save audio link: {}", err))?;
    std::io::copy(&mut reader, &mut file)
        .map_err(|err| format!("Audio download stopped: {}", err))?;
    if file.metadata().map(|m| m.len()).unwrap_or(0) < 4096 {
        let _ = std::fs::remove_file(&path);
        return Err("That link did not return an audio file".to_string());
    }
    Ok(path)
}

fn ensure_synth_wav(audio_dir: &Path, kind: &str) -> Result<PathBuf, String> {
    let _ = std::fs::create_dir_all(audio_dir);
    let path = audio_dir.join(format!("ambient_v3_{}.wav", kind));
    if path.is_file() {
        return Ok(path);
    }

    let sr = 44_100u32;
    let loop_secs = if kind == "lofi" { 24 } else { 16 };
    let loop_len = (sr * loop_secs) as usize;
    let xfade = (sr * 2) as usize;
    let raw_len = loop_len + xfade;

    let mut raw_l = vec![0.0f32; raw_len];
    let mut raw_r = vec![0.0f32; raw_len];
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_u = || -> f32 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (((seed >> 33) as f32) / (u32::MAX as f32 / 2.0)) * 2.0 - 1.0
    };

    // Dual-stage low-pass state for warm, non-harsh spectrum
    let (mut l1, mut l2, mut r1, mut r2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (mut lp_l, mut lp_r) = (0.0f32, 0.0f32);

    for i in 0..raw_len {
        let t = i as f32 / sr as f32;
        let (sl, sr_val) = match kind {
            "rain" => {
                // Soft steady rain: warm pink-like noise + subtle filtered air, zero shrillness
                let wl = next_u();
                let wr = next_u();
                l1 = l1 * 0.96 + wl * 0.04;
                r1 = r1 * 0.96 + wr * 0.04;
                l2 = l2 * 0.72 + wl * 0.28;
                r2 = r2 * 0.72 + wr * 0.28;
                lp_l = lp_l * 0.85 + (l1 * 1.4 + l2 * 0.22) * 0.15;
                lp_r = lp_r * 0.85 + (r1 * 1.4 + r2 * 0.22) * 0.15;
                (lp_l * 0.95, lp_r * 0.95)
            }
            "pad" => {
                // Ultra-soft warm Cmaj9 ambient chord with slow breathing swell
                let freqs = [130.81f32, 196.00, 246.94, 293.66, 329.63];
                let mut al = 0.0f32;
                let mut ar = 0.0f32;
                for (k, &f) in freqs.iter().enumerate() {
                    let phase = 2.0 * PI * f * t;
                    let breath = 0.55 + 0.45 * (2.0 * PI * t / 16.0 + k as f32 * 0.7).sin();
                    al += (phase).sin() * breath * 0.045;
                    ar += (phase + 0.35 + k as f32 * 0.1).sin() * breath * 0.045;
                }
                (al, ar)
            }
            "lofi" => {
                // 80 BPM, eight bars of Dm7 - G7 - Cmaj7 - Am7 with a lazy
                // kick, brushed snare, vinyl crackle, and a soft bass root.
                let bar_len = 3.0f32;
                let bar = ((t / bar_len) as usize) % 8;
                let in_bar = t % bar_len;
                let chord: [f32; 4] = match bar {
                    0 | 1 => [146.83, 174.61, 220.00, 261.63],
                    2 | 3 => [98.00, 123.47, 146.83, 174.61],
                    4 | 5 => [130.81, 164.81, 196.00, 246.94],
                    _ => [110.00, 130.81, 164.81, 196.00],
                };
                let edge = (in_bar / 0.35).min((bar_len - in_bar) / 0.45).clamp(0.0, 1.0);
                let env = edge * edge * (3.0 - 2.0 * edge);
                let mut al = 0.0f32;
                let mut ar = 0.0f32;
                for (k, &f) in chord.iter().enumerate() {
                    let phase = 2.0 * PI * f * t + k as f32 * 0.3;
                    let tone = phase.sin() * 0.60
                        + (phase * 2.0).sin() * 0.12
                        + (phase * 3.0).sin() * 0.045;
                    let pan = 0.5 + (k as f32 - 1.5) * 0.12;
                    al += tone * env * (1.0 - pan) * 0.10;
                    ar += tone * env * pan * 0.10;
                }
                let bass = (2.0 * PI * (chord[0] * 0.5) * t).sin() * env * 0.055;
                let beat = in_bar % 0.75;
                let kick = (2.0 * PI * (48.0 + 28.0 * (-beat * 9.0).exp()) * beat).sin()
                    * (-beat * 13.0).exp()
                    * 0.16;
                let snare_at = in_bar % 1.5;
                let snare = if snare_at < 0.18 {
                    (next_u() * 0.45 + (2.0 * PI * 180.0 * snare_at).sin() * 0.55)
                        * (-snare_at * 24.0).exp()
                        * 0.075
                } else {
                    0.0
                };
                let crackle = if next_u() > 0.9993 { next_u() * 0.09 } else { 0.0 };
                let hiss = next_u() * 0.004;
                (
                    al + bass + kick + snare + crackle + hiss,
                    ar + bass + kick + snare + crackle + hiss,
                )
            }
            "piano" => {
                // 60 BPM, four bars of soft arpeggios with a rain bed.
                let bar_len = 4.0f32;
                let bar = ((t / bar_len) as usize) % 4;
                let in_bar = t % bar_len;
                let chord: [f32; 4] = match bar {
                    0 => [261.63, 329.63, 392.00, 493.88],
                    1 => [220.00, 261.63, 329.63, 392.00],
                    2 => [174.61, 220.00, 261.63, 349.23],
                    _ => [196.00, 246.94, 293.66, 349.23],
                };
                let mut al = 0.0f32;
                let mut ar = 0.0f32;
                for (k, &f) in chord.iter().enumerate() {
                    let start = k as f32 * 0.45;
                    if in_bar >= start {
                        let dt = in_bar - start;
                        let env = (-dt * 1.55).exp() * (1.0 - (-dt * 30.0).exp()).max(0.0);
                        let tone = (2.0 * PI * f * dt).sin()
                            + (2.0 * PI * 2.0 * f * dt).sin() * 0.26
                            + (2.0 * PI * 3.0 * f * dt).sin() * 0.08;
                        let pan = 0.5 + (k as f32 - 1.5) * 0.10;
                        al += tone * env * (1.0 - pan) * 0.105;
                        ar += tone * env * pan * 0.105;
                    }
                }
                let bass = if in_bar < 3.2 {
                    (2.0 * PI * (chord[0] * 0.5) * in_bar).sin()
                        * (-in_bar * 1.15).exp()
                        * 0.075
                } else {
                    0.0
                };
                let wl = next_u();
                let wr = next_u();
                l1 = l1 * 0.97 + wl * 0.03;
                r1 = r1 * 0.97 + wr * 0.03;
                (al + bass + l1 * 0.045, ar + bass + r1 * 0.045)
            }
            "tape" => {
                // Warm tape pad with slow wow, hiss, and a soft static chord.
                let freqs = [130.81f32, 164.81, 196.00, 246.94, 293.66];
                let wow = 1.0 + 0.0030 * (2.0 * PI * 0.13 * t).sin();
                let mut al = 0.0f32;
                let mut ar = 0.0f32;
                for (k, &f) in freqs.iter().enumerate() {
                    let swell = 0.62 + 0.38 * (2.0 * PI * t / 16.0 + k as f32 * 0.62).sin();
                    let phase = 2.0 * PI * f * wow * t + k as f32 * 0.21;
                    al += (phase).sin() * swell * 0.034;
                    ar += (phase + 0.4).sin() * swell * 0.034;
                }
                l1 = l1 * 0.76 + next_u() * 0.24;
                r1 = r1 * 0.76 + next_u() * 0.24;
                (al + l1 * 0.016, ar + r1 * 0.016)
            }
            _ => {
                // Cozy deep brown noise (like soft airplane cabin / waterfall rumble)
                let wl = next_u();
                let wr = next_u();
                l1 = (l1 + wl * 0.025) * 0.992;
                r1 = (r1 + wr * 0.025) * 0.992;
                l2 = l2 * 0.92 + l1 * 0.08;
                r2 = r2 * 0.92 + r1 * 0.08;
                (l2 * 1.35, r2 * 1.35)
            }
        };
        raw_l[i] = sl;
        raw_r[i] = sr_val;
    }

    // Equal-power circular crossfade so loop seam is completely inaudible
    let mut pcm = Vec::with_capacity(loop_len * 2);
    for i in 0..loop_len {
        let (l, r) = if i < xfade {
            let a = (i as f32 / xfade as f32) * (PI * 0.5);
            let w_in = a.sin();
            let w_out = a.cos();
            (
                raw_l[i] * w_in + raw_l[loop_len + i] * w_out,
                raw_r[i] * w_in + raw_r[loop_len + i] * w_out,
            )
        } else {
            (raw_l[i], raw_r[i])
        };
        pcm.push((l.clamp(-0.9, 0.9) * 32767.0) as i16);
        pcm.push((r.clamp(-0.9, 0.9) * 32767.0) as i16);
    }

    // Write atomically with a unique temp name so two quick clicks cannot
    // leave a half-written WAV or race on the same .part file.
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp = audio_dir.join(format!("ambient_v3_{}.{}.part", kind, stamp));
    write_stereo_wav(&tmp, sr, &pcm).map_err(|e| e.to_string())?;
    match std::fs::rename(&tmp, &path) {
        Ok(()) => Ok(path),
        Err(_) if path.is_file() => {
            let _ = std::fs::remove_file(&tmp);
            Ok(path)
        }
        Err(err) => Err(err.to_string()),
    }
}

fn write_stereo_wav(path: &Path, sample_rate: u32, pcm: &[i16]) -> std::io::Result<()> {
    let data_bytes = (pcm.len() * 2) as u32;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 4).to_le_bytes());
    buf.extend_from_slice(&4u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for s in pcm {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    let mut file = File::create(path)?;
    file.write_all(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_synth_wav_generation() {
        let dir = std::env::temp_dir().join("miffy_audio_v3_test");
        let _ = std::fs::remove_dir_all(&dir);
        let wav = ensure_synth_wav(&dir, "brown").unwrap();
        let bytes = std::fs::read(&wav).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert!(bytes.len() > 44);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_builtin_synths_decode_with_rodio() {
        let dir = std::env::temp_dir().join("miffy_audio_synths_test");
        let _ = std::fs::remove_dir_all(&dir);
        for kind in ["lofi", "piano", "tape", "rain", "brown", "pad"] {
            let wav = ensure_synth_wav(&dir, kind).unwrap();
            let file = File::open(&wav).unwrap();
            let decoder = Decoder::new_looped(file).unwrap();
            assert_eq!(decoder.take(4096).count(), 4096, "{} should decode", kind);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn channels_keep_independent_volumes_and_loading_state() {
        let dir = std::env::temp_dir().join("miffy_audio_channels_test");
        let _ = std::fs::remove_dir_all(&dir);
        let mut player = AudioPlayer::new(dir.clone());
        player.begin_load(Channel::Music, "Lofi Study");
        player.begin_load(Channel::Ambient, "Soft Rain");
        player.set_volume(Channel::Music, 0.42);
        player.set_volume(Channel::Ambient, 0.17);

        let music = player.snapshot(Channel::Music);
        let ambient = player.snapshot(Channel::Ambient);
        assert_eq!(music.volume_pct, 42);
        assert_eq!(ambient.volume_pct, 17);
        assert!(music.loading && ambient.loading);

        player.stop_all();
        assert!(!player.snapshot(Channel::Music).loading);
        assert!(!player.snapshot(Channel::Ambient).loading);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_local_track_has_a_clear_error() {
        let dir = std::env::temp_dir().join("miffy_audio_missing_test");
        let path = dir.join("not-there.mp3");
        let err = AudioPlayer::resolve_source_path(&dir, path.to_string_lossy().as_ref())
            .unwrap_err();
        assert!(err.contains("Missing audio file"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
