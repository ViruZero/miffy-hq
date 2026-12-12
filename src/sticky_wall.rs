use crate::{MainWindow, StickyBoardItem, StickyCardItem, StickyEdgeItem};
use rusqlite::{params, Connection};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const CARD_W: f32 = 216.0;
const CARD_H: f32 = 132.0;

#[derive(Clone, Debug)]
struct DbCard {
    id: i64,
    _board_id: i64,
    title: String,
    item1: String,
    done1: bool,
    item2: String,
    done2: bool,
    item3: String,
    done3: bool,
    x: f32,
    y: f32,
    color_idx: i32,
}

#[derive(Clone, Debug)]
struct DbEdge {
    id: i64,
    from_card: i64,
    to_card: i64,
}

pub struct StickyController {
    db_path: PathBuf,
    active_board_id: i64,
    new_color_idx: i32,
    connect_mode: bool,
    connect_from_id: i64,
    cards_cache: Vec<DbCard>,
    edges_cache: Vec<DbEdge>,
    cards_model: Rc<VecModel<StickyCardItem>>,
    edges_model: Rc<VecModel<StickyEdgeItem>>,
    boards_model: Rc<VecModel<StickyBoardItem>>,
}

impl StickyController {
    pub fn new(db_path: PathBuf) -> Self {
        let _ = init_sticky_tables(&db_path);
        let first_board = load_boards(&db_path).first().map(|(id, _)| *id).unwrap_or(1);
        let mut ctrl = Self {
            db_path,
            active_board_id: first_board,
            new_color_idx: 1,
            connect_mode: false,
            connect_from_id: -1,
            cards_cache: Vec::new(),
            edges_cache: Vec::new(),
            cards_model: Rc::new(VecModel::default()),
            edges_model: Rc::new(VecModel::default()),
            boards_model: Rc::new(VecModel::default()),
        };
        ctrl.reload_from_db();
        ctrl
    }

    pub fn attach_models(&self, ui: &MainWindow) {
        ui.set_sticky_cards(ModelRc::from(self.cards_model.clone()));
        ui.set_sticky_edges(ModelRc::from(self.edges_model.clone()));
        ui.set_sticky_boards(ModelRc::from(self.boards_model.clone()));
        self.sync_ui_flags(ui);
    }

    pub fn sync_ui_flags(&self, ui: &MainWindow) {
        let board_name = load_boards(&self.db_path)
            .into_iter()
            .find(|(id, _)| *id == self.active_board_id)
            .map(|(_, n)| n)
            .unwrap_or_else(|| "Project Roadmap".to_string());
        ui.set_sticky_board_id(self.active_board_id as i32);
        ui.set_sticky_board_name(SharedString::from(board_name));
        ui.set_sticky_new_color(self.new_color_idx);
        ui.set_sticky_connect_mode(self.connect_mode);
        let hint = if !self.connect_mode {
            "Drag cards freely • Click Edit to customize • Use Connect to draw roadmap lines"
        } else if self.connect_from_id < 0 {
            "Connect Mode: Click the starting card"
        } else {
            "Connect Mode: Click a second card to link (or click X on any line to remove)"
        };
        ui.set_sticky_status(SharedString::from(hint));
    }

    pub fn select_board(&mut self, board_id: i64, ui: &MainWindow) {
        self.active_board_id = board_id;
        self.connect_from_id = -1;
        self.reload_from_db();
        self.sync_ui_flags(ui);
    }

    pub fn create_board(&mut self, name: &str, ui: &MainWindow) {
        let clean = name.trim();
        if clean.is_empty() { return; }
        if let Ok(conn) = Connection::open(&self.db_path) {
            if conn.execute("INSERT INTO sticky_boards (name) VALUES (?1)", params![clean]).is_ok() {
                self.active_board_id = conn.last_insert_rowid();
                self.connect_from_id = -1;
                self.reload_from_db();
                self.sync_ui_flags(ui);
            }
        }
    }

    pub fn set_new_color(&mut self, idx: i32, ui: &MainWindow) {
        self.new_color_idx = idx.clamp(0, 5);
        self.sync_ui_flags(ui);
    }

