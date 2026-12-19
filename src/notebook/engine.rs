//! Deterministic parametric engineering problem engine (Slice 1).
//!
//! Slice 1 is 100% deterministic Rust with zero LLM calls: the same seed,
//! archetype, and unit system always produce the same values, text, and SVGs.
//! Every problem comes with a clean setup diagram and a sequence of progressive
//! solution steps, each with its own diagram, shared by the Guided Walkthrough
//! and Mock Exam modes.

pub const DEFAULT_TOLERANCE_PCT: f64 = 2.0;
/// Absolute tolerance used instead of the percentage when |expected| < 1.0.
pub const ABS_FALLBACK_TOLERANCE: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitSystem {
    Si,
    Us,
}

impl UnitSystem {
    pub fn as_str(&self) -> &'static str {
        match self {
            UnitSystem::Si => "SI",
            UnitSystem::Us => "US",
        }
    }

    pub fn is_us(&self) -> bool {
        matches!(self, UnitSystem::Us)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Checkpoint {
    pub label: String,
    pub symbol: String,
    pub expected_value: f64,
    pub unit: String,
    pub hint: String,
    /// Percentage tolerance (2.0 by default). Ignored when |expected| < 1.0,
    /// where an absolute tolerance of 0.05 applies instead.
    pub tolerance_pct: f64,
    /// Index into `GeneratedProblem::steps` of the step that derives this value.
    pub linked_step_index: usize,
}

impl Checkpoint {
    pub fn new(
        label: &str,
        symbol: &str,
        expected_value: f64,
        unit: &str,
        hint: &str,
        linked_step_index: usize,
    ) -> Self {
        Self {
            label: label.to_string(),
            symbol: symbol.to_string(),
            expected_value,
            unit: unit.to_string(),
            hint: hint.to_string(),
            tolerance_pct: DEFAULT_TOLERANCE_PCT,
            linked_step_index,
        }
    }

    /// Allowed absolute error: `tolerance_pct`% of |expected|, or 0.05 when
    /// |expected| < 1.0.
    pub fn tolerance_abs(&self) -> f64 {
        if self.expected_value.abs() < 1.0 {
            ABS_FALLBACK_TOLERANCE
        } else {
            self.expected_value.abs() * self.tolerance_pct / 100.0
        }
    }

    pub fn is_correct(&self, answer: f64) -> bool {
        answer.is_finite()
            && (answer - self.expected_value).abs() <= self.tolerance_abs() + 1e-12
    }
}

/// One progressive visual step of a solution (shared by walkthrough and remediation).
#[derive(Clone, Debug, PartialEq)]
pub struct SolutionStep {
    /// 1-based step number.
    pub step_number: usize,
    /// Short title shown on the step pill, e.g. "1. FBD".
    pub short_title: String,
    /// Teaching narration: why this step is done.
    pub explanation: String,
    /// Symbolic formula + substituted numbers + result.
    pub equations: Vec<String>,
    /// Handwritten engineering-pad heading, e.g. "2) Equilibrium Equations — Reactions at A & B".
    pub heading: String,
    /// Dedicated 560x280 textbook-style procedural diagram illustrating this step.
    pub diagram_svg_light: String,
    pub diagram_svg_dark: String,
    /// Procedural 560x240 handwritten engineering-pad math sheet for this step.
    pub math_sheet_light: String,
    pub math_sheet_dark: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeneratedProblem {
    pub seed: u64,
    /// One of "Statics" | "Mechanics of Materials" | "Dynamics" | "Thermodynamics".
    pub course: String,
    pub archetype_id: String,
    pub archetype_name: String,
    /// "SI" | "US".
    pub unit_system: String,
    pub prompt_text: String,
    pub givens: Vec<(String, String)>,
    /// Clean initial problem diagram with no solution spoilers (Mock Exam Mode).
    pub setup_svg_light: String,
    pub setup_svg_dark: String,
    /// Progressive solution steps (5 for the beam, 4 for the other archetypes).
    pub steps: Vec<SolutionStep>,
    pub checkpoints: Vec<Checkpoint>,
    /// (equation, short sign convention / unit note) for the formula drawer.
    pub formulas: Vec<(String, String)>,
}

impl GeneratedProblem {
    pub fn check(&self, index: usize, answer: f64) -> bool {
        self.checkpoints
            .get(index)
            .map(|c| c.is_correct(answer))
            .unwrap_or(false)
    }

    /// Step index linked to a checkpoint, clamped to the available steps.
    pub fn step_for_checkpoint(&self, index: usize) -> Option<usize> {
        let cp = self.checkpoints.get(index)?;
        if self.steps.is_empty() {
            None
        } else {
            Some(cp.linked_step_index.min(self.steps.len() - 1))
        }
    }
}

/// Extensible generator interface: one implementation per archetype.
pub trait ProblemGenerator {
    fn course(&self) -> &'static str;
    fn archetype_id(&self) -> &'static str;
    fn archetype_name(&self) -> &'static str;
    /// Short label used for the archetype selector pills.
    fn short_name(&self) -> &'static str {
        self.archetype_name()
    }
    fn generate(&self, seed: u64, unit_system: UnitSystem) -> GeneratedProblem;
}

/// SplitMix64: small, fast, fully deterministic PRNG (no OS randomness).
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(0xD1B5_4A32_D192_ED03),
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn pick_copied<T: Copy>(&mut self, items: &[T]) -> T {
        items[(self.next_u64() % items.len() as u64) as usize]
    }

    pub fn sign(&mut self) -> f64 {
        if self.next_u64() & 1 == 0 {
            1.0
        } else {
            -1.0
        }
    }
}

