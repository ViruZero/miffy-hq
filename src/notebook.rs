use crate::config::{AppConfig, DEFAULT_GROQ_MODEL};
use crate::{MainWindow, NbChatItem, NbNoteItem, NbSourceItem, NotebookItem};
use chrono::Local;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub mod beam;
pub mod engine;
pub mod exam;
pub mod exam_ui;
pub mod heat_exchanger;
pub mod mathsheet;
pub mod pendulum;
pub mod prep;
pub mod svg;
pub mod svg_style;
pub mod torsion;
pub mod tutor;
pub mod workbench;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug)]
pub struct VerifiedProblem {
    pub title: String,
    pub body: String,
    pub solution: String,
    pub diagram_kind: String,
    pub params_json: String,
}

pub fn solve_piston_polytropic(gas: &str, v1: f64, v2: f64, p1_kpa: f64, n: f64) -> VerifiedProblem {
    let p2_kpa = p1_kpa * (v1 / v2).powf(n);
    let work_kj = if (n - 1.0).abs() < 1e-4 {
        p1_kpa * v1 * (v2 / v1).ln()
    } else {
        (p2_kpa * v2 - p1_kpa * v1) / (1.0 - n)
    };
    let action = if v2 < v1 { "compressed" } else { "expanded" };
    let sign_note = if work_kj < 0.0 {
        format!("{:.2} kJ of boundary work is done ON the gas (W_b = {:.2} kJ).", work_kj.abs(), work_kj)
    } else {
        format!("{:.2} kJ of boundary work is done BY the gas (W_b = +{:.2} kJ).", work_kj, work_kj)
    };
    let body = format!(
        "A piston-cylinder device contains {gas} initially at V1 = {v1:.2} m^3 and P1 = {p1_kpa:.0} kPa. \
         The gas is {action} polytropically according to PV^{n:.2} = C until the final volume reaches V2 = {v2:.2} m^3.\n\n\
         (a) Calculate the final pressure P2 in kPa.\n\
         (b) Determine the boundary work W_b in kJ and state whether work is done by or on the gas."
    );
    let solution = format!(
        "VERIFIED STEP-BY-STEP SOLUTION:\n\
         1. Final Pressure (P1 * V1^n = P2 * V2^n):\n   \
            P2 = {p1_kpa:.0} * ({v1:.2} / {v2:.2})^{n:.2} = {p2_kpa:.2} kPa\n\
         2. Polytropic Boundary Work (W_b = (P2*V2 - P1*V1) / (1 - n)):\n   \
            W_b = ({p2_kpa:.2}*{v2:.2} - {p1_kpa:.0}*{v1:.2}) / (1 - {n:.2})\n   \
            W_b = {work_kj:.2} kJ\n\
         3. Result: {sign_note}"
    );
    let params_json = json!({
        "gas": gas, "v1": v1, "v2": v2, "p1_kpa": p1_kpa, "p2_kpa": p2_kpa, "n": n
    }).to_string();
    VerifiedProblem {
        title: format!("Thermo Picture Problem: Polytropic {gas}"),
        body,
        solution,
        diagram_kind: "piston_polytropic".to_string(),
        params_json,
    }
}

pub fn solve_beam_point_load(length_m: f64, a_m: f64, force_kn: f64) -> VerifiedProblem {
    let rb = (force_kn * a_m) / length_m;
    let ra = force_kn - rb;
    let m_max = ra * a_m;
    let body = format!(
        "A simply supported beam of length L = {length_m:.1} m has a pin support at A and a roller support at B. \
         A downward point load F = {force_kn:.1} kN acts at a = {a_m:.1} m from support A.\n\n\
         (a) Find the vertical support reactions R_A and R_B (in kN).\n\
         (b) Calculate the maximum internal bending moment M_max (in kN*m)."
    );
    let solution = format!(
        "VERIFIED STEP-BY-STEP SOLUTION:\n\
         1. Sum of Moments about A (Sigma M_A = 0):\n   \
            R_B * {length_m:.1} - {force_kn:.1} * {a_m:.1} = 0  =>  R_B = {rb:.2} kN\n\
         2. Sum of Vertical Forces (Sigma F_y = 0):\n   \
            R_A = {force_kn:.1} - {rb:.2} = {ra:.2} kN\n\
         3. Maximum Bending Moment (occurs directly under the load):\n   \
            M_max = R_A * a = {ra:.2} * {a_m:.1} = {m_max:.2} kN*m"
    );
    let params_json = json!({ "length_m": length_m, "a_m": a_m, "force_kn": force_kn }).to_string();
    VerifiedProblem {
        title: format!("Statics Picture Problem: Beam ({force_kn:.0} kN)"),
        body,
        solution,
        diagram_kind: "beam_point_load".to_string(),
        params_json,
    }
}

