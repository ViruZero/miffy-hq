//! Thermodynamics — Steady-Flow Cross-Flow Heat Exchanger (Radiator Energy Balance).
//!
//! 4-step walkthrough: control volume schematic → first law energy balance →
//! temperature profile with ΔT_lm → sizing equation for the surface area A.

use super::engine::{rng_for, Checkpoint, GeneratedProblem, ProblemGenerator, SolutionStep, UnitSystem};
use super::mathsheet::{self, Sheet};
use super::svg::{self, Palette, DARK, LIGHT};
use super::svg_style;

pub struct HeatExchanger;

struct HeatGeom {
    m_h: f64,
    cp_h: f64,
    m_c: f64,
    cp_c: f64,
    t_hi: f64,
    t_ho: f64,
    t_ci: f64,
    t_co: f64,
    u: f64,
    f_corr: f64,
    /// Heat-transfer rate in display units (kW for SI, Btu/h for US).
    q_dot: f64,
    dt1: f64,
    dt2: f64,
    dt_lm: f64,
    area: f64,
    hot_fluid: &'static str,
    cold_fluid: &'static str,
    q_unit: &'static str,
    temp_unit: &'static str,
    u_unit: &'static str,
    area_unit: &'static str,
    cp_unit: &'static str,
    m_unit: &'static str,
}

fn dashed_rect(x: f64, y: f64, w: f64, h: f64, rx: f64, stroke: &str, sw: f64, dash: &str) -> String {
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-dasharray=\"{}\"/>\n",
        svg::fmt(x, 2),
        svg::fmt(y, 2),
        svg::fmt(w, 2),
        svg::fmt(h, 2),
        svg::fmt(rx, 2),
        stroke,
        svg::fmt(sw, 2),
        dash
    )
}

/// Shaded shell-and-tube cutaway: steel bonnets + bolted flanges, warm shell, cold inner tube.
fn shell_unit(x: f64, y: f64, w: f64, h: f64, p: &Palette) -> String {
    let d = svg_style::is_dark(p);
    let f = svg::fmt;
    let mut s = String::new();
    s.push_str(&format!(
        "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"5\" fill=\"#000000\" fill-opacity=\"{}\"/>\n",
        f(x + w / 2.0, 2), f(y + h + 6.0, 2), f(w * 0.44, 2), if d { 0.35 } else { 0.10 }
    ));
    let bx = x + 16.0;
    let bw = w - 32.0;
    s.push_str(&format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"url(#gHot)\" stroke=\"{}\" stroke-width=\"2\"/>\n",
        f(bx, 2), f(y, 2), f(bw, 2), f(h, 2), f((h * 0.36).min(20.0), 2), p.text
    ));
    s.push_str(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"1.8\" stroke-linecap=\"round\"/>\n",
        f(bx + h * 0.30, 2), f(y + h * 0.13, 2), f(bx + bw - h * 0.30, 2), f(y + h * 0.13, 2), if d { 0.28 } else { 0.55 }
    ));
    let ty = y + h * 0.56;
    let th = h * 0.32;
    let tx = bx + 8.0;
    let tw = bw - 16.0;
    s.push_str(&format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"#000000\" fill-opacity=\"0.16\" stroke=\"none\"/>\n",
        f(tx + 1.5, 2), f(ty + 2.0, 2), f(tw, 2), f(th, 2), f(th / 2.0, 2)
    ));
    s.push_str(&format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"url(#gCold)\" stroke=\"{}\" stroke-width=\"1.8\"/>\n",
        f(tx, 2), f(ty, 2), f(tw, 2), f(th, 2), f(th / 2.0, 2), p.text
    ));
    s.push_str(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#FFFFFF\" stroke-opacity=\"0.55\" stroke-width=\"1.4\" stroke-linecap=\"round\"/>\n",
        f(tx + th * 0.6, 2), f(ty + th * 0.28, 2), f(tx + tw - th * 0.6, 2), f(ty + th * 0.28, 2)
    ));
    for fx in [bx - 2.0, bx + bw - 8.0] {
        s.push_str(&format!(
            "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"{}\" rx=\"2.5\" fill=\"url(#gBeam)\" stroke=\"{}\" stroke-width=\"1.6\"/>\n",
            f(fx, 2), f(y - 4.0, 2), f(h + 8.0, 2), p.text
        ));
        for by in [y + 6.0, y + h * 0.5, y + h - 6.0] {
            s.push_str(&format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"2.1\" fill=\"{}\" fill-opacity=\"0.35\" stroke=\"{}\" stroke-width=\"1.1\"/>\n",
                f(fx + 5.0, 2), f(by, 2), p.text, p.text
            ));
        }
    }
    for ex in [x, x + w - 16.0] {
        s.push_str(&format!(
            "<rect x=\"{}\" y=\"{}\" width=\"16\" height=\"{}\" rx=\"7\" fill=\"url(#gBeam)\" stroke=\"{}\" stroke-width=\"1.8\"/>\n",
            f(ex, 2), f(y + h * 0.14, 2), f(h * 0.72, 2), p.text
        ));
        s.push_str(&format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"1.3\" stroke-linecap=\"round\"/>\n",
            f(ex + 5.0, 2), f(y + h * 0.24, 2), f(ex + 5.0, 2), f(y + h * 0.76, 2), if d { 0.30 } else { 0.75 }
        ));
    }
    s
}

/// Shaded stream duct with a warm/cold gradient and top highlight.
fn duct(x: f64, y: f64, w: f64, h: f64, grad: &str, p: &Palette) -> String {
    let d = svg_style::is_dark(p);
    let f = svg::fmt;
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"#000000\" fill-opacity=\"{}\"/>\n\
         <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"url(#{})\" stroke=\"{}\" stroke-width=\"2\"/>\n\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"1.6\" stroke-linecap=\"round\"/>\n",
        f(x + 1.5, 2), f(y + 2.5, 2), f(w, 2), f(h, 2), f(h / 2.0, 2), if d { 0.35 } else { 0.14 },
        f(x, 2), f(y, 2), f(w, 2), f(h, 2), f(h / 2.0, 2), grad, p.text,
        f(x + h * 0.45, 2), f(y + h * 0.28, 2), f(x + w - h * 0.45, 2), f(y + h * 0.28, 2), if d { 0.32 } else { 0.60 }
    )
}

/// Soft-shadowed panel card with a colored accent border.
fn card(x: f64, y: f64, w: f64, h: f64, accent: &str, p: &Palette) -> String {
    let d = svg_style::is_dark(p);
    let f = svg::fmt;
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"12\" fill=\"#000000\" fill-opacity=\"{}\"/>\n\
         <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"12\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.8\"/>\n",
        f(x + 2.0, 2), f(y + 3.0, 2), f(w, 2), f(h, 2), if d { 0.32 } else { 0.10 },
        f(x, 2), f(y, 2), f(w, 2), f(h, 2), svg_style::panel(p), accent
    )
}

/// Vertical double-arrow bracket used for ΔT_1 / ΔT_2 dimensioning.
fn bracket_v(x: f64, y1: f64, y2: f64, p: &Palette) -> String {
    let col = svg_style::cad(p);
    let f = svg::fmt;
    let (top, bot) = if y1 <= y2 { (y1, y2) } else { (y2, y1) };
    let mut s = String::new();
    for y in [top, bot] {
        s.push_str(&format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>\n",
            f(x - 4.0, 2), f(y, 2), f(x + 4.0, 2), f(y, 2), col
        ));
    }
    if bot - top < 16.0 {
        s.push_str(&svg::line(x, top, x, bot, col, 1.8));
        return s;
    }
    let head = 5.5;
    let hh = 3.2;
    s.push_str(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>\n",
        f(x, 2), f(top + head * 0.6, 2), f(x, 2), f(bot - head * 0.6, 2), col
    ));
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\"/>\n",
        f(x, 2), f(top, 2), f(x - hh, 2), f(top + head, 2), f(x + hh, 2), f(top + head, 2), col
    ));
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\"/>\n",
        f(x, 2), f(bot, 2), f(x - hh, 2), f(bot - head, 2), f(x + hh, 2), f(bot - head, 2), col
    ));
    s
}

