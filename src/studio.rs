use crate::app_state::{
    apply_agents_and_logs, apply_bots_to_ui, apply_profile_to_ui, apply_selected_bot_avatar,
    build_pack_rows, clear_sprite_cache, get_pack_avatar_img, get_pack_preview_room_img,
    get_user_avatar_exact_img, list_packs, list_user_avatars, SharedBotUiState,
};
use crate::config::{self, AgentConfig, AppConfig, MAX_AGENTS};
use crate::sprites::{hsv_to_rgb, rgb_to_hsv};
use crate::{MainWindow, PackOptionItem, UserAvatarOption};
use chrono::Local;
use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use std::cell::Cell;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn hsv_to_hex(h: f32, s: f32, v: f32) -> String {
    let (r, g, b) = hsv_to_rgb(h, s, v);
    format!("#{:02X}{:02X}{:02X}", r, g, b)
}

pub fn hex_to_hsv(raw: &str) -> Option<(f32, f32, f32)> {
    let clean = raw.trim().trim_start_matches('#');
    if clean.len() != 6 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
    let (h, s, v) = rgb_to_hsv(r, g, b);
    Some((h, s, v.max(0.05)))
}

fn pretty_pack_label(pack: &str) -> String {
    match pack.to_lowercase().as_str() {
        "default" => "Classic Miffy".to_string(),
        "coder" => "Developer".to_string(),
        "server" => "Hermes Tech".to_string(),
        "artist" => "Cafe Artist".to_string(),
        "tracker" => "Price Tracker".to_string(),
        "weather" => "Observatory".to_string(),
        other => {
            let mut c = other.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => other.to_string(),
            }
        }
    }
}

pub fn apply_studio_to_ui(ui: &MainWindow, cfg: &AppConfig, studio_idx: usize) {
    let (h, s, v) = cfg.visuals.shirt_hsv();
    let (pr, pg, pb) = hsv_to_rgb(h, 1.0, 1.0);
    let (sr, sg, sb) = hsv_to_rgb(h, s, v);

    ui.set_shirt_hue(h);
    ui.set_shirt_sat(s);
    ui.set_shirt_val(v);
    ui.set_shirt_hex(SharedString::from(hsv_to_hex(h, s, v)));
    ui.set_shirt_pure_hue(Color::from_rgb_u8(pr, pg, pb));
    ui.set_shirt_color(Color::from_rgb_u8(sr, sg, sb));

    let count = cfg.agents.len();
    let idx = if count == 0 { 0 } else { studio_idx.min(count - 1) };
    let is_night = ui.get_is_night();

    if let Some(ag) = cfg.agents.get(idx) {
        let pack = cfg.visuals.pack_for(&ag.id);
        let rm = get_pack_preview_room_img(&pack, is_night, Some((h, s, v)));
        let av = get_pack_avatar_img(&pack, Some((h, s, v)));

        ui.set_studio_agent_idx(idx as i32);
        ui.set_studio_agent_id(ag.id.clone().into());
        ui.set_studio_agent_name(ag.name.clone().into());
        ui.set_studio_agent_room(ag.room.clone().into());
        ui.set_studio_pack_name(pack.clone().into());
        ui.set_studio_is_default_pack(pack.eq_ignore_ascii_case("default"));
        ui.set_studio_can_remove(count > 0);
        ui.set_studio_has_room(rm.is_some());
        ui.set_studio_room_preview(rm.unwrap_or_else(Image::default));
        ui.set_studio_has_avatar(av.is_some());
        ui.set_studio_avatar_preview(av.unwrap_or_else(Image::default));

        let opts: Vec<PackOptionItem> = list_packs().into_iter().map(|p| {
            let pav = get_pack_avatar_img(&p, Some((h, s, v)));
            PackOptionItem {
                selected: p.eq_ignore_ascii_case(&pack),
                label: pretty_pack_label(&p).into(),
                pack_id: p.into(),
                has_avatar: pav.is_some(),
                avatar: pav.unwrap_or_else(Image::default),
            }
        }).collect();
        ui.set_studio_pack_options(ModelRc::from(Rc::new(VecModel::from(opts))));
    }

    let avatars: Vec<UserAvatarOption> = list_user_avatars().into_iter().map(|fname| {
        let img = get_user_avatar_exact_img(&fname);
        UserAvatarOption {
            selected: fname.eq_ignore_ascii_case(&cfg.profile.avatar_file),
            filename: fname.into(),
            has_img: img.is_some(),
            img: img.unwrap_or_else(Image::default),
        }
    }).collect();
    ui.set_user_avatar_options(ModelRc::from(Rc::new(VecModel::from(avatars))));
}