pub fn solve_inclined_plane(mass_kg: f64, angle_deg: f64, mu: f64) -> VerifiedProblem {
    let g = 9.81;
    let rad = angle_deg.to_radians();
    let normal = mass_kg * g * rad.cos();
    let f_down = mass_kg * g * rad.sin();
    let fk = mu * normal;
    let accel = ((f_down - fk) / mass_kg).max(0.0);
    let body = format!(
        "A {mass_kg:.1} kg block is released from rest on a rough plane inclined at theta = {angle_deg:.0} degrees \
         with a coefficient of kinetic friction mu_k = {mu:.2}. Take g = 9.81 m/s^2.\n\n\
         (a) Determine the normal force N (in N) and kinetic friction force f_k (in N).\n\
         (b) Find the acceleration a of the block down the incline (in m/s^2)."
    );
    let solution = format!(
        "VERIFIED STEP-BY-STEP SOLUTION:\n\
         1. Normal Force (Sigma F_perp = 0):\n   \
            N = m*g*cos(theta) = {mass_kg:.1} * 9.81 * cos({angle_deg:.0} deg) = {normal:.2} N\n\
         2. Kinetic Friction Force:\n   \
            f_k = mu_k * N = {mu:.2} * {normal:.2} = {fk:.2} N\n\
         3. Acceleration Down the Incline:\n   \
            a = (m*g*sin(theta) - f_k) / m = ({f_down:.2} - {fk:.2}) / {mass_kg:.1} = {accel:.2} m/s^2"
    );
    let params_json = json!({ "mass_kg": mass_kg, "angle_deg": angle_deg, "mu": mu }).to_string();
    VerifiedProblem {
        title: format!("Dynamics Picture Problem: {angle_deg:.0} deg Incline"),
        body,
        solution,
        diagram_kind: "inclined_plane".to_string(),
        params_json,
    }
}

pub fn generate_verified_problem(template: &str, seed: u64) -> VerifiedProblem {
    let s = seed as usize;
    match template {
        "beam" => {
            let lengths: [f64; 4] = [6.0, 8.0, 10.0, 12.0];
            let fracs: [f64; 5] = [0.25, 0.35, 0.4, 0.5, 0.6];
            let forces: [f64; 5] = [12.0, 18.0, 24.0, 30.0, 40.0];
            let l = lengths[s % lengths.len()];
            let a = (l * fracs[(s / 3) % fracs.len()] * 2.0).round() / 2.0;
            let f = forces[(s / 5) % forces.len()];
            solve_beam_point_load(l, a.clamp(1.0, l - 1.0), f)
        }
        "incline" => {
            let masses = [4.0, 5.0, 8.0, 10.0, 12.0];
            let angles = [25.0, 30.0, 35.0, 40.0];
            let mus = [0.15, 0.20, 0.25, 0.30];
            solve_inclined_plane(
                masses[s % masses.len()],
                angles[(s / 2) % angles.len()],
                mus[(s / 5) % mus.len()],
            )
        }
        _ => {
            let gases = ["Air", "Nitrogen", "Argon", "Ideal Gas"];
            let cases = [
                (0.25, 0.15, 200.0, 1.30),
                (0.40, 0.16, 150.0, 1.25),
                (0.18, 0.45, 420.0, 1.35),
                (0.30, 0.12, 180.0, 1.40),
                (0.20, 0.50, 350.0, 1.20),
            ];
            let (v1, v2, p1, n) = cases[s % cases.len()];
            solve_piston_polytropic(gases[(s / 2) % gases.len()], v1, v2, p1, n)
        }
    }
}

