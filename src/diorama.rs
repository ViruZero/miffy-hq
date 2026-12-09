use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Bed,
    Desk,
    Rug,
    Window,
}

#[derive(Clone, Copy, Debug)]
pub struct RoomLayout {
    pub bed: (f32, f32),
    pub desk: (f32, f32),
    pub desk_scale: f32,
    pub rug_min_x: f32,
    pub rug_max_x: f32,
    pub rug_y: f32,
    pub win_spot: (f32, f32),
    pub win_rect: (f32, f32, f32, f32),
    pub lamp_pos: (f32, f32),
    pub mug_pos: (f32, f32),
}

pub fn room_layout(pack: &str) -> RoomLayout {
    match pack.to_lowercase().as_str() {
        "coder" => RoomLayout {
            bed: (0.215, 0.745),
            desk: (0.692, 0.728),
            desk_scale: 0.218,
            rug_min_x: 0.39, rug_max_x: 0.56, rug_y: 0.875,
            win_spot: (0.49, 0.81),
            win_rect: (0.40, 0.18, 0.19, 0.39),
            lamp_pos: (0.73, 0.54),
            mug_pos: (0.85, 0.62),
        },
        "server" => RoomLayout {
            bed: (0.215, 0.745),
            desk: (0.692, 0.728),
            desk_scale: 0.218,
            rug_min_x: 0.42, rug_max_x: 0.56, rug_y: 0.88,
            win_spot: (0.44, 0.82),
            win_rect: (0.25, 0.18, 0.16, 0.34),
            lamp_pos: (0.73, 0.50),
            mug_pos: (0.85, 0.61),
        },
        "weather" => RoomLayout {
            bed: (0.215, 0.745),
            desk: (0.688, 0.718),
            desk_scale: 0.216,
            rug_min_x: 0.41, rug_max_x: 0.56, rug_y: 0.88,
            win_spot: (0.56, 0.83),
            win_rect: (0.83, 0.13, 0.11, 0.42),
            lamp_pos: (0.72, 0.46),
            mug_pos: (0.825, 0.61),
        },
        "tracker" => RoomLayout {
            bed: (0.225, 0.745),
            desk: (0.738, 0.732),
            desk_scale: 0.218,
            rug_min_x: 0.44, rug_max_x: 0.60, rug_y: 0.885,
            win_spot: (0.57, 0.82),
            win_rect: (0.54, 0.17, 0.20, 0.37),
            lamp_pos: (0.79, 0.50),
            mug_pos: (0.885, 0.62),
        },
        "artist" => RoomLayout {
            bed: (0.220, 0.745),
            desk: (0.708, 0.795),
            desk_scale: 0.232,
            rug_min_x: 0.43, rug_max_x: 0.59, rug_y: 0.88,
            win_spot: (0.58, 0.82),
            win_rect: (0.83, 0.16, 0.11, 0.36),
            lamp_pos: (0.63, 0.28),
            mug_pos: (0.0, 0.0),
        },
        _ => RoomLayout {
            bed: (0.225, 0.745),
            desk: (0.695, 0.728),
            desk_scale: 0.218,
            rug_min_x: 0.43, rug_max_x: 0.58, rug_y: 0.88,
            win_spot: (0.57, 0.83),
            win_rect: (0.83, 0.14, 0.11, 0.41),
            lamp_pos: (0.73, 0.52),
            mug_pos: (0.85, 0.63),
        },
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ActorState {
    SleepingInBed,
    WorkingAtDesk,
    IdleStanding { remaining: f32, spot: Activity },
    Walking {
        target_x: f32,
        target_y: f32,
        dest: Activity,
        stride_dist: f32,
    },
    AlertReacting,
}

#[derive(Clone, Debug)]
pub struct ActorVisual {
    pub pose: &'static str,
    pub frame_idx: usize,
    pub flip_x: bool,
    pub x: f32,
    pub y: f32,
    pub scale_frac: f32,
    pub hop_frac: f32,
    pub sway_frac: f32,
    pub shadow_visible: bool,
    pub shadow_scale: f32,
    pub is_sleeping: bool,
    pub is_working: bool,
    pub emote_text: &'static str,
}

struct BotActor {
    id_seed: u32,
    x: f32,
    y: f32,
    facing_left: bool,
    state: ActorState,
    last_status: String,
    uptime: f32,
    phase_offset: f32,
    greet_timer: f32,
    rng: u32,
}

impl BotActor {
    fn new(idx: usize) -> Self {
        let seed = (idx as u32 + 1).wrapping_mul(0x9E37_79B9);
        Self {
            id_seed: idx as u32,
            x: 0.215,
            y: 0.745,
            facing_left: false,
            state: ActorState::SleepingInBed,
            last_status: "SLEEPING".to_string(),
            uptime: 0.0,
            phase_offset: (idx as f32) * 1.37,
            greet_timer: 0.0,
            rng: seed ^ 0xA5A5_1357,
        }
    }
}

fn rng_next(rng: &mut u32) -> f32 {
    *rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
    ((*rng >> 8) as f32) / ((1u32 << 24) as f32)
}

pub struct DioramaEngine {
    actors: Vec<BotActor>,
    pub anim_phase: f32,
}

impl DioramaEngine {
    pub fn new(count: usize) -> Self {
        Self {
            actors: (0..count).map(BotActor::new).collect(),
            anim_phase: 0.0,
        }
    }

    pub fn ensure_count(&mut self, count: usize) {
        while self.actors.len() < count {
            self.actors.push(BotActor::new(self.actors.len()));
        }
        self.actors.truncate(count);
    }

    pub fn trigger_greet(&mut self, idx: usize) {
        if let Some(a) = self.actors.get_mut(idx) {
            a.greet_timer = 1.4;
        }
    }

    pub fn sync_status(&mut self, idx: usize, status: &str, pack: &str) {
        self.ensure_count(idx + 1);
        let a = &mut self.actors[idx];
        if a.last_status.eq_ignore_ascii_case(status) {
            return;
        }
        let prev = a.last_status.clone();
        a.last_status = status.to_string();

        let lay = room_layout(pack);
        let rug_mid = ((lay.rug_min_x + lay.rug_max_x) * 0.5, lay.rug_y);
        let (tx, ty, dest) = if status.eq_ignore_ascii_case("SLEEPING") {
            (lay.bed.0, lay.bed.1, Activity::Bed)
        } else if status.eq_ignore_ascii_case("ACTIVE") || status.eq_ignore_ascii_case("WAKING") {
            (lay.desk.0, lay.desk.1, Activity::Desk)
        } else {
            (rug_mid.0, rug_mid.1, Activity::Rug)
        };

        let arrived_state = |d: Activity| -> ActorState {
            match d {
                Activity::Bed => ActorState::SleepingInBed,
                Activity::Desk => ActorState::WorkingAtDesk,
                Activity::Rug if status.eq_ignore_ascii_case("ALERT") => ActorState::AlertReacting,
                other => ActorState::IdleStanding { remaining: 5.0, spot: other },
            }
        };

        if prev == "SLEEPING" && a.uptime < 3.5 && !status.eq_ignore_ascii_case("SLEEPING") {
            a.x = tx;
            a.y = ty;
            a.facing_left = false;
            a.state = arrived_state(dest);
            return;
        }

        if (a.x - tx).abs() > 0.015 || (a.y - ty).abs() > 0.015 {
            if matches!(a.state, ActorState::SleepingInBed) {
                a.x = lay.rug_min_x;
                a.y = lay.rug_y - 0.02;
            }
            a.facing_left = tx < a.x;
            a.state = ActorState::Walking { target_x: tx, target_y: ty, dest, stride_dist: 0.0 };
        } else {
            // Already at target coordinates: transition immediately (fixes IDLE -> ALERT on rug)
            a.facing_left = false;
            a.state = arrived_state(dest);
        }
    }

    pub fn tick(&mut self, dt: f32, packs: &[String]) {
        self.ensure_count(packs.len());
        self.anim_phase = (self.anim_phase + dt * 0.28) % 1.0;

        for (i, a) in self.actors.iter_mut().enumerate() {
            let pack = packs.get(i).map(|s| s.as_str()).unwrap_or("default");
            let lay = room_layout(pack);
            a.uptime += dt;
            if a.greet_timer > 0.0 {
                a.greet_timer = (a.greet_timer - dt).max(0.0);
            }

            let cur_status = a.last_status.clone();
            match &mut a.state {
                ActorState::Walking { target_x, target_y, dest, stride_dist } => {
                    let dx = *target_x - a.x;
                    let dy = *target_y - a.y;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let speed = if cur_status.eq_ignore_ascii_case("ALERT") { 0.16 } else { 0.11 };
                    let step = speed * dt;

                    if dist <= step {
                        a.x = *target_x;
                        a.y = *target_y;
                        let arrived = *dest;
                        a.state = match arrived {
                            Activity::Bed => { a.facing_left = false; ActorState::SleepingInBed }
                            Activity::Desk => {
                                a.facing_left = false;
                                if cur_status.eq_ignore_ascii_case("ACTIVE") || cur_status.eq_ignore_ascii_case("WAKING") {
                                    ActorState::WorkingAtDesk
                                } else {
                                    let wait = 4.5 + rng_next(&mut a.rng) * 5.0;
                                    ActorState::IdleStanding { remaining: wait, spot: Activity::Desk }
                                }
                            }
                            Activity::Rug if cur_status.eq_ignore_ascii_case("ALERT") => {
                                a.facing_left = false;
                                ActorState::AlertReacting
                            }
                            other => {
                                let wait = 4.5 + rng_next(&mut a.rng) * 5.5;
                                ActorState::IdleStanding { remaining: wait, spot: other }
                            }
                        };
                    } else {
                        a.x += (dx / dist) * step;
                        a.y += (dy / dist) * step;
                        a.facing_left = dx < -0.002;
                        *stride_dist += step;
                    }
                }
                ActorState::IdleStanding { remaining, spot } => {
                    *remaining -= dt;
                    if *remaining <= 0.0 {
                        let cur_spot = *spot;
                        let roll = rng_next(&mut a.rng);
                        let next_spot = if roll < 0.50 { Activity::Rug }
                            else if roll < 0.80 { Activity::Window }
                            else { Activity::Desk };
                        let (mut tx, ty) = match next_spot {
                            Activity::Rug => (
                                lay.rug_min_x + rng_next(&mut a.rng) * (lay.rug_max_x - lay.rug_min_x),
                                lay.rug_y,
                            ),
                            Activity::Window => lay.win_spot,
                            Activity::Desk => (lay.desk.0 - 0.09, lay.rug_y),
                            Activity::Bed => lay.bed,
                        };
                        if next_spot == cur_spot && (tx - a.x).abs() < 0.04 {
                            tx = lay.rug_min_x + rng_next(&mut a.rng) * (lay.rug_max_x - lay.rug_min_x);
                        }
                        a.facing_left = tx < a.x;
                        a.state = ActorState::Walking { target_x: tx, target_y: ty, dest: next_spot, stride_dist: 0.0 };
                    }
                }
                ActorState::SleepingInBed | ActorState::WorkingAtDesk | ActorState::AlertReacting => {}
            }
        }
    }

    pub fn visual_for(&self, idx: usize, pack: &str) -> ActorVisual {
        let a = &self.actors[idx];
        let lay = room_layout(pack);
        let t = a.uptime + a.phase_offset;
        let greet_hop = if a.greet_timer > 0.0 {
            -((a.greet_timer * PI * 3.0).sin().abs()) * 0.024
        } else {
            0.0
        };

        match &a.state {
            ActorState::SleepingInBed => {
                let breath = (t * 1.8).sin() * 0.003;
                ActorVisual {
                    pose: "sleeping", frame_idx: 0, flip_x: false,
                    x: a.x, y: a.y, scale_frac: 0.215 + breath,
                    hop_frac: greet_hop * 0.3, sway_frac: 0.0,
                    shadow_visible: true, shadow_scale: 1.05,
                    is_sleeping: true, is_working: false,
                    emote_text: if a.greet_timer > 0.0 { "zz?" } else { "" },
                }
            }
            ActorState::WorkingAtDesk => {
                // Smooth seated typing/painting sway + gentle rhythm bob (no floor shadow over wheels)
                let typing_bob = -((t * 6.4).sin().abs()) * 0.0055;
                let sway = (t * 3.2).sin() * 0.0035;
                let frame = ((t * 3.5) as usize) % 2;
                let emote = if a.greet_timer > 0.0 {
                    "Hi!"
                } else if (t as u32 + a.id_seed) % 9 < 3 {
                    match pack { "artist" => "art", "weather" => "v2", "tracker" => "$$", _ => "</>" }
                } else { "" };
                ActorVisual {
                    pose: "active", frame_idx: frame, flip_x: false,
                    x: a.x, y: a.y, scale_frac: lay.desk_scale,
                    hop_frac: typing_bob + greet_hop, sway_frac: sway,
                    shadow_visible: false, shadow_scale: 0.0,
                    is_sleeping: false, is_working: true,
                    emote_text: emote,
                }
            }
            ActorState::Walking { stride_dist, .. } => {
                let cycle = (*stride_dist * 34.0) as usize % 4;
                let (pose, frame_idx) = match cycle {
                    0 => ("walk", 0), 1 => ("default", 0), 2 => ("walk", 1), _ => ("default", 0),
                };
                let hop = -((stride_dist * 34.0 * PI * 0.5).sin().abs()) * 0.015;
                let emote = if a.last_status.eq_ignore_ascii_case("ALERT") { "!" }
                    else if a.greet_timer > 0.0 { "Hi!" } else { "" };
                ActorVisual {
                    pose, frame_idx, flip_x: a.facing_left,
                    x: a.x, y: a.y, scale_frac: 0.365,
                    hop_frac: hop + greet_hop, sway_frac: 0.0,
                    shadow_visible: true, shadow_scale: (1.0 + hop * 8.0).clamp(0.75, 1.0),
                    is_sleeping: false, is_working: false,
                    emote_text: emote,
                }
            }
            ActorState::AlertReacting => {
                let bounce = -((t * 6.5).sin().abs()) * 0.022;
                ActorVisual {
                    pose: "default", frame_idx: 0, flip_x: false,
                    x: a.x, y: a.y, scale_frac: 0.368,
                    hop_frac: bounce, sway_frac: 0.0,
                    shadow_visible: true, shadow_scale: (1.0 + bounce * 7.0).clamp(0.72, 1.0),
                    is_sleeping: false, is_working: false,
                    emote_text: "!",
                }
            }
            ActorState::IdleStanding { .. } => {
                let breath = (t * 2.2).sin() * 0.003;
                ActorVisual {
                    pose: "default", frame_idx: 0, flip_x: a.facing_left,
                    x: a.x, y: a.y, scale_frac: 0.365 + breath,
                    hop_frac: greet_hop, sway_frac: 0.0,
                    shadow_visible: true, shadow_scale: 0.90,
                    is_sleeping: false, is_working: false,
                    emote_text: if a.greet_timer > 0.0 { "Hi!" } else { "" },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_idle_to_alert_transitions_immediately_at_same_spot() {
        let mut eng = DioramaEngine::new(1);
        let packs = vec!["tracker".to_string()];
        eng.sync_status(0, "IDLE", "tracker");
        eng.tick(4.0, &packs);
        eng.sync_status(0, "ALERT", "tracker");
        assert_eq!(eng.visual_for(0, "tracker").emote_text, "!");
    }
}

