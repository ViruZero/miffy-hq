use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

type HsvKey = (u16, u8, u8);

pub struct SpriteLibrary {
    base_dir: PathBuf,
    // Key: (path, shirt_hsv_key, flip_x, lighting_mode: 0=day 1=night_dim 2=night_warm)
    image_cache: HashMap<(PathBuf, Option<HsvKey>, bool, u8), Image>,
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
            .ok().into_iter().flatten().flatten()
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

    pub fn list_user_avatars(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.base_dir.join("avatars"))
            .ok().into_iter().flatten().flatten()
            .map(|e| e.path())
            .filter(|p| is_img(p))
            .filter_map(|p| p.file_name()?.to_str().map(|s| s.to_string()))
            .collect();
        names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        names
    }

    pub fn get_user_avatar(&mut self, filename: &str) -> Option<Image> {
        let dir = self.base_dir.join("avatars");
        let direct = dir.join(filename);
        if direct.is_file() {
            return self.load_cached(&direct, None, false, 0);
        }
        let first = self.list_user_avatars().into_iter().next()?;
        self.load_cached(&dir.join(first), None, false, 0)
    }

    pub fn get_user_avatar_exact(&mut self, filename: &str) -> Option<Image> {
        let path = self.base_dir.join("avatars").join(filename);
        if path.is_file() { self.load_cached(&path, None, false, 0) } else { None }
    }

    pub fn get_pack_avatar(&mut self, pack: &str, shirt_hsv: Option<(f32, f32, f32)>) -> Option<Image> {
        let hsv_key = pack_hsv_key(pack, shirt_hsv);
        let avatar_path = self.base_dir.join("packs").join(pack).join("avatar.png");
        if avatar_path.is_file() {
            return self.load_cached(&avatar_path, hsv_key, false, 0);
        }
        self.get_pose_frame(pack, "default", 0, shirt_hsv, false, 0)
    }

    pub fn get_pose_frame(
        &mut self,
        pack: &str,
        pose: &str,
        frame_tick: usize,
        shirt_hsv: Option<(f32, f32, f32)>,
        flip_x: bool,
        lighting: u8,
    ) -> Option<Image> {
        let key = format!("pose:{}:{}", pack, pose.to_lowercase());
        if !self.frame_cache.contains_key(&key) {
            let frames = resolve_pose_frames(&self.base_dir, pack, pose);
            self.frame_cache.insert(key.clone(), frames);
        }
        let frames = self.frame_cache.get(&key).cloned().unwrap_or_default();
        if frames.is_empty() { return None; }
        let path = &frames[frame_tick % frames.len()];
        self.load_cached(path, pack_hsv_key(pack, shirt_hsv), flip_x, lighting)
    }

    pub fn get_scene_room(
        &mut self,
        pack: &str,
        is_night: bool,
        scene_state: &str,
        frame_tick: usize,
        shirt_hsv: Option<(f32, f32, f32)>,
    ) -> (Option<Image>, bool) {
        let mode = if is_night { "night" } else { "day" };
        let hsv_key = pack_hsv_key(pack, shirt_hsv);
        if scene_state == "sleep" || scene_state == "work" {
            let key = format!("scene:{}:{}:{}", pack, mode, scene_state);
            if !self.frame_cache.contains_key(&key) {
                let prefix = format!("room_{}_{}", mode, scene_state);
                let frames = find_frames(&self.base_dir.join("packs").join(pack), &[prefix]);
                self.frame_cache.insert(key.clone(), frames);
            }
            let frames = self.frame_cache.get(&key).cloned().unwrap_or_default();
            if !frames.is_empty() {
                let path = &frames[frame_tick % frames.len()];
                return (self.load_cached(path, hsv_key, false, 0), true);
            }
        }
        let key = format!("room:{}:{}", pack, mode);
        if !self.frame_cache.contains_key(&key) {
            let frames = resolve_room_frames(&self.base_dir, pack, is_night);
            self.frame_cache.insert(key.clone(), frames);
        }
        let frames = self.frame_cache.get(&key).cloned().unwrap_or_default();
        let img = frames.first().and_then(|p| self.load_cached(p, None, false, 0));
        (img, false)
    }

    pub fn summary_counts(&self) -> (usize, usize) {
        (count_images(&self.base_dir.join("packs")), self.list_packs().len())
    }

    fn load_cached(&mut self, path: &Path, hsv_key: Option<HsvKey>, flip_x: bool, lighting: u8) -> Option<Image> {
        let cache_key = (path.to_path_buf(), hsv_key, flip_x, lighting);
        if let Some(img) = self.image_cache.get(&cache_key) {
            return Some(img.clone());
        }
        let mut img = Image::load_from_path(path).ok()?;
        if let Some((h, s, v)) = hsv_key {
            let (hf, sf, vf) = (h as f32, s as f32 / 100.0, v as f32 / 100.0);
            let is_default_orange = (hf - 22.0).abs() < 2.0 && (sf - 0.85).abs() < 0.03 && (vf - 0.92).abs() < 0.03;
            if !is_default_orange {
                let is_scene = path.file_stem().and_then(|st| st.to_str())
                    .map(|st| st.to_lowercase().starts_with("room_")).unwrap_or(false);
                img = if is_scene {
                    tint_scene_shirt_hsv(&img, hf, sf, vf)
                } else {
                    tint_shirt_hsv(&img, hf, sf, vf)
                };
            }
        }
        if lighting != 0 {
            img = apply_night_lighting(&img, lighting);
        }
        if flip_x {
            img = flip_horizontal(&img);
        }
        // Keep cache bounded when user drags the live color picker
        if self.image_cache.len() > 180 {
            self.image_cache.clear();
        }
        self.image_cache.insert(cache_key, img.clone());
        Some(img)
    }
}

