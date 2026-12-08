use slint::Image;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const BOT_IDS: [&str; 5] = ["developer", "hermes", "artist", "trackerpro", "kalshi"];

pub struct SpriteLibrary {
    base_dir: PathBuf,
    image_cache: HashMap<PathBuf, Image>,
    frame_cache: HashMap<String, Vec<PathBuf>>,
}

impl SpriteLibrary {
    pub fn new(base_dir: PathBuf) -> Self {
        ensure_asset_dirs(&base_dir);
        Self {
            base_dir,
            image_cache: HashMap::new(),
            frame_cache: HashMap::new(),
        }
    }

    pub fn clear_cache(&mut self) {
        self.image_cache.clear();
        self.frame_cache.clear();
    }

    pub fn list_outfits(&self, bot_id: &str) -> Vec<String> {
        list_subfolders(&self.base_dir.join("outfits").join(bot_id))
    }

    pub fn list_room_themes(&self) -> Vec<String> {
        list_subfolders(&self.base_dir.join("rooms"))
    }

    pub fn get_sprite_frame(
        &mut self,
        bot_id: &str,
        outfit: &str,
        status: &str,
        frame_tick: usize,
    ) -> (Option<Image>, bool) {
        let key = format!("sprite:{}:{}:{}", bot_id, outfit, status.to_lowercase());
        if !self.frame_cache.contains_key(&key) {
            let frames = resolve_sprite_frames(&self.base_dir, bot_id, outfit, status);
            self.frame_cache.insert(key.clone(), frames);
        }
        let frames = self.frame_cache.get(&key).cloned().unwrap_or_default();
        if frames.is_empty() {
            return (None, false);
        }
        let is_anim = frames.len() > 1;
        let path = &frames[frame_tick % frames.len()];
        (self.load_cached(path), is_anim)
    }

    pub fn get_room_frame(
        &mut self,
        bot_id: &str,
        room_theme: &str,
        is_night: bool,
        status: &str,
        frame_tick: usize,
    ) -> (Option<Image>, bool) {
        let mode = if is_night { "night" } else { "day" };
        let key = format!(
            "room:{}:{}:{}:{}",
            bot_id,
            room_theme,
            mode,
            status.to_lowercase()
        );
        if !self.frame_cache.contains_key(&key) {
            let frames = resolve_room_frames(&self.base_dir, bot_id, room_theme, is_night, status);
            self.frame_cache.insert(key.clone(), frames);
        }
        let frames = self.frame_cache.get(&key).cloned().unwrap_or_default();
        if frames.is_empty() {
            return (None, false);
        }
        let is_anim = frames.len() > 1;
        let path = &frames[frame_tick % frames.len()];
        (self.load_cached(path), is_anim)
    }

    pub fn summary_counts(&self) -> (usize, usize, usize) {
        let files = count_images_recursive(&self.base_dir.join("outfits"))
            + count_images_recursive(&self.base_dir.join("rooms"))
            + count_images_recursive(&self.base_dir.join("sprites"));
        let outfit_packs: usize = BOT_IDS.iter().map(|b| self.list_outfits(b).len()).sum();
        let room_packs = self.list_room_themes().len();
        (files, outfit_packs, room_packs)
    }

    fn load_cached(&mut self, path: &Path) -> Option<Image> {
        if let Some(img) = self.image_cache.get(path) {
            return Some(img.clone());
        }
        let img = Image::load_from_path(path).ok()?;
        self.image_cache.insert(path.to_path_buf(), img.clone());
        Some(img)
    }
}