/// Clean setup diagram: sleek shell-and-tube cutaway with streams and givens (no spoilers).
fn render_setup_svg(g: &HeatGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    let f = svg::fmt;
    let (bx, by, bw, bh) = (122.0, 66.0, 306.0, 112.0);
    let hot_y = by + bh * 0.22;
    let cold_y = by + bh * 0.72;

    s.push_str(&svg::text(14.0, 19.0, 11.5, 600, p.muted, "start", "Cross-flow heat exchanger · steady flow, no work"));
    s.push_str(&svg::text(14.0, 40.0, 11.0, 600, p.muted, "start", &format!(
        "Hot ({}): ṁ_h = {} {} · c_p = {} {}",
        g.hot_fluid, f(g.m_h, 2), g.m_unit, f(g.cp_h, 2), g.cp_unit
    )));

    // Shaded shell-and-tube cutaway.
    s.push_str(&shell_unit(bx, by, bw, bh, p));

    // Hot stream (left → right) and cold stream (right → left through the inner tube).
    s.push_str(&svg_style::arrow_h(hot_y, 36.0, bx, svg_style::CRIMSON, 2.8, 5.5, 11.0));
    s.push_str(&svg_style::arrow_h(hot_y, bx + bw, 530.0, svg_style::CRIMSON, 2.8, 5.5, 11.0));
    s.push_str(&svg_style::arrow_h(cold_y, 530.0, bx + bw, svg_style::STEEL_BLUE, 2.8, 5.5, 11.0));
    s.push_str(&svg_style::arrow_h(cold_y, bx, 36.0, svg_style::STEEL_BLUE, 2.8, 5.5, 11.0));

    // Heat transfer from the hot shell to the cold tube.
    s.push_str(&svg_style::arrow_v(280.0, 101.0, 125.0, svg_style::CRIMSON, 2.6, 4.5, 9.0));
    s.push_str(&svg_style::panel_rect(286.0, 96.0, 56.0, 28.0, p));
    s.push_str(&svg::text(314.0, 115.5, 11.5, 800, svg_style::CRIMSON, "middle", "Q_dot"));

    // Stream temperatures (T_c,out stays unknown in the clean setup).
    s.push_str(&svg::text(14.0, 60.0, 12.5, 700, p.ink, "start", &format!("T_h,in = {} {}", f(g.t_hi, 0), g.temp_unit)));
    s.push_str(&svg::text(546.0, 60.0, 12.5, 700, p.ink, "end", &format!("T_h,out = {} {}", f(g.t_ho, 0), g.temp_unit)));
    s.push_str(&svg::text(14.0, 176.0, 12.5, 700, p.ink, "start", "T_c,out = ?"));
    s.push_str(&svg::text(546.0, 176.0, 12.5, 700, p.ink, "end", &format!("T_c,in = {} {}", f(g.t_ci, 0), g.temp_unit)));

    // Cold stream info, overall data and task summary.
    s.push_str(&svg::text(14.0, 209.0, 11.0, 600, p.muted, "start", &format!(
        "Cold ({}): ṁ_c = {} {} · c_p = {} {}",
        g.cold_fluid, f(g.m_c, 2), g.m_unit, f(g.cp_c, 2), g.cp_unit
    )));
    s.push_str(&svg::line(14.0, 222.0, 546.0, 222.0, p.border, 1.2));
    s.push_str(&svg::text(280.0, 243.0, 12.5, 700, p.ink, "middle", &format!(
        "Overall U = {} {} · correction factor F = {}",
        f(g.u, 2), g.u_unit, f(g.f_corr, 2)
    )));
    s.push_str(&svg::text(280.0, 263.0, 12.0, 700, p.ink, "middle", "Find: Q_dot, T_c,out, ΔT_lm, and the required area A"));
    s.push_str(svg::end());
    s
}

/// Step 1: control volume around the exchanger with both shaded streams and Q_dot.
fn render_cv_svg(g: &HeatGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    let f = svg::fmt;
    s.push_str(&svg::text(14.0, 18.0, 11.5, 700, p.ink, "start", "Control volume (dashed): steady flow, no work, ΔKE ≈ ΔPE ≈ 0"));

    // Faint control-volume tint + dashed boundary drawn under the equipment.
    s.push_str(&format!(
        "<rect x=\"112\" y=\"40\" width=\"336\" height=\"192\" rx=\"16\" fill=\"{}\" fill-opacity=\"0.05\" stroke=\"none\"/>\n",
        p.amber
    ));
    s.push_str(&dashed_rect(112.0, 40.0, 336.0, 192.0, 16.0, p.amber, 2.2, "8 6"));

    // Stream labels inside the CV.
    s.push_str(&svg::text(152.0, 58.0, 11.5, 700, p.ink, "start", &format!(
        "Hot: T_h,in = {} {} → T_h,out = {} {}",
        f(g.t_hi, 0), g.temp_unit, f(g.t_ho, 0), g.temp_unit
    )));
    s.push_str(&svg::text(152.0, 218.0, 11.5, 700, p.ink, "start", &format!(
        "Cold: T_c,in = {} {} → T_c,out = ?", f(g.t_ci, 0), g.temp_unit
    )));

    // Shaded warm/cold ducts.
    s.push_str(&duct(164.0, 66.0, 232.0, 36.0, "gHot", p));
    s.push_str(&duct(164.0, 160.0, 232.0, 36.0, "gCold", p));

    // Streams crossing the control-volume boundary.
    s.push_str(&svg_style::arrow_h(84.0, 40.0, 164.0, svg_style::CRIMSON, 2.8, 5.5, 11.0));
    s.push_str(&svg_style::arrow_h(84.0, 396.0, 520.0, svg_style::CRIMSON, 2.8, 5.5, 11.0));
    s.push_str(&svg_style::arrow_h(178.0, 520.0, 396.0, svg_style::STEEL_BLUE, 2.8, 5.5, 11.0));
    s.push_str(&svg_style::arrow_h(178.0, 164.0, 40.0, svg_style::STEEL_BLUE, 2.8, 5.5, 11.0));
    s.push_str(&svg::text(34.0, 72.0, 10.5, 700, p.muted, "start", "Hot in"));
    s.push_str(&svg::text(526.0, 72.0, 10.5, 700, p.muted, "end", "Hot out"));
    s.push_str(&svg::text(34.0, 199.0, 10.5, 700, p.muted, "start", "Cold out"));
    s.push_str(&svg::text(526.0, 199.0, 10.5, 700, p.muted, "end", "Cold in"));

    // Heat transfer from the hot stream to the cold stream.
    s.push_str(&svg_style::arrow_v(280.0, 106.0, 154.0, svg_style::CRIMSON, 2.8, 5.5, 10.0));
    s.push_str(&svg_style::panel_rect(290.0, 117.0, 52.0, 24.0, p));
    s.push_str(&svg::text(316.0, 134.0, 12.0, 800, svg_style::CRIMSON, "middle", "Q_dot"));

    s.push_str(&svg::text(280.0, 250.0, 10.8, 700, p.ink, "middle", "First law: Q_dot = ṁ_h·c_p,h·(T_h,in − T_h,out)"));
    s.push_str(&svg::text(280.0, 271.0, 10.8, 700, p.ink, "middle", "= ṁ_c·c_p,c·(T_c,out − T_c,in)"));
    s.push_str(svg::end());
    s
}

