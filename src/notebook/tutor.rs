//! Slice 2 Socratic Tutor & deterministic error diagnosis.
//!
//! Math stays 100% deterministic in Rust. This module classifies a wrong
//! answer, builds the grounded coaching context from a `GeneratedProblem`,
//! and optionally asks Groq for a short Socratic nudge. Groq never computes,
//! overrides or verifies a target value: the Rust-computed target is passed as
//! authoritative context, and offline mode always returns an instant
//! deterministic hint with the `Offline Hint` tag.

use super::engine::{parse_answer, GeneratedProblem};
use super::call_notebook_groq;
use crate::config::AppConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorClass {
    SignFlip,
    UnitOrMagnitude,
    WrongFormulaOrComponent,
    RoundingNearMiss,
    BlankOrUnparseable,
    NoError,
}

impl ErrorClass {
    pub fn label(&self) -> &'static str {
        match self {
            ErrorClass::SignFlip => "Sign flip",
            ErrorClass::UnitOrMagnitude => "Unit / magnitude",
            ErrorClass::WrongFormulaOrComponent => "Formula / component",
            ErrorClass::RoundingNearMiss => "Rounding near-miss",
            ErrorClass::BlankOrUnparseable => "Blank / not a number",
            ErrorClass::NoError => "No error detected",
        }
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TutorTrigger {
    MissedCheckpoint,
    HintRequest,
    MockExamMiss,
    ExamReview,
}

impl TutorTrigger {
    pub fn label(&self) -> &'static str {
        match self {
            TutorTrigger::MissedCheckpoint => "missed checkpoint",
            TutorTrigger::HintRequest => "hint request",
            TutorTrigger::MockExamMiss => "missed mock-exam checkpoint",
            TutorTrigger::ExamReview => "score-report review",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TutorContext {
    pub problem_prompt: String,
    pub course: String,
    pub archetype: String,
    pub trigger: TutorTrigger,
    pub checkpoint_index: usize,
    pub checkpoint_label: String,
    pub checkpoint_symbol: String,
    pub unit: String,
    pub expected_value: f64,
    pub tolerance_pct: f64,
    pub tolerance_abs: f64,
    pub user_answer: String,
    pub error_class: ErrorClass,
    pub step_number: usize,
    pub step_heading: String,
    pub step_explanation: String,
    pub step_formula: String,
    pub checkpoint_hint: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TutorReply {
    pub text: String,
    pub tag: &'static str,
    pub offline: bool,
    pub error_class: ErrorClass,
}

pub fn format_expected_value(v: f64) -> String {
    let a = v.abs();
    if a >= 1000.0 {
        super::svg::fmt(v, 1)
    } else if a >= 1.0 {
        super::svg::fmt(v, 2)
    } else {
        super::svg::fmt(v, 3)
    }
}

/// Parse a numeric answer typed by a student, tolerating commas, spaces and
/// an optional unit suffix or leading "symbol =" prefix.
pub fn parse_user_number(input: &str, unit: &str) -> Option<f64> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }
    let mut s = raw.replace(',', " ");
    if let Some((_, rhs)) = s.rsplit_once('=') {
        s = rhs.to_string();
    }
    let mut cleaned = s.trim().to_string();
    let unit_l = unit.trim().to_lowercase();
    if !unit_l.is_empty() {
        let lower = cleaned.to_lowercase();
        if lower.ends_with(&unit_l) {
            let new_len = cleaned.len() - unit_l.len();
            cleaned.truncate(new_len);
        }
    }
    let cleaned: String = cleaned
        .trim()
        .trim_end_matches('°')
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    parse_answer(&cleaned).filter(|v| v.is_finite())
}

/// Ratio factors that point to a familiar unit-conversion or order-of-magnitude
/// mistake (kPa/Pa, kN/N, m/ft, kg/lb, minutes/hours, ...).
const UNIT_FACTORS: &[f64] = &[
    1e6,
    1e-6,
    1000.0,
    0.001,
    100.0,
    0.01,
    10.0,
    0.1,
    3.280_839_895,
    0.3048,
    2.204_622_622,
    0.453_592_37,
    9.80665,
    1.0 / 9.80665,
    60.0,
    1.0 / 60.0,
    3600.0,
    1.0 / 3600.0,
    2.54,
    1.0 / 2.54,
];

/// Deterministic error classification. Never calls an LLM.
pub fn classify_error(
    expected: f64,
    tolerance_abs: f64,
    user_input: &str,
) -> (ErrorClass, Option<f64>) {
    let Some(answer) = parse_user_number(user_input, "") else {
        return (ErrorClass::BlankOrUnparseable, None);
    };
    let tol = tolerance_abs.max(1e-12);
    let err = (answer - expected).abs();
    if err <= tol + 1e-12 {
        return (ErrorClass::NoError, Some(answer));
    }
    let magnitude = expected.abs().max(1e-12);
    // Opposite sign with a magnitude close to the target.
    if answer != 0.0 && expected != 0.0 && answer.signum() != expected.signum() {
        let sign_tol = tol.max(magnitude * 0.03);
        if (answer + expected).abs() <= sign_tol {
            return (ErrorClass::SignFlip, Some(answer));
        }
    }
    // Unit conversion or order-of-magnitude slip.
    if answer != 0.0 && expected != 0.0 {
        let ratio = (answer / expected).abs();
        if UNIT_FACTORS.iter().any(|f| (ratio / f - 1.0).abs() <= 0.04) {
            return (ErrorClass::UnitOrMagnitude, Some(answer));
        }
    }
    // Just outside the tolerance band: likely rounding too early.
    if err <= tol * 2.5 + 1e-12 {
        return (ErrorClass::RoundingNearMiss, Some(answer));
    }
    if magnitude > 0.0 && err <= magnitude * 0.06 && err <= tol * 4.0 + 1e-12 {
        return (ErrorClass::RoundingNearMiss, Some(answer));
    }
    (ErrorClass::WrongFormulaOrComponent, Some(answer))
}

pub fn build_context(
    problem: &GeneratedProblem,
    checkpoint_index: usize,
    user_input: &str,
    trigger: TutorTrigger,
) -> Option<TutorContext> {
    let cp = problem.checkpoints.get(checkpoint_index)?;
    let step_index = cp.linked_step_index.min(problem.steps.len().saturating_sub(1));
    let step = problem.steps.get(step_index)?;
    let tol_abs = cp.tolerance_abs();
    let (error_class, _) = classify_error(cp.expected_value, tol_abs, user_input);
    Some(TutorContext {
        problem_prompt: problem.prompt_text.clone(),
        course: problem.course.clone(),
        archetype: problem.archetype_name.clone(),
        trigger,
        checkpoint_index,
        checkpoint_label: cp.label.clone(),
        checkpoint_symbol: cp.symbol.clone(),
        unit: cp.unit.clone(),
        expected_value: cp.expected_value,
        tolerance_pct: cp.tolerance_pct,
        tolerance_abs: tol_abs,
        user_answer: user_input.trim().to_string(),
        error_class,
        step_number: step_index + 1,
        step_heading: step.heading.clone(),
        step_explanation: step.explanation.clone(),
        step_formula: step.equations.join(" | "),
        checkpoint_hint: cp.hint.clone(),
    })
}

/// Instant deterministic hint, designed to guide without revealing the target.
pub fn deterministic_hint(ctx: &TutorContext) -> String {
    let symbol = if ctx.checkpoint_symbol.is_empty() {
        "this quantity"
    } else {
        ctx.checkpoint_symbol.as_str()
    };
    let unit_clause = if ctx.unit.is_empty() {
        String::new()
    } else {
        format!(" in {}", ctx.unit)
    };
    match ctx.error_class {
        ErrorClass::SignFlip => format!(
            "Sign check: your value for {} has the opposite sign of the convention in step {}. Decide which direction or moment orientation is positive, then re-apply that convention.",
            symbol, ctx.step_number
        ),
        ErrorClass::UnitOrMagnitude => format!(
            "Unit and magnitude check: your value for {} looks off by a familiar unit or order-of-magnitude factor. Convert every term before substituting, then confirm the result should be {}.",
            symbol, if unit_clause.is_empty() { "in the requested unit system".to_string() } else { unit_clause.trim().to_string() }
        ),
        ErrorClass::RoundingNearMiss => format!(
            "You are just outside the tolerance band for {}. Keep full precision through intermediate steps, round only the final value, and check its sign and units.",
            symbol
        ),
        ErrorClass::WrongFormulaOrComponent => format!(
            "Formula check: this checkpoint asks for {} ({}). Compare the quantity you calculated with step {} and check which component or section you substituted.",
            ctx.checkpoint_label, symbol, ctx.step_number
        ),
        ErrorClass::BlankOrUnparseable => format!(
            "Enter a numeric value for {}{} first. Then start from step {} and apply the equation shown there.",
            symbol, unit_clause, ctx.step_number
        ),
        ErrorClass::NoError => format!(
            "Your draft already fits the tolerance for {}. To be certain, explain why step {} produces this quantity, and check the sign and units.",
            symbol, ctx.step_number
        ),
    }
}

/// Deterministic reply used when the user asks a follow-up offline.
pub fn offline_followup(ctx: &TutorContext, question: &str) -> String {
    let q = question.trim();
    let prefix = if q.is_empty() {
        String::new()
    } else {
        format!("About your question (\"{}\"): ", truncate(q, 90))
    };
    format!(
        "{}I cannot reach the AI tutor right now. {} Step {} hint: {}",
        prefix,
        deterministic_hint(ctx),
        ctx.step_number,
        ctx.checkpoint_hint
    )
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

pub fn groq_available(cfg: &AppConfig) -> bool {
    let prov = cfg.assistant.provider.trim().to_ascii_lowercase();
    !prov.is_empty() && prov != "ollama" && !cfg.assistant.groq_api_key.trim().is_empty()
}

pub fn build_system_prompt() -> &'static str {
    "You are Miffy's Socratic engineering tutor. The numeric target, tolerance and steps were computed deterministically by Rust and are authoritative: never compute, change, verify or override the target value. Give a short 2-3 sentence coaching nudge with one guiding question and one conceptual pointer. Do NOT state the final numeric answer or the verified target unless REVEALED is true. If the student asks a follow-up, answer only about that specific step and keep it concise. Never use markdown headings or bullet lists."
}

pub fn build_user_prompt(ctx: &TutorContext, revealed: bool, follow_up: Option<&str>) -> String {
    let user_answer = if ctx.user_answer.is_empty() {
        "(blank)".to_string()
    } else {
        ctx.user_answer.clone()
    };
    let mut out = String::new();
    out.push_str("PROBLEM STATEMENT:\n");
    out.push_str(&ctx.problem_prompt);
    out.push_str("\n\nCOURSE / ARCHETYPE: ");
    out.push_str(&format!("{} / {}\n", ctx.course, ctx.archetype));
    out.push_str(&format!(
        "STEP {} — {}\n",
        ctx.step_number, ctx.step_heading
    ));
    out.push_str(&format!("CURRENT STEP FORMULA: {}\n", ctx.step_formula));
    out.push_str(&format!("STEP EXPLANATION: {}\n", ctx.step_explanation));
    out.push_str(&format!(
        "CHECKPOINT: {} ({}){}\n",
        ctx.checkpoint_label,
        ctx.checkpoint_symbol,
        if ctx.unit.is_empty() { String::new() } else { format!(" [{}]", ctx.unit) }
    ));
    out.push_str(&format!(
        "RUST-VERIFIED TARGET VALUE (authoritative, do not recalculate): {} {}\n",
        format_expected_value(ctx.expected_value),
        ctx.unit
    ));
    out.push_str(&format!(
        "TOLERANCE: ±{}% (or ±{} absolute)\n",
        ctx.tolerance_pct, ctx.tolerance_abs
    ));
    out.push_str(&format!("DETERMINISTIC ERROR CLASS: {}\n", ctx.error_class.label()));
    out.push_str(&format!("TRIGGER: {}\n", ctx.trigger.label()));
    out.push_str(&format!("USER SUBMITTED ANSWER: {}\n", user_answer));
    out.push_str(&format!("STEP HINT: {}\n", ctx.checkpoint_hint));
    out.push_str(&format!("REVEALED: {}\n", if revealed { "true" } else { "false" }));
    if let Some(q) = follow_up {
        out.push_str(&format!("STUDENT FOLLOW-UP QUESTION: {}\n", q.trim()));
    }
    out.push_str(
        "\nWrite 2-3 sentences of Socratic coaching: one guiding question and one conceptual pointer. Use only the Rust-verified context above. Do not state the verified numeric target or final answer unless REVEALED is true.",
    );
    out
}

pub fn request_coaching(
    cfg: &AppConfig,
    ctx: &TutorContext,
    revealed: bool,
    follow_up: Option<&str>,
) -> Result<String, String> {
    if !groq_available(cfg) {
        return Err("Groq is not configured".to_string());
    }
    let user_prompt = build_user_prompt(ctx, revealed, follow_up);
    let reply = call_notebook_groq(cfg, build_system_prompt(), &user_prompt)?;
    if reply.trim().is_empty() {
        Err("Empty tutor reply".to_string())
    } else {
        Ok(reply.trim().to_string())
    }
}

/// Deterministic reply used whenever Groq is unconfigured, rate-limited,
/// offline, or returns an error.
pub fn offline_reply(ctx: &TutorContext, follow_up: Option<&str>) -> TutorReply {
    let text = match follow_up {
        Some(q) if !q.trim().is_empty() => offline_followup(ctx, q),
        _ => deterministic_hint(ctx),
    };
    TutorReply {
        text,
        tag: "Offline Hint",
        offline: true,
        error_class: ctx.error_class,
    }
}

/// Complete tutor response with graceful deterministic fallback. This is the
/// single function used by both tests and the background Groq worker.
pub fn coaching_reply(
    cfg: &AppConfig,
    ctx: &TutorContext,
    revealed: bool,
    follow_up: Option<&str>,
) -> TutorReply {
    if !groq_available(cfg) {
        return offline_reply(ctx, follow_up);
    }
    match request_coaching(cfg, ctx, revealed, follow_up) {
        Ok(text) => TutorReply {
            text,
            tag: "Groq Tutor",
            offline: false,
            error_class: ctx.error_class,
        },
        Err(_) => offline_reply(ctx, follow_up),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notebook::engine::generators;

    fn beam_problem() -> GeneratedProblem {
        generators()[0].generate(1000, super::super::engine::UnitSystem::Si)
    }

    #[test]
    fn deterministic_error_classification_covers_sign_unit_and_near_miss() {
        // Target 117.72 with tolerance ±2% => ±2.3544.
        let expected = 117.72;
        let tol = expected * 0.02;
        assert_eq!(classify_error(expected, tol, "117.7").0, ErrorClass::NoError);
        assert_eq!(classify_error(expected, tol, "").0, ErrorClass::BlankOrUnparseable);
        assert_eq!(classify_error(expected, tol, "not a number").0, ErrorClass::BlankOrUnparseable);
        assert_eq!(classify_error(expected, tol, "-117.72").0, ErrorClass::SignFlip);
        assert_eq!(classify_error(expected, tol, "0.11772").0, ErrorClass::UnitOrMagnitude);
        assert_eq!(classify_error(expected, tol, "117720").0, ErrorClass::UnitOrMagnitude);
        assert_eq!(classify_error(expected, tol, "121").0, ErrorClass::RoundingNearMiss);
        assert_eq!(classify_error(expected, tol, "50").0, ErrorClass::WrongFormulaOrComponent);
        // Negative target with opposite sign.
        assert_eq!(classify_error(-27.6, 0.552, "27.6").0, ErrorClass::SignFlip);
        // Unit suffix and commas are stripped before parsing.
        assert_eq!(parse_user_number(" 1,200 kN ", "kN"), Some(1200.0));
        assert_eq!(parse_user_number("N_r = 84.96 N", "N"), Some(84.96));
    }

    #[test]
    fn context_and_prompt_carry_rust_target_error_class_and_no_spoiler_rule() {
        let problem = beam_problem();
        let cp = &problem.checkpoints[0];
        let ctx = build_context(&problem, 0, "-1", TutorTrigger::HintRequest).unwrap();
        assert_eq!(ctx.error_class, ErrorClass::WrongFormulaOrComponent);
        assert_eq!(ctx.expected_value, cp.expected_value);
        assert_eq!(ctx.step_number, cp.linked_step_index + 1);

        let hint = deterministic_hint(&ctx);
        assert!(hint.contains("Formula check") || hint.contains("Sign check"));
        let target = format_expected_value(cp.expected_value);
        assert!(!hint.contains(&target), "offline hint must not spoil the numeric target");

        let prompt = build_user_prompt(&ctx, false, None);
        assert!(prompt.contains(&problem.prompt_text));
        assert!(prompt.contains("RUST-VERIFIED TARGET VALUE"));
        assert!(prompt.contains(&target));
        assert!(prompt.contains("DETERMINISTIC ERROR CLASS:"));
        assert!(prompt.contains("USER SUBMITTED ANSWER: -1"));
        assert!(prompt.contains("REVEALED: false"));
        assert!(prompt.to_lowercase().contains("do not state the verified numeric target"));
        assert!(build_system_prompt().contains("never compute"));

        // Sign classification through the context builder.
        let sign_ctx = build_context(
            &problem,
            0,
            &format!("{}", -cp.expected_value),
            TutorTrigger::MissedCheckpoint,
        )
        .unwrap();
        assert_eq!(sign_ctx.error_class, ErrorClass::SignFlip);
    }

    #[test]
    fn offline_tutor_fallback_returns_deterministic_hint_with_offline_tag() {
        let problem = beam_problem();
        let cp = &problem.checkpoints[0];
        let ctx = build_context(
            &problem,
            0,
            &format!("{}", -cp.expected_value),
            TutorTrigger::MissedCheckpoint,
        )
        .unwrap();
        let cfg = AppConfig::default();
        assert!(!groq_available(&cfg));
        let reply = coaching_reply(&cfg, &ctx, false, None);
        assert!(reply.offline);
        assert_eq!(reply.tag, "Offline Hint");
        assert_eq!(reply.text, deterministic_hint(&ctx));
        assert_eq!(reply.error_class, ErrorClass::SignFlip);

        let follow = coaching_reply(&cfg, &ctx, false, Some("Why is the moment negative?"));
        assert!(follow.offline);
        assert_eq!(follow.tag, "Offline Hint");
        assert!(follow.text.contains("Why is the moment negative?"));
        assert!(!follow.text.contains(&format_expected_value(cp.expected_value)));

        // The pure offline reply helper produces the same non-blocking tag for
        // any Groq failure (timeout, rate limit, invalid key, empty reply).
        let reply2 = offline_reply(&ctx, Some("Which sign convention applies?"));
        assert_eq!(reply2.tag, "Offline Hint");
        assert!(reply2.offline);
        assert_eq!(reply2.error_class, ErrorClass::SignFlip);
        assert!(reply2.text.contains("Which sign convention applies?"));
        assert!(reply2.text.contains("Sign check"));

        // A configured provider (non-empty key, non-ollama) is detected without
        // making any network call in unit tests.
        let mut cfg2 = AppConfig::default();
        cfg2.assistant.provider = "groq".to_string();
        cfg2.assistant.groq_api_key = "test_key_not_used".to_string();
        assert!(groq_available(&cfg2));
        cfg2.assistant.provider = "ollama".to_string();
        assert!(!groq_available(&cfg2), "Ollama is not the Groq Socratic tutor path");
    }
}