    pub fn toggle_connect_mode(&mut self, ui: &MainWindow) {
        self.connect_mode = !self.connect_mode;
        self.connect_from_id = -1;
        self.refresh_card_selection();
        self.sync_ui_flags(ui);
    }

    pub fn add_card(&mut self, ui: &MainWindow) {
        self.add_card_with("New Idea", "First step", "", ui);
    }

    /// Add a card pre-filled by an assistant workspace action, then refresh the board.
    pub fn add_card_with(&mut self, title: &str, item1: &str, item2: &str, ui: &MainWindow) {
        let count = self.cards_cache.len() as f32;
        let x = 90.0 + ((count * 44.0) % 520.0);
        let y = 80.0 + ((count * 36.0) % 280.0);
        let clean_title = if title.trim().is_empty() { "New Idea" } else { title.trim() };
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute(
                "INSERT INTO sticky_cards (board_id, title, item1, done1, item2, done2, item3, done3, x, y, color_idx)
                 VALUES (?1, ?2, ?3, 0, ?4, 0, '', 0, ?5, ?6, ?7)",
                params![
                    self.active_board_id, clean_title, item1.trim(), item2.trim(),
                    x as f64, y as f64, self.new_color_idx
                ],
            );
        }
        self.reload_from_db();
        self.sync_ui_flags(ui);
    }

    pub fn move_card_live(&mut self, card_id: i64, new_x: f32, new_y: f32) {
        let x = new_x.clamp(12.0, 2200.0);
        let y = new_y.clamp(12.0, 1400.0);
        if let Some(pos) = self.cards_cache.iter().position(|c| c.id == card_id) {
            self.cards_cache[pos].x = x;
            self.cards_cache[pos].y = y;
            let row = self.to_card_item(&self.cards_cache[pos]);
            self.cards_model.set_row_data(pos, row);
            self.rebuild_edges_model();
        }
    }

    pub fn commit_card_pos(&self, card_id: i64) {
        if let Some(c) = self.cards_cache.iter().find(|c| c.id == card_id) {
            if let Ok(conn) = Connection::open(&self.db_path) {
                let _ = conn.execute(
                    "UPDATE sticky_cards SET x = ?1, y = ?2 WHERE id = ?3",
                    params![c.x as f64, c.y as f64, c.id],
                );
            }
        }
    }

    pub fn update_card(
        &mut self, card_id: i64, title: &str, item1: &str, item2: &str, item3: &str, color_idx: i32,
    ) {
        let clean_title = if title.trim().is_empty() { "Untitled" } else { title.trim() };
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute(
                "UPDATE sticky_cards SET title = ?1, item1 = ?2, item2 = ?3, item3 = ?4, color_idx = ?5 WHERE id = ?6",
                params![clean_title, item1.trim(), item2.trim(), item3.trim(), color_idx.clamp(0, 5), card_id],
            );
        }
        self.reload_from_db();
    }

    pub fn toggle_card_check(&mut self, card_id: i64, slot: i32) {
        let Some(pos) = self.cards_cache.iter().position(|c| c.id == card_id) else { return; };
        let c = &mut self.cards_cache[pos];
        let col = match slot {
            1 => { c.done1 = !c.done1; ("done1", c.done1) }
            2 => { c.done2 = !c.done2; ("done2", c.done2) }
            3 => { c.done3 = !c.done3; ("done3", c.done3) }
            _ => return,
        };
        if let Ok(conn) = Connection::open(&self.db_path) {
            let sql = format!("UPDATE sticky_cards SET {} = ?1 WHERE id = ?2", col.0);
            let _ = conn.execute(&sql, params![if col.1 { 1 } else { 0 }, card_id]);
        }
        let item = self.to_card_item(&self.cards_cache[pos]);
        self.cards_model.set_row_data(pos, item);
    }

    pub fn delete_card(&mut self, card_id: i64, ui: &MainWindow) {
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute("DELETE FROM sticky_edges WHERE from_card = ?1 OR to_card = ?1", params![card_id]);
            let _ = conn.execute("DELETE FROM sticky_cards WHERE id = ?1", params![card_id]);
        }
        if self.connect_from_id == card_id { self.connect_from_id = -1; }
        self.reload_from_db();
        self.sync_ui_flags(ui);
    }

    pub fn handle_connect_click(&mut self, card_id: i64, ui: &MainWindow) {
        if !self.connect_mode { return; }
        if self.connect_from_id < 0 {
            self.connect_from_id = card_id;
            self.refresh_card_selection();
            self.sync_ui_flags(ui);
            return;
        }
        if self.connect_from_id == card_id {
            self.connect_from_id = -1;
            self.refresh_card_selection();
            self.sync_ui_flags(ui);
            return;
        }
        let from_id = self.connect_from_id;
        self.connect_from_id = -1;
        if let Ok(conn) = Connection::open(&self.db_path) {
            let exists: i64 = conn.query_row(
                "SELECT COUNT(*) FROM sticky_edges WHERE board_id = ?1 AND ((from_card = ?2 AND to_card = ?3) OR (from_card = ?3 AND to_card = ?2))",
                params![self.active_board_id, from_id, card_id],
                |r| r.get(0),
            ).unwrap_or(0);
            if exists == 0 {
                let _ = conn.execute(
                    "INSERT INTO sticky_edges (board_id, from_card, to_card) VALUES (?1, ?2, ?3)",
                    params![self.active_board_id, from_id, card_id],
                );
            }
        }
        self.reload_from_db();
        self.sync_ui_flags(ui);
    }

    pub fn delete_edge(&mut self, edge_id: i64) {
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute("DELETE FROM sticky_edges WHERE id = ?1", params![edge_id]);
        }
        self.reload_from_db();
    }

    pub fn clear_board(&mut self, ui: &MainWindow) {
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute("DELETE FROM sticky_edges WHERE board_id = ?1", params![self.active_board_id]);
            let _ = conn.execute("DELETE FROM sticky_cards WHERE board_id = ?1", params![self.active_board_id]);
        }
        self.connect_from_id = -1;
        self.reload_from_db();
        self.sync_ui_flags(ui);
    }

    fn reload_from_db(&mut self) {
        let boards: Vec<StickyBoardItem> = load_boards(&self.db_path)
            .into_iter()
            .map(|(id, name)| StickyBoardItem { id: id as i32, name: name.into(), active: id == self.active_board_id })
            .collect();
        self.boards_model.set_vec(boards);

        self.cards_cache = load_cards(&self.db_path, self.active_board_id);
        self.edges_cache = load_edges(&self.db_path, self.active_board_id);

        let items: Vec<StickyCardItem> = self.cards_cache.iter().map(|c| self.to_card_item(c)).collect();
        self.cards_model.set_vec(items);
        self.rebuild_edges_model();
    }

    fn refresh_card_selection(&self) {
        for (i, c) in self.cards_cache.iter().enumerate() {
            if i < self.cards_model.row_count() {
                self.cards_model.set_row_data(i, self.to_card_item(c));
            }
        }
    }

    fn rebuild_edges_model(&self) {
        let mut out = Vec::new();
        for e in &self.edges_cache {
            let Some(a) = self.cards_cache.iter().find(|c| c.id == e.from_card) else { continue; };
            let Some(b) = self.cards_cache.iter().find(|c| c.id == e.to_card) else { continue; };
            out.push(compute_bezier_edge(e.id as i32, a.x, a.y, b.x, b.y));
        }
        self.edges_model.set_vec(out);
    }

    fn to_card_item(&self, c: &DbCard) -> StickyCardItem {
        StickyCardItem {
            id: c.id as i32,
            title: c.title.clone().into(),
            item1: c.item1.clone().into(), done1: c.done1,
            item2: c.item2.clone().into(), done2: c.done2,
            item3: c.item3.clone().into(), done3: c.done3,
            x: c.x, y: c.y,
            color_idx: c.color_idx,
            is_selected: self.connect_mode && self.connect_from_id == c.id,
        }
    }
}