/// Step 2: first law energy balance cards (hot side Q_dot, cold side T_c,out).
fn render_balance_svg(g: &HeatGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    let f = svg::fmt;
    let us = g.q_unit == "Btu/h";
    s.push_str(&svg::text(14.0, 20.0, 11.5, 600, p.muted, "start", "First law energy balance on the two streams"));
    s.push_str(&svg::text(280.0, 39.0, 12.0, 700, p.ink, "middle", "Energy in = Energy out:   Q_dot,hot = Q_dot,cold"));

    // Hot card (full width rows: heading + properties, temperatures + formula, substitution + result).
    let hot_y = 46.0;
    s.push_str(&card(6.0, hot_y, 548.0, 88.0, svg_style::CRIMSON, p));
    s.push_str(&format!(
        "<circle cx=\"28\" cy=\"{}\" r=\"5\" fill=\"{}\"/>\n",
        f(hot_y + 14.0, 2), svg_style::CRIMSON
    ));
    s.push_str(&svg::text(40.0, hot_y + 20.0, 12.5, 700, p.ink, "start", "Hot stream releases heat"));
    s.push_str(&svg::text(542.0, hot_y + 20.0, 10.5, 600, p.muted, "end", &format!(
        "ṁ_h = {} {} · c_p = {} {}",
        f(g.m_h, 2), g.m_unit, f(g.cp_h, 2), g.cp_unit
    )));
    s.push_str(&svg::text(18.0, hot_y + 43.0, 11.0, 700, p.ink, "start", &format!(
        "T_h,in = {} {} → T_h,out = {} {}",
        f(g.t_hi, 0), g.temp_unit, f(g.t_ho, 0), g.temp_unit
    )));
    s.push_str(&svg::text(542.0, hot_y + 43.0, 10.0, 600, p.muted, "end", "Q_dot = ṁ_h·c_p,h·(T_h,in − T_h,out)"));
    let hot_sub = if us {
        format!("= {}·{}·({} − {})·3600", f(g.m_h, 2), f(g.cp_h, 2), f(g.t_hi, 0), f(g.t_ho, 0))
    } else {
        format!("= {}·{}·({} − {})", f(g.m_h, 2), f(g.cp_h, 2), f(g.t_hi, 0), f(g.t_ho, 0))
    };
    s.push_str(&svg::text(18.0, hot_y + 71.0, 11.0, 700, p.ink, "start", &hot_sub));
    s.push_str(&format!(
        "<rect x=\"336\" y=\"{}\" width=\"206\" height=\"30\" rx=\"8\" fill=\"{}\" fill-opacity=\"0.13\" stroke=\"{}\" stroke-width=\"1.3\"/>\n",
        f(hot_y + 51.0, 2), svg_style::CRIMSON, svg_style::CRIMSON
    ));
    s.push_str(&svg::text(348.0, hot_y + 70.0, 14.0, 700, p.ink, "start", &format!("= {} {}", f(g.q_dot, 2), g.q_unit)));
    s.push_str(&svg::text(530.0, hot_y + 70.0, 10.5, 800, svg_style::CRIMSON, "end", "Q_dot"));

    // Cold card.
    let cold_y = 156.0;
    s.push_str(&card(6.0, cold_y, 548.0, 88.0, svg_style::STEEL_BLUE, p));
    s.push_str(&format!(
        "<circle cx=\"28\" cy=\"{}\" r=\"5\" fill=\"{}\"/>\n",
        f(cold_y + 14.0, 2), svg_style::STEEL_BLUE
    ));
    s.push_str(&svg::text(40.0, cold_y + 20.0, 12.5, 700, p.ink, "start", "Cold stream absorbs heat"));
    s.push_str(&svg::text(542.0, cold_y + 20.0, 10.5, 600, p.muted, "end", &format!(
        "ṁ_c = {} {} · c_p = {} {}",
        f(g.m_c, 2), g.m_unit, f(g.cp_c, 2), g.cp_unit
    )));
    s.push_str(&svg::text(18.0, cold_y + 43.0, 11.0, 700, p.ink, "start", &format!(
        "T_c,in = {} {} → T_c,out = ?", f(g.t_ci, 0), g.temp_unit
    )));
    let cold_formula = if us {
        "T_c,out = T_c,in + Q_dot/(3600·ṁ_c·c_p,c)"
    } else {
        "T_c,out = T_c,in + Q_dot/(ṁ_c·c_p,c)"
    };
    s.push_str(&svg::text(542.0, cold_y + 43.0, 10.0, 600, p.muted, "end", cold_formula));
    let cold_sub = if us {
        format!("= {} + {}/(3600·{}·{})", f(g.t_ci, 0), f(g.q_dot, 2), f(g.m_c, 2), f(g.cp_c, 2))
    } else {
        format!("= {} + {}/({}·{})", f(g.t_ci, 0), f(g.q_dot, 2), f(g.m_c, 2), f(g.cp_c, 2))
    };
    s.push_str(&svg::text(18.0, cold_y + 71.0, 11.0, 700, p.ink, "start", &cold_sub));
    s.push_str(&format!(
        "<rect x=\"336\" y=\"{}\" width=\"206\" height=\"30\" rx=\"8\" fill=\"{}\" fill-opacity=\"0.15\" stroke=\"{}\" stroke-width=\"1.3\"/>\n",
        f(cold_y + 51.0, 2), svg_style::STEEL_BLUE, svg_style::STEEL_BLUE
    ));
    s.push_str(&svg::text(348.0, cold_y + 70.0, 14.0, 700, p.ink, "start", &format!("= {} {}", f(g.t_co, 2), g.temp_unit)));
    s.push_str(&svg::text(530.0, cold_y + 70.0, 10.5, 800, svg_style::STEEL_BLUE, "end", "T_c,out"));

    // Heat-link badge between the cards.
    s.push_str(&format!(
        "<circle cx=\"280\" cy=\"145\" r=\"11\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.4\"/>\n",
        p.amber, p.text
    ));
    s.push_str(&svg::text(280.0, 149.5, 11.0, 800, if svg_style::is_dark(p) { "#141923" } else { "#2B2620" }, "middle", "Q"));

    s.push_str(&svg::text(280.0, 264.0, 11.5, 700, p.ink, "middle", &format!(
        "Check: T_h,out = {} {} > T_c,out = {} {}  →  no temperature cross",
        f(g.t_ho, 0), g.temp_unit, f(g.t_co, 2), g.temp_unit
    )));
    s.push_str(svg::end());
    s
}