pub fn ensure_asset_dirs(base_dir: &Path) {
    for bot in BOT_IDS {
        let _ = std::fs::create_dir_all(base_dir.join("outfits").join(bot).join("default"));
    }
    let _ = std::fs::create_dir_all(base_dir.join("rooms").join("default"));

    let readme = base_dir.join("README.txt");
    let guide = "\
Miffy HQ Swappable Outfits & Room Themes (PNG / JPG / WebP / GIF)
=================================================================
Click 'Reload Art Assets' in Settings after adding new folders or images.

1. Swappable Bot Outfits (assets/outfits/<bot_id>/<outfit_name>/):
   Create any new folder name under developer, hermes, artist, trackerpro, or kalshi
   (e.g. assets/outfits/artist/default/, assets/outfits/artist/winter/).
   Inside each outfit folder, put status poses or multi-frame animations:
     - Status animation:  active_1.png, active_2.png (or active(1).png, active(2).png)
     - Single status:     sleeping.png, active.png, waking.png, alert.png, idle.png
     - Outfit fallback:   default.png (or <bot_id>.png)

2. Swappable Room Themes (assets/rooms/<theme_name>/):
   Create any new folder name under assets/rooms/ (e.g. default, coding_lab, cozy_cafe).
   Every bot can pick any room theme independently in Settings!
   Inside each room folder:
     - Status-reactive:   day_alert.png, night_alert_1.png, night_active_1.png
     - Animated Day/Night: day_1.png, day_2.png / night_1.png, night_2.png
     - Static Day/Night:  day.png / night.png

Note: Make sure the file extension matches the actual format (real PNG for .png, JPEG for .jpg).
";
    let _ = std::fs::write(readme, guide);
}

pub fn list_subfolders(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    if !names.iter().any(|n| n.eq_ignore_ascii_case("default")) {
        names.insert(0, "default".to_string());
    } else if let Some(pos) = names.iter().position(|n| n.eq_ignore_ascii_case("default")) {
        let def = names.remove(pos);
        names.insert(0, def);
    }
    names
}

pub fn resolve_sprite_frames(
    base_dir: &Path,
    bot_id: &str,
    outfit: &str,
    status: &str,
) -> Vec<PathBuf> {
    let st = status.trim().to_lowercase();
    let mut prefixes = vec![st.clone()];
    if st != "idle" {
        prefixes.push("idle".to_string());
    }
    prefixes.push("default".to_string());
    prefixes.push("base".to_string());
    prefixes.push(bot_id.to_lowercase());

    // 1. Selected outfit folder
    let outfit_dir = base_dir.join("outfits").join(bot_id).join(outfit);
    let found = find_frames_in_dir(&outfit_dir, &prefixes);
    if !found.is_empty() {
        return found;
    }

    // 2. Fallback to default outfit folder for this bot
    if !outfit.eq_ignore_ascii_case("default") {
        let def_dir = base_dir.join("outfits").join(bot_id).join("default");
        let found = find_frames_in_dir(&def_dir, &prefixes);
        if !found.is_empty() {
            return found;
        }
    }

    // 3. Legacy flat assets/sprites/ fallback
    let legacy_dir = base_dir.join("sprites");
    find_frames_in_dir(
        &legacy_dir,
        &[format!("{}_{}", bot_id, st), bot_id.to_lowercase()],
    )
}

pub fn resolve_room_frames(
    base_dir: &Path,
    bot_id: &str,
    room_theme: &str,
    is_night: bool,
    status: &str,
) -> Vec<PathBuf> {
    let mode = if is_night { "night" } else { "day" };
    let st = status.trim().to_lowercase();
    let prefixes = vec![
        format!("{}_{}", mode, st),
        mode.to_string(),
        "room".to_string(),
    ];

    // 1. Selected room theme folder
    let theme_dir = base_dir.join("rooms").join(room_theme);
    let found = find_frames_in_dir(&theme_dir, &prefixes);
    if !found.is_empty() {
        return found;
    }

    // 2. Fallback to default room theme folder
    if !room_theme.eq_ignore_ascii_case("default") {
        let def_dir = base_dir.join("rooms").join("default");
        let found = find_frames_in_dir(&def_dir, &prefixes);
        if !found.is_empty() {
            return found;
        }
    }

    // 3. Legacy flat assets/rooms/ fallback
    let legacy_dir = base_dir.join("rooms");
    find_frames_in_dir(
        &legacy_dir,
        &[format!("{}_{}", bot_id, mode), format!("default_{}", mode)],
    )
}

