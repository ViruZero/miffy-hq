//! Slice 2 timed multi-problem Mock Exam engine and score history.
//!
//! Math stays deterministic: every problem comes from the Slice 1 Rust
//! generators and every answer is graded by `CheckSession::submit_exam`.
//! The runner is pure state (no wall clock inside), so tests can drive the
//! countdown and auto-submit directly. Score history is stored in SQLite in
//! the app database next to the other notebook tables.

use super::engine::{ExamResult, GeneratedProblem, ProblemGenerator, UnitSystem};
use chrono::Local;
use rusqlite::{params, Connection};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExamCourse {
    Statics,
    MechanicsOfMaterials,
    Dynamics,
    Thermodynamics,
}

pub const ALL_EXAM_COURSES: [ExamCourse; 4] = [
    ExamCourse::Statics,
    ExamCourse::MechanicsOfMaterials,
    ExamCourse::Dynamics,
    ExamCourse::Thermodynamics,
];

impl ExamCourse {
    pub fn id(self) -> i32 {
        match self {
            ExamCourse::Statics => 0,
            ExamCourse::MechanicsOfMaterials => 1,
            ExamCourse::Dynamics => 2,
            ExamCourse::Thermodynamics => 3,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            0 => Some(ExamCourse::Statics),
            1 => Some(ExamCourse::MechanicsOfMaterials),
            2 => Some(ExamCourse::Dynamics),
            3 => Some(ExamCourse::Thermodynamics),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ExamCourse::Statics => "Statics",
            ExamCourse::MechanicsOfMaterials => "Mechanics of Materials",
            ExamCourse::Dynamics => "Dynamics",
            ExamCourse::Thermodynamics => "Thermodynamics",
        }
    }

    pub fn all() -> Vec<ExamCourse> {
        ALL_EXAM_COURSES.to_vec()
    }

    fn matches_generator(self, g: &dyn ProblemGenerator) -> bool {
        match self {
            ExamCourse::Statics => g.archetype_id() == "mom.beam_shear_moment",
            ExamCourse::MechanicsOfMaterials => g.course() == "Mechanics of Materials",
            ExamCourse::Dynamics => g.course() == "Dynamics",
            ExamCourse::Thermodynamics => g.course() == "Thermodynamics",
        }
    }

