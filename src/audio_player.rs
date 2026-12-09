use std::f32::consts::PI;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const AUDIO_DAEMON_PS1: &str = include_str!("../scripts/audio_daemon.ps1");

pub struct AudioPlayer {
    audio_dir: PathBuf,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    volume: f32,
    looping: bool,
    playing: bool,
    paused: bool,
}

impl AudioPlayer {
    pub fn new(audio_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&audio_dir);
        Self {
            audio_dir,
            child: None,
            stdin: None,
            volume: 0.70,
            looping: true,
            playing: false,
            paused: false,
        }
    }

    pub fn volume_pct(&self) -> i32 { (self.volume * 100.0).round() as i32 }
    pub fn is_looping(&self) -> bool { self.looping }
    pub fn is_playing(&self) -> bool { self.playing && !self.paused }

    pub fn resolve_source_uri(audio_dir: &Path, source: &str) -> Result<String, String> {
        let s = source.trim();
        if let Some(kind) = s.strip_prefix("synth://") {
            let wav = ensure_smooth_ambient_wav(audio_dir, kind)?;
            Ok(abs_path_string(&wav))
        } else if s.to_lowercase().contains("spotify.com") || s.starts_with("spotify:") {
            Err("Spotify uses DRM; paste a YouTube or direct audio URL to play in-app".to_string())
        } else if s.starts_with("ytsearch")
            || s.to_lowercase().contains("youtube.com")
            || s.to_lowercase().contains("youtu.be")
        {
            resolve_youtube_audio(s)
        } else {
            Ok(s.to_string())
        }
    }

    pub fn play_resolved_uri(&mut self, uri: &str) -> Result<(), String> {
        let clean = uri.replace('|', "").replace('\n', "").replace('\r', "");
        let cmd = format!("PLAY|{}|{:.2}|{}", clean, self.volume, if self.looping { 1 } else { 0 });
        self.send_cmd(&cmd)?;
        self.playing = true;
        self.paused = false;
        Ok(())
    }

    pub fn toggle_pause(&mut self) {
        if !self.playing { return; }
        if self.paused {
            let _ = self.send_cmd("RESUME");
            self.paused = false;
        } else {
            let _ = self.send_cmd("PAUSE");
            self.paused = true;
        }
    }

    pub fn stop(&mut self) {
        let _ = self.send_cmd("STOP");
        self.playing = false;
        self.paused = false;
    }

    pub fn adjust_volume(&mut self, delta: f32) {
        self.volume = (self.volume + delta).clamp(0.0, 1.0);
        if self.stdin.is_some() {
            let _ = self.send_cmd(&format!("VOL|{:.2}", self.volume));
        }
    }

    pub fn toggle_loop(&mut self) {
        self.looping = !self.looping;
        if self.stdin.is_some() {
            let _ = self.send_cmd(&format!("LOOP|{}", if self.looping { 1 } else { 0 }));
        }
    }

    pub fn shutdown(&mut self) {
        let _ = self.send_cmd("QUIT");
        self.stdin = None;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    fn ensure_daemon(&mut self) -> Result<(), String> {
        if let Some(child) = self.child.as_mut() {
            if matches!(child.try_wait(), Ok(None)) && self.stdin.is_some() {
                return Ok(());
            }
        }
        let script_path = self.audio_dir.join("daemon.ps1");
        std::fs::write(&script_path, AUDIO_DAEMON_PS1).map_err(|e| e.to_string())?;

        #[cfg(windows)]
        {
            let mut cmd = Command::new("powershell");
            cmd.args([
                "-NoProfile", "-ExecutionPolicy", "Bypass", "-STA",
                "-File", &abs_path_string(&script_path),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);

            let mut child = cmd.spawn().map_err(|e| format!("Audio host failed: {}", e))?;
            self.stdin = child.stdin.take();
            self.child = Some(child);
            Ok(())
        }
        #[cfg(not(windows))]
        {
            Err("In-app audio host is configured for Windows".to_string())
        }
    }

    fn send_cmd(&mut self, cmd: &str) -> Result<(), String> {
        self.ensure_daemon()?;
        if let Some(stdin) = self.stdin.as_mut() {
            writeln!(stdin, "{}", cmd).map_err(|e| e.to_string())?;
            stdin.flush().map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn find_ytdlp_bin() -> PathBuf {
    let local = PathBuf::from("data").join("tools").join("yt-dlp.exe");
    if local.is_file() {
        return local;
    }
    PathBuf::from("yt-dlp")
}

fn resolve_youtube_audio(source: &str) -> Result<String, String> {
    let bin = find_ytdlp_bin();
    let mut cmd = Command::new(&bin);
    // Prefer direct HTTPS m4a/AAC (format 140) so Windows Media Foundation plays natively with zero codecs
    cmd.args([
        "-f",
        "140/bestaudio[ext=m4a][protocol^=http]/bestaudio[acodec^=mp4a][protocol^=http]/bestaudio[ext=mp3]",
        "-g",
        "--no-playlist",
    ]);
    if source.starts_with("ytsearch") {
        cmd.args(["--match-filter", "!is_live"]);
    }
    cmd.arg(source);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|_| {
        "Missing data/tools/yt-dlp.exe — run the curl download command to enable YouTube audio".to_string()
    })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("live") {
            return Err("Live streams need a regular 1h+ YouTube video link for native playback".to_string());
        }
        return Err("Could not extract playable m4a audio from that YouTube link".to_string());
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find(|l| l.starts_with("http"))
        .map(|s| s.trim().to_string())
        .ok_or_else(|| "No playable audio stream found for that link".to_string())
}

fn ensure_smooth_ambient_wav(audio_dir: &Path, kind: &str) -> Result<PathBuf, String> {
    let _ = std::fs::create_dir_all(audio_dir);
    let path = audio_dir.join(format!("ambient_v2_{}.wav", kind));
    if path.is_file() {
        return Ok(path);
    }

    let sr = 44_100u32;
    let loop_len = (sr * 16) as usize;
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

    write_stereo_wav(&path, sr, &pcm).map_err(|e| e.to_string())?;
    Ok(path)
}

fn abs_path_string(path: &Path) -> String {
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    full.to_string_lossy().trim_start_matches(r"\\?\").to_string()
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
    std::fs::write(path, buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_smooth_ambient_wav_generation() {
        let dir = std::env::temp_dir().join("miffy_audio_v2_test");
        let _ = std::fs::remove_dir_all(&dir);
        let wav = ensure_smooth_ambient_wav(&dir, "brown").unwrap();
        let bytes = std::fs::read(&wav).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert!(bytes.len() > 44);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