fn pack_hsv_key(pack: &str, shirt_hsv: Option<(f32, f32, f32)>) -> Option<HsvKey> {
    if !pack.eq_ignore_ascii_case("default") { return None; }
    shirt_hsv.map(|(h, s, v)| (
        (h.rem_euclid(360.0).round() as u16) % 360,
        (s.clamp(0.0, 1.0) * 100.0).round() as u8,
        (v.clamp(0.05, 1.0) * 100.0).round() as u8,
    ))
}

pub fn ensure_pack_dirs(base_dir: &Path) {
    let _ = std::fs::create_dir_all(base_dir.join("avatars"));
    for p in ["default", "coder", "server", "artist", "tracker", "weather"] {
        let _ = std::fs::create_dir_all(base_dir.join("packs").join(p));
    }
}

pub fn resolve_pose_frames(base_dir: &Path, pack: &str, pose: &str) -> Vec<PathBuf> {
    let p = pose.trim().to_lowercase();
    let mut prefixes = vec![p.clone()];
    if p != "default" { prefixes.push("default".to_string()); }
    let found = find_frames(&base_dir.join("packs").join(pack), &prefixes);
    if !found.is_empty() { return found; }
    if !pack.eq_ignore_ascii_case("default") {
        return find_frames(&base_dir.join("packs").join("default"), &prefixes);
    }
    Vec::new()
}

pub fn resolve_room_frames(base_dir: &Path, pack: &str, is_night: bool) -> Vec<PathBuf> {
    let mode = if is_night { "night" } else { "day" };
    let prefixes = vec![format!("room_{}", mode), mode.to_string(), "room".to_string()];
    let found = find_frames(&base_dir.join("packs").join(pack), &prefixes);
    if !found.is_empty() { return found; }
    if !pack.eq_ignore_ascii_case("default") {
        return find_frames(&base_dir.join("packs").join("default"), &prefixes);
    }
    Vec::new()
}

fn apply_night_lighting(img: &Image, mode: u8) -> Image {
    let Some(buf) = img.to_rgba8() else { return img.clone(); };
    let (w, h) = (buf.width(), buf.height());
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let src = buf.as_slice();
    let dst = out.make_mut_slice();
    let (mr, mg, mb) = if mode == 2 { (0.90f32, 0.84f32, 0.74f32) } else { (0.71f32, 0.75f32, 0.85f32) };
    for (s, d) in src.iter().zip(dst.iter_mut()) {
        if s.a > 8 {
            *d = Rgba8Pixel {
                r: ((s.r as f32) * mr).round().clamp(0.0, 255.0) as u8,
                g: ((s.g as f32) * mg).round().clamp(0.0, 255.0) as u8,
                b: ((s.b as f32) * mb).round().clamp(0.0, 255.0) as u8,
                a: s.a,
            };
        } else { *d = *s; }
    }
    Image::from_rgba8(out)
}

