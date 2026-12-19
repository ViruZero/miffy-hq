//! Slint controller for the deterministic Engineering Problem Workbench (Slice 1).
//!
//! Two modes share one step-by-step visual engine:
//! 0 = Guided Walkthrough (steps, pills, teaching card)
//! 1 = Mock Exam (clean setup only; all-correct → celebration, any wrong →
//!     walkthrough auto-opens at the linked step of the first missed checkpoint).
//! All problem data comes from the seeded parametric engine; this module only
//! translates between the engine, the session state, and the `WorkbenchState` global.

use super::engine::{self, CheckSession, GeneratedProblem, ProblemGenerator, UnitSystem};
#[cfg(test)]
use crate::GivenRow;
#[cfg(test)]
use crate::ArchetypeOption;
use crate::{
    CheckpointRow, FormulaItem, MainWindow, MenuOption, StepPill, WorkbenchState,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

const START_SEED: u64 = 1000;

/// Pair flat givens into two-pill rows (legacy helper retained for tests).
#[cfg(test)]
fn split_givens(givens: &[(String, String)]) -> Vec<GivenRow> {
    let mut rows = Vec::with_capacity(givens.len().div_ceil(2));
    for pair in givens.chunks(2) {
        let (a_label, a_value) = &pair[0];
        let (b_label, b_value) = if pair.len() > 1 {
            (pair[1].0.as_str(), pair[1].1.as_str())
        } else {
            ("", "")
        };
        rows.push(GivenRow {
            a_label: a_label.as_str().into(),
            a_value: a_value.as_str().into(),
            b_label: b_label.into(),
            b_value: b_value.into(),
        });
    }
    rows
}

/// Expected value formatted for the remediation callout.
fn format_expected(v: f64) -> String {
    let a = v.abs();
    if a >= 1000.0 {
        super::svg::fmt(v, 1)
    } else if a >= 1.0 {
        super::svg::fmt(v, 2)
    } else {
        super::svg::fmt(v, 3)
    }
}

/// Pair a raw exam answer with the diagnostic callout text.
fn callout_for(problem: &GeneratedProblem, answer: &str, index: usize) -> String {
    let cp = &problem.checkpoints[index];
    let mut user = answer.trim().to_string();
    if !cp.unit.is_empty() {
        if let Some(stripped) = user.strip_suffix(cp.unit.as_str()) {
            user = stripped.trim().to_string();
        }
    }
    if user.is_empty() {
        user = "(blank)".to_string();
    }
    format!(
        "Your answer: {} {} vs. Expected: {} {}",
        user,
        cp.unit,
        format_expected(cp.expected_value),
        cp.unit
    )
}

struct ProblemImages {
    key: (u64, String, String),
    setup: (Image, Image),
    steps: Vec<(Image, Image)>,
    sheets: Vec<(Image, Image)>,
}

fn load_svg(svg: &str) -> Image {
    Image::load_from_svg_data(svg.as_bytes()).unwrap_or_default()
}

fn decode_images(problem: &GeneratedProblem) -> ProblemImages {
    let setup = (
        load_svg(&problem.setup_svg_light),
        load_svg(&problem.setup_svg_dark),
    );
    let steps = problem
        .steps
        .iter()
        .map(|s| (load_svg(&s.diagram_svg_light), load_svg(&s.diagram_svg_dark)))
        .collect();
    let sheets = problem
        .steps
        .iter()
        .map(|s| (load_svg(&s.math_sheet_light), load_svg(&s.math_sheet_dark)))
        .collect();
    ProblemImages {
        key: (problem.seed, problem.archetype_id.clone(), problem.unit_system.clone()),
        setup,
        steps,
        sheets,
    }
}

pub struct WorkbenchController {
    generators: Vec<Box<dyn ProblemGenerator>>,
    seed: u64,
    #[cfg(test)]
    course_filter: i32,
    generator_idx: usize,
    use_us: bool,
    problem: GeneratedProblem,
    session: CheckSession,
    /// 0 = Guided Walkthrough, 1 = Mock Exam.
    mode: i32,
    exam_submitted: bool,
    exam_passed: bool,
    remediation: bool,
    celebrating: bool,
    /// True while the on-demand step-by-step help sheet is expanded.
    help_open: bool,
    active_step: usize,
    exam_streak: usize,
    solved_total: usize,
    callout_text: String,
    callout_step: usize,
    show_hint: Vec<bool>,
    rows: Option<Rc<VecModel<CheckpointRow>>>,
    pills: Option<Rc<VecModel<StepPill>>>,
    images: Option<ProblemImages>,
}

impl WorkbenchController {
    pub fn new() -> Self {
        let generators = engine::generators();
        let seed = START_SEED;
        let generator_idx = 0;
        let problem = generators[generator_idx].generate(seed, UnitSystem::Si);
        let session = CheckSession::new(problem.checkpoints.len());
        let show_hint = vec![false; problem.checkpoints.len()];
        Self {
            generators,
            seed,
            #[cfg(test)]
            course_filter: 0,
            generator_idx,
            use_us: false,
            problem,
            session,
            mode: 0,
            exam_submitted: false,
            exam_passed: false,
            remediation: false,
            celebrating: false,
            help_open: false,
            active_step: 0,
            exam_streak: 0,
            solved_total: 0,
            callout_text: String::new(),
            callout_step: 0,
            show_hint,
            rows: None,
            pills: None,
            images: None,
        }
    }

    fn unit(&self) -> UnitSystem {
        if self.use_us {
            UnitSystem::Us
        } else {
            UnitSystem::Si
        }
    }

    /// Generator indices that pass the active course filter (in course order).
    #[cfg(test)]
    fn available_indices(&self) -> Vec<usize> {
        self.generators
            .iter()
            .enumerate()
            .filter(|(_, g)| {
                self.course_filter == 0 || engine::course_index(g.course()) as i32 == self.course_filter
            })
            .map(|(i, _)| i)
            .collect()
    }

    #[cfg(test)]
    fn archetype_options(&self) -> Vec<ArchetypeOption> {
        self.available_indices()
            .iter()
            .enumerate()
            .map(|(pos, &gi)| ArchetypeOption {
                index: pos as i32,
                label: self.generators[gi].short_name().into(),
            })
            .collect()
    }

    /// Position of the active generator inside the filtered archetype list.
    #[cfg(test)]
    fn archetype_filter(&self) -> i32 {
        self.available_indices()
            .iter()
            .position(|&gi| gi == self.generator_idx)
            .map(|p| p as i32)
            .unwrap_or(0)
    }

    fn steps_len(&self) -> usize {
        self.problem.steps.len()
    }

    /// True only while the on-demand step-by-step walkthrough is visible:
    /// opened by the user in practice mode, or auto-opened by a missed mock exam.
    fn walkthrough_visible(&self) -> bool {
        self.help_open && (self.mode == 0 || self.remediation)
    }

    /// True when step navigation is allowed (practice mode or remediation review).
    fn steps_unlocked(&self) -> bool {
        self.mode == 0 || self.remediation
    }

    /// 0 = guided rows, 1 = exam pre-submit rows, 2 = locked result rows.
    fn row_variant(&self) -> i32 {
        if self.mode == 0 {
            0
        } else if !self.exam_submitted {
            1
        } else {
            2
        }
    }

    /// Reset everything that belongs to one attempt at the current problem.
    fn reset_round(&mut self) {
        self.session = CheckSession::new(self.problem.checkpoints.len());
        self.show_hint = vec![false; self.problem.checkpoints.len()];
        self.exam_submitted = false;
        self.exam_passed = false;
        self.remediation = false;
        self.celebrating = false;
        self.help_open = false;
        self.callout_text.clear();
        self.callout_step = 0;
        self.active_step = 0;
    }

    fn regenerate(&mut self) {
        self.problem = self.generators[self.generator_idx].generate(self.seed, self.unit());
        self.reset_round();
    }

    fn clamp_active_step(&mut self) {
        if self.active_step >= self.steps_len() {
            self.active_step = self.steps_len().saturating_sub(1);
        }
    }

    fn row_data(&self, i: usize) -> CheckpointRow {
        let cp = &self.problem.checkpoints[i];
        let variant = self.row_variant();
        CheckpointRow {
            index: i as i32,
            symbol: cp.symbol.as_str().into(),
            label: cp.label.as_str().into(),
            unit: cp.unit.as_str().into(),
            hint: cp.hint.as_str().into(),
            answer: self.session.answers[i].as_str().into(),
            status: if variant == 1 { 0 } else { self.session.status(i) as i32 },
            current: variant == 0 && self.session.current_index() == Some(i) && self.session.status(i) == 0,
            show_hint: if variant == 1 { false } else { self.show_hint.get(i).copied().unwrap_or(false) },
            locked: variant == 2 || (variant == 0 && self.session.status(i) == 1),
        }
    }

    /// Update one row in place, keeping element instances (and input focus) alive.
    fn sync_row(&self, i: usize) {
        if let Some(model) = &self.rows {
            if i < self.problem.checkpoints.len() {
                model.set_row_data(i, self.row_data(i));
            }
        }
    }

    fn sync_rows(&self) {
        if let Some(model) = &self.rows {
            for i in 0..self.problem.checkpoints.len() {
                model.set_row_data(i, self.row_data(i));
            }
        }
    }

    fn exam_counts(&self) -> (usize, usize) {
        let total = self.problem.checkpoints.len();
        let correct = if self.exam_passed {
            total
        } else {
            self.session.solved_count()
        };
        let missed = total - correct;
        (correct, missed)
    }

    // ---------- pure state transitions (no UI handle; used by apply and tests) ----------

    fn state_select_mode(&mut self, mode: i32) {
        let mode = mode.clamp(0, 1);
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.reset_round();
    }

    fn state_select_step(&mut self, index: i32) {
        if index < 0 || !self.steps_unlocked() {
            return;
        }
        let i = index as usize;
        if i < self.steps_len() {
            self.active_step = i;
        }
    }

    fn state_step_delta(&mut self, delta: i32) {
        if delta == 0 || !self.steps_unlocked() {
            return;
        }
        let next = self.active_step as i32 + delta;
        if next >= 0 && (next as usize) < self.steps_len() {
            self.active_step = next as usize;
        }
    }

    /// Open or close the on-demand step-by-step help (never during a live mock exam).
    fn state_toggle_help(&mut self) {
        if self.mode == 1 && !self.remediation {
            return;
        }
        self.help_open = !self.help_open;
    }

    /// Select one of the four generators directly from the course + archetype menu.
    fn state_select_generator(&mut self, generator_idx: i32) {
        if generator_idx < 0 || generator_idx as usize >= self.generators.len() {
            return;
        }
        let gi = generator_idx as usize;
        if gi == self.generator_idx {
            return;
        }
        self.generator_idx = gi;
        self.regenerate();
    }

    /// Items for the single Course + Archetype dropdown menu.
    fn course_menu_options(&self) -> Vec<MenuOption> {
        self.generators
            .iter()
            .enumerate()
            .map(|(i, g)| MenuOption {
                index: i as i32,
                label: g.short_name().into(),
                group: g.course().into(),
                active: i == self.generator_idx,
            })
            .collect()
    }

    /// Quiet feedback line under the practice answer rows.
    fn practice_feedback_text(&self) -> String {
        let total = self.problem.checkpoints.len();
        let solved = self.session.solved_count();
        if total == 0 {
            return String::new();
        }
        if solved == total {
            format!(
                "All {} checkpoints correct! Open Step-by-Step Help to see the worked solution, or start a new problem.",
                total
            )
        } else if self.session.attempts.iter().any(|a| *a > 0) {
            let wrong = (0..total).filter(|&i| self.session.status(i) == 2).count();
            if wrong == 0 {
                format!(
                    "{} of {} correct. Keep going — fill in the remaining values and check again.",
                    solved, total
                )
            } else {
                let rows = if wrong == 1 {
                    "1 row needs".to_string()
                } else {
                    format!("{} rows need", wrong)
                };
                format!(
                    "{} of {} correct. {} another look — try again or open Step-by-Step Help.",
                    solved, total, rows
                )
            }
        } else {
            // Quiet by default: the answers card needs no helper blurb.
            String::new()
        }
    }

    fn state_set_unit(&mut self, use_us: bool) {
        if use_us == self.use_us {
            return;
        }
        self.use_us = use_us;
        self.regenerate();
    }

    fn state_new_problem(&mut self) {
        self.seed = self.seed.wrapping_add(1);
        self.regenerate();
    }

    fn state_answer_changed(&mut self, index: i32, text: &str) {
        if index < 0 {
            return;
        }
        let i = index as usize;
        if i < self.problem.checkpoints.len() {
            self.session.set_answer(i, text);
        }
    }

    fn state_toggle_hint(&mut self, index: i32) {
        if index < 0 {
            return;
        }
        let i = index as usize;
        if let Some(flag) = self.show_hint.get_mut(i) {
            *flag = !*flag;
        }
    }

    #[cfg(test)]
    fn state_check_checkpoint(&mut self, index: i32, text: &str) {
        if index < 0 || self.mode != 0 {
            return;
        }
        let i = index as usize;
        if i >= self.problem.checkpoints.len() {
            return;
        }
        self.session.set_answer(i, text);
        let before = self.session.solved_count();
        self.session.check(i, &self.problem, text);
        let after = self.session.solved_count();
        self.solved_total += after - before;
    }

    fn state_check_all(&mut self) {
        if self.mode != 0 {
            return;
        }
        let before = self.session.solved_count();
        self.session.check_all(&self.problem);
        let after = self.session.solved_count();
        self.solved_total += after - before;
    }

    /// Grade the mock exam. Returns true when the celebration should start.
    fn state_submit_exam(&mut self) -> bool {
        if self.mode != 1 || self.exam_submitted {
            return false;
        }
        let before = self.session.solved_count();
        let result = self.session.submit_exam(&self.problem);
        self.solved_total += self.session.solved_count() - before;
        self.exam_submitted = true;
        if result.all_correct() {
            self.exam_passed = true;
            self.remediation = false;
            self.exam_streak += 1;
            self.celebrating = true;
            true
        } else {
            self.exam_passed = false;
            self.remediation = true;
            self.help_open = true;
            self.celebrating = false;
            self.exam_streak = 0;
            self.active_step = result.first_missed_step.unwrap_or(0);
            self.clamp_active_step();
            if let Some(idx) = result.first_missed {
                let answer = self.session.answers.get(idx).cloned().unwrap_or_default();
                self.callout_text = callout_for(&self.problem, &answer, idx);
                self.callout_step = self.active_step;
            }
            false
        }
    }

    /// Publish the full controller state to the Slint global.
    pub fn apply(&mut self, ui: &MainWindow) {
        let state = ui.global::<WorkbenchState>();

        state.set_use_us(self.use_us);
        state.set_seed_text(format!("Seed {}", self.seed).into());
        state.set_course_name(self.problem.course.as_str().into());
        state.set_archetype_name(self.problem.archetype_name.as_str().into());
        state.set_menu_label(
            format!(
                "{} · {}",
                self.problem.course,
                self.generators[self.generator_idx].short_name()
            )
            .into(),
        );
        state.set_unit_system(self.problem.unit_system.as_str().into());
        state.set_prompt_text(self.problem.prompt_text.as_str().into());

        let formulas: Vec<FormulaItem> = self
            .problem
            .formulas
            .iter()
            .map(|(equation, note)| FormulaItem {
                equation: equation.as_str().into(),
                note: note.as_str().into(),
            })
            .collect();
        state.set_formulas(ModelRc::from(Rc::new(VecModel::from(formulas))));
        let menu_items = self.course_menu_options();
        state.set_menu_items(ModelRc::from(Rc::new(VecModel::from(menu_items))));

        // Decode the procedural SVGs only when the problem changed.
        let key = (
            self.problem.seed,
            self.problem.archetype_id.clone(),
            self.problem.unit_system.clone(),
        );
        let stale = self.images.as_ref().map(|im| im.key != key).unwrap_or(true);
        if stale {
            self.images = Some(decode_images(&self.problem));
        }
        if let Some(imgs) = &self.images {
            state.set_setup_light(imgs.setup.0.clone());
            state.set_setup_dark(imgs.setup.1.clone());
            let step = imgs.steps.get(self.active_step).cloned().unwrap_or_default();
            state.set_step_light(step.0);
            state.set_step_dark(step.1);
            let sheet = imgs.sheets.get(self.active_step).cloned().unwrap_or_default();
            state.set_math_sheet_light(sheet.0);
            state.set_math_sheet_dark(sheet.1);
        }

        // Checkpoint rows: keep the model instance so text inputs keep focus.
        let count = self.problem.checkpoints.len();
        if self.rows.as_ref().map(|m| m.row_count() != count).unwrap_or(true) {
            let rows: Vec<CheckpointRow> = (0..count).map(|i| self.row_data(i)).collect();
            self.rows = Some(Rc::new(VecModel::from(rows)));
        }
        if let Some(model) = &self.rows {
            state.set_checkpoint_rows(ModelRc::from(model.clone()));
        }
        self.sync_rows();

        // Step pills.
        let pills: Vec<StepPill> = self
            .problem
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| StepPill {
                index: i as i32,
                title: s.short_title.as_str().into(),
                active: i == self.active_step,
            })
            .collect();
        self.pills = Some(Rc::new(VecModel::from(pills)));
        if let Some(model) = &self.pills {
            state.set_step_pills(ModelRc::from(model.clone()));
        }

        // Active step teaching content (handwritten pad sheet + explanation).
        let step = &self.problem.steps[self.active_step];
        state.set_step_count(self.steps_len() as i32);
        state.set_active_step_number((self.active_step + 1) as i32);
        state.set_active_step_explanation(step.explanation.as_str().into());
        state.set_can_prev(self.active_step > 0);
        state.set_can_next(self.active_step + 1 < self.steps_len());

        // Mode flags and captions.
        let variant = self.row_variant();
        let walkthrough = self.walkthrough_visible();
        state.set_mode(self.mode);
        state.set_exam_passed(self.exam_passed);
        state.set_remediation(self.remediation);
        state.set_celebrating(self.celebrating);
        state.set_help_open(self.help_open);
        state.set_row_variant(variant);
        state.set_show_walkthrough(walkthrough);
        state.set_has_callout(
            self.remediation && !self.callout_text.is_empty() && self.active_step == self.callout_step,
        );
        state.set_callout_text(self.callout_text.as_str().into());
        if !self.celebrating {
            state.set_celebrate_phase(0.0);
        }

        let (correct, _missed) = self.exam_counts();
        let total = count;
        let step_total = self.steps_len();
        let plain_title = step
            .short_title
            .split_once(". ")
            .map(|(_, t)| t)
            .unwrap_or(step.short_title.as_str());
        if walkthrough {
            state.set_diagram_caption(
                format!("Step {} of {} · {}", self.active_step + 1, step_total, plain_title).into(),
            );
        } else {
            state.set_diagram_caption("Problem Diagram".into());
        }

        let solved = self.session.solved_count();
        state.set_checkpoint_header_text(if variant == 0 {
            format!("{} of {} solved", solved, total).into()
        } else if variant == 1 {
            format!("{} checkpoints · ±2% tolerance", total).into()
        } else {
            format!("{} of {} correct", correct, total).into()
        });
        let all_solved = self.mode == 0 && total > 0 && solved == total;
        state.set_all_solved(all_solved);
        state.set_check_button_label(if all_solved {
            format!("All {} Correct ✓", total).into()
        } else {
            "Check Answers".into()
        });
        state.set_practice_feedback(self.practice_feedback_text().into());

        state.set_stats_text(
            format!("Exam Streak: {} | Solved: {}", self.exam_streak, self.solved_total).into(),
        );

        // Persistent banner (success or remediation review).
        if self.mode == 1 && self.exam_submitted && self.exam_passed {
            state.set_banner_kind(1);
            state.set_banner_title(format!("Nailed it! {}/{} checkpoints exact", correct, total).into());
            state.set_banner_text(
                format!(
                    "Every answer is within tolerance. Exam streak is now {}. Try the next problem, or turn off Mock Exam to review the steps.",
                    self.exam_streak
                )
                .into(),
            );
            state.set_banner_button("Try Next Problem".into());
        } else if self.remediation {
            state.set_banner_kind(2);
            state.set_banner_title(format!("Walkthrough unlocked · {} of {} correct", correct, total).into());
            let missed_symbol = self
                .problem
                .checkpoints
                .iter()
                .enumerate()
                .find(|(i, _)| self.session.status(*i) == 2)
                .map(|(_, cp)| cp.symbol.clone())
                .unwrap_or_default();
            let step_title = self.problem.steps[self.active_step].short_title.as_str();
            let step_plain = step_title.split_once(". ").map(|(_, t)| t).unwrap_or(step_title);
            state.set_banner_text(
                format!(
                    "First missed checkpoint ({}) opens at step {} of {} — {}. Click through every step to trace your work, then retry with fresh numbers.",
                    missed_symbol,
                    self.active_step + 1,
                    step_total,
                    step_plain
                )
                .into(),
            );
            state.set_banner_button("Retry Fresh Numbers".into());
        } else {
            state.set_banner_kind(0);
            state.set_banner_title(SharedString::new());
            state.set_banner_text(SharedString::new());
            state.set_banner_button(SharedString::new());
        }

        // Celebration texts.
        state.set_celebrate_title(format!("Nailed it! {}/{} checkpoints exact", correct, total).into());
        state.set_celebrate_sub("Every answer is within tolerance. Steps stay hidden — great work!".into());
        state.set_celebrate_streak_text(format!("Exam Streak: {} (+1)", self.exam_streak).into());
    }

    // ---------- UI-facing handlers (mutate state, then publish) ----------

    pub fn select_generator(&mut self, ui: &MainWindow, generator_idx: i32) {
        self.state_select_generator(generator_idx);
        self.apply(ui);
    }

    pub fn toggle_help(&mut self, ui: &MainWindow) {
        self.state_toggle_help();
        self.apply(ui);
    }

    pub fn set_unit(&mut self, ui: &MainWindow, use_us: bool) {
        self.state_set_unit(use_us);
        self.apply(ui);
    }

    pub fn new_problem(&mut self, ui: &MainWindow) {
        self.state_new_problem();
        self.apply(ui);
    }

    pub fn select_mode(&mut self, ui: &MainWindow, mode: i32) {
        self.state_select_mode(mode);
        self.apply(ui);
    }

    pub fn select_step(&mut self, ui: &MainWindow, index: i32) {
        self.state_select_step(index);
        self.apply(ui);
    }

    pub fn step_delta(&mut self, ui: &MainWindow, delta: i32) {
        self.state_step_delta(delta);
        self.apply(ui);
    }

    pub fn answer_changed(&mut self, index: i32, text: &str) {
        self.state_answer_changed(index, text);
        if index >= 0 {
            self.sync_row(index as usize);
        }
    }

    pub fn toggle_hint(&mut self, index: i32) {
        self.state_toggle_hint(index);
        if index >= 0 {
            self.sync_row(index as usize);
        }
    }

    pub fn check_all(&mut self, ui: &MainWindow) {
        self.state_check_all();
        self.apply(ui);
    }

    pub fn submit_exam(&mut self, ui: &MainWindow) {
        let celebrate = self.state_submit_exam();
        self.apply(ui);
        if celebrate {
            // Kick the Slint `animate` from phase 0 to 1 on the next event-loop turn.
            let weak = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(30), move || {
                if let Some(u) = weak.upgrade() {
                    let state = u.global::<WorkbenchState>();
                    if state.get_celebrating() {
                        state.set_celebrate_phase(1.0);
                    }
                }
            });
        }
    }

    pub fn celebration_finished(&mut self, ui: &MainWindow) {
        if self.celebrating {
            self.celebrating = false;
            self.apply(ui);
        }
    }
}

