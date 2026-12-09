use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct SpriteLibrary {
    base_dir: PathBuf,
    image_cache: HashMap<(PathBuf, Option<u16>), Image>,
    frame_cache: HashMap<String, Vec<PathBuf>>,
}

impl SpriteLibrary {
    pub fn new(base_dir: PathBuf) -> Self {
        ensure_pack_dirs(&base_dir);
        Self { base_dir, image_cache: HashMap::new(), frame_cache: HashMap::new() }
    }

    pub fn clear_cache(&mut self) {
        self.image_cache.clear();
        self.frame_cache.clear();
    }

    pub fn list_packs(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.base_dir.join("packs"))
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        if let Some(pos) = names.iter().position(|n| n.eq_ignore_ascii_case("default")) {
            let def = names.remove(pos);
            names.insert(0, def);
        } else {
            names.insert(0, "default".to_string());
        }
        names
    }

    pub fn get_pose_frame(
        &mut self,
        pack: &str,
        pose: &str,
        frame_tick: usize,
        shirt_hue: Option<f32>,
    ) -> (Option<Image>, bool) {
        let key = format!("pose:{}:{}", pack, pose.to_lowercase());
        if !self.frame_cache.contains_key(&key) {
            let frames = resolve_pose_frames(&self.base_dir, pack, pose);
            self.frame_cache.insert(key.clone(), frames);
        }
        let frames = self.frame_cache.get(&key).cloned().unwrap_or_default();
        if frames.is_empty() {
            return (None, false);
        }
        let is_anim = frames.len() > 1;
        let path = &frames[frame_tick % frames.len()];
        let hue_key = if pack.eq_ignore_ascii_case("default") {
            shirt_hue.map(|h| (h.rem_euclid(360.0).round() as u16) % 360)
        } else {
            None
        };
        (self.load_cached(path, hue_key), is_anim)
    }

    pub fn get_linked_room(
        &mut self,
        pack: &str,
        is_night: bool,
        frame_tick: usize,
    ) -> (Option<Image>, bool) {
        let mode = if is_night { "night" } else { "day" };
        let key = format!("room:{}:{}", pack, mode);
        if !self.frame_cache.contains_key(&key) {
            let frames = resolve_room_frames(&self.base_dir, pack, is_night);
            self.frame_cache.insert(key.clone(), frames);
        }
        let frames = self.frame_cache.get(&key).cloned().unwrap_or_default();
        if frames.is_empty() {
            return (None, false);
        }
        let is_anim = frames.len() > 1;
        let path = &frames[frame_tick % frames.len()];
        (self.load_cached(path, None), is_anim)
    }

    pub fn summary_counts(&self) -> (usize, usize) {
        let packs_dir = self.base_dir.join("packs");
        let files = count_images(&packs_dir);
        let packs = self.list_packs().len();
        (files, packs)
    }

    fn load_cached(&mut self, path: &Path, hue_deg: Option<u16>) -> Option<Image> {
        let cache_key = (path.to_path_buf(), hue_deg);
        if let Some(img) = self.image_cache.get(&cache_key) {
            return Some(img.clone());
        }
        let mut img = Image::load_from_path(path).ok()?;
        if let Some(deg) = hue_deg {
            // 22 deg is the original orange shirt hue
            let delta = ((deg as f32 - 22.0 + 540.0) % 360.0) - 180.0;
            if delta.abs() > 1.5 {
                img = tint_shirt_hsv(&img, delta);
            }
        }
        self.image_cache.insert(cache_key, img.clone());
        Some(img)
    }
}

pub fn ensure_pack_dirs(base_dir: &Path) {
    for p in ["default", "coder", "server", "artist", "tracker", "weather"] {
        let _ = std::fs::create_dir_all(base_dir.join("packs").join(p));
    }
    let readme = base_dir.join("README.txt");
    let guide = "\
Miffy HQ Collective Packs (assets/packs/<pack_name>/)
====================================================
Any user with any number of bots can pick from these packs in Settings.
Each pack couples a character's poses/animations with its matching room!

Inside assets/packs/<pack_name>/:
  default.png        - standing pose / fallback
  sleeping.png       - curled up on the left bed when SLEEPING
  active_1.png       - working pose at desk/easel when ACTIVE (add active_2.png to loop)
  walk_1.png, walk_2.png - alternating floor walking frames
  room_day.png       - daytime room background
  room_night.png     - nighttime room background

The 'default' pack supports live shirt-color wheel tinting in Settings.
";
    let _ = std::fs::write(readme, guide);
}