/// Step 3: counter-flow temperature profile with shaded gap, ΔT brackets and ΔT_lm band.
fn render_profile_svg(g: &HeatGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    let f = svg::fmt;
    let cad = svg_style::cad(p);
    let (x0, x1, y_top, y_bot) = (78.0, 468.0, 118.0, 178.0);

    s.push_str(&svg::text(14.0, 19.0, 11.5, 600, p.muted, "start", "Temperature profile — counter-flow end differences"));
    s.push_str(&svg::text(14.0, 38.0, 11.5, 600, p.muted, "start", "(F-corrected LMTD for cross-flow)"));

    // ΔT callout chips.
    for (cx, label) in [
        (14.0, format!("ΔT_1 = {} {}", f(g.dt1, 2), g.temp_unit)),
        (356.0, format!("ΔT_2 = {} {}", f(g.dt2, 2), g.temp_unit)),
    ] {
        s.push_str(&svg_style::panel_rect(cx, 46.0, 190.0, 28.0, p));
        s.push_str(&format!(
            "<rect x=\"{}\" y=\"53\" width=\"4\" height=\"14\" rx=\"2\" fill=\"{}\"/>\n",
            f(cx + 8.0, 2), cad
        ));
        s.push_str(&svg::text(cx + 18.0, 65.0, 12.0, 700, p.ink, "start", &label));
    }
    s.push_str(&svg::text(x0, 92.0, 11.0, 700, p.ink, "start", &format!("T [{}]", g.temp_unit)));

    let lo = g.t_ci.min(g.t_co).min(g.t_ho).min(g.t_hi);
    let hi = g.t_ci.max(g.t_co).max(g.t_ho).max(g.t_hi);
    let pad = ((hi - lo) * 0.24).max(8.0);
    let t_min = lo - pad;
    let t_max = hi + pad;
    let yt = |t: f64| y_bot - (t - t_min) / (t_max - t_min) * (y_bot - y_top);

    // Grid + y tick labels.
    for k in 0..=3 {
        let tv = t_min + (t_max - t_min) * k as f64 / 3.0;
        let y = yt(tv);
        s.push_str(&svg::dashed(x0, y, x1, y, p.border, 1.0, "3 4"));
        s.push_str(&svg::text(x0 - 8.0, y + 3.5, 10.5, 600, p.muted, "end", &f(tv, 0)));
    }

    let (y_hi, y_ho, y_co, y_ci) = (yt(g.t_hi), yt(g.t_ho), yt(g.t_co), yt(g.t_ci));
    // Shaded gap between the two stream lines.
    s.push_str(&svg::polygon_opacity(&[(x0, y_hi), (x1, y_ho), (x1, y_ci), (x0, y_co)], p.amber, 0.09));

    // Axes with arrowheads.
    s.push_str(&svg::line(x0, y_top - 4.0, x0, y_bot, cad, 1.6));
    s.push_str(&svg::line(x0, y_bot, x1 + 12.0, y_bot, cad, 1.6));
    s.push_str(&svg::polygon(&[(x0, y_top - 10.0), (x0 - 3.6, y_top - 2.5), (x0 + 3.6, y_top - 2.5)], cad));
    s.push_str(&svg::polygon(&[(x1 + 16.0, y_bot), (x1 + 8.5, y_bot - 3.6), (x1 + 8.5, y_bot + 3.6)], cad));
    s.push_str(&svg::text(x0, y_bot + 16.0, 10.5, 600, p.muted, "start", "0"));
    s.push_str(&svg::text(x1 + 4.0, y_bot + 16.0, 10.5, 600, p.muted, "start", "L"));

    // Hot line (crimson) and cold line (steel blue) with soft glow.
    s.push_str(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-opacity=\"0.16\" stroke-width=\"9\" stroke-linecap=\"round\"/>\n",
        f(x0, 2), f(y_hi, 2), f(x1, 2), f(y_ho, 2), svg_style::CRIMSON
    ));
    s.push_str(&svg::line(x0, y_hi, x1, y_ho, svg_style::CRIMSON, 3.2));
    s.push_str(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-opacity=\"0.16\" stroke-width=\"9\" stroke-linecap=\"round\"/>\n",
        f(x0, 2), f(y_co, 2), f(x1, 2), f(y_ci, 2), svg_style::STEEL_BLUE
    ));
    s.push_str(&svg::line(x0, y_co, x1, y_ci, svg_style::STEEL_BLUE, 3.2));
    for (cx, cy, col) in [
        (x0, y_hi, svg_style::CRIMSON),
        (x1, y_ho, svg_style::CRIMSON),
        (x0, y_co, svg_style::STEEL_BLUE),
        (x1, y_ci, svg_style::STEEL_BLUE),
    ] {
        s.push_str(&format!(
            "<circle cx=\"{}\" cy=\"{}\" r=\"3.6\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.4\"/>\n",
            f(cx, 2), f(cy, 2), col, p.bg
        ));
    }

    // End-difference dimension brackets.
    s.push_str(&bracket_v(x0 + 7.0, y_hi, y_co, p));
    s.push_str(&bracket_v(x1 - 7.0, y_ho, y_ci, p));

    // Endpoint labels.
    s.push_str(&svg::text_halo(x0 + 10.0, y_hi - 8.0, 11.5, 700, p.ink, p.bg, "start", &format!("T_h,in = {} {}", f(g.t_hi, 0), g.temp_unit)));
    s.push_str(&svg::text_halo(x1 - 10.0, y_ho - 8.0, 11.5, 700, p.ink, p.bg, "end", &format!("T_h,out = {} {}", f(g.t_ho, 0), g.temp_unit)));
    s.push_str(&svg::text_halo(x0 + 10.0, y_co + 17.0, 11.5, 700, p.ink, p.bg, "start", &format!("T_c,out = {} {}", f(g.t_co, 2), g.temp_unit)));
    s.push_str(&svg::text_halo(x1 - 10.0, y_ci + 17.0, 11.5, 700, p.ink, p.bg, "end", &format!("T_c,in = {} {}", f(g.t_ci, 0), g.temp_unit)));

    // Result band with the exact ΔT_lm formula.
    s.push_str(&format!(
        "<rect x=\"14\" y=\"204\" width=\"532\" height=\"32\" rx=\"10\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.6\"/>\n         <rect x=\"14\" y=\"204\" width=\"6\" height=\"32\" rx=\"3\" fill=\"{}\"/>\n",
        svg_style::panel(p), p.amber, p.amber
    ));
    s.push_str(&svg::text(286.0, 225.5, 12.5, 700, p.ink, "middle", &format!(
        "ΔT_lm = (ΔT_1 − ΔT_2) / ln(ΔT_1/ΔT_2) = {} {}",
        f(g.dt_lm, 2), g.temp_unit
    )));
    s.push_str(&svg::text(280.0, 254.0, 10.5, 600, p.muted, "middle", "Counter-flow: ΔT is widest where hot enters;"));
    s.push_str(&svg::text(280.0, 274.0, 10.5, 600, p.muted, "middle", "both end differences stay positive (no cross)."));
    s.push_str(svg::end());
    s
}

/// Step 4: compact exchanger sketch + rate equation card solved for the area A.
fn render_sizing_svg(g: &HeatGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    let f = svg::fmt;
    s.push_str(&svg::text(20.0, 20.0, 12.0, 700, p.muted, "start", "Sizing the heat-transfer surface"));

    // Compact shaded exchanger sketch with area dimension.
    let (sx, sy, sw, sh) = (150.0, 36.0, 260.0, 54.0);
    s.push_str(&shell_unit(sx, sy, sw, sh, p));
    let hot_y = sy + sh * 0.22;
    let cold_y = sy + sh * 0.72;
    s.push_str(&svg_style::arrow_h(hot_y, 118.0, sx, svg_style::CRIMSON, 2.4, 4.2, 9.0));
    s.push_str(&svg_style::arrow_h(hot_y, sx + sw, 442.0, svg_style::CRIMSON, 2.4, 4.2, 9.0));
    s.push_str(&svg_style::arrow_h(cold_y, 442.0, sx + sw, svg_style::STEEL_BLUE, 2.4, 4.2, 9.0));
    s.push_str(&svg_style::arrow_h(cold_y, sx, 118.0, svg_style::STEEL_BLUE, 2.4, 4.2, 9.0));
    s.push_str(&svg_style::dim_h(sx, sx + sw, 116.0, "Surface area A", p));

    // Rate equation, substitution, and highlighted area result.
    s.push_str(&svg::text(280.0, 152.0, 12.5, 700, p.ink, "middle", "Rate equation:  A = Q_dot / (U · F · ΔT_lm)"));
    s.push_str(&svg::text(
        280.0,
        178.0,
        13.0,
        600,
        p.text,
        "middle",
        &format!(
            "A = {} / ({} · {} · {})",
            f(g.q_dot, 2), f(g.u, 2), f(g.f_corr, 2), f(g.dt_lm, 2)
        ),
    ));
    s.push_str(&format!(
        "<rect x=\"140\" y=\"196\" width=\"280\" height=\"44\" rx=\"11\" fill=\"{}\" fill-opacity=\"0.20\" stroke=\"{}\" stroke-width=\"1.8\"/>\n",
        p.amber, p.amber
    ));
    s.push_str(&svg::text(280.0, 224.5, 17.0, 700, p.ink, "middle", &format!("A = {} {}", f(g.area, 2), g.area_unit)));

    let note = if g.q_unit == "Btu/h" {
        "Q_dot [Btu/h], U [Btu/(h·ft²·°F)], ΔT_lm [°F] → A [ft²]"
    } else {
        "Q_dot [kW], U [kW/(m²·K)], ΔT_lm [K] → A [m²]"
    };
    s.push_str(&svg::text(280.0, 268.0, 11.0, 600, p.muted, "middle", note));
    s.push_str(svg::end());
    s
}