pub fn wire_callbacks(ui: &MainWindow, ctrl: &Rc<RefCell<StickyController>>) {
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_sticky_select_board(move |id| { if let Some(u) = w.upgrade() { c.borrow_mut().select_board(id as i64, &u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_sticky_create_board(move |n| { if let Some(u) = w.upgrade() { c.borrow_mut().create_board(n.as_str(), &u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_sticky_set_color(move |i| { if let Some(u) = w.upgrade() { c.borrow_mut().set_new_color(i, &u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_sticky_toggle_connect(move || { if let Some(u) = w.upgrade() { c.borrow_mut().toggle_connect_mode(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_sticky_add_card(move || { if let Some(u) = w.upgrade() { c.borrow_mut().add_card(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_sticky_add_card_with(move |t, i1, i2| { if let Some(u) = w.upgrade() { c.borrow_mut().add_card_with(t.as_str(), i1.as_str(), i2.as_str(), &u); } }); }
    { let c = ctrl.clone(); ui.on_sticky_move_card(move |id, x, y| { c.borrow_mut().move_card_live(id as i64, x, y); }); }
    { let c = ctrl.clone(); ui.on_sticky_commit_pos(move |id| { c.borrow().commit_card_pos(id as i64); }); }
    { let c = ctrl.clone(); ui.on_sticky_update_card(move |id, t, i1, i2, i3, col| { c.borrow_mut().update_card(id as i64, t.as_str(), i1.as_str(), i2.as_str(), i3.as_str(), col); }); }
    { let c = ctrl.clone(); ui.on_sticky_toggle_check(move |id, slot| { c.borrow_mut().toggle_card_check(id as i64, slot); }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_sticky_delete_card(move |id| { if let Some(u) = w.upgrade() { c.borrow_mut().delete_card(id as i64, &u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_sticky_connect_click(move |id| { if let Some(u) = w.upgrade() { c.borrow_mut().handle_connect_click(id as i64, &u); } }); }
    { let c = ctrl.clone(); ui.on_sticky_delete_edge(move |id| { c.borrow_mut().delete_edge(id as i64); }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_sticky_clear_board(move || { if let Some(u) = w.upgrade() { c.borrow_mut().clear_board(&u); } }); }
}

pub fn compute_bezier_edge(id: i32, ax: f32, ay: f32, bx: f32, by: f32) -> StickyEdgeItem {
    let (acx, acy) = (ax + CARD_W * 0.5, ay + CARD_H * 0.5);
    let (bcx, bcy) = (bx + CARD_W * 0.5, by + CARD_H * 0.5);
    let (dx, dy) = (bcx - acx, bcy - acy);

    let (x1, y1, cx1, cy1, cx2, cy2, x2, y2) = if dx.abs() >= dy.abs() {
        let dir = if dx >= 0.0 { 1.0 } else { -1.0 };
        let sx = acx + dir * (CARD_W * 0.5);
        let ex = bcx - dir * (CARD_W * 0.5);
        let span = ((ex - sx).abs() * 0.45).max(40.0);
        (sx, acy, sx + dir * span, acy, ex - dir * span, bcy, ex, bcy)
    } else {
        let dir = if dy >= 0.0 { 1.0 } else { -1.0 };
        let sy = acy + dir * (CARD_H * 0.5);
        let ey = bcy - dir * (CARD_H * 0.5);
        let span = ((ey - sy).abs() * 0.45).max(36.0);
        (acx, sy, acx, sy + dir * span, bcx, ey - dir * span, bcx, ey)
    };

    let mx = 0.125 * x1 + 0.375 * cx1 + 0.375 * cx2 + 0.125 * x2;
    let my = 0.125 * y1 + 0.375 * cy1 + 0.375 * cy2 + 0.125 * y2;

    StickyEdgeItem { id, x1, y1, cx1, cy1, cx2, cy2, x2, y2, mx, my }
}

fn init_sticky_tables(db_path: &Path) -> rusqlite::Result<()> {
    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sticky_boards (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS sticky_cards (
            id INTEGER PRIMARY KEY AUTOINCREMENT, board_id INTEGER NOT NULL, title TEXT NOT NULL,
            item1 TEXT NOT NULL DEFAULT '', done1 INTEGER NOT NULL DEFAULT 0,
            item2 TEXT NOT NULL DEFAULT '', done2 INTEGER NOT NULL DEFAULT 0,
            item3 TEXT NOT NULL DEFAULT '', done3 INTEGER NOT NULL DEFAULT 0,
            x REAL NOT NULL, y REAL NOT NULL, color_idx INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS sticky_edges (
            id INTEGER PRIMARY KEY AUTOINCREMENT, board_id INTEGER NOT NULL, from_card INTEGER NOT NULL, to_card INTEGER NOT NULL
         );",
    )?;
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM sticky_boards", [], |r| r.get(0))?;
    if count == 0 {
        conn.execute("INSERT INTO sticky_boards (name) VALUES ('Miffy HQ Roadmap')", [])?;
        let bid = conn.last_insert_rowid();
        let seed = [
            ("Miffy HQ Hub", "Mission Control UI", 1, "Multi-provider Sync", 1, "Phase 2 Diorama", 0, 460.0, 220.0, 0),
            ("Design & Rooms", "Layered quilt mask", 0, "Desk depth occlusion", 0, "Proportional sprites", 0, 140.0, 90.0, 1),
            ("Planner Suite", "Calendar + Canvas", 1, "Exam Dates Radar", 1, "Sticky Roadmap", 1, 790.0, 90.0, 2),
            ("Bot Pipeline", "TrackerPro alerts", 1, "Kalshi v2 journal", 1, "Hermes auto-wake", 1, 790.0, 340.0, 4),
        ];
        let mut ids = Vec::new();
        for (t, i1, d1, i2, d2, i3, d3, x, y, c) in seed {
            conn.execute(
                "INSERT INTO sticky_cards (board_id, title, item1, done1, item2, done2, item3, done3, x, y, color_idx)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![bid, t, i1, d1, i2, d2, i3, d3, x, y, c],
            )?;
            ids.push(conn.last_insert_rowid());
        }
        for target in &ids[1..] {
            conn.execute("INSERT INTO sticky_edges (board_id, from_card, to_card) VALUES (?1, ?2, ?3)", params![bid, ids[0], *target])?;
        }
    }
    Ok(())
}

fn load_boards(db_path: &Path) -> Vec<(i64, String)> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut st) = conn.prepare("SELECT id, name FROM sticky_boards ORDER BY id ASC") else { return Vec::new(); };
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|r| r.flatten().collect()).unwrap_or_default()
}

fn load_cards(db_path: &Path, board_id: i64) -> Vec<DbCard> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut st) = conn.prepare(
        "SELECT id, board_id, title, item1, done1, item2, done2, item3, done3, x, y, color_idx
         FROM sticky_cards WHERE board_id = ?1 ORDER BY id ASC"
    ) else { return Vec::new(); };
    st.query_map(params![board_id], |r| Ok(DbCard {
        id: r.get(0)?, _board_id: r.get(1)?, title: r.get(2)?,
        item1: r.get(3)?, done1: r.get::<_, i64>(4)? != 0,
        item2: r.get(5)?, done2: r.get::<_, i64>(6)? != 0,
        item3: r.get(7)?, done3: r.get::<_, i64>(8)? != 0,
        x: r.get::<_, f64>(9)? as f32, y: r.get::<_, f64>(10)? as f32, color_idx: r.get(11)?,
    })).map(|r| r.flatten().collect()).unwrap_or_default()
}

fn load_edges(db_path: &Path, board_id: i64) -> Vec<DbEdge> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut st) = conn.prepare("SELECT id, from_card, to_card FROM sticky_edges WHERE board_id = ?1 ORDER BY id ASC") else { return Vec::new(); };
    st.query_map(params![board_id], |r| Ok(DbEdge { id: r.get(0)?, from_card: r.get(1)?, to_card: r.get(2)? }))
        .map(|r| r.flatten().collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bezier_edge_anchors_and_midpoint() {
        let e = compute_bezier_edge(1, 100.0, 100.0, 500.0, 100.0);
        assert_eq!(e.x1, 100.0 + CARD_W);
        assert_eq!(e.x2, 500.0);
        assert!((e.mx - (e.x1 + e.x2) * 0.5).abs() < 0.01);
        assert!((e.my - e.y1).abs() < 0.01);
    }
}

