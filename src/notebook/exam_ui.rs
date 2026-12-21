//! Slint controller for the Slice 2 Mock Exam runner, score report, history
//! strip and Calendar-integrated exam prep launcher. All grading, timing and
//! report values come from the deterministic `exam` module; this file only
//! translates state to the `NotebookExamState` global and coordinates handoff
//! to the Workbench Socratic tutor.

use super::engine;
use super::exam::{
    init_exam_history, load_exam_history, save_exam_history, ExamConfig, ExamCourse,
    ExamHistoryEntry, ExamProblem, ExamProblemScore, ExamReport, ExamRunner, UnitMode,
    ALL_EXAM_COURSES,
};
use super::prep::{self, UpcomingExam, WeakArchetype};
use super::tutor;
use super::workbench::WorkbenchController;
use crate::{
    ExamAnswerRowItem, ExamCourseOption, ExamProblemPill, ExamReportProblemItem,
    ExamWeakTopicItem, MainWindow, NotebookExamState, RecentExamItem,
};
use chrono::Local;
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

fn load_svg(svg: &str) -> Image {
    Image::load_from_svg_data(svg.as_bytes()).unwrap_or_default()
}

fn fmt_mmss(secs: i64) -> String {
    let s = secs.max(0);
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn fresh_seed() -> u64 {
    (Local::now().timestamp_nanos_opt().unwrap_or(0) as u64) ^ 0x5DEE_CE66_D1CE_4E5B
}

fn short_courses(labels: &[String]) -> String {
    if labels.is_empty() {
        return "Mock Exam".to_string();
    }
    labels
        .iter()
        .map(|l| match l.as_str() {
            "Mechanics of Materials" => "Mech. of Materials",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

pub struct ExamController {
    db_path: PathBuf,
    config: ExamConfig,
    phase: i32,
    runner: Option<ExamRunner>,
    report: Option<ExamReport>,
    expanded: Vec<bool>,
    setup_error: String,
    history: Vec<ExamHistoryEntry>,
    prep: Option<UpcomingExam>,
    weak: Option<WeakArchetype>,
    started_at: Option<Instant>,
    diagram_cache: Option<(usize, u64, Image, Image)>,
    answer_rows_model: Option<Rc<VecModel<ExamAnswerRowItem>>>,
    rows_problem: Option<usize>,
}

impl ExamController {
    pub fn new(db_path: PathBuf) -> Self {
        let _ = init_exam_history(&db_path);
        let mut ctrl = Self {
            db_path,
            config: ExamConfig::default(),
            phase: 0,
            runner: None,
            report: None,
            expanded: Vec::new(),
            setup_error: String::new(),
            history: Vec::new(),
            prep: None,
            weak: None,
            started_at: None,
            diagram_cache: None,
            answer_rows_model: None,
            rows_problem: None,
        };
        ctrl.refresh_data();
        ctrl
    }

    fn refresh_data(&mut self) {
        self.history = load_exam_history(&self.db_path, 20);
        let today = Local::now().date_naive();
        self.prep = prep::find_upcoming_exams(&self.db_path, today, 14)
            .into_iter()
            .next();
        self.weak = prep::weakest_archetype(&self.history);
    }

    fn elapsed_now(&self) -> i64 {
        self.started_at
            .map(|t| t.elapsed().as_secs() as i64)
            .unwrap_or(0)
    }

    fn apply_prep(&self, state: &NotebookExamState) {
        match &self.prep {
            Some(exam) => {
                state.set_prep_exists(true);
                state.set_prep_overline("UPCOMING EXAM PREP".into());
                state.set_prep_title(exam.title.clone().into());
                state.set_prep_course(exam.course.clone().into());
                state.set_prep_when(
                    format!("{} · {}", exam.date_label(), exam.when_label()).into(),
                );
                let review_note = match &self.weak {
                    Some(w) => format!(
                        " · Guided Review: {} ({} miss{}).",
                        w.label,
                        w.misses,
                        if w.misses == 1 { "" } else { "es" }
                    ),
                    None => " · Start Prep Exam for a focused timed set.".to_string(),
                };
                state.set_prep_helper(
                    format!("{} {}{}", exam.source, exam.when_label(), review_note).into(),
                );
                state.set_prep_action_label("Start Prep Exam".into());
            }
            None => {
                state.set_prep_exists(false);
                state.set_prep_overline("EXAM PREP · QUICK START".into());
                state.set_prep_title("No upcoming exams in the next 14 days".into());
                state.set_prep_course("Calendar & Classes scan clear".into());
                state.set_prep_when("Next 14 days free".into());
                state.set_prep_helper(
                    "No exams in Calendar or Classes for 14 days. Start a 3-problem drill."
                        .into(),
                );
                state.set_prep_action_label("Quick Mock Exam".into());
            }
        }
        state.set_prep_has_review(self.weak.is_some());
        state.set_prep_review_label("Guided Review".into());
    }

    fn apply_history(&self, state: &NotebookExamState) {
        state.set_has_history(!self.history.is_empty());
        if self.history.is_empty() {
            state.set_history_accuracy("No attempts yet".into());
            state.set_history_helper(
                "Finish a timed mock exam and your score, time and missed topics will appear here."
                    .into(),
            );
            let empty: Vec<RecentExamItem> = Vec::new();
            state.set_history_items(ModelRc::from(Rc::new(VecModel::from(empty))));
            return;
        }
        let recent: Vec<&ExamHistoryEntry> = self.history.iter().take(5).collect();
        let avg = (recent.iter().map(|e| e.score_pct as i64).sum::<i64>() as f64
            / recent.len().max(1) as f64)
            .round() as i32;
        let best = self.history.iter().map(|e| e.score_pct).max().unwrap_or(0);
        let weak_note = self
            .weak
            .as_ref()
            .map(|w| format!(" · Weakest: {}", w.label))
            .unwrap_or_default();
        let _ = &weak_note;
        state.set_history_accuracy(format!("{}% avg", avg).into());
        state.set_history_helper(
            format!(
                "Recent {} · best {}%{}",
                if recent.len() == 1 { "attempt".to_string() } else { format!("{} attempts", recent.len()) },
                best,
                weak_note
            )
            .into(),
        );
        let items: Vec<RecentExamItem> = self
            .history
            .iter()
            .take(3)
            .map(|e| RecentExamItem {
                date_label: e
                    .completed_at
                    .split_whitespace()
                    .next()
                    .unwrap_or(e.completed_at.as_str())
                    .into(),
                title: short_courses(&e.courses).into(),
                detail: format!("{} probs · {}", e.problem_count, fmt_mmss(e.duration_secs)).into(),
                score_text: format!("{}%", e.score_pct).into(),
            })
            .collect();
        state.set_history_items(ModelRc::from(Rc::new(VecModel::from(items))));
    }

    fn apply_active(&mut self, state: &NotebookExamState) {
        let active = {
            let Some(r) = self.runner.as_ref() else {
                return;
            };
            let remaining = r.remaining_secs();
            let pills: Vec<ExamProblemPill> = r
                .problems
                .iter()
                .enumerate()
                .map(|(i, p)| ExamProblemPill {
                    index: i as i32,
                    number: (i + 1) as i32,
                    answered: p.is_answered(),
                    flagged: p.flagged,
                    active: i == r.current,
                })
                .collect();
            (
                remaining,
                pills,
                r.current,
                r.problems.len(),
                r.current_problem().cloned(),
                r.current > 0,
                r.current + 1 < r.problems.len(),
                r.answered_problem_count(),
                r.flagged_problem_count(),
            )
        };
        let (remaining, pills, current_idx, total, current_problem, can_prev, can_next, answered, flagged) = active;
        state.set_timer_text(fmt_mmss(remaining).into());
        state.set_timer_low(remaining <= 300);
        state.set_problem_pills(ModelRc::from(Rc::new(VecModel::from(pills))));
        state.set_current_number_text(
            format!("Problem {} of {}", current_idx + 1, total).into(),
        );
        state.set_can_prev(can_prev);
        state.set_can_next(can_next);
        state.set_exam_progress_text(
            format!("{} of {} answered · {} flagged", answered, total, flagged).into(),
        );
        if let Some(p) = current_problem {
            state.set_exam_course_text(p.course_label.clone().into());
            state.set_exam_archetype_text(
                format!("{} · {}", p.problem.archetype_name, p.unit.as_str()).into(),
            );
            state.set_exam_prompt_text(p.problem.prompt_text.clone().into());

            let stale = self
                .diagram_cache
                .as_ref()
                .map(|(idx, seed, _, _)| *idx != current_idx || *seed != p.problem.seed)
                .unwrap_or(true);
            if stale {
                self.diagram_cache = Some((
                    current_idx,
                    p.problem.seed,
                    load_svg(&p.problem.setup_svg_light),
                    load_svg(&p.problem.setup_svg_dark),
                ));
            }
            if let Some((_, _, light, dark)) = &self.diagram_cache {
                state.set_exam_setup_light(light.clone());
                state.set_exam_setup_dark(dark.clone());
            }

            // Keep one VecModel per active problem so TextInput focus survives
            // answer edits, flag toggles and navigation back to the same index.
            let need_new_model = self.rows_problem != Some(current_idx)
                || self
                    .answer_rows_model
                    .as_ref()
                    .map(|m| m.row_count() != p.problem.checkpoints.len())
                    .unwrap_or(true);
            if need_new_model {
                let rows: Vec<ExamAnswerRowItem> = p
                    .problem
                    .checkpoints
                    .iter()
                    .enumerate()
                    .map(|(i, cp)| ExamAnswerRowItem {
                        index: i as i32,
                        symbol: cp.symbol.clone().into(),
                        label: cp.label.clone().into(),
                        unit: cp.unit.clone().into(),
                        answer: p.answers.get(i).cloned().unwrap_or_default().into(),
                    })
                    .collect();
                self.answer_rows_model = Some(Rc::new(VecModel::from(rows)));
                self.rows_problem = Some(current_idx);
            } else if let Some(model) = &self.answer_rows_model {
                for (i, cp) in p.problem.checkpoints.iter().enumerate() {
                    if i < model.row_count() {
                        model.set_row_data(
                            i,
                            ExamAnswerRowItem {
                                index: i as i32,
                                symbol: cp.symbol.clone().into(),
                                label: cp.label.clone().into(),
                                unit: cp.unit.clone().into(),
                                answer: p.answers.get(i).cloned().unwrap_or_default().into(),
                            },
                        );
                    }
                }
            }
            if let Some(model) = &self.answer_rows_model {
                state.set_answer_rows(ModelRc::from(model.clone()));
            }
            state.set_current_flagged(p.flagged);
        }
    }

    fn solution_text_for(ps: &ExamProblemScore, ex: &ExamProblem) -> String {
        let mut lines: Vec<String> = Vec::new();
        let indices: Vec<usize> = if ps.missed.is_empty() {
            (0..ex.problem.checkpoints.len()).collect()
        } else {
            ps.missed.clone()
        };
        let mut seen_steps: Vec<usize> = Vec::new();
        for ci in indices {
            let Some(cp) = ex.problem.checkpoints.get(ci) else {
                continue;
            };
            let step_idx = cp
                .linked_step_index
                .min(ex.problem.steps.len().saturating_sub(1));
            if seen_steps.contains(&step_idx) || ex.problem.steps.is_empty() {
                continue;
            }
            seen_steps.push(step_idx);
            let step = &ex.problem.steps[step_idx];
            lines.push(format!(
                "Step {} — {}\n{}\nEquations: {}\nRust target: {} = {} {}",
                step_idx + 1,
                step.heading,
                step.explanation,
                step.equations.join(" ; "),
                cp.symbol,
                tutor::format_expected_value(cp.expected_value),
                cp.unit
            ));
        }
        if lines.is_empty() {
            "Every checkpoint matched the deterministic Rust solution.".to_string()
        } else {
            lines.join("\n\n")
        }
    }

    fn answer_lines_for(ps: &ExamProblemScore, ex: &ExamProblem) -> String {
        let mut lines: Vec<String> = Vec::new();
        for (ci, cp) in ex.problem.checkpoints.iter().enumerate() {
            let ok = !ps.missed.contains(&ci);
            let raw = ps
                .answers
                .get(ci)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("(blank)");
            lines.push(format!(
                "{} {}: your answer {} {} · Rust {} {} ({})",
                if ok { "✓" } else { "✗" },
                cp.label,
                raw,
                cp.unit,
                tutor::format_expected_value(cp.expected_value),
                cp.unit,
                if ok { "match" } else { "missed" }
            ));
        }
        lines.join("\n")
    }

    fn apply_report(&self, state: &NotebookExamState) {
        let Some(report) = self.report.as_ref() else {
            return;
        };
        state.set_report_badge_text(
            if report.auto_submitted {
                "AUTO-SUBMITTED AT 00:00"
            } else {
                "EXAM COMPLETE"
            }
            .into(),
        );
        state.set_report_auto_submitted(report.auto_submitted);
        state.set_report_score_pct(report.score_pct);
        state.set_report_score_text(format!("{}%", report.score_pct).into());
        state.set_report_summary_text(
            format!(
                "{} of {} checkpoints correct across {} problem{} · {}",
                report.correct_checkpoints,
                report.total_checkpoints,
                report.problems.len(),
                if report.problems.len() == 1 { "" } else { "s" },
                short_courses(&report.course_labels)
            )
            .into(),
        );
        state.set_report_time_text(
            format!(
                "{} / {}",
                fmt_mmss(report.duration_secs),
                fmt_mmss(report.time_limit_secs)
            )
            .into(),
        );
        state.set_report_avg_text(
            fmt_mmss(report.duration_secs / report.problems.len().max(1) as i64).into(),
        );

        let weak_items: Vec<ExamWeakTopicItem> = report
            .weak_topics
            .iter()
            .map(|w| ExamWeakTopicItem {
                name: w.name.clone().into(),
                detail: format!(
                    "{} missed checkpoint{} across {} problem{} · {}",
                    w.missed_checkpoints,
                    if w.missed_checkpoints == 1 { "" } else { "s" },
                    w.problems_with_misses,
                    if w.problems_with_misses == 1 { "" } else { "s" },
                    w.course
                )
                .into(),
            })
            .collect();
        state.set_report_weak_topics(ModelRc::from(Rc::new(VecModel::from(weak_items))));
        state.set_report_weak_helper(
            if report.weak_topics.is_empty() {
                "No missed topics — every checkpoint matched the deterministic Rust solver. Keep your streak going with a harder set."
            } else {
                "Focus your next study block here. Guided Review on the Mock Exams setup tab starts from your most-missed topic."
            }
            .into(),
        );

        let items: Vec<ExamReportProblemItem> = report
            .problems
            .iter()
            .map(|ps| {
                let ex = self.runner.as_ref().and_then(|r| r.problems.get(ps.index));
                let title = ex
                    .map(|e| e.problem.archetype_name.clone())
                    .unwrap_or_else(|| format!("Problem {}", ps.index + 1));
                let course = ex
                    .map(|e| format!("{} · {}", e.course_label, e.unit.as_str()))
                    .unwrap_or_default();
                let expanded = self.expanded.get(ps.index).copied().unwrap_or(false);
                let answer_lines = ex
                    .map(|e| Self::answer_lines_for(ps, e))
                    .unwrap_or_default();
                let solution_text = ex
                    .map(|e| Self::solution_text_for(ps, e))
                    .unwrap_or_else(|| "Solution unavailable.".to_string());
                ExamReportProblemItem {
                    index: ps.index as i32,
                    title: format!("#{} · {}", ps.index + 1, title).into(),
                    course: course.into(),
                    archetype: ex
                        .map(|e| e.problem.archetype_id.clone())
                        .unwrap_or_default()
                        .into(),
                    score_text: format!("{}/{} · {}%", ps.correct, ps.total, ps.pct()).into(),
                    status_text: if ps.passed() { "Mastered" } else { "Review" }.into(),
                    passed: ps.passed(),
                    expanded,
                    answer_lines: answer_lines.into(),
                    solution_text: solution_text.into(),
                    has_missed: !ps.missed.is_empty(),
                }
            })
            .collect();
        state.set_report_problems(ModelRc::from(Rc::new(VecModel::from(items))));
    }

    pub fn apply(&mut self, ui: &MainWindow) {
        let state = ui.global::<NotebookExamState>();
        state.set_phase(self.phase);

        let make_option = |c: &ExamCourse| ExamCourseOption {
            id: c.id(),
            label: c.label().into(),
            selected: self.config.courses.contains(c),
        };
        let top: Vec<ExamCourseOption> = ALL_EXAM_COURSES
            .iter()
            .filter(|c| c.id() < 2)
            .map(&make_option)
            .collect();
        let bottom: Vec<ExamCourseOption> = ALL_EXAM_COURSES
            .iter()
            .filter(|c| c.id() >= 2)
            .map(&make_option)
            .collect();
        state.set_course_rows_top(ModelRc::from(Rc::new(VecModel::from(top))));
        state.set_course_rows_bottom(ModelRc::from(Rc::new(VecModel::from(bottom))));
        state.set_problem_count(self.config.problem_count as i32);
        state.set_unit_mode(self.config.unit_mode.id());
        state.set_time_limit_minutes((self.config.time_limit_secs / 60) as i32);
        state.set_setup_summary(
            format!(
                "{} problems · {} min · {} units",
                self.config.problem_count,
                self.config.time_limit_secs / 60,
                self.config.unit_mode.label()
            )
            .into(),
        );
        state.set_setup_error(self.setup_error.clone().into());
        self.apply_prep(&state);
        self.apply_history(&state);
        match self.phase {
            1 => self.apply_active(&state),
            2 => self.apply_report(&state),
            _ => {}
        }
    }

    fn start_exam(&mut self, ui: &MainWindow) {
        if self.config.courses.is_empty() {
            self.setup_error = "Select at least one course before starting.".to_string();
            self.apply(ui);
            return;
        }
        if self.config.time_limit_secs < 5 * 60 || self.config.time_limit_secs > 180 * 60 {
            self.setup_error = "Choose a time limit from 5 to 180 minutes.".to_string();
            self.apply(ui);
            return;
        }
        let cfg = self
            .config
            .clone()
            .with_seed(fresh_seed().wrapping_add(self.config.problem_count as u64));
        let generators = engine::generators();
        match ExamRunner::start(&cfg, &generators) {
            Ok(runner) => {
                self.config.seed = cfg.seed;
                self.runner = Some(runner);
                self.report = None;
                self.expanded.clear();
                self.setup_error.clear();
                self.phase = 1;
                self.started_at = Some(Instant::now());
                self.diagram_cache = None;
                self.answer_rows_model = None;
                self.rows_problem = None;
                ui.set_nb_view_tab(1);
                self.apply(ui);
            }
            Err(e) => {
                self.setup_error = e;
                self.apply(ui);
            }
        }
    }

    fn finish_if_reported(&mut self, ui: &MainWindow) -> bool {
        let report = self.runner.as_ref().and_then(|r| r.report.clone());
        let Some(report) = report else {
            return false;
        };
        if self.phase == 2 {
            return false;
        }
        let _ = save_exam_history(&self.db_path, &report);
        self.expanded = vec![false; report.problems.len()];
        self.report = Some(report);
        self.phase = 2;
        self.refresh_data();
        self.apply(ui);
        true
    }

    fn reset_to_setup(&mut self, ui: &MainWindow) {
        self.phase = 0;
        self.runner = None;
        self.report = None;
        self.expanded.clear();
        self.setup_error.clear();
        self.started_at = None;
        self.answer_rows_model = None;
        self.rows_problem = None;
        self.diagram_cache = None;
        ui.set_nb_view_tab(1);
        self.refresh_data();
        self.apply(ui);
    }

    fn quick_start(&mut self, ui: &MainWindow) {
        self.config = ExamConfig::default()
            .with_courses(ExamCourse::all())
            .with_count(3)
            .with_units(UnitMode::Si)
            .with_time_limit(15 * 60);
        self.start_exam(ui);
    }

    fn prep_start(&mut self, ui: &MainWindow) {
        let courses = self
            .prep
            .as_ref()
            .and_then(|e| e.course_enum())
            .map(|c| vec![c])
            .unwrap_or_else(ExamCourse::all);
        self.config = ExamConfig::default()
            .with_courses(courses)
            .with_count(5)
            .with_units(UnitMode::Si)
            .with_time_limit(30 * 60);
        self.start_exam(ui);
    }
}

/// Register the NotebookExamState callbacks. `wb_ctrl` is the same Workbench
/// controller wired by `workbench::wire`, allowing score-report Socratic review
/// and Guided Review to open problems in the Problem Workbench tab.
pub fn wire(
    ui: &MainWindow,
    db_path: PathBuf,
    wb_ctrl: Rc<RefCell<WorkbenchController>>,
) {
    let ctrl = Rc::new(RefCell::new(ExamController::new(db_path)));
    ctrl.borrow_mut().apply(ui);
    let state = ui.global::<NotebookExamState>();

    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_refresh(move || {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if b.phase == 0 {
                    b.refresh_data();
                    b.apply(&u);
                }
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_open_setup(move || {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if b.phase == 0 {
                    b.apply(&u);
                    u.set_nb_view_tab(1);
                }
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_toggle_course(move |id| {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                let Some(course) = ExamCourse::from_id(id) else {
                    return;
                };
                if b.config.courses.contains(&course) {
                    if b.config.courses.len() <= 1 {
                        b.setup_error = "Keep at least one course selected.".to_string();
                    } else {
                        b.config.courses.retain(|x| *x != course);
                        b.setup_error.clear();
                    }
                } else {
                    b.config.courses.push(course);
                    b.config.courses.sort_by_key(|x| x.id());
                    b.setup_error.clear();
                }
                b.apply(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_set_problem_count(move |n| {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if matches!(n, 3 | 5 | 8) {
                    b.config.problem_count = n as usize;
                    b.setup_error.clear();
                }
                b.apply(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_set_unit_mode(move |mode| {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                b.config.unit_mode = UnitMode::from_id(mode);
                b.setup_error.clear();
                b.apply(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_set_time_minutes(move |mins| {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if (5..=180).contains(&mins) {
                    b.config.time_limit_secs = mins as i64 * 60;
                    b.setup_error.clear();
                }
                b.apply(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_set_custom_minutes(move |text| {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                match text.trim().parse::<i64>() {
                    Ok(mins) if (5..=180).contains(&mins) => {
                        b.config.time_limit_secs = mins * 60;
                        b.setup_error.clear();
                    }
                    _ => {
                        b.setup_error =
                            "Enter a custom time limit from 5 to 180 minutes.".to_string();
                    }
                }
                b.apply(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_start(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().start_exam(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_quick_start(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().quick_start(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_start_prep_exam(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().prep_start(&u);
            }
        });
    }
    {
        let (w, c, wb) = (ui.as_weak(), ctrl.clone(), wb_ctrl.clone());
        state.on_start_guided_review(move || {
            let Some(u) = w.upgrade() else { return };
            let weak = {
                let b = c.borrow();
                b.weak.clone()
            };
            let Some(weak) = weak else { return };
            let generators = engine::generators();
            let Some(gi) = generators
                .iter()
                .position(|g| g.archetype_id() == weak.archetype_id)
            else {
                return;
            };
            {
                let mut b = c.borrow_mut();
                b.phase = 0;
                b.runner = None;
                b.report = None;
                b.expanded.clear();
                b.started_at = None;
                b.answer_rows_model = None;
                b.rows_problem = None;
                b.apply(&u);
            }
            u.set_nb_view_tab(0);
            wb.borrow_mut().start_guided_review(&u, gi);
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_pill_clicked(move |index| {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if b.phase == 1 {
                    if let Some(r) = b.runner.as_mut() {
                        r.jump(index.max(0) as usize);
                    }
                    b.apply(&u);
                }
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_answer_changed(move |row, text| {
            let Some(u) = w.upgrade() else { return };
            let mut b = c.borrow_mut();
            if b.phase != 1 {
                return;
            }
            let row_i = row.max(0) as usize;
            let Some(r) = b.runner.as_mut() else {
                return;
            };
            r.set_current_answer(row_i, text.as_str());
            let Some(p) = r.current_problem() else {
                return;
            };
            let Some(cp) = p.problem.checkpoints.get(row_i) else {
                return;
            };
            let row_data = ExamAnswerRowItem {
                index: row_i as i32,
                symbol: cp.symbol.clone().into(),
                label: cp.label.clone().into(),
                unit: cp.unit.clone().into(),
                answer: p.answers.get(row_i).cloned().unwrap_or_default().into(),
            };
            let pills: Vec<ExamProblemPill> = r
                .problems
                .iter()
                .enumerate()
                .map(|(i, pr)| ExamProblemPill {
                    index: i as i32,
                    number: (i + 1) as i32,
                    answered: pr.is_answered(),
                    flagged: pr.flagged,
                    active: i == r.current,
                })
                .collect();
            let progress = format!(
                "{} of {} answered · {} flagged",
                r.answered_problem_count(),
                r.problems.len(),
                r.flagged_problem_count()
            );
            if let Some(model) = &b.answer_rows_model {
                if row_i < model.row_count() {
                    model.set_row_data(row_i, row_data);
                }
            }
            let state = u.global::<NotebookExamState>();
            state.set_problem_pills(ModelRc::from(Rc::new(VecModel::from(pills))));
            state.set_exam_progress_text(progress.into());
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_flag_toggle(move || {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if b.phase == 1 {
                    if let Some(r) = b.runner.as_mut() {
                        r.toggle_flag();
                    }
                    b.apply(&u);
                }
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_prev(move || {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if b.phase == 1 {
                    if let Some(r) = b.runner.as_mut() {
                        if r.current > 0 {
                            let idx = r.current - 1;
                            r.jump(idx);
                        }
                    }
                    b.apply(&u);
                }
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_next(move || {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if b.phase == 1 {
                    if let Some(r) = b.runner.as_mut() {
                        let idx = r.current + 1;
                        r.jump(idx);
                    }
                    b.apply(&u);
                }
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_submit(move || {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if b.phase != 1 {
                    return;
                }
                let elapsed = b.elapsed_now();
                if let Some(r) = b.runner.as_mut() {
                    let auto = r.set_elapsed_secs(elapsed);
                    if !auto && !r.submitted {
                        r.submit();
                    }
                }
                b.finish_if_reported(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_tick(move || {
            let Some(u) = w.upgrade() else { return };
            let mut b = c.borrow_mut();
            if b.phase != 1 {
                return;
            }
            let elapsed = b.elapsed_now();
            let auto = match b.runner.as_mut() {
                Some(r) => r.set_elapsed_secs(elapsed),
                None => false,
            };
            if auto {
                b.finish_if_reported(&u);
            } else {
                let remaining = b.runner.as_ref().map(|r| r.remaining_secs()).unwrap_or(0);
                let state = u.global::<NotebookExamState>();
                state.set_timer_text(fmt_mmss(remaining).into());
                state.set_timer_low(remaining <= 300);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_toggle_report_problem(move |index| {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                if b.phase == 2 {
                    let i = index.max(0) as usize;
                    if i < b.expanded.len() {
                        b.expanded[i] = !b.expanded[i];
                        b.apply(&u);
                    }
                }
            }
        });
    }
    {
        let (w, c, wb) = (ui.as_weak(), ctrl.clone(), wb_ctrl.clone());
        state.on_exam_review_problem(move |index| {
            let Some(u) = w.upgrade() else { return };
            let payload = {
                let b = c.borrow();
                if b.phase != 2 {
                    return;
                }
                let Some(report) = b.report.as_ref() else {
                    return;
                };
                let Some(ps) = report.problems.iter().find(|p| p.index == index.max(0) as usize)
                else {
                    return;
                };
                let Some(ex) = b.runner.as_ref().and_then(|r| r.problems.get(ps.index)) else {
                    return;
                };
                (ex.problem.clone(), ps.answers.clone(), ps.missed.clone())
            };
            {
                let mut b = c.borrow_mut();
                b.phase = 0;
                b.runner = None;
                b.report = None;
                b.expanded.clear();
                b.started_at = None;
                b.answer_rows_model = None;
                b.rows_problem = None;
                b.apply(&u);
            }
            u.set_nb_view_tab(0);
            wb.borrow_mut()
                .open_exam_review(&u, payload.0, &payload.1, &payload.2);
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_retake(move || {
            if let Some(u) = w.upgrade() {
                let mut b = c.borrow_mut();
                b.start_exam(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        state.on_exam_back_to_setup(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().reset_to_setup(&u);
            }
        });
    }
}