/// Four handwritten engineering-pad math sheets (one per step), rendered for both themes.
fn math_sheets(g: &HeatGeom) -> Vec<Sheet> {
    let f = svg::fmt;
    let us = g.q_unit == "Btu/h";

    let sheet1 = Sheet::new("1) Control Volume — Overall Energy Balance")
        .eq("Q_{dot} = ṁ_h · c_{p,h} · \\paren{T_{h,in} − T_{h,out}}")
        .eq("Q_{dot} = ṁ_c · c_{p,c} · \\paren{T_{c,out} − T_{c,in}}")
        .eq("\\text{Balance: } \\hl{Q_{dot,hot} = Q_{dot,cold}}")
        .eq("T_{c,out} − T_{c,in} = \\frac{ṁ_h · c_{p,h}}{ṁ_c · c_{p,c}} · \\paren{T_{h,in} − T_{h,out}}");

    let hot_sub = if us {
        format!(
            "= {}·{}·({} − {})·3600 = \\hl{{{} {}}}",
            f(g.m_h, 2), f(g.cp_h, 2), f(g.t_hi, 0), f(g.t_ho, 0), f(g.q_dot, 2), g.q_unit
        )
    } else {
        format!(
            "= {}·{}·({} − {}) = \\hl{{{} {}}}",
            f(g.m_h, 2), f(g.cp_h, 2), f(g.t_hi, 0), f(g.t_ho, 0), f(g.q_dot, 2), g.q_unit
        )
    };
    let tco_eq = if us {
        format!(
            "T_{{c,out}} = T_{{c,in}} + \\frac{{Q_{{dot}}}}{{3600 · ṁ_c · c_{{p,c}}}} = \\hl{{{} {}}}",
            f(g.t_co, 2), g.temp_unit
        )
    } else {
        format!(
            "T_{{c,out}} = T_{{c,in}} + \\frac{{Q_{{dot}}}}{{ṁ_c · c_{{p,c}}}} = \\hl{{{} {}}}",
            f(g.t_co, 2), g.temp_unit
        )
    };
    let sheet2 = Sheet::new("2) Energy Balance — Heat Rate & Outlet Temp")
        .eq("Q_{dot} = ṁ_h · c_{p,h} · \\paren{T_{h,in} − T_{h,out}}")
        .eq(&hot_sub)
        .eq(&tco_eq)
        .note(&format!(
            "Check: T_{{h,out}} = {} {} > T_{{c,out}} = {} {} → no cross",
            f(g.t_ho, 0), g.temp_unit, f(g.t_co, 2), g.temp_unit
        ));

    let d1 = f(g.dt1, 2);
    let d2 = f(g.dt2, 2);
    let dlm = f(g.dt_lm, 2);
    let sheet3 = Sheet::new("3) Log-Mean Temperature Difference ΔT_{lm}")
        .eq(&format!(
            "ΔT_1 = T_{{h,in}} − T_{{c,out}} = {} − {} = \\hl{{{} {}}}",
            f(g.t_hi, 0), f(g.t_co, 2), d1, g.temp_unit
        ))
        .eq(&format!(
            "ΔT_2 = T_{{h,out}} − T_{{c,in}} = {} − {} = \\hl{{{} {}}}",
            f(g.t_ho, 0), f(g.t_ci, 0), d2, g.temp_unit
        ))
        .eq(&format!(
            "ΔT_{{lm}} = \\frac{{ΔT_1 − ΔT_2}}{{ln\\paren{{ΔT_1 / ΔT_2}}}} = \\hl{{{} {}}}",
            dlm, g.temp_unit
        ))
        .eq(&format!(
            "\\frac{{{d1} − {d2}}}{{ln\\paren{{{d1} / {d2}}}}} = \\hl{{{dlm} {unit}}}",
            unit = g.temp_unit
        ));

    let unit_note = if us {
        "\\text{Use } Q_{dot} [Btu/h], U [Btu/(h·ft²·°F)], ΔT_{lm} [°F] → A [ft²]"
    } else {
        "\\text{Use } Q_{dot} [kW], U [kW/(m²·K)], ΔT_{lm} [K] → A [m²]"
    };
    let area_line = format!(
        "A = \\frac{{Q_{{dot}}}}{{U · F · ΔT_{{lm}}}} = \\frac{{{q}}}{{{u} · {fc} · {dt}}}",
        q = f(g.q_dot, 2), u = f(g.u, 2), fc = f(g.f_corr, 2), dt = f(g.dt_lm, 2)
    );
    let sheet4 = Sheet::new("4) Sizing — Rate Equation & Area")
        .eq("Q_{dot} = U · A · F · ΔT_{lm}")
        .eq(&area_line)
        .eq(&format!("A = \\hl{{{} {}}}", f(g.area, 2), g.area_unit))
        .note(unit_note);

    vec![sheet1, sheet2, sheet3, sheet4]
}