pub fn wire_callbacks(
    ui: &MainWindow,
    cfg: &Arc<Mutex<AppConfig>>,
    cfg_path: &PathBuf,
    bots: &Arc<Mutex<SharedBotUiState>>,
    studio_idx: &Rc<Cell<usize>>,
) {
    // Select agent in Studio
    {
        let (w, c, sidx) = (ui.as_weak(), cfg.clone(), studio_idx.clone());
        ui.on_studio_select_agent(move |idx| {
            let i = idx.max(0) as usize;
            sidx.set(i);
            if let Some(u) = w.upgrade() {
                apply_studio_to_ui(&u, &c.lock().unwrap(), i);
            }
        });
    }

    // Equip character pack for selected Studio agent
    {
        let (w, b, c, p, sidx) = (ui.as_weak(), bots.clone(), cfg.clone(), cfg_path.clone(), studio_idx.clone());
        ui.on_studio_set_pack(move |pack_id| {
            let snap_cfg = {
                let mut g = c.lock().unwrap();
                let i = sidx.get().min(g.agents.len().saturating_sub(1));
                if let Some(ag) = g.agents.get(i) {
                    let id = ag.id.clone();
                    g.visuals.bot_packs.insert(id, pack_id.to_string());
                    config::save_config(&g, &p);
                }
                g.clone()
            };
            if let Some(u) = w.upgrade() {
                let st = b.lock().unwrap().clone();
                apply_bots_to_ui(&u, &st, &snap_cfg);
                apply_agents_and_logs(&u, &st, &snap_cfg);
                apply_selected_bot_avatar(&u, &snap_cfg, u.get_selected_bot_idx());
                u.set_pack_rows(build_pack_rows(&snap_cfg));
                apply_studio_to_ui(&u, &snap_cfg, sidx.get());
            }
        });
    }

    // Rename selected Studio agent / room
    {
        let (w, b, c, p, sidx) = (ui.as_weak(), bots.clone(), cfg.clone(), cfg_path.clone(), studio_idx.clone());
        ui.on_studio_rename_agent(move |name, room| {
            let snap_cfg = {
                let mut g = c.lock().unwrap();
                let i = sidx.get().min(g.agents.len().saturating_sub(1));
                if let Some(ag) = g.agents.get_mut(i) {
                    if !name.trim().is_empty() { ag.name = name.trim().to_string(); }
                    if !room.trim().is_empty() { ag.room = room.trim().to_string(); }
                    config::save_config(&g, &p);
                }
                g.clone()
            };
            if let Some(u) = w.upgrade() {
                let st = b.lock().unwrap().clone();
                apply_bots_to_ui(&u, &st, &snap_cfg);
                apply_agents_and_logs(&u, &st, &snap_cfg);
                u.set_pack_rows(build_pack_rows(&snap_cfg));
                apply_studio_to_ui(&u, &snap_cfg, sidx.get());
            }
        });
    }

    // Add / Remove Agent Room (1..=6)
    {
        let (w, b, c, p, sidx) = (ui.as_weak(), bots.clone(), cfg.clone(), cfg_path.clone(), studio_idx.clone());
        ui.on_add_agent(move || {
            let (snap_cfg, new_idx) = {
                let mut g = c.lock().unwrap();
                if g.agents.len() >= MAX_AGENTS { return; }
                let num = g.agents.len() + 1;
                let id = format!("agent_{}", Local::now().timestamp_millis() % 100000);
                g.visuals.bot_packs.insert(id.clone(), "default".to_string());
                g.agents.push(AgentConfig {
                    id, name: format!("Miffy #{}", num), room: format!("Cozy Room #{}", num),
                    role: "Built-in AI Companion".to_string(), kind: "builtin".to_string(), ..Default::default()
                });
                config::save_config(&g, &p);
                (g.clone(), g.agents.len() - 1)
            };
            sidx.set(new_idx);
            if let Some(u) = w.upgrade() {
                let st = b.lock().unwrap().clone();
                apply_bots_to_ui(&u, &st, &snap_cfg);
                apply_agents_and_logs(&u, &st, &snap_cfg);
                u.set_pack_rows(build_pack_rows(&snap_cfg));
                apply_studio_to_ui(&u, &snap_cfg, new_idx);
            }
        });
    }
    {
        let (w, b, c, p, sidx) = (ui.as_weak(), bots.clone(), cfg.clone(), cfg_path.clone(), studio_idx.clone());
        ui.on_remove_agent(move |bot_id| {
            let id = bot_id.to_string();
            let snap_cfg = {
                let mut g = c.lock().unwrap();
                if g.agents.is_empty() { return; }
                g.agents.retain(|a| a.id != id);
                g.visuals.bot_packs.remove(&id);
                config::save_config(&g, &p);
                g.clone()
            };
            let clamped = sidx.get().min(snap_cfg.agents.len().saturating_sub(1));
            sidx.set(clamped);
            if let Some(u) = w.upgrade() {
                let st = b.lock().unwrap().clone();
                u.set_drawer_open(false);
                apply_bots_to_ui(&u, &st, &snap_cfg);
                apply_agents_and_logs(&u, &st, &snap_cfg);
                u.set_pack_rows(build_pack_rows(&snap_cfg));
                apply_studio_to_ui(&u, &snap_cfg, clamped);
            }
        });
    }

    // Full 2D HSV & HEX Color Picker callbacks
    {
        let (w, b, c, p, sidx) = (ui.as_weak(), bots.clone(), cfg.clone(), cfg_path.clone(), studio_idx.clone());
        ui.on_set_shirt_hsv(move |h, s, v| {
            let snap_cfg = {
                let mut g = c.lock().unwrap();
                g.visuals.default_shirt_hue = h.rem_euclid(360.0);
                g.visuals.default_shirt_sat = s.clamp(0.0, 1.0);
                g.visuals.default_shirt_val = v.clamp(0.05, 1.0);
                config::save_config(&g, &p);
                g.clone()
            };
            if let Some(u) = w.upgrade() {
                let st = b.lock().unwrap().clone();
                apply_bots_to_ui(&u, &st, &snap_cfg);
                apply_agents_and_logs(&u, &st, &snap_cfg);
                apply_selected_bot_avatar(&u, &snap_cfg, u.get_selected_bot_idx());
                apply_studio_to_ui(&u, &snap_cfg, sidx.get());
            }
        });
    }
    {
        let (w, b, c, p, sidx) = (ui.as_weak(), bots.clone(), cfg.clone(), cfg_path.clone(), studio_idx.clone());
        ui.on_set_shirt_hex(move |hex| {
            let Some((h, s, v)) = hex_to_hsv(hex.as_str()) else { return; };
            let snap_cfg = {
                let mut g = c.lock().unwrap();
                g.visuals.default_shirt_hue = h;
                g.visuals.default_shirt_sat = s;
                g.visuals.default_shirt_val = v;
                config::save_config(&g, &p);
                g.clone()
            };
            if let Some(u) = w.upgrade() {
                let st = b.lock().unwrap().clone();
                apply_bots_to_ui(&u, &st, &snap_cfg);
                apply_agents_and_logs(&u, &st, &snap_cfg);
                apply_selected_bot_avatar(&u, &snap_cfg, u.get_selected_bot_idx());
                apply_studio_to_ui(&u, &snap_cfg, sidx.get());
            }
        });
    }

    // Local Profile Display Name, Avatar Pick & Native Photo Import
    {
        let (w, c, p) = (ui.as_weak(), cfg.clone(), cfg_path.clone());
        ui.on_set_user_name(move |name| {
            let clean = name.trim();
            if clean.is_empty() { return; }
            let snap_cfg = {
                let mut g = c.lock().unwrap();
                g.profile.display_name = clean.to_string();
                config::save_config(&g, &p);
                g.clone()
            };
            if let Some(u) = w.upgrade() {
                apply_profile_to_ui(&u, &snap_cfg);
                u.set_profile_status(SharedString::from("Profile name saved!"));
            }
        });
    }
    {
        let (w, c, p, sidx) = (ui.as_weak(), cfg.clone(), cfg_path.clone(), studio_idx.clone());
        ui.on_select_user_avatar(move |fname| {
            let snap_cfg = {
                let mut g = c.lock().unwrap();
                g.profile.avatar_file = fname.to_string();
                config::save_config(&g, &p);
                g.clone()
            };
            if let Some(u) = w.upgrade() {
                apply_profile_to_ui(&u, &snap_cfg);
                apply_studio_to_ui(&u, &snap_cfg, sidx.get());
                u.set_profile_status(SharedString::from("Avatar updated!"));
            }
        });
    }
    {
        let (w, c, p, sidx) = (ui.as_weak(), cfg.clone(), cfg_path.clone(), studio_idx.clone());
        ui.on_import_user_avatar(move || {
            let cur_idx = sidx.get();
            spawn_import_avatar(w.clone(), c.clone(), p.clone(), cur_idx);
        });
    }
}