fn is_supported_image(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|s| s.to_str())
            .map(|ext| {
                matches!(
                    ext.to_lowercase().as_str(),
                    "png" | "webp" | "gif" | "jpg" | "jpeg"
                )
            })
            .unwrap_or(false)
}

fn match_frame_stem(stem_lower: &str, prefix: &str) -> Option<(u8, u32)> {
    if stem_lower == prefix {
        return Some((0, 0));
    }
    // Supports prefix_1, prefix-1, prefix 1
    if let Some(rest) = stem_lower.strip_prefix(prefix) {
        if let Some(num_str) = rest
            .strip_prefix('_')
            .or_else(|| rest.strip_prefix('-'))
            .or_else(|| rest.strip_prefix(' '))
        {
            if !num_str.is_empty() && num_str.chars().all(|c| c.is_ascii_digit()) {
                if let Ok(n) = num_str.parse::<u32>() {
                    return Some((1, n));
                }
            }
        }
        // Supports prefix(1), prefix (1)
        let trimmed = rest.trim();
        if let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
            if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
                if let Ok(n) = inner.parse::<u32>() {
                    return Some((1, n));
                }
            }
        }
    }
    None
}

fn find_frames_in_dir(dir: &Path, prefixes: &[String]) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let files: Vec<(String, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_supported_image(p))
        .filter_map(|p| {
            let stem = p.file_stem()?.to_str()?.to_lowercase();
            Some((stem, p))
        })
        .collect();

    for prefix in prefixes {
        let mut matched: Vec<(u8, u32, PathBuf)> = files
            .iter()
            .filter_map(|(stem, p)| {
                let (kind, num) = match_frame_stem(stem, prefix)?;
                Some((kind, num, p.clone()))
            })
            .collect();
        if !matched.is_empty() {
            matched.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
            return matched.into_iter().map(|(_, _, p)| p).collect();
        }
    }
    Vec::new()
}

fn count_images_recursive(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += count_images_recursive(&path);
        } else if is_supported_image(&path) {
            total += 1;
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_outfit_status_and_multiframe_natural_sort() {
        let tmp = std::env::temp_dir().join("miffy_hq_outfit_anim_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let winter = tmp.join("outfits").join("artist").join("winter");
        std::fs::create_dir_all(&winter).unwrap();

        std::fs::write(winter.join("active_10.png"), b"").unwrap();
        std::fs::write(winter.join("active_2.png"), b"").unwrap();
        std::fs::write(winter.join("active_1.png"), b"").unwrap();
        std::fs::write(winter.join("sleeping(1).png"), b"").unwrap();
        std::fs::write(winter.join("sleeping(2).png"), b"").unwrap();
        std::fs::write(winter.join("default.png"), b"").unwrap();

        let active = resolve_sprite_frames(&tmp, "artist", "winter", "ACTIVE");
        let names: Vec<String> = active
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["active_1.png", "active_2.png", "active_10.png"]);

        let sleep = resolve_sprite_frames(&tmp, "artist", "winter", "SLEEPING");
        assert_eq!(sleep.len(), 2);

        let fallback = resolve_sprite_frames(&tmp, "artist", "winter", "WAKING");
        assert_eq!(fallback, vec![winter.join("default.png")]);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_room_theme_status_override_and_night_anim() {
        let tmp = std::env::temp_dir().join("miffy_hq_room_theme_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let cafe = tmp.join("rooms").join("cozy_cafe");
        std::fs::create_dir_all(&cafe).unwrap();

        std::fs::write(cafe.join("night_1.png"), b"").unwrap();
        std::fs::write(cafe.join("night_2.png"), b"").unwrap();
        std::fs::write(cafe.join("night_alert.png"), b"").unwrap();

        let normal_night = resolve_room_frames(&tmp, "trackerpro", "cozy_cafe", true, "ACTIVE");
        assert_eq!(normal_night.len(), 2);

        let alert_night = resolve_room_frames(&tmp, "trackerpro", "cozy_cafe", true, "ALERT");
        assert_eq!(alert_night, vec![cafe.join("night_alert.png")]);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