impl ProblemGenerator for HeatExchanger {
    fn course(&self) -> &'static str {
        "Thermodynamics"
    }

    fn archetype_id(&self) -> &'static str {
        "thermo.heat_exchanger"
    }

    fn archetype_name(&self) -> &'static str {
        "Cross-Flow Heat Exchanger (Radiator)"
    }

    fn short_name(&self) -> &'static str {
        "Heat Exchanger"
    }

    fn generate(&self, seed: u64, unit_system: UnitSystem) -> GeneratedProblem {
        let mut rng = rng_for(seed, self.archetype_id());
        let us = unit_system.is_us();
        let (q_unit, temp_unit, u_unit, area_unit, cp_unit, m_unit) = if us {
            ("Btu/h", "°F", "Btu/(h·ft²·°F)", "ft²", "Btu/(lb·°F)", "lb/s")
        } else {
            ("kW", "°C", "kW/(m²·K)", "m²", "kJ/(kg·K)", "kg/s")
        };

        let (m_h, cp_h, hot_fluid, m_c, cp_c, cold_fluid, t_ci, u, t_hi_pool, drop_pool, fallback) = if us {
            let hot_water = rng.next_u64() & 1 == 0;
            let cold_water = rng.next_u64() & 1 == 0;
            (
                rng.pick_copied(&[0.8, 1.0, 1.2, 1.5, 1.8, 2.0][..]),
                if hot_water { 1.0 } else { 0.48 },
                if hot_water { "Water" } else { "Oil" },
                rng.pick_copied(&[1.0, 1.2, 1.5, 1.8, 2.0, 2.5][..]),
                if cold_water { 1.0 } else { 0.86 },
                if cold_water { "Water" } else { "Glycol" },
                rng.pick_copied(&[60.0, 65.0, 70.0, 75.0, 80.0, 90.0][..]),
                rng.pick_copied(&[160.0, 200.0, 240.0, 280.0, 320.0, 360.0, 400.0, 440.0][..]),
                &[180.0, 200.0, 220.0, 240.0, 260.0][..],
                &[30.0, 35.0, 40.0, 45.0, 50.0, 60.0][..],
                (260.0, 30.0),
            )
        } else {
            let hot_water = rng.next_u64() & 1 == 0;
            let cold_water = rng.next_u64() & 1 == 0;
            (
                rng.pick_copied(&[0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0][..]),
                if hot_water { 4.18 } else { 2.0 },
                if hot_water { "Water" } else { "Oil" },
                rng.pick_copied(&[0.5, 0.6, 0.8, 1.0, 1.2][..]),
                if cold_water { 4.18 } else { 3.6 },
                if cold_water { "Water" } else { "Glycol" },
                rng.pick_copied(&[10.0, 12.0, 15.0, 18.0, 20.0, 25.0][..]),
                rng.pick_copied(&[0.9, 1.1, 1.3, 1.6, 1.9, 2.2, 2.5][..]),
                &[80.0, 90.0, 100.0, 110.0, 120.0][..],
                &[15.0, 20.0, 25.0, 30.0][..],
                (120.0, 15.0),
            )
        };
        let f_corr = rng.pick_copied(&[0.85, 0.88, 0.90, 0.92, 0.94, 0.96][..]);

        // Heat rate in display units (kW for SI, Btu/h for US) and cold outlet.
        let q_from = |_t_hi: f64, drop: f64| -> f64 {
            if us {
                m_h * cp_h * drop * 3600.0
            } else {
                m_h * cp_h * drop
            }
        };
        let cold_out = |q: f64| -> f64 {
            if us {
                t_ci + q / (3600.0 * m_c * cp_c)
            } else {
                t_ci + q / (m_c * cp_c)
            }
        };
        let mut t_hi = rng.pick_copied(t_hi_pool);
        let mut drop = rng.pick_copied(drop_pool);
        let mut t_ho = t_hi - drop;
        let mut q_dot = q_from(t_hi, drop);
        let mut t_co = cold_out(q_dot);
        // Guarantee no temperature cross: T_h,out > T_c,out + 5.
        if !(t_ho > t_co + 5.0) {
            t_hi = fallback.0;
            drop = fallback.1;
            t_ho = t_hi - drop;
            q_dot = q_from(t_hi, drop);
            t_co = cold_out(q_dot);
        }
        debug_assert!(t_ho > t_co + 5.0, "temperature cross in heat exchanger");

        let dt1 = t_hi - t_co;
        let dt2 = t_ho - t_ci;
        let dt_lm = if (dt1 - dt2).abs() < 1e-9 {
            dt1
        } else {
            (dt1 - dt2) / (dt1 / dt2).ln()
        };
        let area = q_dot / (u * f_corr * dt_lm);

        let g = HeatGeom {
            m_h,
            cp_h,
            m_c,
            cp_c,
            t_hi,
            t_ho,
            t_ci,
            t_co,
            u,
            f_corr,
            q_dot,
            dt1,
            dt2,
            dt_lm,
            area,
            hot_fluid,
            cold_fluid,
            q_unit,
            temp_unit,
            u_unit,
            area_unit,
            cp_unit,
            m_unit,
        };

        let prompt_text = format!(
            "A cross-flow heat exchanger cools a hot stream of {} (ṁ_h = {} {}, c_p = {} {}) from T_h,in = {} {} to T_h,out = {} {}. A cold stream of {} (ṁ_c = {} {}, c_p = {} {}) enters at T_c,in = {} {}. The overall heat-transfer coefficient is U = {} {} and the correction factor is F = {}. Find the heat-transfer rate Q_dot, the cold outlet temperature T_c,out, the log-mean temperature difference ΔT_lm, and the required surface area A.",
            hot_fluid.to_lowercase(),
            svg::fmt(m_h, 2),
            m_unit,
            svg::fmt(cp_h, 2),
            cp_unit,
            svg::fmt(t_hi, 0),
            temp_unit,
            svg::fmt(t_ho, 0),
            temp_unit,
            cold_fluid.to_lowercase(),
            svg::fmt(m_c, 2),
            m_unit,
            svg::fmt(cp_c, 2),
            cp_unit,
            svg::fmt(t_ci, 0),
            temp_unit,
            svg::fmt(u, 2),
            u_unit,
            svg::fmt(f_corr, 2)
        );

        let givens = vec![
            (
                "Hot stream".to_string(),
                format!(
                    "{} · ṁ_h = {} {} · c_p = {} {}",
                    hot_fluid,
                    svg::fmt(m_h, 2),
                    m_unit,
                    svg::fmt(cp_h, 2),
                    cp_unit
                ),
            ),
            (
                "Hot inlet → outlet".to_string(),
                format!(
                    "T_h,in = {} {} → T_h,out = {} {}",
                    svg::fmt(t_hi, 0),
                    temp_unit,
                    svg::fmt(t_ho, 0),
                    temp_unit
                ),
            ),
            (
                "Cold stream".to_string(),
                format!(
                    "{} · ṁ_c = {} {} · c_p = {} {}",
                    cold_fluid,
                    svg::fmt(m_c, 2),
                    m_unit,
                    svg::fmt(cp_c, 2),
                    cp_unit
                ),
            ),
            (
                "Cold inlet".to_string(),
                format!("T_c,in = {} {}", svg::fmt(t_ci, 0), temp_unit),
            ),
            (
                "Overall U".to_string(),
                format!("U = {} {}", svg::fmt(u, 2), u_unit),
            ),
            (
                "Correction F".to_string(),
                format!("F = {}", svg::fmt(f_corr, 2)),
            ),
        ];

        let checkpoints = vec![
            Checkpoint::new(
                "Heat-transfer rate",
                "Q_dot",
                q_dot,
                q_unit,
                "Apply the first law to the hot stream: Q_dot = ṁ_h·c_p,h·(T_h,in − T_h,out). In US units multiply by 3600 s/h to report Btu/h.",
                1,
            ),
            Checkpoint::new(
                "Cold outlet temperature",
                "T_c_out",
                t_co,
                temp_unit,
                "The cold stream absorbs the same Q_dot: T_c,out = T_c,in + Q_dot/(ṁ_c·c_p,c). Use 3600·ṁ_c·c_p,c in US units.",
                1,
            ),
            Checkpoint::new(
                "Log-mean temperature difference",
                "dT_lm",
                dt_lm,
                temp_unit,
                "ΔT_1 = T_h,in − T_c,out and ΔT_2 = T_h,out − T_c,in, then ΔT_lm = (ΔT_1 − ΔT_2) / ln(ΔT_1/ΔT_2).",
                2,
            ),
            Checkpoint::new(
                "Required surface area",
                "A",
                area,
                area_unit,
                "Solve the rate equation Q_dot = U·A·F·ΔT_lm for A = Q_dot / (U·F·ΔT_lm). Keep Q_dot, U, and ΔT_lm in consistent units.",
                3,
            ),
        ];

        let q_eq = if us {
            format!(
                "Q_dot = ṁ_h·c_p,h·(T_h,in − T_h,out)·3600 = {}·{}·({} − {})·3600 = {} {}",
                svg::fmt(m_h, 2),
                svg::fmt(cp_h, 2),
                svg::fmt(t_hi, 0),
                svg::fmt(t_ho, 0),
                svg::fmt(q_dot, 2),
                q_unit
            )
        } else {
            format!(
                "Q_dot = ṁ_h·c_p,h·(T_h,in − T_h,out) = {}·{}·({} − {}) = {} {}",
                svg::fmt(m_h, 2),
                svg::fmt(cp_h, 2),
                svg::fmt(t_hi, 0),
                svg::fmt(t_ho, 0),
                svg::fmt(q_dot, 2),
                q_unit
            )
        };
        let tco_eq = if us {
            format!(
                "T_c,out = T_c,in + Q_dot/(3600·ṁ_c·c_p,c) = {} + {}/(3600·{}·{}) = {} {}",
                svg::fmt(t_ci, 0),
                svg::fmt(q_dot, 2),
                svg::fmt(m_c, 2),
                svg::fmt(cp_c, 2),
                svg::fmt(t_co, 2),
                temp_unit
            )
        } else {
            format!(
                "T_c,out = T_c,in + Q_dot/(ṁ_c·c_p,c) = {} + {}/({}·{}) = {} {}",
                svg::fmt(t_ci, 0),
                svg::fmt(q_dot, 2),
                svg::fmt(m_c, 2),
                svg::fmt(cp_c, 2),
                svg::fmt(t_co, 2),
                temp_unit
            )
        };
        let unit_note = if us {
            "U is per hour: Q_dot in Btu/h and U in Btu/(h·ft²·°F) are consistent, so A is in ft²."
        } else {
            "Q_dot in kW, U in kW/(m²·K), and ΔT_lm in K are consistent, so A is in m²."
        };

        let step_specs: Vec<(&str, String, Vec<String>, fn(&HeatGeom, &Palette) -> String)> = vec![
            (
                "1. Control Volume",
                "Draw a control volume around the heat exchanger. The hot stream enters at T_h,in and leaves at T_h,out, releasing heat Q_dot; the cold stream enters at T_c,in and leaves at T_c,out, absorbing the same Q_dot. Steady flow, no work, and negligible kinetic and potential energy changes give the first law.".to_string(),
                vec![
                    "Q_dot = ṁ_h·c_p,h·(T_h,in − T_h,out)".to_string(),
                    "Q_dot = ṁ_c·c_p,c·(T_c,out − T_c,in)".to_string(),
                    "Energy balance: heat released by the hot stream = heat absorbed by the cold stream".to_string(),
                ],
                render_cv_svg,
            ),
            (
                "2. Energy Balance",
                "The hot stream's temperature drop fixes Q_dot. Then the same energy balance on the cold side gives the cold outlet temperature: T_c,out = T_c,in + Q_dot/(ṁ_c·c_p,c). The hot outlet stays above the cold outlet, so there is no temperature cross.".to_string(),
                vec![
                    q_eq,
                    tco_eq,
                    format!(
                        "Check: T_h,out = {} {} > T_c,out = {} {}  →  no temperature cross",
                        svg::fmt(t_ho, 0),
                        temp_unit,
                        svg::fmt(t_co, 2),
                        temp_unit
                    ),
                ],
                render_balance_svg,
            ),
            (
                "3. Temperature Profile",
                "Plot both stream temperatures along the exchanger. In counter-flow the local difference is ΔT_1 = T_h,in − T_c,out at one end and ΔT_2 = T_h,out − T_c,in at the other. Because the difference changes along the length, use the log-mean temperature difference ΔT_lm. The correction factor F then adapts this counter-flow ΔT_lm to the cross-flow arrangement.".to_string(),
                vec![
                    format!(
                        "ΔT_1 = T_h,in − T_c,out = {} − {} = {} {}",
                        svg::fmt(t_hi, 0),
                        svg::fmt(t_co, 2),
                        svg::fmt(dt1, 2),
                        temp_unit
                    ),
                    format!(
                        "ΔT_2 = T_h,out − T_c,in = {} − {} = {} {}",
                        svg::fmt(t_ho, 0),
                        svg::fmt(t_ci, 0),
                        svg::fmt(dt2, 2),
                        temp_unit
                    ),
                    format!(
                        "ΔT_lm = (ΔT_1 − ΔT_2) / ln(ΔT_1/ΔT_2) = ({} − {}) / ln({}/{}) = {} {}",
                        svg::fmt(dt1, 2),
                        svg::fmt(dt2, 2),
                        svg::fmt(dt1, 2),
                        svg::fmt(dt2, 2),
                        svg::fmt(dt_lm, 2),
                        temp_unit
                    ),
                ],
                render_profile_svg,
            ),
            (
                "4. Sizing A",
                "The rate equation for the exchanger is Q_dot = U·A·F·ΔT_lm. Solve for the required surface area A = Q_dot / (U·F·ΔT_lm), using consistent units for Q_dot, U, and ΔT_lm.".to_string(),
                vec![
                    "Q_dot = U·A·F·ΔT_lm   →   A = Q_dot / (U·F·ΔT_lm)".to_string(),
                    format!(
                        "A = {} / ({}·{}·{}) = {} {}",
                        svg::fmt(q_dot, 2),
                        svg::fmt(u, 2),
                        svg::fmt(f_corr, 2),
                        svg::fmt(dt_lm, 2),
                        svg::fmt(area, 2),
                        area_unit
                    ),
                    unit_note.to_string(),
                ],
                render_sizing_svg,
            ),
        ];

        let sheets = math_sheets(&g);
        let steps: Vec<SolutionStep> = step_specs
            .iter()
            .enumerate()
            .map(|(i, (title, explanation, equations, render))| {
                let sheet = &sheets[i];
                SolutionStep {
                    step_number: i + 1,
                    short_title: title.to_string(),
                    explanation: explanation.clone(),
                    equations: equations.clone(),
                    heading: sheet.heading.clone(),
                    diagram_svg_light: render(&g, &LIGHT),
                    diagram_svg_dark: render(&g, &DARK),
                    math_sheet_light: mathsheet::render(sheet, false),
                    math_sheet_dark: mathsheet::render(sheet, true),
                }
            })
            .collect();

        let formulas = if us {
            vec![
                (
                    "Q_dot = ṁ_h·c_p,h·(T_h,in − T_h,out) = ṁ_c·c_p,c·(T_c,out − T_c,in)".to_string(),
                    "First law for steady flow, no work. With ṁ in lb/s, Q_dot is in Btu/s; multiply by 3600 for Btu/h.".to_string(),
                ),
                (
                    "T_c,out = T_c,in + Q_dot / (3600·ṁ_c·c_p,c)".to_string(),
                    "Cold-side energy balance with Q_dot in Btu/h and ṁ_c in lb/s.".to_string(),
                ),
                (
                    "ΔT_1 = T_h,in − T_c,out;  ΔT_2 = T_h,out − T_c,in".to_string(),
                    "End-point temperature differences for counter-flow.".to_string(),
                ),
                (
                    "ΔT_lm = (ΔT_1 − ΔT_2) / ln(ΔT_1/ΔT_2)".to_string(),
                    "Log-mean temperature difference; both ΔT_1 and ΔT_2 must be positive (no cross).".to_string(),
                ),
                (
                    "Q_dot = U·A·F·ΔT_lm   →   A = Q_dot / (U·F·ΔT_lm)".to_string(),
                    "Rate equation with correction factor F. Q_dot [Btu/h], U [Btu/(h·ft²·°F)] → A [ft²].".to_string(),
                ),
                (
                    "1 h = 3600 s;  Water c_p = 1.0 Btu/(lb·°F);  Oil c_p = 0.48 Btu/(lb·°F);  Glycol c_p = 0.86 Btu/(lb·°F)".to_string(),
                    "Use the fluid properties stated in the givens.".to_string(),
                ),
            ]
        } else {
            vec![
                (
                    "Q_dot = ṁ_h·c_p,h·(T_h,in − T_h,out) = ṁ_c·c_p,c·(T_c,out − T_c,in)".to_string(),
                    "First law for steady flow, no work. With ṁ in kg/s and c_p in kJ/(kg·K), Q_dot is in kW.".to_string(),
                ),
                (
                    "T_c,out = T_c,in + Q_dot / (ṁ_c·c_p,c)".to_string(),
                    "Cold-side energy balance with Q_dot in kW.".to_string(),
                ),
                (
                    "ΔT_1 = T_h,in − T_c,out;  ΔT_2 = T_h,out − T_c,in".to_string(),
                    "End-point temperature differences for counter-flow.".to_string(),
                ),
                (
                    "ΔT_lm = (ΔT_1 − ΔT_2) / ln(ΔT_1/ΔT_2)".to_string(),
                    "Log-mean temperature difference; both ΔT_1 and ΔT_2 must be positive (no cross).".to_string(),
                ),
                (
                    "Q_dot = U·A·F·ΔT_lm   →   A = Q_dot / (U·F·ΔT_lm)".to_string(),
                    "Rate equation with correction factor F. Q_dot [kW], U [kW/(m²·K)] → A [m²].".to_string(),
                ),
                (
                    "Water c_p = 4.18 kJ/(kg·K);  Oil c_p = 2.0 kJ/(kg·K);  Glycol c_p = 3.6 kJ/(kg·K)".to_string(),
                    "Use the fluid properties stated in the givens.".to_string(),
                ),
            ]
        };

        GeneratedProblem {
            seed,
            course: self.course().to_string(),
            archetype_id: self.archetype_id().to_string(),
            archetype_name: self.archetype_name().to_string(),
            unit_system: unit_system.as_str().to_string(),
            prompt_text,
            givens,
            setup_svg_light: render_setup_svg(&g, &LIGHT),
            setup_svg_dark: render_setup_svg(&g, &DARK),
            steps,
            checkpoints,
            formulas,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::engine::testutil::{assert_problem_svgs, leading_f64};
    use super::*;

    fn approx(a: f64, b: f64, rel: f64, abs: f64, what: &str) {
        let tol = (a.abs().max(b.abs()) * rel).max(abs);
        assert!(
            (a - b).abs() <= tol,
            "{what}: expected {b}, got {a} (tol {tol})"
        );
    }

    #[test]
    fn heat_exchanger_25_seeds_both_unit_systems() {
        let gen = HeatExchanger;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let us = unit.is_us();
            let (q_unit, temp_unit, area_unit) = if us {
                ("Btu/h", "°F", "ft²")
            } else {
                ("kW", "°C", "m²")
            };
            let mut saw_fallback = false;
            for seed in 0..25u64 {
                let seed = 900 + seed;
                let problem = gen.generate(seed, unit);
                assert_eq!(problem.course, "Thermodynamics");
                assert_eq!(problem.unit_system, unit.as_str());
                assert_eq!(problem.steps.len(), 4);
                assert_eq!(problem.checkpoints.len(), 4);
                assert_eq!(problem.givens.len(), 6);
                assert_eq!(problem.setup_svg_light, gen.generate(seed, unit).setup_svg_light);

                // Parse givens: hot stream, hot inlet→outlet, cold stream, cold inlet, U, F.
                let hot = &problem.givens[0].1;
                let m_h = leading_f64(hot.split("ṁ_h =").nth(1).unwrap());
                let cp_h = leading_f64(hot.split("c_p =").nth(1).unwrap());
                let hot_temps = &problem.givens[1].1;
                let t_hi = leading_f64(hot_temps.split("T_h,in =").nth(1).unwrap());
                let t_ho = leading_f64(hot_temps.split("T_h,out =").nth(1).unwrap());
                let cold = &problem.givens[2].1;
                let m_c = leading_f64(cold.split("ṁ_c =").nth(1).unwrap());
                let cp_c = leading_f64(cold.split("c_p =").nth(1).unwrap());
                let t_ci = leading_f64(problem.givens[3].1.split("T_c,in =").nth(1).unwrap());
                let u = leading_f64(problem.givens[4].1.split("U =").nth(1).unwrap());
                let f_corr = leading_f64(problem.givens[5].1.split("F =").nth(1).unwrap());
                assert!(m_h > 0.0 && m_c > 0.0 && cp_h > 0.0 && cp_c > 0.0 && u > 0.0);
                assert!((0.85..=0.96).contains(&f_corr));
                assert!(t_hi > t_ho, "hot stream cools");
                if us {
                    assert!(hot.contains("lb/s") && hot.contains("Btu/(lb·°F)"));
                    assert!(problem.givens[4].1.contains("Btu/(h·ft²·°F)"));
                } else {
                    assert!(hot.contains("kg/s") && hot.contains("kJ/(kg·K)"));
                    assert!(problem.givens[4].1.contains("kW/(m²·K)"));
                }

                // Energy balance from the givens.
                let q_dot = if us {
                    m_h * cp_h * (t_hi - t_ho) * 3600.0
                } else {
                    m_h * cp_h * (t_hi - t_ho)
                };
                let t_co = if us {
                    t_ci + q_dot / (3600.0 * m_c * cp_c)
                } else {
                    t_ci + q_dot / (m_c * cp_c)
                };
                assert!(
                    t_ho > t_co + 5.0,
                    "temperature cross: T_h,out = {t_ho}, T_c,out = {t_co}"
                );
                if t_hi == 120.0 && t_ho == 105.0 || t_hi == 260.0 && t_ho == 230.0 {
                    saw_fallback = true;
                }
                // Cold-side energy balance: heat gained equals heat lost.
                let q_cold = if us {
                    m_c * cp_c * (t_co - t_ci) * 3600.0
                } else {
                    m_c * cp_c * (t_co - t_ci)
                };
                approx(q_dot, q_cold, 1e-9, 1e-9, "energy conservation");

                let dt1 = t_hi - t_co;
                let dt2 = t_ho - t_ci;
                assert!(dt1 > 0.0 && dt2 > 0.0);
                let dt_lm = if (dt1 - dt2).abs() < 1e-9 {
                    dt1
                } else {
                    (dt1 - dt2) / (dt1 / dt2).ln()
                };
                assert!(dt_lm > 0.0 && dt_lm.is_finite());
                assert!(dt_lm <= dt1.max(dt2) && dt_lm >= dt1.min(dt2));
                let area = q_dot / (u * f_corr * dt_lm);
                assert!(area > 0.0 && area.is_finite());

                let cps = &problem.checkpoints;
                for cp in cps {
                    assert!(cp.expected_value.is_finite());
                    assert!(!cp.hint.is_empty());
                    assert_eq!(cp.tolerance_pct, 2.0);
                }
                assert_eq!(cps[0].symbol, "Q_dot");
                assert_eq!(cps[1].symbol, "T_c_out");
                assert_eq!(cps[2].symbol, "dT_lm");
                assert_eq!(cps[3].symbol, "A");
                assert_eq!(cps[0].unit, q_unit);
                assert_eq!(cps[1].unit, temp_unit);
                assert_eq!(cps[2].unit, temp_unit);
                assert_eq!(cps[3].unit, area_unit);
                assert_eq!(cps[0].linked_step_index, 1);
                assert_eq!(cps[1].linked_step_index, 1);
                assert_eq!(cps[2].linked_step_index, 2);
                assert_eq!(cps[3].linked_step_index, 3);
                approx(cps[0].expected_value, q_dot, 1e-9, 1e-9, "Q_dot");
                approx(cps[1].expected_value, t_co, 1e-9, 1e-9, "T_c_out");
                approx(cps[2].expected_value, dt_lm, 1e-9, 1e-9, "dT_lm");
                approx(cps[3].expected_value, area, 1e-9, 1e-9, "A");

                // Step titles, equations and diagram labels.
                let titles: Vec<&str> = problem.steps.iter().map(|s| s.short_title.as_str()).collect();
                assert_eq!(
                    titles,
                    vec!["1. Control Volume", "2. Energy Balance", "3. Temperature Profile", "4. Sizing A"]
                );
                assert!(problem.steps[1].equations[0].contains(&format!("= {} {}", svg::fmt(q_dot, 2), q_unit)));
                assert!(problem.steps[1].equations[1].contains(&format!("= {} {}", svg::fmt(t_co, 2), temp_unit)));
                assert!(problem.steps[2].equations[2].contains(&format!("= {} {}", svg::fmt(dt_lm, 2), temp_unit)));
                assert!(problem.steps[3].equations[1].contains(&format!("= {} {}", svg::fmt(area, 2), area_unit)));

                let need = [
                    format!("T_h,in = {} {}", svg::fmt(t_hi, 0), temp_unit),
                    format!("T_h,out = {} {}", svg::fmt(t_ho, 0), temp_unit),
                    format!("T_c,in = {} {}", svg::fmt(t_ci, 0), temp_unit),
                    format!("U = {} {}", svg::fmt(u, 2), if us { "Btu/(h·ft²·°F)" } else { "kW/(m²·K)" }),
                    format!("F = {}", svg::fmt(f_corr, 2)),
                ];
                let refs: Vec<&str> = need.iter().map(|s| s.as_str()).collect();
                assert_problem_svgs(&problem, &refs);
                assert!(problem.setup_svg_light.contains("T_c,out = ?"), "setup must not spoil T_c,out");
                assert!(!problem.setup_svg_light.contains(&format!("= {} {}", svg::fmt(t_co, 2), temp_unit)));
                assert!(problem.steps[0].diagram_svg_light.contains("Control volume"));
                assert!(problem.steps[0].diagram_svg_light.contains("Q_dot"));
                assert!(problem.steps[1].diagram_svg_light.contains(&format!("= {} {}", svg::fmt(q_dot, 2), q_unit)));
                assert!(problem.steps[1].diagram_svg_light.contains(&format!("= {} {}", svg::fmt(t_co, 2), temp_unit)));
                assert!(problem.steps[2].diagram_svg_light.contains("Temperature profile"));
                assert!(problem.steps[2].diagram_svg_light.contains(&format!("ΔT_1 = {} {}", svg::fmt(dt1, 2), temp_unit)));
                assert!(problem.steps[2].diagram_svg_light.contains(&format!("ΔT_2 = {} {}", svg::fmt(dt2, 2), temp_unit)));
                assert!(problem.steps[2].diagram_svg_light.contains(&format!("ΔT_lm = (ΔT_1 − ΔT_2) / ln(ΔT_1/ΔT_2) = {} {}", svg::fmt(dt_lm, 2), temp_unit)));
                assert!(problem.steps[3].diagram_svg_light.contains("Rate equation"));
                assert!(problem.steps[3].diagram_svg_light.contains(&format!("A = {} {}", svg::fmt(area, 2), area_unit)));
            }
            assert!(saw_fallback, "test seeds should exercise the no-cross fallback");
        }
    }

    #[test]
    fn heat_exchanger_deterministic_and_seed_sensitive() {
        let gen = HeatExchanger;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let a = gen.generate(1234, unit);
            let b = gen.generate(1234, unit);
            assert_eq!(a, b, "heat exchanger generator is not deterministic");
            let c = gen.generate(1235, unit);
            assert_ne!(a.checkpoints, c.checkpoints, "heat exchanger generator ignores the seed");
        }
    }

    #[test]
    fn heat_exchanger_diagrams_and_math_sheets_are_textbook_grade() {
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let problem = HeatExchanger.generate(900, unit);
            for svg in [&problem.setup_svg_light, &problem.setup_svg_dark] {
                assert!(svg.contains("url(#gHot)"), "setup uses the warm shell gradient");
                assert!(svg.contains("url(#gCold)"), "setup uses the cold tube gradient");
                assert!(svg.contains("#D63B47"), "crimson hot-stream token");
                assert!(svg.contains("#2B6CB0"), "steel-blue cold-stream token");
            }
            let step0 = &problem.steps[0];
            assert!(step0.diagram_svg_light.contains("url(#gHot)") && step0.diagram_svg_light.contains("url(#gCold)"));
            let step2 = &problem.steps[2];
            assert!(step2.diagram_svg_light.contains("stroke-dasharray"), "plot grid lines");
            assert!(step2.diagram_svg_light.matches("<polygon").count() >= 6, "ΔT brackets and axis arrowheads");
            for step in &problem.steps {
                assert!(!step.heading.is_empty());
                for (sheet, dark) in [(&step.math_sheet_light, false), (&step.math_sheet_dark, true)] {
                    assert!(sheet.contains("Kalam"));
                    assert!(sheet.contains("<tspan dy="), "lowered subscripts via tspans");
                    assert!(sheet.matches("stroke-width=\"2.1\"").count() >= 1, "stacked fraction bar");
                    assert!(sheet.contains("<line"), "fraction bar line");
                    if dark {
                        assert!(sheet.contains("fill=\"#F2B035\"") && sheet.contains("fill-opacity=\"0.28\""));
                    } else {
                        assert!(sheet.contains("fill=\"#7FD1F5\"") && sheet.contains("fill-opacity=\"0.45\""));
                    }
                }
                assert_ne!(step.math_sheet_light, step.math_sheet_dark);
            }
            assert!(problem.steps[0].math_sheet_light.contains("<path d=\"M "), "tall scaling parentheses");
            assert!(problem.steps[2].math_sheet_light.matches("stroke-width=\"2.1\"").count() >= 2, "two stacked fractions");
        }
    }
}