fn spawn_import_avatar(ui_weak: Weak<MainWindow>, cfg: Arc<Mutex<AppConfig>>, cfg_path: PathBuf, studio_idx: usize) {
    std::thread::spawn(move || {
        let dest_name = format!("custom_{}.png", Local::now().timestamp() % 100000);
        let dest_abs = std::env::current_dir().unwrap_or_default().join("assets").join("avatars").join(&dest_name);
        let _ = std::fs::create_dir_all(dest_abs.parent().unwrap());

        #[cfg(windows)]
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
             $d = New-Object System.Windows.Forms.OpenFileDialog; \
             $d.Filter = 'Images (*.png;*.jpg;*.jpeg)|*.png;*.jpg;*.jpeg'; \
             if ($d.ShowDialog() -eq 'OK') {{ \
                 $src = [System.Drawing.Image]::FromFile($d.FileName); \
                 $s = [Math]::Min($src.Width, $src.Height); \
                 $x = [int](($src.Width - $s) / 2); $y = [int](($src.Height - $s) / 2); \
                 $bmp = New-Object System.Drawing.Bitmap(256, 256); \
                 $g = [System.Drawing.Graphics]::FromImage($bmp); \
                 $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic; \
                 $g.DrawImage($src, (New-Object System.Drawing.Rectangle(0,0,256,256)), (New-Object System.Drawing.Rectangle($x,$y,$s,$s)), [System.Drawing.GraphicsUnit]::Pixel); \
                 $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); \
                 $g.Dispose(); $bmp.Dispose(); $src.Dispose(); Write-Output 'OK'; \
             }}",
            dest_abs.to_string_lossy().replace('\'', "''")
        );

        #[cfg(windows)]
        let ok = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains("OK"))
            .unwrap_or(false);

        #[cfg(not(windows))]
        let ok = false;

        if ok && dest_abs.is_file() {
            let snap_cfg = {
                let mut g = cfg.lock().unwrap();
                g.profile.avatar_file = dest_name;
                config::save_config(&g, &cfg_path);
                g.clone()
            };
            let _ = slint::invoke_from_event_loop(move || {
                clear_sprite_cache();
                if let Some(u) = ui_weak.upgrade() {
                    apply_profile_to_ui(&u, &snap_cfg);
                    apply_studio_to_ui(&u, &snap_cfg, studio_idx);
                    u.set_profile_status(SharedString::from("Imported custom avatar!"));
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hsv_hex_roundtrip() {
        let hex = hsv_to_hex(45.0, 0.99, 0.99);
        assert!(hex.starts_with('#') && hex.len() == 7);
        let (h, s, v) = hex_to_hsv("#FCBA03").unwrap();
        assert!((h - 44.0).abs() < 2.0);
        assert!(s > 0.95 && v > 0.95);
        assert!(hex_to_hsv("not-a-hex").is_none());
    }
}