pub fn render_problem_png(prob: &VerifiedProblem) -> Option<String> {
    let fname = format!("data/diagrams/prob_{}.png", Local::now().timestamp_millis());
    let _ = std::fs::create_dir_all("data/diagrams");
    let mut cmd = Command::new("python");
    cmd.args(["scripts/render_problem_diagram.py", &prob.diagram_kind, &prob.params_json, &fname]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let ok = cmd.status().map(|s| s.success()).unwrap_or(false);
    if ok && Path::new(&fname).is_file() { Some(fname) } else { None }
}

pub fn retrieve_grounded_context(sources: &[(String, String)], query: &str, max_chars: usize) -> String {
    if sources.is_empty() { return String::new(); }
    let terms: Vec<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(|s| s.to_string())
        .collect();

    let mut chunks: Vec<(usize, String, String)> = Vec::new();
    for (idx, (title, content)) in sources.iter().enumerate() {
        let tag = format!("Source {}: {}", idx + 1, title);
        for para in content.split("\n\n").filter(|p| !p.trim().is_empty()) {
            let low = para.to_lowercase();
            let score = terms.iter().filter(|t| low.contains(t.as_str())).count();
            let clipped: String = para.trim().chars().take(900).collect();
            chunks.push((score, tag.clone(), clipped));
        }
    }
    chunks.sort_by(|a, b| b.0.cmp(&a.0));

    let mut out = String::new();
    for (_, tag, text) in chunks.into_iter().take(6) {
        let block = format!("[{}]\n{}\n\n", tag, text);
        if out.len() + block.len() > max_chars { break; }
        out.push_str(&block);
    }
    out
}

pub fn call_notebook_groq(cfg: &AppConfig, system_prompt: &str, user_prompt: &str) -> Result<String, String> {
    let prov = cfg.assistant.provider.to_lowercase();
    let (url, model, api_key) = if prov == "ollama" {
        let base = cfg.assistant.ollama_url.trim().trim_end_matches('/');
        (format!("{}/chat/completions", base), cfg.assistant.ollama_model.trim().to_string(), String::new())
    } else {
        let key = cfg.assistant.groq_api_key.trim().to_string();
        if key.is_empty() {
            return Err("Groq API key not set yet. Open Settings -> Connections to paste your free Groq key.".to_string());
        }
        let m = if cfg.assistant.groq_model.trim().is_empty() { DEFAULT_GROQ_MODEL } else { cfg.assistant.groq_model.trim() };
        ("https://api.groq.com/openai/v1/chat/completions".to_string(), m.to_string(), key)
    };

    let payload = json!({
        "model": model,
        "temperature": 0.35,
        "max_tokens": 900,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });

    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--max-time", "30", "-X", "POST", "-H", "Content-Type: application/json"]);
    if !api_key.is_empty() {
        cmd.args(["-H", &format!("Authorization: Bearer {}", api_key)]);
    }
    cmd.args(["-d", "@-", &url]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().map_err(|e| format!("curl failed: {}", e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| format!("Request failed: {}", e))?;
    let raw = String::from_utf8_lossy(&out.stdout);
    let parsed: Value = serde_json::from_str(&raw).map_err(|_| "Invalid response from AI provider.".to_string())?;
    if let Some(err) = parsed.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(format!("AI Error: {}", err));
    }
    parsed.pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .ok_or_else(|| "Empty reply from AI.".to_string())
}

pub struct NotebookController {
    db_path: PathBuf,
    pub active_nb_id: i64,
    pub selected_note_id: i64,
    pub chat_history: Vec<(String, String, bool)>,
    pub problem_counter: u64,
}

impl NotebookController {
    pub fn new(db_path: PathBuf) -> Self {
        let mut ctrl = Self {
            db_path,
            active_nb_id: 1,
            selected_note_id: 0,
            chat_history: Vec::new(),
            problem_counter: Local::now().timestamp() as u64,
        };
        ctrl.init_db();
        ctrl
    }

    fn conn(&self) -> Option<Connection> { Connection::open(&self.db_path).ok() }

    fn init_db(&mut self) {
        let Some(c) = self.conn() else { return; };
        let _ = c.execute_batch(
            "CREATE TABLE IF NOT EXISTS nb_notebooks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS nb_sources (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                notebook_id INTEGER NOT NULL,
                title TEXT NOT NULL,
                content TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS nb_notes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                notebook_id INTEGER NOT NULL,
                title TEXT NOT NULL,
                body TEXT NOT NULL,
                solution TEXT NOT NULL DEFAULT '',
                diagram_path TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );"
        );
        let count: i64 = c.query_row("SELECT COUNT(*) FROM nb_notebooks", [], |r| r.get(0)).unwrap_or(0);
        if count == 0 {
            let now = Local::now().format("%Y-%m-%d").to_string();
            let _ = c.execute("INSERT INTO nb_notebooks (title, created_at) VALUES (?1, ?2)", params!["Engineering Study", now]);
        }
        self.active_nb_id = c.query_row("SELECT id FROM nb_notebooks ORDER BY id ASC LIMIT 1", [], |r| r.get(0)).unwrap_or(1);
    }

    pub fn create_notebook(&mut self, title: &str) {
        let clean = title.trim();
        if clean.is_empty() { return; }
        if let Some(c) = self.conn() {
            let now = Local::now().format("%Y-%m-%d").to_string();
            if c.execute("INSERT INTO nb_notebooks (title, created_at) VALUES (?1, ?2)", params![clean, now]).is_ok() {
                self.active_nb_id = c.last_insert_rowid();
                self.selected_note_id = 0;
                self.chat_history.clear();
            }
        }
    }

    pub fn select_notebook(&mut self, id: i64) {
        self.active_nb_id = id;
        self.selected_note_id = 0;
        self.chat_history.clear();
    }

    pub fn add_source(&mut self, title: &str, content: &str) {
        let t = if title.trim().is_empty() { "Pasted Note" } else { title.trim() };
        let body = content.trim();
        if body.is_empty() { return; }
        if let Some(c) = self.conn() {
            let now = Local::now().format("%Y-%m-%d %H:%M").to_string();
            let _ = c.execute(
                "INSERT INTO nb_sources (notebook_id, title, content, enabled, created_at) VALUES (?1, ?2, ?3, 1, ?4)",
                params![self.active_nb_id, t, body, now],
            );
        }
    }

    pub fn toggle_source(&self, id: i64) {
        if let Some(c) = self.conn() {
            let _ = c.execute("UPDATE nb_sources SET enabled = CASE WHEN enabled = 1 THEN 0 ELSE 1 END WHERE id = ?1", params![id]);
        }
    }

    pub fn delete_source(&self, id: i64) {
        if let Some(c) = self.conn() {
            let _ = c.execute("DELETE FROM nb_sources WHERE id = ?1", params![id]);
        }
    }

    pub fn save_note(&mut self, title: &str, body: &str, solution: &str, diagram_path: &str) {
        if let Some(c) = self.conn() {
            let now = Local::now().format("%Y-%m-%d %H:%M").to_string();
            if c.execute(
                "INSERT INTO nb_notes (notebook_id, title, body, solution, diagram_path, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![self.active_nb_id, title, body, solution, diagram_path, now],
            ).is_ok() {
                self.selected_note_id = c.last_insert_rowid();
            }
        }
    }

    pub fn delete_note(&mut self, id: i64) {
        if let Some(c) = self.conn() {
            let _ = c.execute("DELETE FROM nb_notes WHERE id = ?1", params![id]);
        }
        if self.selected_note_id == id { self.selected_note_id = 0; }
    }

    pub fn active_sources(&self) -> Vec<(String, String)> {
        let Some(c) = self.conn() else { return Vec::new(); };
        let mut stmt = match c.prepare("SELECT title, content FROM nb_sources WHERE notebook_id = ?1 AND enabled = 1 ORDER BY id ASC") {
            Ok(s) => s, Err(_) => return Vec::new(),
        };
        stmt.query_map(params![self.active_nb_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok().into_iter().flatten().flatten().collect()
    }

    pub fn apply_to_ui(&mut self, ui: &MainWindow) {
        let Some(c) = self.conn() else { return; };

        let mut nbs = Vec::new();
        let mut active_title = "Notebook".to_string();
        if let Ok(mut stmt) = c.prepare("SELECT id, title FROM nb_notebooks ORDER BY id ASC") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                for (id, title) in rows.flatten() {
                    let sel = id == self.active_nb_id;
                    if sel { active_title = title.clone(); }
                    nbs.push(NotebookItem { id: id as i32, title: title.into(), selected: sel });
                }
            }
        }
        ui.set_nb_notebooks(ModelRc::from(Rc::new(VecModel::from(nbs))));
        ui.set_nb_active_title(active_title.into());

        let mut srcs = Vec::new();
        if let Ok(mut stmt) = c.prepare("SELECT id, title, content, enabled FROM nb_sources WHERE notebook_id = ?1 ORDER BY id DESC") {
            if let Ok(rows) = stmt.query_map(params![self.active_nb_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
            }) {
                for (id, title, content, en) in rows.flatten() {
                    let words = content.split_whitespace().count();
                    srcs.push(NbSourceItem {
                        id: id as i32,
                        title: title.into(),
                        preview: format!("{} words", words).into(),
                        enabled: en != 0,
                    });
                }
            }
        }
        ui.set_nb_sources(ModelRc::from(Rc::new(VecModel::from(srcs))));

        let mut notes = Vec::new();
        let mut sel_tuple: Option<(i64, String, String, String, String)> = None;
        if let Ok(mut stmt) = c.prepare("SELECT id, title, body, solution, diagram_path FROM nb_notes WHERE notebook_id = ?1 ORDER BY id DESC") {
            if let Ok(rows) = stmt.query_map(params![self.active_nb_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))
            }) {
                for row in rows.flatten() {
                    if self.selected_note_id == 0 { self.selected_note_id = row.0; }
                    let sel = row.0 == self.selected_note_id;
                    if sel { sel_tuple = Some(row.clone()); }
                    notes.push(NbNoteItem {
                        id: row.0 as i32,
                        title: row.1.into(),
                        has_diagram: !row.4.is_empty(),
                        selected: sel,
                    });
                }
            }
        }
        ui.set_nb_notes(ModelRc::from(Rc::new(VecModel::from(notes))));

        if let Some((_, title, body, sol, diag)) = sel_tuple {
            ui.set_nb_note_title(title.into());
            ui.set_nb_note_body(body.into());
            ui.set_nb_note_solution(sol.into());
            let img = if !diag.is_empty() && Path::new(&diag).is_file() {
                Image::load_from_path(Path::new(&diag)).ok()
            } else { None };
            ui.set_nb_note_has_diagram(img.is_some());
            ui.set_nb_note_diagram(img.unwrap_or_else(Image::default));
        } else {
            ui.set_nb_note_title("Studio Output & Picture Problems".into());
            ui.set_nb_note_body("Add class notes on the left, then generate a Summary, Study Guide, Flashcards, or a verified Engineering Picture Problem above.".into());
            ui.set_nb_note_solution(SharedString::new());
            ui.set_nb_note_has_diagram(false);
            ui.set_nb_note_diagram(Image::default());
        }

        let chat_items: Vec<NbChatItem> = self.chat_history.iter().map(|(s, t, u)| NbChatItem {
            sender: s.clone().into(), text: t.clone().into(), is_user: *u,
        }).collect();
        ui.set_nb_chat(ModelRc::from(Rc::new(VecModel::from(chat_items))));
    }
}