pub fn resolve_pose_frames(base_dir: &Path, pack: &str, pose: &str) -> Vec<PathBuf> {
    let p = pose.trim().to_lowercase();
    let mut prefixes = vec![p.clone()];
    if p != "default" {
        prefixes.push("default".to_string());
    }
    let pack_dir = base_dir.join("packs").join(pack);
    let found = find_frames(&pack_dir, &prefixes);
    if !found.is_empty() {
        return found;
    }
    if !pack.eq_ignore_ascii_case("default") {
        return find_frames(&base_dir.join("packs").join("default"), &prefixes);
    }
    Vec::new()
}

pub fn resolve_room_frames(base_dir: &Path, pack: &str, is_night: bool) -> Vec<PathBuf> {
    let mode = if is_night { "night" } else { "day" };
    let prefixes = vec![format!("room_{}", mode), mode.to_string(), "room".to_string()];
    let pack_dir = base_dir.join("packs").join(pack);
    let found = find_frames(&pack_dir, &prefixes);
    if !found.is_empty() {
        return found;
    }
    if !pack.eq_ignore_ascii_case("default") {
        return find_frames(&base_dir.join("packs").join("default"), &prefixes);
    }
    Vec::new()
}

fn tint_shirt_hsv(img: &Image, delta_deg: f32) -> Image {
    let Some(buf) = img.to_rgba8() else { return img.clone(); };
    let (w, h) = (buf.width(), buf.height());
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let src = buf.as_slice();
    let dst = out.make_mut_slice();

    for (s, d) in src.iter().zip(dst.iter_mut()) {
        if s.a > 16 {
            let (hue, sat, val) = rgb_to_hsv(s.r, s.g, s.b);
            if sat > 0.32 && val > 0.22 {
                let (nr, ng, nb) = hsv_to_rgb((hue + delta_deg).rem_euclid(360.0), sat, val);
                *d = Rgba8Pixel { r: nr, g: ng, b: nb, a: s.a };
                continue;
            }
        }
        *d = *s;
    }
    Image::from_rgba8(out)
}

fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let sat = if max == 0.0 { 0.0 } else { d / max };
    let hue = if d == 0.0 {
        0.0
    } else if max == rf {
        60.0 * (((gf - bf) / d).rem_euclid(6.0))
    } else if max == gf {
        60.0 * (((bf - rf) / d) + 2.0)
    } else {
        60.0 * (((rf - gf) / d) + 4.0)
    };
    (hue, sat, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let c = v * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn is_img(path: &Path) -> bool {
    path.is_file()
        && path.extension().and_then(|s| s.to_str()).map(|e| {
            matches!(e.to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif")
        }).unwrap_or(false)
}

fn match_stem(stem: &str, prefix: &str) -> Option<(u8, u32)> {
    if stem == prefix { return Some((0, 0)); }
    let rest = stem.strip_prefix(prefix)?;
    if let Some(n) = rest.strip_prefix('_').or_else(|| rest.strip_prefix('-')).or_else(|| rest.strip_prefix(' ')) {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            return n.parse::<u32>().ok().map(|v| (1, v));
        }
    }
    let trimmed = rest.trim();
    if let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
            return inner.parse::<u32>().ok().map(|v| (1, v));
        }
    }
    None
}

fn find_frames(dir: &Path, prefixes: &[String]) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new(); };
    let files: Vec<(String, PathBuf)> = entries
        .flatten().map(|e| e.path()).filter(|p| is_img(p))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_lowercase(), p)))
        .collect();
    for prefix in prefixes {
        let mut out: Vec<(u8, u32, PathBuf)> = files.iter()
            .filter_map(|(st, p)| match_stem(st, prefix).map(|(k, n)| (k, n, p.clone())))
            .collect();
        if !out.is_empty() {
            out.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
            return out.into_iter().map(|(_, _, p)| p).collect();
        }
    }
    Vec::new()
}

fn count_images(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0; };
    entries.flatten().map(|e| e.path()).map(|p| {
        if p.is_dir() { count_images(&p) } else if is_img(&p) { 1 } else { 0 }
    }).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pack_pose_and_linked_room_resolution() {
        let tmp = std::env::temp_dir().join("miffy_hq_pack_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let artist = tmp.join("packs").join("artist");
        std::fs::create_dir_all(&artist).unwrap();
        std::fs::write(artist.join("walk_1.png"), b"").unwrap();
        std::fs::write(artist.join("walk_2.png"), b"").unwrap();
        std::fs::write(artist.join("room_day.png"), b"").unwrap();

        let walk = resolve_pose_frames(&tmp, "artist", "walk");
        assert_eq!(walk.len(), 2);
        let room = resolve_room_frames(&tmp, "artist", false);
        assert_eq!(room, vec![artist.join("room_day.png")]);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