/// Seeded RNG for one generator, salted with its archetype id so different
/// archetypes produce different draws for the same problem seed.
pub fn rng_for(seed: u64, archetype_id: &str) -> Rng {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in archetype_id.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Rng::new(seed ^ hash.rotate_left(17))
}

/// The four Slice 1 generators in course order.
pub fn generators() -> Vec<Box<dyn ProblemGenerator>> {
    vec![
        Box::new(super::beam::BeamShearMoment),
        Box::new(super::torsion::TorsionShaft),
        Box::new(super::pendulum::Pendulum),
        Box::new(super::heat_exchanger::HeatExchanger),
    ]
}

/// Course filter index: 0 = All, 1 = Mechanics of Materials, 2 = Dynamics, 3 = Thermodynamics.
#[cfg(test)]
pub fn course_index(course: &str) -> usize {
    match course {
        "Mechanics of Materials" | "Statics" => 1,
        "Dynamics" => 2,
        "Thermodynamics" => 3,
        _ => 0,
    }
}

/// Parse a plain decimal/scientific number. Empty or non-finite input is rejected.
pub fn parse_answer(input: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value: f64 = trimmed.parse().ok()?;
    if value.is_finite() {
        Some(value)
    } else {
        None
    }
}

/// Result of grading a mock-exam submission.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExamResult {
    pub total: usize,
    pub correct: usize,
    /// Checkpoint indices graded wrong or left blank, in checkpoint order.
    pub missed: Vec<usize>,
    pub first_missed: Option<usize>,
    /// `linked_step_index` of the first missed checkpoint.
    pub first_missed_step: Option<usize>,
}

impl ExamResult {
    pub fn all_correct(&self) -> bool {
        self.total > 0 && self.missed.is_empty()
    }
}

/// Pure session state for checkpoints: guided checks, hints-free exam submit.
#[derive(Clone, Debug, Default)]
pub struct CheckSession {
    pub answers: Vec<String>,
    pub attempts: Vec<u32>,
    pub solved: Vec<bool>,
    pub first_try: Vec<bool>,
}

impl CheckSession {
    pub fn new(count: usize) -> Self {
        Self {
            answers: vec![String::new(); count],
            attempts: vec![0; count],
            solved: vec![false; count],
            first_try: vec![false; count],
        }
    }

    pub fn set_answer(&mut self, index: usize, text: &str) {
        if let Some(slot) = self.answers.get_mut(index) {
            *slot = text.to_string();
        }
    }