/// Register the workbench callbacks and publish the initial problem.
pub fn wire(ui: &MainWindow) {
    let ctrl = Rc::new(RefCell::new(WorkbenchController::new()));
    ctrl.borrow_mut().apply(ui);

    let state = ui.global::<WorkbenchState>();
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_select_archetype(move |gi| {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().select_generator(&u, gi);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_toggle_help(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().toggle_help(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_set_unit(move |use_us| {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().set_unit(&u, use_us);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_new_problem(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().new_problem(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_next_problem(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().new_problem(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_retry_fresh(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().new_problem(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_select_mode(move |mode| {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().select_mode(&u, mode);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_select_step(move |idx| {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().select_step(&u, idx);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_step_delta(move |d| {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().step_delta(&u, d);
            }
        });
    }
    {
        let c = ctrl.clone();
        state.on_answer_changed(move |idx, text| {
            c.borrow_mut().answer_changed(idx, text.as_str());
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_check_all(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().check_all(&u);
            }
        });
    }
    {
        let c = ctrl.clone();
        state.on_toggle_hint(move |idx| {
            c.borrow_mut().toggle_hint(idx);
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_submit_exam(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().submit_exam(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_celebration_finished(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().celebration_finished(&u);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_givens_pairs_rows_and_pads_odd_tail() {
        let givens = vec![
            ("A".to_string(), "1".to_string()),
            ("B".to_string(), "2".to_string()),
            ("C".to_string(), "3".to_string()),
        ];
        let rows = split_givens(&givens);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].a_label.as_str(), rows[0].a_value.as_str()), ("A", "1"));
        assert_eq!((rows[0].b_label.as_str(), rows[0].b_value.as_str()), ("B", "2"));
        assert_eq!((rows[1].a_label.as_str(), rows[1].a_value.as_str()), ("C", "3"));
        assert_eq!((rows[1].b_label.as_str(), rows[1].b_value.as_str()), ("", ""));
    }

    #[test]
    fn controller_regenerates_with_fresh_sessions_and_filters_by_course() {
        let mut c = WorkbenchController::new();
        assert_eq!(c.problem.archetype_id, "mom.beam_shear_moment");
        assert_eq!(c.problem.course, "Mechanics of Materials");
        assert_eq!(c.problem.steps.len(), 5);
        assert_eq!(c.seed, START_SEED);
        assert_eq!(c.session.solved.len(), 4);
        let r_a_si = c.problem.checkpoints[0].expected_value;

        c.state_set_unit(true);
        assert_eq!(c.problem.unit_system, "US");
        assert_eq!(c.seed, START_SEED);
        assert_ne!(c.problem.checkpoints[0].expected_value, r_a_si);
        assert_eq!(c.session.solved_count(), 0);

        assert_eq!(c.available_indices(), vec![0, 1, 2, 3]);
        assert_eq!(c.archetype_options().len(), 4);
        c.course_filter = 1;
        assert_eq!(c.available_indices(), vec![0, 1], "Mechanics of Materials = beam + torsion");
        assert_eq!(c.archetype_filter(), 0);
        c.course_filter = 2;
        assert_eq!(c.available_indices(), vec![2]);
        c.generator_idx = 2;
        c.regenerate();
        assert_eq!(c.problem.course, "Dynamics");
        assert_eq!(c.archetype_filter(), 0);
        c.course_filter = 3;
        assert_eq!(c.available_indices(), vec![3]);
    }

    #[test]
    fn caller_ranges_and_generation_step_step() {
        let mut c = WorkbenchController::new();
        assert_eq!(c.active_step, 0);
        c.state_step_delta(-1);
        assert_eq!(c.active_step, 0);
        for _ in 0..10 {
            c.state_step_delta(1);
        }
        assert_eq!(c.active_step, 4, "clamped to the last beam step");
        c.state_select_step(2);
        assert_eq!(c.active_step, 2);
        c.state_select_step(99);
        assert_eq!(c.active_step, 2, "out-of-range step ignored");

        // Switching modes resets the per-problem session and returns to step 0.
        c.state_answer_changed(0, "123");
        c.state_check_checkpoint(0, "123");
        assert_eq!(c.session.status(0), 2);
        c.state_select_mode(1);
        assert_eq!(c.mode, 1);
        assert_eq!(c.active_step, 0);
        assert_eq!(c.session.answers[0], "", "mode switch clears the draft answers");
        assert!(!c.walkthrough_visible(), "exam hides the walkthrough before submit");
        c.state_select_step(3);
        assert_eq!(c.active_step, 0, "steps stay locked during the exam");
        c.state_step_delta(1);
        assert_eq!(c.active_step, 0);
        c.state_select_mode(0);
        assert_eq!(c.mode, 0);
        assert!(!c.walkthrough_visible(), "step-by-step help stays hidden until requested");
        c.state_toggle_help();
        assert!(c.walkthrough_visible());
        c.state_toggle_help();
        assert!(!c.walkthrough_visible());
    }

    #[test]
    fn exam_all_correct_starts_celebration_and_increments_streak() {
        let mut c = WorkbenchController::new();
        c.state_select_mode(1);
        for i in 0..4 {
            let v = c.problem.checkpoints[i].expected_value;
            c.state_answer_changed(i as i32, &format!("{v}"));
        }
        let celebrate = c.state_submit_exam();
        assert!(celebrate, "all-correct exam must start the celebration");
        assert!(c.celebrating);
        assert!(c.exam_submitted && c.exam_passed);
        assert!(!c.remediation);
        assert_eq!(c.exam_streak, 1);
        assert_eq!(c.solved_total, 4);
        assert_eq!(c.row_variant(), 2);
        assert_eq!(c.exam_counts(), (4, 0));

        // Celebration end clears only the transient flag.
        c.celebrating = false;
        assert!(c.exam_passed, "persistent success banner stays after the overlay clears");

        // Next problem keeps the exam mode and increments the seed.
        c.state_new_problem();
        assert_eq!(c.seed, START_SEED + 1);
        assert_eq!(c.mode, 1);
        assert!(!c.exam_submitted && !c.exam_passed && !c.remediation);
        assert_eq!(c.session.solved_count(), 0);
        assert_eq!(c.exam_streak, 1, "streak survives a new problem");
        assert_eq!(c.solved_total, 4, "solved total is cumulative across the session");

        // Second perfect exam increments the streak again.
        for i in 0..4 {
            let v = c.problem.checkpoints[i].expected_value;
            c.state_answer_changed(i as i32, &format!("{v}"));
        }
        assert!(c.state_submit_exam());
        assert_eq!(c.exam_streak, 2);
        assert_eq!(c.solved_total, 8);
    }

    #[test]
    fn exam_wrong_m_max_opens_walkthrough_at_graph_step_with_callout() {
        let mut c = WorkbenchController::new();
        c.state_select_mode(1);
        for i in 0..3 {
            let v = c.problem.checkpoints[i].expected_value;
            c.state_answer_changed(i as i32, &format!("{v}"));
        }
        c.state_answer_changed(3, "-1");
        let celebrate = c.state_submit_exam();
        assert!(!celebrate);
        assert!(c.exam_submitted && !c.exam_passed);
        assert!(c.remediation, "wrong answers unlock the walkthrough");
        assert_eq!(c.exam_streak, 0);
        assert_eq!(c.active_step, 4, "M_max is linked to step 5 (index 4)");
        assert!(c.walkthrough_visible());
        assert_eq!(c.row_variant(), 2);
        assert_eq!(c.callout_step, 4);
        assert_eq!(c.session.status(3), 2);
        assert_eq!(c.session.status(0), 1);
        let cp = &c.problem.checkpoints[3];
        let expected = format!(
            "Your answer: -1 {} vs. Expected: {} {}",
            cp.unit,
            format_expected(cp.expected_value),
            cp.unit
        );
        assert_eq!(c.callout_text, expected);

        // The user can page through every step, and the callout stays on the linked step.
        c.state_step_delta(-1);
        assert_eq!(c.active_step, 3);
        c.state_select_step(4);
        assert_eq!(c.active_step, 4);
        c.state_select_step(6);
        assert_eq!(c.active_step, 4);

        // Retry Fresh Numbers gives a new seed in the same exam mode, pre-submit.
        c.state_new_problem();
        assert_eq!(c.mode, 1);
        assert!(!c.exam_submitted && !c.remediation && !c.exam_passed);
        assert_eq!(c.session.solved_count(), 0);
        assert!(c.callout_text.is_empty());
        assert_eq!(c.exam_streak, 0);
    }

    #[test]
    fn exam_wrong_r_a_opens_at_equilibrium_step_with_blank_callout() {
        let mut c = WorkbenchController::new();
        c.state_select_mode(1);
        // Round the beam answers so only R_A is missed; leave the wrong value as a draft.
        for i in 1..4 {
            let v = c.problem.checkpoints[i].expected_value;
            c.state_answer_changed(i as i32, &format!("{v}"));
        }
        c.state_answer_changed(0, "0");
        assert!(!c.state_submit_exam());
        assert_eq!(c.active_step, 1, "R_A is linked to step 2 (index 1)");
        assert!(c.callout_text.starts_with("Your answer: 0 "));
        assert!(c.callout_text.contains(" vs. Expected: "));
        assert!(c.callout_text.ends_with(c.problem.checkpoints[0].unit.as_str()));
        assert_eq!(c.session.status(0), 2);
        let (correct, missed) = c.exam_counts();
        assert_eq!((correct, missed), (3, 1));
    }

    #[test]
    fn guided_checks_accumulate_solved_total_and_fail_exam_resets_streak() {
        let mut c = WorkbenchController::new();
        let good = c.problem.checkpoints[0].expected_value;
        c.state_check_checkpoint(0, &format!("{good}"));
        assert_eq!(c.session.status(0), 1);
        assert_eq!(c.solved_total, 1);
        c.state_answer_changed(1, &format!("{}", c.problem.checkpoints[1].expected_value));
        c.state_check_all();
        assert_eq!(c.session.solved_count(), 2);
        assert_eq!(c.solved_total, 2, "checking an already-solved row adds nothing");

        // Pass an exam to build a streak, then fail the next one: streak resets.
        c.state_select_mode(1);
        for i in 0..4 {
            let v = c.problem.checkpoints[i].expected_value;
            c.state_answer_changed(i as i32, &format!("{v}"));
        }
        assert!(c.state_submit_exam());
        assert_eq!(c.exam_streak, 1);
        c.state_new_problem();
        c.state_answer_changed(0, "0");
        assert!(!c.state_submit_exam());
        assert_eq!(c.exam_streak, 0);
        assert!(c.remediation);
        assert_eq!(c.row_variant(), 2);
    }

    #[test]
    fn callout_trims_a_typed_unit_suffix() {
        let problem = WorkbenchController::new().problem;
        let cp = &problem.checkpoints[0];
        let text = callout_for(&problem, &format!("0 {}", cp.unit), 0);
        let expected = format!(
            "Your answer: 0 {} vs. Expected: {} {}",
            cp.unit,
            format_expected(cp.expected_value),
            cp.unit
        );
        assert_eq!(text, expected);
        let blank = callout_for(&problem, "   ", 0);
        assert!(blank.starts_with("Your answer: (blank) "));
    }

    #[test]
    fn step_by_step_help_is_hidden_by_default_and_opens_on_demand_or_after_a_missed_exam() {
        let mut c = WorkbenchController::new();
        // Default is problem-first: the walkthrough is hidden.
        assert!(!c.help_open);
        assert!(!c.walkthrough_visible());
        // Opening help shows the walkthrough; toggling again hides it.
        c.state_toggle_help();
        assert!(c.help_open && c.walkthrough_visible());
        c.state_toggle_help();
        assert!(!c.help_open && !c.walkthrough_visible());

        // Mock Exam pre-submit never exposes the walkthrough.
        c.state_select_mode(1);
        assert!(!c.help_open && !c.walkthrough_visible());
        c.state_toggle_help();
        assert!(!c.help_open, "help toggle is ignored during a live mock exam");

        // A missed exam answer auto-opens the walkthrough at the linked step.
        c.state_answer_changed(0, "0");
        assert!(!c.state_submit_exam());
        assert!(c.help_open && c.walkthrough_visible());
        assert_eq!(c.active_step, c.problem.checkpoints[0].linked_step_index);
        // Remediation lets the user collapse and reopen the help sheet.
        c.state_toggle_help();
        assert!(!c.walkthrough_visible());
        c.state_toggle_help();
        assert!(c.walkthrough_visible());
        // Retry with fresh numbers closes the walkthrough again.
        c.state_new_problem();
        assert!(!c.help_open && !c.walkthrough_visible());

        // Selecting a problem from the single course + archetype menu resets help.
        c.state_select_mode(0);
        c.state_toggle_help();
        assert!(c.walkthrough_visible());
        c.state_select_generator(2);
        assert_eq!(c.problem.course, "Dynamics");
        assert!(!c.help_open);
        let menu = c.course_menu_options();
        assert_eq!(menu.len(), 4);
        assert!(menu[2].active && !menu[0].active);
        assert_eq!(menu[0].label.as_str(), "Beam V & M Diagrams");
        assert_eq!(menu[0].group.as_str(), "Mechanics of Materials");
        assert_eq!(menu[3].group.as_str(), "Thermodynamics");
    }

    #[test]
    fn practice_feedback_tracks_progress_and_solved_rows_lock() {
        let mut c = WorkbenchController::new();
        // No helper blurb before the first check: the answers card stays quiet until feedback exists.
        assert_eq!(c.practice_feedback_text(), "");
        assert!(!c.row_data(0).locked);
        let good = c.problem.checkpoints[0].expected_value;
        c.state_answer_changed(0, &format!("{good}"));
        c.state_check_all();
        assert_eq!(c.session.status(0), 1);
        assert!(c.row_data(0).locked, "solved practice rows lock");
        assert!(c.practice_feedback_text().contains("1 of 4 correct"));
        for i in 1..4 {
            let v = c.problem.checkpoints[i].expected_value;
            c.state_answer_changed(i as i32, &format!("{v}"));
        }
        c.state_check_all();
        assert_eq!(c.session.solved_count(), 4);
        assert!(c.practice_feedback_text().starts_with("All 4 checkpoints correct!"));
    }
}