    fn generator_indices(self, generators: &[Box<dyn ProblemGenerator>]) -> Vec<usize> {
        generators
            .iter()
            .enumerate()
            .filter(|(_, g)| self.matches_generator(g.as_ref()))
            .map(|(i, _)| i)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitMode {
    Si,
    Us,
    Mixed,
}

impl UnitMode {
    pub fn id(self) -> i32 {
        match self {
            UnitMode::Si => 0,
            UnitMode::Us => 1,
            UnitMode::Mixed => 2,
        }
    }

    pub fn from_id(id: i32) -> Self {
        match id {
            1 => UnitMode::Us,
            2 => UnitMode::Mixed,
            _ => UnitMode::Si,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UnitMode::Si => "SI",
            UnitMode::Us => "US",
            UnitMode::Mixed => "Mixed",
        }
    }

    pub fn unit_for(self, index: usize) -> UnitSystem {
        match self {
            UnitMode::Si => UnitSystem::Si,
            UnitMode::Us => UnitSystem::Us,
            UnitMode::Mixed => {
                if index % 2 == 0 {
                    UnitSystem::Si
                } else {
                    UnitSystem::Us
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExamConfig {
    pub courses: Vec<ExamCourse>,
    pub problem_count: usize,
    pub unit_mode: UnitMode,
    pub time_limit_secs: i64,
    pub seed: u64,
}

impl Default for ExamConfig {
    fn default() -> Self {
        Self {
            courses: ExamCourse::all(),
            problem_count: 3,
            unit_mode: UnitMode::Si,
            time_limit_secs: 30 * 60,
            seed: 1000,
        }
    }
}

impl ExamConfig {
    pub fn with_courses(mut self, courses: Vec<ExamCourse>) -> Self {
        self.courses = courses;
        self
    }

    pub fn with_count(mut self, count: usize) -> Self {
        self.problem_count = count;
        self
    }

    pub fn with_units(mut self, mode: UnitMode) -> Self {
        self.unit_mode = mode;
        self
    }

    pub fn with_time_limit(mut self, secs: i64) -> Self {
        self.time_limit_secs = secs;
        self
    }

    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }
}

/// One problem inside a timed multi-problem exam, plus the student's draft
/// answers and flag state.
#[derive(Clone, Debug, PartialEq)]
pub struct ExamProblem {
    /// Course label chosen on the exam setup screen for this problem.
    pub course_label: String,
    pub generator_idx: usize,
    pub seed: u64,
    pub unit: UnitSystem,
    pub problem: GeneratedProblem,
    pub answers: Vec<String>,
    pub flagged: bool,
}

impl ExamProblem {
    pub fn answered_count(&self) -> usize {
        self.answers
            .iter()
            .filter(|a| !a.trim().is_empty())
            .count()
    }

    pub fn is_answered(&self) -> bool {
        self.answered_count() > 0
    }
}

/// Candidate (exam course, generator) pairs for the selected courses. A
/// generator is only used once; course order is fixed so seeds are stable.
pub fn candidate_pairs(
    courses: &[ExamCourse],
    generators: &[Box<dyn ProblemGenerator>],
) -> Vec<(ExamCourse, usize)> {
    let mut seen: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    for course in ALL_EXAM_COURSES {
        if !courses.contains(&course) {
            continue;
        }
        for gi in course.generator_indices(generators) {
            if !seen.contains(&gi) {
                seen.push(gi);
                out.push((course, gi));
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExamProblemScore {
    pub index: usize,
    pub correct: usize,
    pub total: usize,
    pub missed: Vec<usize>,
    pub answers: Vec<String>,
    pub result: ExamResult,
}

impl ExamProblemScore {
    pub fn passed(&self) -> bool {
        self.total > 0 && self.missed.is_empty()
    }

    pub fn pct(&self) -> i32 {
        if self.total == 0 {
            0
        } else {
            ((self.correct as f64 / self.total as f64) * 100.0).round() as i32
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeakTopic {
    pub archetype_id: String,
    pub name: String,
    pub course: String,
    pub missed_checkpoints: usize,
    pub problems_with_misses: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExamReport {
    pub score_pct: i32,
    pub correct_checkpoints: usize,
    pub total_checkpoints: usize,
    pub problems: Vec<ExamProblemScore>,
    pub weak_topics: Vec<WeakTopic>,
    pub duration_secs: i64,
    pub time_limit_secs: i64,
    pub auto_submitted: bool,
    pub course_labels: Vec<String>,
    pub completed_at: String,
}

#[derive(Clone, Debug)]
pub struct ExamRunner {
    pub problems: Vec<ExamProblem>,
    pub current: usize,
    pub elapsed_secs: i64,
    pub time_limit_secs: i64,
    pub submitted: bool,
    pub auto_submitted: bool,
    pub report: Option<ExamReport>,
}

impl ExamRunner {
    pub fn start(
        config: &ExamConfig,
        generators: &[Box<dyn ProblemGenerator>],
    ) -> Result<Self, String> {
        if config.problem_count == 0 || config.problem_count > 20 {
            return Err("Choose between 1 and 20 problems.".to_string());
        }
        if config.time_limit_secs < 60 {
            return Err("Time limit must be at least 1 minute.".to_string());
        }
        if config.courses.is_empty() {
            return Err("Select at least one course.".to_string());
        }
        let pairs = candidate_pairs(&config.courses, generators);
        if pairs.is_empty() {
            return Err("No problem generator is available for the selected courses.".to_string());
        }
        let mut problems = Vec::with_capacity(config.problem_count);
        for i in 0..config.problem_count {
            let (course, gi) = pairs[i % pairs.len()];
            let unit = config.unit_mode.unit_for(i);
            let seed = config
                .seed
                .wrapping_add((i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let problem = generators[gi].generate(seed, unit);
            let answer_count = problem.checkpoints.len();
            problems.push(ExamProblem {
                course_label: course.label().to_string(),
                generator_idx: gi,
                seed,
                unit,
                problem,
                answers: vec![String::new(); answer_count],
                flagged: false,
            });
        }
        Ok(Self {
            problems,
            current: 0,
            elapsed_secs: 0,
            time_limit_secs: config.time_limit_secs,
            submitted: false,
            auto_submitted: false,
            report: None,
        })
    }

    pub fn current_problem(&self) -> Option<&ExamProblem> {
        self.problems.get(self.current)
    }

    pub fn remaining_secs(&self) -> i64 {
        (self.time_limit_secs - self.elapsed_secs).max(0)
    }

    pub fn jump(&mut self, index: usize) {
        if index < self.problems.len() {
            self.current = index;
        }
    }

    pub fn set_current_answer(&mut self, checkpoint: usize, text: &str) {
        if let Some(p) = self.problems.get_mut(self.current) {
            if let Some(slot) = p.answers.get_mut(checkpoint) {
                *slot = text.to_string();
            }
        }
    }

    pub fn toggle_flag(&mut self) {
        if let Some(p) = self.problems.get_mut(self.current) {
            p.flagged = !p.flagged;
        }
    }

    pub fn answered_problem_count(&self) -> usize {
        self.problems.iter().filter(|p| p.is_answered()).count()
    }

    pub fn flagged_problem_count(&self) -> usize {
        self.problems.iter().filter(|p| p.flagged).count()
    }

    /// Advance the countdown. Returns true when the timer reaches 00:00 and
    /// the exam is auto-submitted.
    #[cfg(test)]
    pub fn advance_secs(&mut self, secs: i64) -> bool {
        if self.submitted || secs <= 0 {
            return false;
        }
        self.elapsed_secs = (self.elapsed_secs + secs).min(self.time_limit_secs);
        if self.elapsed_secs >= self.time_limit_secs {
            self.finalize(true, now_stamp());
            true
        } else {
            false
        }
    }

    /// Set elapsed time from a wall clock. Returns true when the time limit is
    /// reached and the exam is auto-submitted.
    pub fn set_elapsed_secs(&mut self, secs: i64) -> bool {
        if self.submitted {
            return false;
        }
        self.elapsed_secs = secs.clamp(0, self.time_limit_secs);
        if self.elapsed_secs >= self.time_limit_secs {
            self.finalize(true, now_stamp());
            true
        } else {
            false
        }
    }

    /// Submit the exam now and return the deterministic score report.
    pub fn submit(&mut self) -> ExamReport {
        self.finalize(false, now_stamp())
    }

    fn finalize(&mut self, auto: bool, completed_at: String) -> ExamReport {
        if let Some(report) = &self.report {
            return report.clone();
        }
        let mut total_correct = 0usize;
        let mut total_checkpoints = 0usize;
        let mut scores = Vec::with_capacity(self.problems.len());
        let mut weak: BTreeMap<String, WeakTopic> = BTreeMap::new();
        for (index, p) in self.problems.iter().enumerate() {
            let mut session = super::engine::CheckSession::new(p.problem.checkpoints.len());
            for (ci, ans) in p.answers.iter().enumerate() {
                session.set_answer(ci, ans);
            }
            let result = session.submit_exam(&p.problem);
            total_correct += result.correct;
            total_checkpoints += result.total;
            if !result.missed.is_empty() {
                let entry = weak
                    .entry(p.problem.archetype_id.clone())
                    .or_insert_with(|| WeakTopic {
                        archetype_id: p.problem.archetype_id.clone(),
                        name: p.problem.archetype_name.clone(),
                        course: p.course_label.clone(),
                        missed_checkpoints: 0,
                        problems_with_misses: 0,
                    });
                entry.missed_checkpoints += result.missed.len();
                entry.problems_with_misses += 1;
            }
            scores.push(ExamProblemScore {
                index,
                correct: result.correct,
                total: result.total,
                missed: result.missed.clone(),
                answers: p.answers.clone(),
                result,
            });
        }
        let mut weak_topics: Vec<WeakTopic> = weak.into_values().collect();
        weak_topics.sort_by(|a, b| {
            b.missed_checkpoints
                .cmp(&a.missed_checkpoints)
                .then_with(|| a.name.cmp(&b.name))
        });
        let mut course_labels: Vec<String> = Vec::new();
        for p in &self.problems {
            if !course_labels.contains(&p.course_label) {
                course_labels.push(p.course_label.clone());
            }
        }
        let score_pct = if total_checkpoints == 0 {
            0
        } else {
            ((total_correct * 100 + total_checkpoints / 2) / total_checkpoints) as i32
        };
        let report = ExamReport {
            score_pct,
            correct_checkpoints: total_correct,
            total_checkpoints,
            problems: scores,
            weak_topics,
            duration_secs: self.elapsed_secs.min(self.time_limit_secs).max(0),
            time_limit_secs: self.time_limit_secs,
            auto_submitted: auto,
            course_labels,
            completed_at,
        };
        self.submitted = true;
        self.auto_submitted = auto;
        self.report = Some(report.clone());
        report
    }
}

fn now_stamp() -> String {
    Local::now().format("%Y-%m-%d %H:%M").to_string()
}

// ---------------------------------------------------------------------------
// Local score history persistence (SQLite table in data/hq.db)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExamHistoryEntry {
    pub id: i64,
    pub completed_at: String,
    pub courses: Vec<String>,
    pub score_pct: i32,
    pub correct: usize,
    pub total: usize,
    pub duration_secs: i64,
    pub time_limit_secs: i64,
    pub problem_count: usize,
    pub missed_archetypes: Vec<String>,
}

impl ExamHistoryEntry {
    #[cfg(test)]
    pub fn from_report(id: i64, report: &ExamReport) -> Self {
        Self {
            id,
            completed_at: report.completed_at.clone(),
            courses: report.course_labels.clone(),
            score_pct: report.score_pct,
            correct: report.correct_checkpoints,
            total: report.total_checkpoints,
            duration_secs: report.duration_secs,
            time_limit_secs: report.time_limit_secs,
            problem_count: report.problems.len(),
            missed_archetypes: report
                .weak_topics
                .iter()
                .map(|t| t.archetype_id.clone())
                .collect(),
        }
    }
}

const HISTORY_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS nb_exam_attempts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    completed_at TEXT NOT NULL,
    courses_json TEXT NOT NULL DEFAULT '[]',
    missed_archetypes_json TEXT NOT NULL DEFAULT '[]',
    score_pct INTEGER NOT NULL,
    correct INTEGER NOT NULL,
    total INTEGER NOT NULL,
    duration_secs INTEGER NOT NULL,
    time_limit_secs INTEGER NOT NULL,
    problem_count INTEGER NOT NULL
);";

pub fn init_exam_history(db_path: &Path) -> rusqlite::Result<()> {
    let conn = Connection::open(db_path)?;
    conn.execute_batch(HISTORY_SCHEMA)?;
    Ok(())
}

pub fn encode_json_list(items: &[String]) -> String {
    serde_json::to_string(items).unwrap_or_else(|_| "[]".to_string())
}

pub fn decode_json_list(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_else(|_| {
        raw.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    })
}

/// Persist a completed attempt. Returns the new row id.
pub fn save_exam_history(db_path: &Path, report: &ExamReport) -> rusqlite::Result<i64> {
    init_exam_history(db_path)?;
    let conn = Connection::open(db_path)?;
    let missed: Vec<String> = report
        .weak_topics
        .iter()
        .map(|t| t.archetype_id.clone())
        .collect();
    conn.execute(
        "INSERT INTO nb_exam_attempts
         (completed_at, courses_json, missed_archetypes_json, score_pct, correct, total, duration_secs, time_limit_secs, problem_count)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            report.completed_at,
            encode_json_list(&report.course_labels),
            encode_json_list(&missed),
            report.score_pct,
            report.correct_checkpoints as i64,
            report.total_checkpoints as i64,
            report.duration_secs,
            report.time_limit_secs,
            report.problems.len() as i64,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Load recent attempts newest-first. Missing tables return an empty list.
pub fn load_exam_history(db_path: &Path, limit: usize) -> Vec<ExamHistoryEntry> {
    let Ok(conn) = Connection::open(db_path) else {
        return Vec::new();
    };
    let _ = conn.execute_batch(HISTORY_SCHEMA);
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, completed_at, courses_json, missed_archetypes_json, score_pct,
                correct, total, duration_secs, time_limit_secs, problem_count
         FROM nb_exam_attempts ORDER BY id DESC LIMIT ?1",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![limit.max(1) as i64], |r| {
        Ok(ExamHistoryEntry {
            id: r.get(0)?,
            completed_at: r.get(1)?,
            courses: decode_json_list(&r.get::<_, String>(2)?),
            missed_archetypes: decode_json_list(&r.get::<_, String>(3)?),
            score_pct: r.get(4)?,
            correct: r.get::<_, i64>(5)? as usize,
            total: r.get::<_, i64>(6)? as usize,
            duration_secs: r.get(7)?,
            time_limit_secs: r.get(8)?,
            problem_count: r.get::<_, i64>(9)? as usize,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generators() -> Vec<Box<dyn ProblemGenerator>> {
        super::super::engine::generators()
    }

    fn temp_db(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "miffy_exam_{}_{}_{}.db",
            tag,
            std::process::id(),
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn multi_problem_exam_state_scoring_and_navigation() {
        let gens = generators();
        let cfg = ExamConfig::default()
            .with_courses(vec![ExamCourse::Dynamics, ExamCourse::Thermodynamics])
            .with_count(5)
            .with_units(UnitMode::Mixed)
            .with_time_limit(600)
            .with_seed(42);
        let mut runner = ExamRunner::start(&cfg, &gens).expect("exam starts");
        assert_eq!(runner.problems.len(), 5);
        assert_eq!(runner.current, 0);
        assert_eq!(runner.problems[0].problem.course, "Dynamics");
        assert_eq!(runner.problems[1].problem.course, "Thermodynamics");
        assert_eq!(runner.problems[0].unit, UnitSystem::Si);
        assert_eq!(runner.problems[1].unit, UnitSystem::Us);
        assert_eq!(runner.problems[2].unit, UnitSystem::Si);
        assert_eq!(runner.problems[0].course_label, "Dynamics");

        // Navigation clamps and flag/answer tracking are independent.
        runner.jump(2);
        assert_eq!(runner.current, 2);
        runner.jump(99);
        assert_eq!(runner.current, 2);
        runner.set_current_answer(0, "12.5");
        assert!(runner.problems[2].is_answered());
        assert_eq!(runner.answered_problem_count(), 1);
        runner.toggle_flag();
        assert!(runner.problems[2].flagged);
        assert_eq!(runner.flagged_problem_count(), 1);

        // Answer problem 0 fully, problem 1 partially, leave the rest blank.
        runner.jump(0);
        let count0 = runner.problems[0].problem.checkpoints.len();
        for i in 0..count0 {
            let v = runner.problems[0].problem.checkpoints[i].expected_value;
            runner.set_current_answer(i, &format!("{v}"));
        }
        runner.jump(1);
        let v1 = runner.problems[1].problem.checkpoints[0].expected_value;
        runner.set_current_answer(0, &format!("{v1}"));
        runner.set_current_answer(1, "-99999");
        runner.advance_secs(95);
        assert_eq!(runner.remaining_secs(), 505);
        let report = runner.submit();
        let expected_correct = count0 + 1;
        let total: usize = runner.problems.iter().map(|p| p.problem.checkpoints.len()).sum();
        let expected_pct = ((expected_correct * 100 + total / 2) / total) as i32;
        assert_eq!(report.correct_checkpoints, expected_correct);
        assert_eq!(report.total_checkpoints, total);
        assert_eq!(report.score_pct, expected_pct);
        assert_eq!(report.duration_secs, 95);
        assert!(!report.auto_submitted);
        assert!(report.problems[0].passed());
        assert!(!report.problems[1].passed());
        assert_eq!(report.problems[1].correct, 1);
        assert_eq!(report.problems[1].missed, vec![1, 2, 3]);
        assert_eq!(report.problems[4].correct, 0);
        assert!(!report.weak_topics.is_empty());
        assert!(report.weak_topics.iter().any(|t| t.name == "Cross-Flow Heat Exchanger (Radiator)"));
        assert!(report.course_labels.contains(&"Dynamics".to_string()));
        assert!(report.course_labels.contains(&"Thermodynamics".to_string()));
        // Submission is idempotent.
        let again = runner.submit();
        assert_eq!(again.duration_secs, 95);
    }

    #[test]
    fn exam_auto_submits_at_zero_and_keeps_partial_progress() {
        let gens = generators();
        let cfg = ExamConfig::default()
            .with_courses(vec![ExamCourse::Statics])
            .with_count(3)
            .with_units(UnitMode::Si)
            .with_time_limit(60)
            .with_seed(7);
        let mut runner = ExamRunner::start(&cfg, &gens).unwrap();
        let expected = runner.problems[0].problem.checkpoints[0].expected_value;
        runner.set_current_answer(0, &format!("{expected}"));
        assert!(!runner.advance_secs(30));
        assert!(!runner.submitted);
        assert!(runner.report.is_none());
        assert!(runner.advance_secs(30), "timer hitting 00:00 auto-submits");
        assert!(runner.submitted && runner.auto_submitted);
        assert_eq!(runner.remaining_secs(), 0);
        let report = runner.report.clone().unwrap();
        assert!(report.auto_submitted);
        assert_eq!(report.duration_secs, 60);
        assert_eq!(report.problems.len(), 3);
        assert!(report.problems[0].correct >= 1, "typed partial answer is graded");
        assert_eq!(report.problems[1].correct, 0);
        assert_eq!(report.problems[2].correct, 0);
        // Advancing after submission does nothing.
        assert!(!runner.advance_secs(10));
        assert_eq!(runner.report.as_ref().unwrap().duration_secs, 60);

        // Wall-clock setter also auto-submits.
        let mut runner2 = ExamRunner::start(&cfg, &gens).unwrap();
        assert!(!runner2.set_elapsed_secs(59));
        assert!(runner2.set_elapsed_secs(61));
        assert!(runner2.report.as_ref().unwrap().auto_submitted);
        assert_eq!(runner2.remaining_secs(), 0);
    }

    #[test]
    fn exam_config_validation_and_course_mapping() {
        let gens = generators();
        let empty = ExamConfig::default().with_courses(vec![]);
        assert!(ExamRunner::start(&empty, &gens).is_err());
        let zero = ExamConfig::default().with_count(0);
        assert!(ExamRunner::start(&zero, &gens).is_err());
        let too_short = ExamConfig::default().with_time_limit(10);
        assert!(ExamRunner::start(&too_short, &gens).is_err());

        let pairs = candidate_pairs(&ExamCourse::all(), &gens);
        assert_eq!(pairs.len(), 4);
        assert_eq!(pairs[0].0, ExamCourse::Statics);
        assert_eq!(gens[pairs[0].1].archetype_id(), "mom.beam_shear_moment");
        assert!(pairs.iter().any(|(c, gi)| *c == ExamCourse::MechanicsOfMaterials && gens[*gi].archetype_id() == "mom.torsion_shaft"));
        assert!(pairs.iter().any(|(c, gi)| *c == ExamCourse::Dynamics && gens[*gi].course() == "Dynamics"));
        assert!(pairs.iter().any(|(c, gi)| *c == ExamCourse::Thermodynamics && gens[*gi].course() == "Thermodynamics"));

        // Mechanics of Materials draws beam + torsion, Statics draws the beam only.
        let mom = candidate_pairs(&[ExamCourse::MechanicsOfMaterials], &gens);
        assert_eq!(mom.len(), 2);
        let statics = candidate_pairs(&[ExamCourse::Statics], &gens);
        assert_eq!(statics.len(), 1);
    }

    #[test]
    fn score_history_serializes_and_persists_roundtrip() {
        let gens = generators();
        let cfg = ExamConfig::default()
            .with_courses(vec![ExamCourse::Dynamics])
            .with_count(3)
            .with_time_limit(120)
            .with_seed(99);
        let mut runner = ExamRunner::start(&cfg, &gens).unwrap();
        runner.set_current_answer(0, "-123");
        runner.advance_secs(42);
        let report = runner.submit();

        let db = temp_db("history");
        init_exam_history(&db).unwrap();
        let id = save_exam_history(&db, &report).unwrap();
        assert!(id > 0);

        let entries = load_exam_history(&db, 10);
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(e.id, id);
        assert_eq!(e.courses, vec!["Dynamics".to_string()]);
        assert_eq!(e.score_pct, report.score_pct);
        assert_eq!(e.correct, report.correct_checkpoints);
        assert_eq!(e.total, report.total_checkpoints);
        assert_eq!(e.duration_secs, 42);
        assert_eq!(e.time_limit_secs, 120);
        assert_eq!(e.problem_count, 3);
        assert_eq!(
            e.missed_archetypes,
            report.weak_topics.iter().map(|t| t.archetype_id.clone()).collect::<Vec<_>>()
        );
        assert!(!e.completed_at.is_empty());
        let round = ExamHistoryEntry::from_report(id, &report);
        assert_eq!(round, *e);

        // JSON list helpers round-trip and tolerate legacy comma lists.
        let encoded = encode_json_list(&["Dynamics".to_string(), "Statics".to_string()]);
        assert_eq!(decode_json_list(&encoded), vec!["Dynamics".to_string(), "Statics".to_string()]);
        assert_eq!(decode_json_list("A, B"), vec!["A".to_string(), "B".to_string()]);

        // Reopening the same SQLite file still returns the saved attempt, and
        // newer attempts come first.
        let mut runner2 = ExamRunner::start(&cfg, &gens).unwrap();
        for i in 0..runner2.problems[0].problem.checkpoints.len() {
            let v = runner2.problems[0].problem.checkpoints[i].expected_value;
            runner2.set_current_answer(i, &format!("{v}"));
        }
        let report2 = runner2.submit();
        let id2 = save_exam_history(&db, &report2).unwrap();
        let entries = load_exam_history(&db, 10);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, id2);
        assert_eq!(entries[1].id, id);

        let _ = std::fs::remove_file(&db);
    }
}