    /// Check one checkpoint (guided mode). Returns 1 when the row is correct
    /// (including a row that was already solved), 2 when the input is wrong,
    /// and 0 for an invalid index.
    pub fn check(&mut self, index: usize, problem: &GeneratedProblem, input: &str) -> u8 {
        if index >= problem.checkpoints.len() || index >= self.solved.len() {
            return 0;
        }
        if self.solved[index] {
            return 1;
        }
        self.attempts[index] += 1;
        let ok = parse_answer(input)
            .map(|v| problem.check(index, v))
            .unwrap_or(false);
        if ok {
            self.solved[index] = true;
            self.first_try[index] = self.attempts[index] == 1;
            1
        } else {
            2
        }
    }

    /// Check every filled, unsolved row (guided mode). Rows with empty input are skipped.
    pub fn check_all(&mut self, problem: &GeneratedProblem) -> Vec<u8> {
        let mut statuses = Vec::with_capacity(problem.checkpoints.len());
        for i in 0..problem.checkpoints.len() {
            let already = self.solved.get(i).copied().unwrap_or(false);
            let text = self.answers.get(i).cloned().unwrap_or_default();
            if already {
                statuses.push(1);
            } else if text.trim().is_empty() {
                statuses.push(0);
            } else {
                statuses.push(self.check(i, problem, &text));
            }
        }
        statuses
    }

    /// Grade every checkpoint as one mock-exam submission. Blank, invalid, and
    /// out-of-tolerance answers all count as missed.
    pub fn submit_exam(&mut self, problem: &GeneratedProblem) -> ExamResult {
        let total = problem.checkpoints.len();
        let mut correct = 0usize;
        let mut missed = Vec::new();
        for i in 0..total {
            if self.solved.get(i).copied().unwrap_or(false) {
                correct += 1;
                continue;
            }
            let text = self.answers.get(i).cloned().unwrap_or_default();
            self.attempts[i] += 1;
            let ok = parse_answer(&text)
                .map(|v| problem.check(i, v))
                .unwrap_or(false);
            if ok {
                self.solved[i] = true;
                self.first_try[i] = self.attempts[i] == 1;
                correct += 1;
            } else {
                missed.push(i);
            }
        }
        let first_missed = missed.first().copied();
        let first_missed_step = first_missed.and_then(|i| problem.step_for_checkpoint(i));
        ExamResult {
            total,
            correct,
            missed,
            first_missed,
            first_missed_step,
        }
    }

    pub fn solved_count(&self) -> usize {
        self.solved.iter().filter(|s| **s).count()
    }

    #[cfg(test)]
    pub fn first_try_count(&self) -> usize {
        self.solved
            .iter()
            .zip(self.first_try.iter())
            .filter(|(s, f)| **s && **f)
            .count()
    }

    /// Guided-mode checkpoint card header text.
    #[cfg(test)]
    pub fn progress_text(&self) -> String {
        let solved = self.solved_count();
        if solved == 0 {
            "Solved: 0 | First-Try Accuracy: —".to_string()
        } else {
            let accuracy = (self.first_try_count() as f64 / solved as f64 * 100.0).round() as i64;
            format!("Solved: {} | First-Try Accuracy: {}%", solved, accuracy)
        }
    }

    /// Next unsolved checkpoint in sequence, or None when all are solved.
    pub fn current_index(&self) -> Option<usize> {
        self.solved.iter().position(|s| !*s)
    }

    /// Value of one row's inline status: 0 idle, 1 correct, 2 wrong.
    pub fn status(&self, index: usize) -> u8 {
        if self.solved.get(index).copied().unwrap_or(false) {
            1
        } else if self.attempts.get(index).copied().unwrap_or(0) > 0 {
            2
        } else {
            0
        }
    }
}

#[cfg(test)]
pub mod testutil {
    use super::GeneratedProblem;

    /// Parse the leading number of a formatted value such as "90°C" or "11,000 ksi".
    pub fn leading_f64(s: &str) -> f64 {
        let cleaned: String = s.trim_start().chars().filter(|c| *c != ',').collect();
        let mut end = 0usize;
        let mut seen_dot = false;
        for (i, ch) in cleaned.char_indices() {
            match ch {
                '0'..='9' => end = i + 1,
                '.' if !seen_dot => {
                    seen_dot = true;
                    end = i + 1;
                }
                '-' | '+' if i == 0 => end = i + 1,
                _ => break,
            }
        }
        cleaned[..end]
            .parse()
            .unwrap_or_else(|_| panic!("no leading number in {s:?}"))
    }