fn browse_and_read_source_file() -> Option<(String, String)> {
    #[cfg(windows)]
    {
        let ps = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = 'Import Note or Document'; $d.Filter = 'Notes & Docs (*.txt;*.md;*.csv;*.pdf;*.py)|*.txt;*.md;*.csv;*.pdf;*.py|All Files (*.*)|*.*'; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
        let out = Command::new("powershell").args(["-NoProfile", "-STA", "-Command", ps]).creation_flags(CREATE_NO_WINDOW).output().ok()?;
        let path_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path_str.is_empty() { return None; }
        let p = Path::new(&path_str);
        let title = p.file_name()?.to_string_lossy().to_string();
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let content = if ext == "pdf" {
            let py = "import sys; p=sys.argv[1]\ntry:\n import pypdf; print('\\n\\n'.join(pg.extract_text() or '' for pg in pypdf.PdfReader(p).pages))\nexcept Exception:\n try:\n  import fitz; print('\\n\\n'.join(pg.get_text() for pg in fitz.open(p)))\n except Exception:\n  print('Install pypdf (`pip install pypdf`) to extract PDF text automatically, or copy-paste your PDF text directly.')";
            let res = Command::new("python").args(["-c", py, &path_str]).creation_flags(CREATE_NO_WINDOW).output().ok()?;
            String::from_utf8_lossy(&res.stdout).trim().to_string()
        } else {
            std::fs::read_to_string(p).unwrap_or_default()
        };
        if content.trim().is_empty() { None } else { Some((title, content)) }
    }
    #[cfg(not(windows))]
    { None }
}