fn flip_horizontal(img: &Image) -> Image {
    let Some(buf) = img.to_rgba8() else { return img.clone(); };
    let (w, h) = (buf.width() as usize, buf.height() as usize);
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let src = buf.as_slice();
    let dst = out.make_mut_slice();
    for y in 0..h {
        let row = y * w;
        for x in 0..w { dst[row + (w - 1 - x)] = src[row + x]; }
    }
    Image::from_rgba8(out)
}

fn tint_scene_shirt_hsv(img: &Image, th: f32, ts: f32, tv: f32) -> Image {
    let Some(buf) = img.to_rgba8() else { return img.clone(); };
    let (w, h) = (buf.width(), buf.height());
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let src = buf.as_slice();
    let dst = out.make_mut_slice();
    let y_min = (h * 46) / 100;
    for y in 0..h {
        let row = (y * w) as usize;
        for x in 0..w {
            let idx = row + x as usize;
            let s = src[idx];
            if y >= y_min && s.a > 16 {
                let (hue, sat, val) = rgb_to_hsv(s.r, s.g, s.b);
                if sat > 0.62 && val > 0.45 && (hue <= 26.0 || hue >= 352.0) {
                    let shade = (val / 0.86).clamp(0.55, 1.12);
                    let (nr, ng, nb) = hsv_to_rgb(th, ts, (tv * shade).clamp(0.04, 1.0));
                    dst[idx] = Rgba8Pixel { r: nr, g: ng, b: nb, a: s.a };
                    continue;
                }
            }
            dst[idx] = s;
        }
    }
    Image::from_rgba8(out)
}

fn tint_shirt_hsv(img: &Image, th: f32, ts: f32, tv: f32) -> Image {
    let Some(buf) = img.to_rgba8() else { return img.clone(); };
    let (w, h) = (buf.width(), buf.height());
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let src = buf.as_slice();
    let dst = out.make_mut_slice();
    for (s, d) in src.iter().zip(dst.iter_mut()) {
        if s.a > 16 {
            let (_, sat, val) = rgb_to_hsv(s.r, s.g, s.b);
            if sat > 0.32 && val > 0.22 {
                let shade = (val / 0.88).clamp(0.50, 1.12);
                let (nr, ng, nb) = hsv_to_rgb(th, ts, (tv * shade).clamp(0.04, 1.0));
                *d = Rgba8Pixel { r: nr, g: ng, b: nb, a: s.a };
                continue;
            }
        }
        *d = *s;
    }
    Image::from_rgba8(out)
}

pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let sat = if max == 0.0 { 0.0 } else { d / max };
    let hue = if d == 0.0 { 0.0 }
        else if max == rf { 60.0 * (((gf - bf) / d).rem_euclid(6.0)) }
        else if max == gf { 60.0 * (((bf - rf) / d) + 2.0) }
        else { 60.0 * (((rf - gf) / d) + 4.0) };
    (hue, sat, max)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let hh = h.rem_euclid(360.0);
    let c = v * s;
    let x = c * (1.0 - (((hh / 60.0) % 2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match hh as u32 {
        0..=59 => (c, x, 0.0), 60..=119 => (x, c, 0.0), 120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c), 240..=299 => (x, 0.0, c), _ => (c, 0.0, x),
    };
    (
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn is_img(path: &Path) -> bool {
    path.is_file() && path.extension().and_then(|s| s.to_str())
        .map(|e| matches!(e.to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif"))
        .unwrap_or(false)
}

fn match_stem(stem: &str, prefix: &str) -> Option<(u8, u32)> {
    if stem == prefix { return Some((0, 0)); }
    let rest = stem.strip_prefix(prefix)?;
    if let Some(n) = rest.strip_prefix('_').or_else(|| rest.strip_prefix('-')).or_else(|| rest.strip_prefix(' ')) {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            return n.parse::<u32>().ok().map(|v| (1, v));
        }
    }
    None
}

fn find_frames(dir: &Path, prefixes: &[String]) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new(); };
    let files: Vec<(String, PathBuf)> = entries.flatten().map(|e| e.path()).filter(|p| is_img(p))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_lowercase(), p))).collect();
    for prefix in prefixes {
        let mut out: Vec<(u8, u32, PathBuf)> = files.iter()
            .filter_map(|(st, p)| match_stem(st, prefix).map(|(k, n)| (k, n, p.clone()))).collect();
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