    /// Basic structural checks for a procedural diagram SVG string (560x280).
    pub fn assert_valid_svg(svg: &str, dark: bool, required: &[&str]) {
        assert!(
            svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 560 280\""),
            "bad SVG header"
        );
        assert!(svg.trim_end().ends_with("</svg>"), "SVG is not closed");
        assert!(svg.contains("<text"), "SVG has no labels");
        assert!(
            svg.contains(if dark { "#141923" } else { "#FBF7F0" }),
            "SVG is missing the {} canvas token",
            if dark { "dark" } else { "light" }
        );
        if dark {
            assert!(svg.contains("#F2B035"), "SVG is missing the dark amber token");
        } else {
            assert!(svg.contains("#C98212"), "SVG is missing the light amber token");
            assert!(svg.contains("#8A5706"), "SVG is missing the light amber ink token");
        }
        for bad in ["NaN", "inf", "undefined"] {
            assert!(!svg.contains(bad), "SVG contains {bad}");
        }
        for needle in required {
            assert!(svg.contains(needle), "SVG is missing label {needle:?}");
        }
    }

    /// Structural checks for a 560x240 handwritten engineering-pad math sheet.
    pub fn assert_valid_math_sheet(svg: &str, dark: bool, heading: &str) {
        assert!(
            svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 560 240\""),
            "bad math sheet SVG header"
        );
        assert!(svg.trim_end().ends_with("</svg>"), "math sheet is not closed");
        assert!(svg.contains("<text"), "math sheet has no heading or equations");
        assert!(
            svg.contains("url(#padGridMajor)") && svg.contains("width=\"18\" height=\"18\""),
            "math sheet is missing the 18px graph-paper grid"
        );
        assert!(
            svg.contains("font-family=\"Kalam"),
            "math sheet is missing the handwritten Kalam font stack"
        );
        assert!(
            svg.contains("<tspan dy=") && svg.contains("font-size="),
            "math sheet must lower subscripts with <tspan dy=... font-size=...>"
        );
        assert!(!heading.is_empty(), "step has an empty math-sheet heading");
        if dark {
            assert!(
                svg.contains("#1B2332") && svg.contains("#EEF2F7"),
                "dark math sheet is missing the slate blueprint palette"
            );
            assert!(
                svg.contains("#F2B035") && svg.contains("fill-opacity=\"0.28\""),
                "dark math sheet is missing the amber 28% highlighter"
            );
        } else {
            assert!(
                svg.contains("#F3F8F6") && svg.contains("#1F2933"),
                "light math sheet is missing the warm-mint pad palette"
            );
            assert!(
                svg.contains("#7FD1F5") && svg.contains("fill-opacity=\"0.45\""),
                "light math sheet is missing the sky-blue 45% highlighter"
            );
        }
        for bad in [
            "NaN",
            "undefined",
            "\\frac",
            "\\paren",
            "\\hl",
            "\\text",
            "_{",
            "^{",
        ] {
            assert!(!svg.contains(bad), "math sheet contains raw markup or bad value: {bad}");
        }
    }

    /// Validate the clean setup diagram and every step diagram, both themes.
    pub fn assert_problem_svgs(problem: &GeneratedProblem, required_setup: &[&str]) {
        assert_valid_svg(&problem.setup_svg_light, false, required_setup);
        assert_valid_svg(&problem.setup_svg_dark, true, required_setup);
        assert_ne!(problem.setup_svg_light, problem.setup_svg_dark);
        assert!(!problem.steps.is_empty(), "problem has no solution steps");
        for (i, step) in problem.steps.iter().enumerate() {
            assert_eq!(step.step_number, i + 1, "step numbering");
            assert!(!step.short_title.is_empty(), "step {i} title");
            assert!(!step.explanation.is_empty(), "step {i} explanation");
            assert!(!step.equations.is_empty(), "step {i} equations");
            for eq in &step.equations {
                assert!(!eq.contains("NaN") && !eq.contains("inf"), "bad equation: {eq}");
            }
            assert_valid_svg(&step.diagram_svg_light, false, &[]);
            assert_valid_svg(&step.diagram_svg_dark, true, &[]);
            assert_ne!(step.diagram_svg_light, step.diagram_svg_dark);
            assert_ne!(
                step.diagram_svg_light, problem.setup_svg_light,
                "step {i} diagram must differ from the clean setup diagram"
            );
            assert_valid_math_sheet(&step.math_sheet_light, false, &step.heading);
            assert_valid_math_sheet(&step.math_sheet_dark, true, &step.heading);
            assert_ne!(step.math_sheet_light, step.math_sheet_dark);
            assert!(
                !step.math_sheet_light.contains("&lt;tspan"),
                "step {i} math sheet escaped its tspans"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol, "expected {b}, got {a}");
    }

    #[test]
    fn tolerance_uses_percent_or_absolute_fallback() {
        let big = Checkpoint::new("big", "X", 100.0, "kN", "hint", 0);
        assert_eq!(big.tolerance_pct, 2.0);
        assert!(big.is_correct(102.0));
        assert!(big.is_correct(98.0));
        assert!(!big.is_correct(102.01));
        assert!(!big.is_correct(f64::NAN));
        assert!(!big.is_correct(f64::INFINITY));

        let small = Checkpoint::new("small", "Y", 0.5, "deg", "hint", 0);
        assert_eq!(small.tolerance_pct, 2.0);
        assert!(small.is_correct(0.54));
        assert!(small.is_correct(0.46));
        assert!(!small.is_correct(0.56));
        assert!(!small.is_correct(0.44));

        let zero = Checkpoint::new("zero", "Z", 0.0, "N", "hint", 0);
        assert!(zero.is_correct(0.05));
        assert!(!zero.is_correct(0.06));
    }

    #[test]
    fn parse_answer_accepts_signs_and_exponents_only() {
        assert_eq!(parse_answer(" 12.5 "), Some(12.5));
        assert_eq!(parse_answer("-3.2e2"), Some(-320.0));
        assert_eq!(parse_answer("+45"), Some(45.0));
        assert_eq!(parse_answer(""), None);
        assert_eq!(parse_answer("abc"), None);
        assert_eq!(parse_answer("NaN"), None);
        assert_eq!(parse_answer("inf"), None);
    }

    #[test]
    fn generators_expose_valid_steps_and_linked_checkpoints() {
        let gens = generators();
        assert_eq!(gens.len(), 4);
        let expected_steps = [5usize, 4, 4, 4];
        for (gi, g) in gens.iter().enumerate() {
            for unit in [UnitSystem::Si, UnitSystem::Us] {
                let p = g.generate(42, unit);
                assert_eq!(p.steps.len(), expected_steps[gi], "{} step count", g.archetype_id());
                assert!(matches!(
                    p.course.as_str(),
                    "Statics" | "Mechanics of Materials" | "Dynamics" | "Thermodynamics"
                ));
                assert_eq!(p.course, g.course());
                assert_eq!(p.archetype_id, g.archetype_id());
                assert_eq!(p.unit_system, unit.as_str());
                assert!(!p.formulas.is_empty());
                for (i, cp) in p.checkpoints.iter().enumerate() {
                    assert!(cp.expected_value.is_finite(), "checkpoint {i} finite");
                    assert_eq!(cp.tolerance_pct, 2.0);
                    assert!(!cp.hint.is_empty());
                    assert!(
                        cp.linked_step_index < p.steps.len(),
                        "{} checkpoint {i} linked step out of bounds",
                        g.archetype_id()
                    );
                    assert_eq!(p.step_for_checkpoint(i), Some(cp.linked_step_index));
                }
            }
        }
    }

    #[test]
    fn session_tracks_first_try_accuracy_and_sequence() {
        let gens = generators();
        let problem = gens[0].generate(7, UnitSystem::Si);
        let mut s = CheckSession::new(problem.checkpoints.len());
        assert_eq!(s.progress_text(), "Solved: 0 | First-Try Accuracy: —");
        assert_eq!(s.current_index(), Some(0));

        // Wrong first attempt on step 0, then correct.
        assert_eq!(s.check(0, &problem, "0"), 2);
        assert_eq!(s.status(0), 2);
        assert_eq!(s.current_index(), Some(0));
        let good0 = problem.checkpoints[0].expected_value;
        assert_eq!(s.check(0, &problem, &format!("{good0}")), 1);
        assert_eq!(s.status(0), 1);
        assert_eq!(s.current_index(), Some(1));
        assert_eq!(s.progress_text(), "Solved: 1 | First-Try Accuracy: 0%");

        // First-try correct on step 1.
        let good1 = problem.checkpoints[1].expected_value;
        s.set_answer(1, &format!("{good1}"));
        let statuses = s.check_all(&problem);
        assert_eq!(statuses[1], 1);
        assert_eq!(statuses[2], 0); // empty rows are skipped by Check All
        assert_eq!(s.solved_count(), 2);
        assert_eq!(s.progress_text(), "Solved: 2 | First-Try Accuracy: 50%");

        // Checking an already-solved row does not count another attempt.
        let before = s.attempts[0];
        assert_eq!(s.check(0, &problem, "wrong"), 1);
        assert_eq!(s.attempts[0], before);
    }

    #[test]
    fn session_check_all_marks_invalid_filled_rows_wrong() {
        let problem = generators()[1].generate(3, UnitSystem::Si);
        let mut s = CheckSession::new(problem.checkpoints.len());
        s.set_answer(0, "nonsense");
        let statuses = s.check_all(&problem);
        assert_eq!(statuses[0], 2);
        assert_eq!(s.status(0), 2);
        assert_eq!(s.attempts[0], 1);
    }

    #[test]
    fn session_progress_for_all_first_try() {
        let problem = generators()[2].generate(11, UnitSystem::Si);
        let mut s = CheckSession::new(problem.checkpoints.len());
        for (i, cp) in problem.checkpoints.iter().enumerate() {
            s.set_answer(i, &format!("{}", cp.expected_value));
        }
        let statuses = s.check_all(&problem);
        assert!(statuses.iter().all(|v| *v == 1));
        assert_eq!(s.solved_count(), 4);
        assert_eq!(s.progress_text(), "Solved: 4 | First-Try Accuracy: 100%");
        assert_eq!(s.current_index(), None);
        approx(0.0, 0.0, 1e-9);
    }

    #[test]
    fn exam_submit_all_correct_passes() {
        let problem = generators()[0].generate(1000, UnitSystem::Si);
        let mut s = CheckSession::new(problem.checkpoints.len());
        for (i, cp) in problem.checkpoints.iter().enumerate() {
            s.set_answer(i, &format!("{}", cp.expected_value));
        }
        let result = s.submit_exam(&problem);
        assert_eq!(result.total, 4);
        assert_eq!(result.correct, 4);
        assert!(result.missed.is_empty());
        assert!(result.all_correct());
        assert_eq!(result.first_missed, None);
        assert_eq!(result.first_missed_step, None);
        assert_eq!(s.solved_count(), 4);
    }

    #[test]
    fn exam_submit_reports_first_missed_and_linked_step() {
        let problem = generators()[0].generate(1000, UnitSystem::Si);
        let mut s = CheckSession::new(problem.checkpoints.len());
        // First two checkpoints (R_A, R_B) correct; |V_max| is blank; M_max is wrong.
        for i in 0..2 {
            s.set_answer(i, &format!("{}", problem.checkpoints[i].expected_value));
        }
        s.set_answer(3, "0.5");
        let result = s.submit_exam(&problem);
        assert_eq!(result.total, 4);
        assert_eq!(result.correct, 2);
        assert!(!result.all_correct());
        assert_eq!(result.missed, vec![2, 3]);
        assert_eq!(result.first_missed, Some(2));
        assert_eq!(result.first_missed_step, Some(problem.checkpoints[2].linked_step_index));
        assert_eq!(result.first_missed_step, Some(3));
        assert_eq!(s.status(0), 1);
        assert_eq!(s.status(2), 2, "blank exam rows count as missed");
        assert_eq!(s.status(3), 2);
        // The first missed step for a wrong M_max is the graph step (index 4).
        let mut s2 = CheckSession::new(problem.checkpoints.len());
        for i in 0..3 {
            s2.set_answer(i, &format!("{}", problem.checkpoints[i].expected_value));
        }
        s2.set_answer(3, "-1");
        let r2 = s2.submit_exam(&problem);
        assert_eq!(r2.first_missed, Some(3));
        assert_eq!(r2.first_missed_step, Some(4));
    }
}