pub fn wire_callbacks(ui: &MainWindow, ctrl: &Rc<RefCell<NotebookController>>, cfg: &Arc<Mutex<AppConfig>>) {
    // Slice 1 deterministic Engineering Problem Workbench, extended in Slice 2
    // with the Socratic tutor feedback panel.
    let wb_ctrl = workbench::wire(ui, cfg.clone());
    // Slice 2 timed Mock Exam runner, local score history and exam prep launcher.
    exam_ui::wire(ui, ctrl.borrow().db_path.clone(), wb_ctrl);
    {
        let (w, nb) = (ui.as_weak(), ctrl.clone());
        ui.on_nb_create(move |title| {
            nb.borrow_mut().create_notebook(title.as_str());
            if let Some(u) = w.upgrade() { nb.borrow_mut().apply_to_ui(&u); }
        });
    }
    {
        let (w, nb) = (ui.as_weak(), ctrl.clone());
        ui.on_nb_select(move |id| {
            nb.borrow_mut().select_notebook(id as i64);
            if let Some(u) = w.upgrade() { nb.borrow_mut().apply_to_ui(&u); }
        });
    }
    {
        let (w, nb) = (ui.as_weak(), ctrl.clone());
        ui.on_nb_add_source(move |title, content| {
            nb.borrow_mut().add_source(title.as_str(), content.as_str());
            if let Some(u) = w.upgrade() {
                u.set_nb_status("Source added!".into());
                nb.borrow_mut().apply_to_ui(&u);
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_nb_import_file(move || {
            let w2 = w.clone();
            if let Some(u) = w.upgrade() {
                u.set_nb_status("Opening file picker...".into());
            }
            // The native dialog and PDF text extraction can take seconds: keep them off the UI thread
            // and collect the result through the pending-job queue.
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let picked = browse_and_read_source_file();
                let _ = tx.send(picked);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = w2.upgrade() { u.invoke_nb_poll_pending(); }
                });
            });
            PENDING_NB_RX.with(|cell| cell.borrow_mut().push(PendingNbJob::ImportedSource(rx)));
        });
    }
    {
        let (w, nb) = (ui.as_weak(), ctrl.clone());
        ui.on_nb_toggle_source(move |id| {
            nb.borrow().toggle_source(id as i64);
            if let Some(u) = w.upgrade() { nb.borrow_mut().apply_to_ui(&u); }
        });
    }
    {
        let (w, nb) = (ui.as_weak(), ctrl.clone());
        ui.on_nb_delete_source(move |id| {
            nb.borrow().delete_source(id as i64);
            if let Some(u) = w.upgrade() { nb.borrow_mut().apply_to_ui(&u); }
        });
    }
    {
        let (w, nb) = (ui.as_weak(), ctrl.clone());
        ui.on_nb_select_note(move |id| {
            nb.borrow_mut().selected_note_id = id as i64;
            if let Some(u) = w.upgrade() {
                u.set_nb_show_solution(false);
                nb.borrow_mut().apply_to_ui(&u);
            }
        });
    }
    {
        let (w, nb) = (ui.as_weak(), ctrl.clone());
        ui.on_nb_delete_note(move |id| {
            nb.borrow_mut().delete_note(id as i64);
            if let Some(u) = w.upgrade() { nb.borrow_mut().apply_to_ui(&u); }
        });
    }
    {
        let (w, nb, c) = (ui.as_weak(), ctrl.clone(), cfg.clone());
        ui.on_nb_ask(move |question| {
            let q = question.trim().to_string();
            if q.is_empty() { return; }
            let sources = nb.borrow().active_sources();
            nb.borrow_mut().chat_history.push(("You".into(), q.clone(), true));
            if let Some(u) = w.upgrade() {
                u.set_nb_status("Thinking with Groq...".into());
                nb.borrow_mut().apply_to_ui(&u);
            }
            let context = retrieve_grounded_context(&sources, &q, 6500);
            let snap_cfg = c.lock().unwrap().clone();
            let w2 = w.clone();
            // Keep UI responsive by running HTTP call on worker thread and updating via channel/callback
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let sys = format!(
                    "You are Miffy Notebook AI. Answer strictly using the user's selected notebook sources below. \
                     Cite sources inline like [Source 1]. If the sources don't cover the answer, say so clearly.\n\n{}",
                    if context.is_empty() { "(No sources selected yet — give a brief helpful note.)" } else { &context }
                );
                let reply = call_notebook_groq(&snap_cfg, &sys, &q).unwrap_or_else(|e| e);
                let _ = tx.send(reply);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = w2.upgrade() { u.invoke_nb_poll_pending(); }
                });
            });
            // Store receiver in thread-local pending queue via callback helper below
            PENDING_NB_RX.with(|cell| cell.borrow_mut().push(PendingNbJob::Chat(rx)));
        });
    }
    {
        let (w, nb, c) = (ui.as_weak(), ctrl.clone(), cfg.clone());
        ui.on_nb_generate_studio(move |kind| {
            let kind_str = kind.to_string();
            let sources = nb.borrow().active_sources();
            if sources.is_empty() {
                if let Some(u) = w.upgrade() { u.set_nb_status("Add & check at least 1 source on the left first.".into()); }
                return;
            }
            if let Some(u) = w.upgrade() { u.set_nb_status(SharedString::from(format!("Generating {}...", kind_str))); }
            let context = retrieve_grounded_context(&sources, &kind_str, 7000);
            let snap_cfg = c.lock().unwrap().clone();
            let w2 = w.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let (title, prompt) = match kind_str.as_str() {
                    "summary" => ("Executive Summary", "Write a clear, structured summary with key takeaways and [Source N] citations."),
                    "guide" => ("Study Guide", "Create a concise engineering study guide: core formulas, key definitions, and 3 conceptual review questions."),
                    _ => ("Flashcards", "Generate 6 concise Q&A flashcards formatted as 'Q1: ... / A1: ...' strictly from the sources."),
                };
                let sys = format!("You are Miffy Notebook Studio. Use ONLY these sources:\n\n{}", context);
                let body = call_notebook_groq(&snap_cfg, &sys, prompt).unwrap_or_else(|e| e);
                let _ = tx.send((title.to_string(), body));
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = w2.upgrade() { u.invoke_nb_poll_pending(); }
                });
            });
            PENDING_NB_RX.with(|cell| cell.borrow_mut().push(PendingNbJob::StudioNote(rx)));
        });
    }
    {
        let (w, nb) = (ui.as_weak(), ctrl.clone());
        ui.on_nb_generate_picture_problem(move |template| {
            let seed = {
                let mut g = nb.borrow_mut();
                g.problem_counter = g.problem_counter.wrapping_add(1);
                g.problem_counter
            };
            let template_str = template.to_string();
            if let Some(u) = w.upgrade() {
                u.set_nb_show_solution(false);
                u.set_nb_status("Drawing verified problem & diagram...".into());
            }
            // Python renders the diagram; run it off the UI thread and save the note when it returns.
            let w2 = w.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let prob = generate_verified_problem(&template_str, seed);
                let diag_path = render_problem_png(&prob).unwrap_or_default();
                let _ = tx.send((prob, diag_path));
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = w2.upgrade() { u.invoke_nb_poll_pending(); }
                });
            });
            PENDING_NB_RX.with(|cell| cell.borrow_mut().push(PendingNbJob::PictureProblem(rx)));
        });
    }
    {
        let (w, nb) = (ui.as_weak(), ctrl.clone());
        ui.on_nb_poll_pending(move || {
            let mut updated = false;
            let mut status: Option<String> = None;
            PENDING_NB_RX.with(|cell| {
                let mut list = cell.borrow_mut();
                list.retain(|job| match job {
                    PendingNbJob::Chat(rx) => match rx.try_recv() {
                        Ok(reply) => {
                            nb.borrow_mut().chat_history.push(("Notebook AI".into(), reply, false));
                            updated = true;
                            false
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => true,
                        Err(_) => { status = Some("Notebook AI request failed".into()); false }
                    },
                    PendingNbJob::StudioNote(rx) => match rx.try_recv() {
                        Ok((title, body)) => {
                            nb.borrow_mut().save_note(&title, &body, "", "");
                            updated = true;
                            false
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => true,
                        Err(_) => { status = Some("Studio generation failed".into()); false }
                    },
                    PendingNbJob::ImportedSource(rx) => match rx.try_recv() {
                        Ok(Some((title, content))) => {
                            nb.borrow_mut().add_source(&title, &content);
                            status = Some(format!("Imported {}", title));
                            updated = true;
                            false
                        }
                        Ok(None) => { status = Some("Import cancelled".into()); false }
                        Err(std::sync::mpsc::TryRecvError::Empty) => true,
                        Err(_) => { status = Some("Import failed".into()); false }
                    },
                    PendingNbJob::PictureProblem(rx) => match rx.try_recv() {
                        Ok((prob, diag_path)) => {
                            nb.borrow_mut().save_note(&prob.title, &prob.body, &prob.solution, &diag_path);
                            status = Some("Verified picture problem & diagram generated!".into());
                            updated = true;
                            false
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => true,
                        Err(_) => { status = Some("Picture problem failed".into()); false }
                    },
                });
            });
            if let Some(u) = w.upgrade() {
                if updated {
                    u.set_nb_status("Ready".into());
                    nb.borrow_mut().apply_to_ui(&u);
                } else if let Some(msg) = status {
                    u.set_nb_status(SharedString::from(msg));
                }
            }
        });
    }
}

enum PendingNbJob {
    Chat(std::sync::mpsc::Receiver<String>),
    StudioNote(std::sync::mpsc::Receiver<(String, String)>),
    ImportedSource(std::sync::mpsc::Receiver<Option<(String, String)>>),
    PictureProblem(std::sync::mpsc::Receiver<(VerifiedProblem, String)>),
}

thread_local! {
    static PENDING_NB_RX: RefCell<Vec<PendingNbJob>> = const { RefCell::new(Vec::new()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_piston_polytropic_matches_exact_thermo_math() {
        let p = solve_piston_polytropic("Gas", 0.25, 0.15, 200.0, 1.3);
        assert!(p.solution.contains("388.54 kPa"));
        assert!(p.solution.contains("-27.60 kJ"));
    }

    #[test]
    fn test_beam_and_incline_solvers_exact() {
        let b = solve_beam_point_load(10.0, 4.0, 20.0);
        assert!(b.solution.contains("R_B = 8.00 kN") && b.solution.contains("= 12.00 kN"));
        let inc = solve_inclined_plane(10.0, 30.0, 0.2);
        assert!(inc.solution.contains("10.0 * 9.81 * cos(30 deg) = 84.96 N"));
    }
}


