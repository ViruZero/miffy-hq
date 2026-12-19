//! Mechanics of Materials — Beam Internal Loading + Shear & Moment Diagrams.
//!
//! Flagship 5-step walkthrough: FBD → ΣF/ΣM → Section Cuts → V(x) & M(x) →
//! aligned V & M graphs. Simply supported beam with a full-span UDL w and a
//! downward point load P at x = a (0.25L ≤ a ≤ 0.75L).

use super::engine::{rng_for, Checkpoint, GeneratedProblem, ProblemGenerator, SolutionStep, UnitSystem};
use super::mathsheet::{self, Sheet};
use super::svg::{self, Palette, DARK, LIGHT};
use super::svg_style::{self, CRIMSON, STEEL_BLUE};

pub struct BeamShearMoment;

const XL: f64 = 70.0;
const XR: f64 = 490.0;

struct BeamDiagram {
    l: f64,
    a: f64,
    p: f64,
    w: f64,
    r_a: f64,
    r_b: f64,
    w_total: f64,
    v_max: f64,
    x_star: f64,
    m_max: f64,
    m_a: f64,
    len_unit: &'static str,
    force_unit: &'static str,
    line_unit: &'static str,
    moment_unit: &'static str,
}

impl BeamDiagram {
    fn px(&self, x: f64) -> f64 {
        XL + (XR - XL) * (x / self.l)
    }

    fn m_at(&self, x: f64) -> f64 {
        let point = if x > self.a + 1e-12 {
            self.p * (x - self.a)
        } else {
            0.0
        };
        self.r_a * x - 0.5 * self.w * x * x - point
    }
}

// Readable load-label ink on both themes (geometry keeps the bold crimson / steel-blue tokens).
fn blue_ink(p: &Palette) -> &'static str {
    if svg_style::is_dark(p) { "#8CC5F5" } else { "#1E5C9A" }
}

fn crimson_ink(p: &Palette) -> &'static str {
    if svg_style::is_dark(p) { "#FF8A93" } else { "#B3283A" }
}

/// Translucent rounded value tag used for solved reactions in diagrams.
fn value_tag(x: f64, y: f64, w: f64, h: f64, p: &Palette, tint: &str, opacity: f64) -> String {
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"7\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"{}\" stroke-width=\"1.2\"/>\n",
        svg::fmt(x, 2),
        svg::fmt(y, 2),
        svg::fmt(w, 2),
        svg::fmt(h, 2),
        tint,
        svg::fmt(opacity, 2),
        p.border
    )
}

/// Label + anchor for a load label placed beside its arrow, away from the other load.
fn side_label(pos: f64, other: f64, mid: f64, close: bool, gap: f64) -> (f64, &'static str) {
    if close {
        if pos > other { (pos + gap, "start") } else { (pos - gap, "end") }
    } else if other > mid {
        (mid - gap, "end")
    } else {
        (mid + gap, "start")
    }
}

/// Clean initial diagram: shaded beam, pin + roller supports, steel-blue UDL,
/// bold crimson point load, CAD dimensions and italic serif point labels. No reactions.
fn render_setup_svg(d: &BeamDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let yb = 132.0;
    let thick = 14.0;
    let xp = d.px(d.a);
    let top = yb - thick / 2.0 - 2.0;

    // Uniform distributed load over the full span (steel blue).
    s.push_str(&svg_style::uw_load(XL, XR, 64.0, top, 15, STEEL_BLUE));
    s.push_str(&svg::text_halo(
        XL,
        54.0,
        13.0,
        700,
        blue_ink(p),
        p.bg,
        "start",
        &format!("w = {} {}", svg::fmt(d.w, 2), d.line_unit),
    ));

    // Downward point load at x = a (bold crimson).
    s.push_str(&svg_style::arrow_v(xp, 34.0, top, CRIMSON, 3.0, 7.5, 16.0));
    s.push_str(&svg::text_halo(
        xp,
        26.0,
        13.5,
        700,
        crimson_ink(p),
        p.bg,
        "middle",
        &format!("P = {} {}", svg::fmt(d.p, 2), d.force_unit),
    ));

    // Shaded beam, pin clevis at A and roller wheels on hatched ground at B.
    s.push_str(&svg_style::beam(XL, XR, yb, thick, p));
    s.push_str(&svg_style::pin_support(XL, yb, p, 1.0));
    s.push_str(&svg_style::roller_support(XR, yb, p, 1.0));
    s.push_str(&svg_style::serif_label(XL - 8.0, yb + 4.0, 17.0, p.text, "end", "A"));
    s.push_str(&svg_style::serif_label(XR + 8.0, yb + 4.0, 17.0, p.text, "start", "B"));

    // CAD dimensions: a (A to P) and L (A to B) with extension lines.
    let cad = svg_style::cad(p);
    s.push_str(&svg::line(xp, yb + thick / 2.0 + 6.0, xp, 222.0, cad, 1.2));
    s.push_str(&svg::line(XL, yb + 46.5, XL, 248.0, cad, 1.2));
    s.push_str(&svg::line(XR, yb + 53.0, XR, 248.0, cad, 1.2));
    s.push_str(&svg_style::dim_h(
        XL,
        xp,
        214.0,
        &format!("a = {} {}", svg::fmt(d.a, 3), d.len_unit),
        p,
    ));
    s.push_str(&svg_style::dim_h(
        XL,
        XR,
        240.0,
        &format!("L = {} {}", svg::fmt(d.l, 2), d.len_unit),
        p,
    ));

    s.push_str(svg::end());
    s
}

/// Step 1: free-body diagram with R_Ax, R_Ay, R_By and the UDL resultant W = w·L at L/2.
fn render_fbd_svg(d: &BeamDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let yb = 124.0;
    let thick = 14.0;
    let xp = d.px(d.a);
    let mid = (XL + XR) / 2.0;
    let top = yb - thick / 2.0 - 2.0;
    let close = (xp - mid).abs() < 95.0;
    let w_x = if close {
        if xp <= mid { mid + 26.0 } else { mid - 26.0 }
    } else {
        mid
    };

    // Faint dashed ghost of the original UDL that is replaced by the resultant W.
    s.push_str("<g opacity=\"0.42\">\n");
    s.push_str(&svg::dashed(XL, 78.0, XR, 78.0, STEEL_BLUE, 1.4, "4 5"));
    for i in 0..11 {
        let x = XL + 12.0 + (XR - XL - 24.0) * i as f64 / 10.0;
        s.push_str(&svg_style::arrow_v(x, 80.0, 96.0, STEEL_BLUE, 1.2, 3.0, 7.0));
    }
    s.push_str("</g>\n");

    // Shaded beam + supports.
    s.push_str(&svg_style::beam(XL, XR, yb, thick, p));
    s.push_str(&svg_style::pin_support(XL, yb, p, 0.86));
    s.push_str(&svg_style::roller_support(XR, yb, p, 0.86));

    // Resultant W = w·L at L/2 (steel blue) and point load P at x = a (crimson).
    s.push_str(&svg_style::arrow_v(w_x, 42.0, top, STEEL_BLUE, 2.8, 7.0, 15.0));
    s.push_str(&svg_style::arrow_v(xp, 40.0, top, CRIMSON, 3.0, 7.5, 16.0));
    let w_lbl = format!("W = w·L = {} {}", svg::fmt(d.w_total, 2), d.force_unit);
    let (wx, wanc) = side_label(w_x, xp, mid, close, 10.0);
    s.push_str(&svg::text_halo(wx, 58.0, 12.5, 700, blue_ink(p), p.bg, wanc, &w_lbl));
    s.push_str(&svg::text_halo(
        xp,
        32.0,
        13.0,
        700,
        crimson_ink(p),
        p.bg,
        "middle",
        &format!("P = {} {}", svg::fmt(d.p, 2), d.force_unit),
    ));

    // Horizontal reaction R_Ax at the pin (amber) and vertical reactions at A and B.
    s.push_str(&svg_style::arrow_h(106.0, XL, XL + 44.0, p.amber, 2.6, 6.0, 13.0));
    s.push_str(&svg::text_halo(XL + 49.0, 110.5, 12.0, 700, p.ink, p.bg, "start", "R_Ax"));
    s.push_str(&svg_style::arrow_v(XL, 190.0, 140.0, p.amber, 2.8, 7.0, 15.0));
    s.push_str(&svg_style::arrow_v(XR, 190.0, 140.0, p.amber, 2.8, 7.0, 15.0));
    s.push_str(&svg::text_halo(
        XL,
        210.0,
        12.5,
        700,
        p.ink,
        p.bg,
        "middle",
        &format!("R_Ay = {} {}", svg::fmt(d.r_a, 2), d.force_unit),
    ));
    s.push_str(&svg::text_halo(
        XR,
        210.0,
        12.5,
        700,
        p.ink,
        p.bg,
        "middle",
        &format!("R_By = {} {}", svg::fmt(d.r_b, 2), d.force_unit),
    ));
    s.push_str(&svg_style::serif_label(XL - 2.0, 232.0, 15.0, p.text, "end", "A"));
    s.push_str(&svg::text(XL + 2.0, 232.0, 10.5, 600, p.muted, "start", "(pin)"));
    s.push_str(&svg_style::serif_label(XR + 2.0, 232.0, 15.0, p.text, "start", "B"));
    s.push_str(&svg::text(XR + 16.0, 232.0, 10.5, 600, p.muted, "start", "(roller)"));

    s.push_str(&svg::text(
        280.0,
        252.0,
        10.5,
        600,
        p.muted,
        "middle",
        "FBD: pin A → R_Ax = 0, R_Ay · roller B → R_By",
    ));
    s.push_str(&svg::text(
        280.0,
        273.0,
        10.5,
        600,
        p.muted,
        "middle",
        "UDL → resultant W = w·L at x = L/2",
    ));

    s.push_str(svg::end());
    s
}

/// Step 2: highlight pivot A, show the moment equation and the solved reactions.
fn render_equilibrium_svg(d: &BeamDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let yb = 112.0;
    let thick = 14.0;
    let xp = d.px(d.a);
    let mid = (XL + XR) / 2.0;
    let top = yb - thick / 2.0 - 2.0;
    let close = (xp - mid).abs() < 95.0;
    let w_x = if close {
        if xp <= mid { mid + 26.0 } else { mid - 26.0 }
    } else {
        mid
    };

    // Loads.
    s.push_str(&svg_style::arrow_v(w_x, 40.0, top, STEEL_BLUE, 2.8, 7.0, 15.0));
    s.push_str(&svg_style::arrow_v(xp, 38.0, top, CRIMSON, 3.0, 7.5, 16.0));
    let w_lbl = format!("W = {} {}", svg::fmt(d.w_total, 2), d.force_unit);
    let (wx, wanc) = side_label(w_x, xp, mid, close, 10.0);
    s.push_str(&svg::text_halo(wx, 56.0, 12.5, 700, blue_ink(p), p.bg, wanc, &w_lbl));
    s.push_str(&svg::text_halo(
        xp,
        30.0,
        13.0,
        700,
        crimson_ink(p),
        p.bg,
        "middle",
        &format!("P = {} {}", svg::fmt(d.p, 2), d.force_unit),
    ));

    // Beam + supports with italic serif point labels.
    s.push_str(&svg_style::beam(XL, XR, yb, thick, p));
    s.push_str(&svg_style::pin_support(XL, yb, p, 0.90));
    s.push_str(&svg_style::roller_support(XR, yb, p, 0.90));
    s.push_str(&svg_style::serif_label(XL - 8.0, yb + 4.0, 17.0, p.text, "end", "A"));
    s.push_str(&svg_style::serif_label(XR + 8.0, yb + 4.0, 17.0, p.text, "start", "B"));

    // Pivot A highlight + counter-clockwise moment arc about A.
    s.push_str(&svg::circle(XL, yb + 14.0, 15.5, "none", p.amber, 2.2, None));
    s.push_str(&svg::arc_arrow(XL, yb, 38.0, 335.0, 200.0, p.amber, 2.4));
    s.push_str(&svg::text_halo(XL + 46.0, yb - 32.0, 12.5, 700, p.ink, p.bg, "start", "ΣM_A = 0"));

    // Solved reactions with translucent amber value tags.
    s.push_str(&svg_style::arrow_v(XL, 198.0, 136.0, p.amber, 2.8, 7.0, 15.0));
    s.push_str(&svg_style::arrow_v(XR, 198.0, 136.0, p.amber, 2.8, 7.0, 15.0));
    let tag_w = 132.0;
    s.push_str(&value_tag(XL - tag_w / 2.0, 202.0, tag_w, 28.0, p, p.amber, 0.16));
    s.push_str(&svg::text(
        XL,
        221.5,
        12.5,
        700,
        p.ink,
        "middle",
        &format!("R_A = {} {}", svg::fmt(d.r_a, 2), d.force_unit),
    ));
    s.push_str(&value_tag(XR - tag_w / 2.0, 202.0, tag_w, 28.0, p, p.amber, 0.16));
    s.push_str(&svg::text(
        XR,
        221.5,
        12.5,
        700,
        p.ink,
        "middle",
        &format!("R_B = {} {}", svg::fmt(d.r_b, 2), d.force_unit),
    ));

    s.push_str(&svg::text(
        280.0,
        251.0,
        10.5,
        600,
        p.muted,
        "middle",
        "Pivot at A: ΣM_A = 0 gives R_B, then ΣF_y = 0 gives R_A",
    ));
    s.push_str(&svg::text(
        280.0,
        272.0,
        10.5,
        600,
        p.muted,
        "middle",
        "(counter-clockwise moments positive)",
    ));

    s.push_str(svg::end());
    s
}

/// Step 3: two isolated cut free-body diagrams side by side with positive V and M arrows.
fn render_cuts_svg(_d: &BeamDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let yb = 126.0;
    let thick = 12.0;
    let top = yb - thick / 2.0 - 2.0;

    // Panel cards and headings.
    s.push_str(&svg::rect(10.0, 32.0, 262.0, 202.0, svg_style::panel(p), p.border, 1.5, 10.0));
    s.push_str(&svg::rect(288.0, 32.0, 262.0, 202.0, svg_style::panel(p), p.border, 1.5, 10.0));
    s.push_str(&svg::text(141.0, 24.0, 13.0, 800, p.ink, "middle", "Cut 1: 0 < x < a"));
    s.push_str(&svg::text(419.0, 24.0, 13.0, 800, p.ink, "middle", "Cut 2: a < x < L"));

    // ---- Cut 1: left piece from A to the cut at x ----
    let a_x = 36.0;
    let cut1 = 166.0;
    s.push_str(&svg_style::uw_load(a_x + 6.0, cut1 - 4.0, 86.0, top, 5, STEEL_BLUE));
    s.push_str(&svg::text(a_x + 2.0, 78.0, 12.5, 700, blue_ink(p), "start", "w"));
    s.push_str(&svg_style::beam(a_x, cut1, yb, thick, p));
    s.push_str(&svg::line(cut1, yb - 15.0, cut1, yb + 15.0, p.amber, 2.6));
    s.push_str(&svg::rect(cut1 - 2.2, yb - 12.0, 4.4, 24.0, "url(#hatchDiag)", p.amber, 1.2, 1.0));
    s.push_str(&svg_style::pin_support(a_x, yb, p, 0.56));
    s.push_str(&svg_style::serif_label(a_x - 16.0, yb + 4.0, 14.0, p.text, "end", "A"));
    s.push_str(&svg_style::arrow_v(a_x, 176.0, 136.0, p.amber, 2.4, 6.0, 13.0));
    s.push_str(&svg::text_halo(a_x, 192.0, 12.0, 700, p.ink, p.bg, "middle", "R_A"));
    // Cut face with positive internal V_1 (down on the right face) and M_1 (CCW).
    s.push_str(&svg_style::arrow_v(cut1 + 30.0, 88.0, yb + 2.0, p.amber, 2.6, 6.0, 13.0));
    s.push_str(&svg::text_halo(cut1 + 40.0, 100.0, 12.0, 700, p.ink, p.bg, "start", "V_1(x)"));
    s.push_str(&svg::arc_arrow(cut1, yb, 21.0, 335.0, 210.0, p.amber, 2.2));
    s.push_str(&svg::text_halo(cut1 + 30.0, 156.0, 12.0, 700, p.ink, p.bg, "start", "M_1(x)"));
    s.push_str(&svg_style::dim_h(a_x, cut1, 214.0, "x", p));

    // ---- Cut 2: right piece from the cut at x to B ----
    let cut2 = 376.0;
    let b_x = 524.0;
    let p_x = 452.0;
    s.push_str(&svg_style::uw_load(cut2 + 4.0, b_x - 6.0, 86.0, top, 5, STEEL_BLUE));
    s.push_str(&svg::text(cut2 + 4.0, 78.0, 12.5, 700, blue_ink(p), "start", "w"));
    s.push_str(&svg_style::arrow_v(p_x, 54.0, top, CRIMSON, 2.6, 6.5, 14.0));
    s.push_str(&svg::text_halo(p_x, 46.0, 13.0, 700, crimson_ink(p), p.bg, "middle", "P"));
    s.push_str(&svg_style::beam(cut2, b_x, yb, thick, p));
    s.push_str(&svg::line(cut2, yb - 15.0, cut2, yb + 15.0, p.amber, 2.6));
    s.push_str(&svg::rect(cut2 - 2.2, yb - 12.0, 4.4, 24.0, "url(#hatchDiag)", p.amber, 1.2, 1.0));
    s.push_str(&svg_style::roller_support(b_x, yb, p, 0.56));
    s.push_str(&svg_style::serif_label(b_x + 10.0, yb + 4.0, 14.0, p.text, "start", "B"));
    s.push_str(&svg_style::arrow_v(b_x, 176.0, 136.0, p.amber, 2.4, 6.0, 13.0));
    s.push_str(&svg::text_halo(b_x, 192.0, 12.0, 700, p.ink, p.bg, "middle", "R_B"));
    // Cut face with positive internal V_2 (up on the left face) and M_2 (CW).
    s.push_str(&svg_style::arrow_v(cut2 - 30.0, yb + 2.0, 88.0, p.amber, 2.6, 6.0, 13.0));
    s.push_str(&svg::text_halo(cut2 - 40.0, 100.0, 12.0, 700, p.ink, p.bg, "end", "V_2(x)"));
    s.push_str(&svg::arc_arrow(cut2, yb, 21.0, 205.0, 330.0, p.amber, 2.2));
    s.push_str(&svg::text_halo(cut2 - 30.0, 156.0, 12.0, 700, p.ink, p.bg, "end", "M_2(x)"));
    s.push_str(&svg_style::dim_h(cut2, b_x, 214.0, "L − x", p));

    s.push_str(&svg::text(
        280.0,
        253.0,
        10.5,
        600,
        p.muted,
        "middle",
        "Positive V: down on a right face, up on a left face",
    ));
    s.push_str(&svg::text(
        280.0,
        274.0,
        10.5,
        600,
        p.muted,
        "middle",
        "Positive M: sagging (CCW on right face)",
    ));

    s.push_str(svg::end());
    s
}

/// Step 4: piecewise V(x) and M(x) equations with the zero-shear point x* marked on the beam.
fn render_vm_equations_svg(d: &BeamDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let yb = 84.0;
    let thick = 12.0;
    let xa = d.px(d.a);
    let xs = d.px(d.x_star);
    let v_left = d.r_a - d.w * d.a;
    let v_right = v_left - d.p;

    // Zone labels.
    let z1c = (XL + xa) / 2.0;
    let z2c = (xa + XR) / 2.0;
    s.push_str(&svg::text(
        z1c,
        20.0,
        11.5,
        700,
        p.ink,
        "middle",
        &format!("Zone 1: 0 ≤ x < a = {} {}", svg::fmt(d.a, 3), d.len_unit),
    ));
    s.push_str(&svg::text(
        z2c,
        20.0,
        11.5,
        700,
        p.ink,
        "middle",
        &format!("Zone 2: a < x ≤ L = {} {}", svg::fmt(d.l, 2), d.len_unit),
    ));

    // Shaded beam with translucent zone tints, supports and point load.
    s.push_str(&svg_style::beam(XL, XR, yb, thick, p));
    let tint = |x0: f64, x1: f64, col: &str, op: f64| {
        format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" fill=\"{}\" fill-opacity=\"{}\"/>\n",
            svg::fmt(x0, 2),
            svg::fmt(yb - thick / 2.0 + 1.0, 2),
            svg::fmt(x1 - x0, 2),
            svg::fmt(thick - 2.0, 2),
            col,
            svg::fmt(op, 2)
        )
    };
    s.push_str(&tint(XL + 2.0, xa - 1.0, p.amber, 0.30));
    s.push_str(&tint(xa + 1.0, XR - 2.0, p.sage, 0.28));
    s.push_str(&svg::line(xa, yb - thick / 2.0, xa, yb + thick / 2.0, p.bg, 2.2));
    s.push_str(&svg_style::pin_support(XL, yb, p, 0.5));
    s.push_str(&svg_style::roller_support(XR, yb, p, 0.5));
    s.push_str(&svg_style::serif_label(XL, 124.0, 14.0, p.text, "middle", "A"));
    s.push_str(&svg_style::serif_label(XR, 124.0, 14.0, p.text, "middle", "B"));

    // Point load P at x = a (bold crimson).
    let top_beam = yb - thick / 2.0 - 2.0;
    s.push_str(&svg_style::arrow_v(xa, 50.0, top_beam, CRIMSON, 2.4, 6.5, 13.0));
    s.push_str(&svg::text_halo(xa + 8.0, 63.0, 12.5, 700, crimson_ink(p), p.bg, "start", "P"));

    // Zero-shear location x*: dashed guide, amber dot and label above the beam.
    s.push_str(&svg::dashed(xs, 30.0, xs, yb - thick / 2.0 - 2.0, p.amber, 2.0, "5 4"));
    s.push_str(&svg::circle(xs, yb, 4.2, p.amber, p.bg, 1.5, None));
    let (lx, lx_anchor) = if xs < 140.0 {
        (xs + 6.0, "start")
    } else if xs > 450.0 {
        (xs - 6.0, "end")
    } else {
        (xs, "middle")
    };
    s.push_str(&svg::text_halo(
        lx,
        41.0,
        12.0,
        700,
        p.ink,
        p.bg,
        lx_anchor,
        &format!("x* = {} {}", svg::fmt(d.x_star, 3), d.len_unit),
    ));

    // Four piecewise equation cards.
    let rows = [
        (
            format!(
                "V_1(x) = R_A − w·x = {} − {}·x   (0 ≤ x < {} {})",
                svg::fmt(d.r_a, 2),
                svg::fmt(d.w, 2),
                svg::fmt(d.a, 3),
                d.len_unit
            ),
            format!("V_1(a⁻) = {} {}", svg::fmt(v_left, 2), d.force_unit),
        ),
        (
            format!(
                "M_1(x) = R_A·x − ½·w·x² = {}·x − {}·x²",
                svg::fmt(d.r_a, 2),
                svg::fmt(0.5 * d.w, 2)
            ),
            format!("M_1(a) = {} {}", svg::fmt(d.m_a, 2), d.moment_unit),
        ),
        (
            format!(
                "V_2(x) = R_A − P − w·x = {} − {}·x   ({} < x ≤ {} {})",
                svg::fmt(d.r_a - d.p, 2),
                svg::fmt(d.w, 2),
                svg::fmt(d.a, 3),
                svg::fmt(d.l, 2),
                d.len_unit
            ),
            format!("V_2(a⁺) = {} {}", svg::fmt(v_right, 2), d.force_unit),
        ),
        (
            "M_2(x) = R_A·x − P·(x − a) − ½·w·x²".to_string(),
            format!("M_2(L) = 0 {}", d.moment_unit),
        ),
    ];
    for (i, (left, right)) in rows.iter().enumerate() {
        let y = 132.0 + i as f64 * 30.0;
        s.push_str(&svg::rect(4.0, y, 552.0, 28.0, svg_style::panel(p), p.border, 1.2, 8.0));
        s.push_str(&svg::rect(7.0, y + 5.0, 2.5, 18.0, p.amber, "none", 0.0, 1.5));
        s.push_str(&svg::text(12.0, y + 19.0, 11.5, 600, p.text, "start", left));
        s.push_str(&svg::text(550.0, y + 19.0, 11.0, 700, p.ink, "end", right));
    }

    s.push_str(&svg::text_halo(
        280.0,
        273.0,
        12.5,
        700,
        p.ink,
        p.bg,
        "middle",
        &format!(
            "Zero shear: x* = {} {}  →  M_max = {} {}",
            svg::fmt(d.x_star, 3),
            d.len_unit,
            svg::fmt(d.m_max, 2),
            d.moment_unit
        ),
    ));

    s.push_str(svg::end());
    s
}

/// Step 5: aligned Shear V(x) and Bending Moment M(x) plots under a mini beam schematic.
/// Positive and negative shear share one dynamic scale so the jump at x = a stays clear.
fn render_vm_graphs_svg(d: &BeamDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let x0 = 72.0;
    let x1 = 512.0;
    let px = |x: f64| x0 + (x1 - x0) * (x / d.l);
    let xa = px(d.a);
    let xs = px(d.x_star);
    let v_left = d.r_a - d.w * d.a;
    let v_right = v_left - d.p;

    // ---- Mini shaded beam schematic ----
    let yb = 48.0;
    s.push_str(&svg_style::beam(x0, x1, yb, 8.0, p));
    s.push_str(&svg_style::pin_support(x0, yb, p, 0.36));
    s.push_str(&svg_style::roller_support(x1, yb, p, 0.36));
    s.push_str(&svg_style::serif_label(x0 - 12.0, yb + 5.0, 13.0, p.text, "end", "A"));
    s.push_str(&svg_style::serif_label(x1 + 12.0, yb + 5.0, 13.0, p.text, "start", "B"));
    s.push_str(&svg_style::arrow_v(xa, 26.0, yb - 7.5, CRIMSON, 2.2, 5.0, 10.0));
    s.push_str(&svg::text(
        xa,
        21.0,
        11.0,
        700,
        crimson_ink(p),
        "middle",
        &format!("P = {} {}", svg::fmt(d.p, 2), d.force_unit),
    ));

    // ---- Shear panel (one dynamic scale for positive and negative lobes) ----
    let v_top = d.r_a.max(v_left).max(0.0).max(1e-9);
    let v_bot = d.r_b.max(-v_right).max(0.0).max(1e-9);
    let v_scale = 62.0 / (v_top + v_bot);
    let y_v = 102.0 + v_top * v_scale;
    let yv = |v: f64| y_v - v * v_scale;
    s.push_str(&svg::text(
        24.0,
        86.0,
        11.0,
        800,
        p.muted,
        "start",
        &format!("Shear V(x) [{}]", d.force_unit),
    ));
    s.push_str(&svg::line(x0 - 8.0, y_v, x1 + 10.0, y_v, svg_style::cad(p), 1.5));

    // Shaded areas between the shear curve and the zero axis.
    s.push_str(&svg::polygon_opacity(
        &[(x0, y_v), (x0, yv(d.r_a)), (xa, yv(v_left)), (xa, y_v)],
        p.amber,
        0.22,
    ));
    s.push_str(&svg::polygon_opacity(
        &[(xa, y_v), (xa, yv(v_right)), (x1, yv(-d.r_b)), (x1, y_v)],
        svg_style::STEEL_BLUE,
        0.18,
    ));

    // ---- Moment panel ----
    let y_m = 266.0;
    let ym = |m: f64| y_m - (m / d.m_max.max(1e-9)) * 48.0;
    s.push_str(&svg::text(
        24.0,
        186.0,
        11.0,
        800,
        p.muted,
        "start",
        &format!("Bending moment M(x) [{}]", d.moment_unit),
    ));
    s.push_str(&svg::line(x0 - 8.0, y_m, x1 + 10.0, y_m, svg_style::cad(p), 1.5));

    // Moment curve samples (quadratic in each zone) with a translucent area fill.
    let mut curve: Vec<(f64, f64)> = Vec::new();
    let n = 28;
    for i in 0..=n {
        let x = d.a * i as f64 / n as f64;
        curve.push((px(x), ym(d.m_at(x))));
    }
    for i in 1..=n {
        let x = d.a + (d.l - d.a) * i as f64 / n as f64;
        curve.push((px(x), ym(d.m_at(x))));
    }
    let mut fill = vec![(x0, y_m)];
    fill.extend_from_slice(&curve);
    fill.push((x1, y_m));
    s.push_str(&svg::path_opacity(&svg::closed_path(&fill), p.amber, 0.16, "none", 0.0));

    // Alignment guides: x = a (muted, when it differs from x*) and x = x* (amber).
    let m_a_distinct = (d.x_star - d.a).abs() > 0.02 * d.l;
    if m_a_distinct {
        s.push_str(&svg::dashed(xa, 50.0, xa, 274.0, p.muted, 1.2, "3 5"));
    }
    s.push_str(&svg::dashed(xs, 50.0, xs, 274.0, p.amber, 1.7, "5 4"));

    // Shear curve (piecewise linear with the jump at x = a) and moment curve.
    let v_pts = [(x0, yv(d.r_a)), (xa, yv(v_left)), (xa, yv(v_right)), (x1, yv(-d.r_b))];
    s.push_str(&svg::path(&svg::polyline_path(&v_pts), "none", p.text, 2.6));
    s.push_str(&svg::line(xa, yv(v_left), xa, yv(v_right), CRIMSON, 2.8));
    s.push_str(&svg::path(&svg::polyline_path(&curve), "none", p.text, 2.6));

    // x* callout between the mini beam and the shear panel title row.
    let (xlx, xl_anchor) = if xs > 420.0 { (xs - 8.0, "end") } else { (xs + 8.0, "start") };
    s.push_str(&svg::text_halo(
        xlx,
        80.0,
        11.5,
        700,
        p.ink,
        p.bg,
        xl_anchor,
        &format!("x* = {} {}", svg::fmt(d.x_star, 2), d.len_unit),
    ));

    // Shear annotations.
    s.push_str(&svg::circle(xs, y_v, 3.8, p.amber, p.bg, 1.5, None));
    s.push_str(&svg::text_halo(
        x0 + 6.0,
        yv(d.r_a) + 15.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "start",
        &format!("R_A = {}", svg::fmt(d.r_a, 2)),
    ));
    s.push_str(&svg::text_halo(
        x1 - 4.0,
        yv(-d.r_b) + 15.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "end",
        &format!("−R_B = {}", svg::fmt(d.r_b, 2)),
    ));
    let (jx, janchor) = if xa > 420.0 { (xa - 10.0, "end") } else { (xa + 10.0, "start") };
    s.push_str(&svg::text_halo(
        jx,
        y_v - 9.0,
        11.5,
        700,
        p.ink,
        p.bg,
        janchor,
        &format!("jump = P = {} {}", svg::fmt(d.p, 2), d.force_unit),
    ));

    // Moment annotations: peak value above the hump, M(a) when distinct.
    let lx = xs.clamp(190.0, 420.0);
    s.push_str(&svg::circle(xs, ym(d.m_max), 4.2, p.amber, p.bg, 1.5, None));
    s.push_str(&svg::text_halo(
        lx,
        ym(d.m_max) - 8.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "middle",
        &format!("M_max = {} {}", svg::fmt(d.m_max, 2), d.moment_unit),
    ));
    if m_a_distinct {
        s.push_str(&svg::circle(xa, ym(d.m_a), 3.4, p.amber, p.bg, 1.4, None));
        let (ma_x, ma_anchor) = if xa > 400.0 { (xa - 9.0, "end") } else { (xa + 9.0, "start") };
        s.push_str(&svg::text_halo(
            ma_x,
            ym(d.m_a) + 16.0,
            11.0,
            600,
            p.muted,
            p.bg,
            ma_anchor,
            &format!("M(a) = {}", svg::fmt(d.m_a, 2)),
        ));
    }
    s.push_str(&svg::text(x0 - 10.0, y_m + 4.0, 10.5, 600, p.muted, "end", "0"));
    s.push_str(&svg::text(x1 + 10.0, y_m + 4.0, 10.5, 600, p.muted, "start", "x"));

    s.push_str(svg::end());
    s
}

/// Handwritten engineering-pad sheets for the five beam steps (560x240 each).
fn math_sheets(d: &BeamDiagram) -> Vec<Sheet> {
    let (fu, mu, lu, wu) = (d.force_unit, d.moment_unit, d.len_unit, d.line_unit);
    let w_s = svg::fmt(d.w, 2);
    let l_s = svg::fmt(d.l, 2);
    let a_s = svg::fmt(d.a, 3);
    let p_s = svg::fmt(d.p, 2);
    let wt_s = svg::fmt(d.w_total, 2);
    let ra_s = svg::fmt(d.r_a, 2);
    let rb_s = svg::fmt(d.r_b, 2);
    let vmax_s = svg::fmt(d.v_max, 2);
    let mmax_s = svg::fmt(d.m_max, 2);
    let xs_s = svg::fmt(d.x_star, 3);
    let half_w_s = svg::fmt(0.5 * d.w, 2);
    let l2_s = svg::fmt(d.l / 2.0, 2);
    let ra_p_s = svg::fmt(d.r_a - d.p, 2);
    let v_left = d.r_a - d.w * d.a;
    let v_right = v_left - d.p;
    let vl_s = svg::fmt(v_left, 2);
    let vr_s = svg::fmt(v_right, 2);

    // 1) Free-body diagram: replace the UDL with its resultant W at L/2.
    let s1 = Sheet::new("1) Free-Body Diagram — Resultant of UDL")
        .eq("ΣF_x = 0:  R_{Ax} = \\hl{0}")
        .eq(&format!("W = w · L = {w_s} {wu} × {l_s} {lu}"))
        .eq(&format!(
            "W = \\hl{{{wt_s} {fu} (↓)}}  \\text{{at}}  x = \\frac{{L}}{{2}} = {l2_s} {lu}"
        ))
        .note(&format!("P = {p_s} {fu} (↓)  \\text{{acts at}}  x = a = {a_s} {lu}"));

    // 2) Equilibrium: ΣM_A = 0 gives R_B, then ΣF_y = 0 gives R_A.
    let s2 = Sheet::new("2) Equilibrium Equations — Reactions at A & B")
        .eq("ΣM_A = 0:  R_B · L − P · a − W · \\frac{L}{2} = 0")
        .eq(&format!(
            "R_B = \\frac{{P · a + W · (L/2)}}{{L}} = \\hl{{{rb_s} {fu} (↑)}}"
        ))
        .eq(&format!(
            "ΣF_y = 0:  R_A = P + W − R_B = \\hl{{{ra_s} {fu} (↑)}}"
        ))
        .note("Take moments about pin A; counter-clockwise moments are positive.");

    // 3) Method of sections: positive internal shear and moment in each cut.
    let s3 = Sheet::new("3) Method of Sections — Cut 1 & Cut 2")
        .eq("\\text{Cut 1: } (0 < x < a) \\quad \\hl{V_1(x) = R_A − w·x}")
        .eq("M_1(x) = R_A·x − \\frac{1}{2} w·x^{2}")
        .eq("\\text{Cut 2: } (a < x < L) \\quad \\hl{V_2(x) = R_A − P − w·x}")
        .eq("M_2(x) = R_A·x − P·(x − a) − \\frac{1}{2} w·x^{2}");

    // 4) Piecewise V(x) & M(x) with the zero-shear location x*.
    let zero_line = if (d.x_star - d.a).abs() < 1e-9 {
        format!("V(x^{{*}}) = 0 \\text{{ at }} x^{{*}} = a = \\hl{{{a_s} {lu}}}")
    } else if d.x_star < d.a {
        format!(
            "x^{{*}} = \\frac{{R_A}}{{w}} = \\frac{{{ra_s}}}{{{w_s}}} = \\hl{{{xs_s} {lu}}}"
        )
    } else {
        format!(
            "x^{{*}} = \\frac{{R_A − P}}{{w}} = \\frac{{{ra_p_s}}}{{{w_s}}} = \\hl{{{xs_s} {lu}}}"
        )
    };
    let s4 = Sheet::new("4) Shear & Moment — Locate Zero Shear x*")
        .eq(&format!("V_1(x) = R_A − w·x = {ra_s} − {w_s}·x"))
        .eq(&format!(
            "M_1(x) = R_A·x − \\frac{{1}}{{2}} w·x^{{2}} = {ra_s}·x − {half_w_s}·x^{{2}}"
        ))
        .eq(&format!("V_2(x) = R_A − P − w·x = {ra_p_s} − {w_s}·x"))
        .eq(&zero_line);

    // 5) Diagram summary: maximum shear, maximum moment and the jump at x = a.
    let m_max_line = if d.x_star > d.a + 1e-9 {
        format!(
            "M_{{max}} = R_Ax^{{*}} − P(x^{{*}} − a) − \\frac{{1}}{{2}}w(x^{{*}})^{{2}} = \\hl{{{mmax_s} {mu}}}"
        )
    } else {
        format!(
            "M_{{max}} = R_Ax^{{*}} − \\frac{{1}}{{2}}w(x^{{*}})^{{2}} = \\hl{{{mmax_s} {mu}}}"
        )
    };
    let s5 = Sheet::new("5) V & M Diagrams — Maximum Values")
        .eq(&format!(
            "|V_{{max}}| = max(|R_A|, |R_B|) = \\hl{{{vmax_s} {fu}}}"
        ))
        .eq(&format!(
            "M_{{max}} = M(x^{{*}}) \\text{{ at }} x^{{*}} = {xs_s} {lu}"
        ))
        .eq(&m_max_line)
        .note(&format!(
            "V \\text{{ jumps at }} x = a: {} → {} {fu}",
            vl_s.replace('-', "−"),
            vr_s.replace('-', "−")
        ));

    vec![s1, s2, s3, s4, s5]
}

impl ProblemGenerator for BeamShearMoment {
    fn course(&self) -> &'static str {
        "Mechanics of Materials"
    }

    fn archetype_id(&self) -> &'static str {
        "mom.beam_shear_moment"
    }

    fn archetype_name(&self) -> &'static str {
        "Beam Internal Loading & Shear-Moment Diagrams"
    }

    fn short_name(&self) -> &'static str {
        "Beam V & M Diagrams"
    }

    fn generate(&self, seed: u64, unit_system: UnitSystem) -> GeneratedProblem {
        let mut rng = rng_for(seed, self.archetype_id());
        let us = unit_system.is_us();
        let (len_unit, force_unit, line_unit, moment_unit) = if us {
            ("ft", "kip", "kip/ft", "kip·ft")
        } else {
            ("m", "kN", "kN/m", "kN·m")
        };

        let (l, p, w): (f64, f64, f64) = if us {
            let l = rng.pick_copied(&[8.0, 10.0, 12.0, 15.0, 16.0, 18.0, 20.0]);
            let p = rng.pick_copied(&[2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]);
            let w = rng.pick_copied(&[0.5, 0.75, 1.0, 1.25, 1.5, 2.0]);
            (l, p, w)
        } else {
            let l = rng.pick_copied(&[4.0, 5.0, 6.0, 8.0, 10.0]);
            let p = rng.pick_copied(&[6.0, 8.0, 10.0, 12.0, 15.0, 18.0, 20.0, 24.0]);
            let w = rng.pick_copied(&[1.0, 2.0, 2.5, 3.0, 4.0, 5.0]);
            (l, p, w)
        };
        let frac: f64 = rng.pick_copied(&[0.25, 0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6, 0.65, 0.7, 0.75]);
        let a = l * frac;

        // Reactions (upward positive).
        let w_total = w * l;
        let r_b = (p * a + 0.5 * w * l * l) / l;
        let r_a = p + w_total - r_b;
        let v_max = r_a.abs().max(r_b.abs());

        // Exact zero-shear location x* (left of a, at a, or right of a).
        let x_before = r_a / w;
        let v_left = r_a - w * a; // just left of the point load
        let v_right = v_left - p; // just right of the point load
        let x_star;
        let zero_note;
        if x_before < a - 1e-12 {
            x_star = x_before;
            zero_note = format!(
                "Zero shear occurs left of the point load: x* = R_A / w = {} / {} = {} {} (< a).",
                svg::fmt(r_a, 2),
                svg::fmt(w, 2),
                svg::fmt(x_star, 3),
                len_unit
            );
        } else if v_left >= -1e-12 && v_right <= 1e-12 {
            x_star = a;
            zero_note = format!(
                "Shear changes sign across the point load: x* = a = {} {}.",
                svg::fmt(a, 3),
                len_unit
            );
        } else {
            x_star = (r_a - p) / w;
            zero_note = format!(
                "Zero shear occurs right of the point load: x* = (R_A − P) / w = ({} − {}) / {} = {} {} (> a).",
                svg::fmt(r_a, 2),
                svg::fmt(p, 2),
                svg::fmt(w, 2),
                svg::fmt(x_star, 3),
                len_unit
            );
        }
        let m_at = |x: f64| {
            let point_term = if x > a + 1e-12 { p * (x - a) } else { 0.0 };
            r_a * x - 0.5 * w * x * x - point_term
        };
        let m_max = m_at(x_star);
        let m_a = m_at(a);

        let d = BeamDiagram {
            l,
            a,
            p,
            w,
            r_a,
            r_b,
            w_total,
            v_max,
            x_star,
            m_max,
            m_a,
            len_unit,
            force_unit,
            line_unit,
            moment_unit,
        };

        let checkpoints = vec![
            Checkpoint::new(
                "Reaction at pin A",
                "R_A",
                r_a,
                force_unit,
                "Take moments about A to find R_B first, then use ΣF_y = 0: R_A = P + w·L − R_B.",
                1,
            ),
            Checkpoint::new(
                "Reaction at roller B",
                "R_B",
                r_b,
                force_unit,
                "ΣM_A = 0 gives R_B·L = P·a + w·L·(L/2), so R_B = (P·a + 0.5·w·L²) / L.",
                1,
            ),
            Checkpoint::new(
                "Maximum shear force magnitude",
                "|V_max|",
                v_max,
                force_unit,
                "Shear jumps at the supports and at the point load. The extreme value is the larger of |R_A| and |R_B|.",
                3,
            ),
            Checkpoint::new(
                "Maximum bending moment",
                "M_max",
                m_max,
                moment_unit,
                "Locate zero shear first: x* = R_A/w (< a), x* = a (sign change across P), or x* = (R_A − P)/w (> a). Then evaluate M(x*).",
                4,
            ),
        ];

        let prompt_text = format!(
            "A simply supported beam spans L = {} {} between a pin support at A (x = 0) and a roller support at B (x = L). A downward point load P = {} {} acts at a = {} {} from A, and a downward uniform distributed load w = {} {} acts over the full span. Draw the FBD, find the support reactions, derive V(x) and M(x), and determine |V_max| and M_max.",
            svg::fmt(l, 2),
            len_unit,
            svg::fmt(p, 2),
            force_unit,
            svg::fmt(a, 3),
            len_unit,
            svg::fmt(w, 2),
            line_unit
        );

        let givens = vec![
            ("Span L".to_string(), format!("{} {}", svg::fmt(l, 2), len_unit)),
            ("Point load P".to_string(), format!("{} {}", svg::fmt(p, 2), force_unit)),
            (
                "Load position a".to_string(),
                format!("{} {} from A", svg::fmt(a, 3), len_unit),
            ),
            ("Uniform load w".to_string(), format!("{} {}", svg::fmt(w, 2), line_unit)),
        ];

        let zero_eq = if (x_star - a).abs() < 1e-9 {
            format!(
                "V jumps from {} to {} across P:  x* = a = {} {}  →  M_max = {} {}",
                svg::fmt(v_left, 2),
                svg::fmt(v_right, 2),
                svg::fmt(a, 3),
                len_unit,
                svg::fmt(m_max, 2),
                moment_unit
            )
        } else if x_star < a {
            format!(
                "V(x*) = 0 (left of a):  x* = R_A / w = {} / {} = {} {}  →  M_max = {} {}",
                svg::fmt(r_a, 2),
                svg::fmt(w, 2),
                svg::fmt(x_star, 3),
                len_unit,
                svg::fmt(m_max, 2),
                moment_unit
            )
        } else {
            format!(
                "V(x*) = 0 (right of a):  x* = (R_A − P) / w = ({} − {}) / {} = {} {}  →  M_max = {} {}",
                svg::fmt(r_a, 2),
                svg::fmt(p, 2),
                svg::fmt(w, 2),
                svg::fmt(x_star, 3),
                len_unit,
                svg::fmt(m_max, 2),
                moment_unit
            )
        };

        let step_specs: Vec<(&str, String, Vec<String>, fn(&BeamDiagram, &Palette) -> String)> = vec![
            (
                "1. FBD",
                "Replace the pin at A with reactions R_Ax and R_Ay, and the roller at B with R_By. Replace the uniform load w over the full span with its single resultant W = w·L acting at the midpoint L/2. The point load P stays at x = a.".to_string(),
                vec![
                    "ΣF_x = 0  →  R_Ax = 0".to_string(),
                    format!(
                        "W = w·L = {} {} × {} {} = {} {}",
                        svg::fmt(w, 2),
                        line_unit,
                        svg::fmt(l, 2),
                        len_unit,
                        svg::fmt(w_total, 2),
                        force_unit
                    ),
                    format!(
                        "W acts at L/2 = {} {};  P = {} {} acts at a = {} {}",
                        svg::fmt(l / 2.0, 2),
                        len_unit,
                        svg::fmt(p, 2),
                        force_unit,
                        svg::fmt(a, 3),
                        len_unit
                    ),
                ],
                render_fbd_svg,
            ),
            (
                "2. ΣF / ΣM",
                "Take moments about the pin A: R_Ax and R_Ay pass through A, so only R_By, P and W produce moments. Solve ΣM_A = 0 for R_B, then use vertical equilibrium ΣF_y = 0 to get R_A.".to_string(),
                vec![
                    format!(
                        "ΣM_A = 0:  R_B·L = P·a + W·(L/2)  →  R_B = ({}·{} + {}·{}) / {} = {} {}",
                        svg::fmt(p, 2),
                        svg::fmt(a, 3),
                        svg::fmt(w_total, 2),
                        svg::fmt(l / 2.0, 2),
                        svg::fmt(l, 2),
                        svg::fmt(r_b, 2),
                        force_unit
                    ),
                    format!(
                        "ΣF_y = 0:  R_A = P + W − R_B = {} + {} − {} = {} {}",
                        svg::fmt(p, 2),
                        svg::fmt(w_total, 2),
                        svg::fmt(r_b, 2),
                        svg::fmt(r_a, 2),
                        force_unit
                    ),
                ],
                render_equilibrium_svg,
            ),
            (
                "3. Section Cuts",
                "Cut the beam at distance x from A. For 0 < x < a keep the left piece: R_A and the UDL over length x act on it. For a < x < L keep the right piece: P and R_B act on it. On the cut face, positive shear V points down on a right face and up on a left face; positive moment M is sagging.".to_string(),
                vec![
                    "Cut 1 (0 < x < a):  V_1(x) = R_A − w·x   ·   M_1(x) = R_A·x − ½·w·x²".to_string(),
                    "Cut 2 (a < x < L):  V_2(x) = R_A − P − w·x   ·   M_2(x) = R_A·x − P·(x − a) − ½·w·x²".to_string(),
                ],
                render_cuts_svg,
            ),
            (
                "4. V(x) & M(x)",
                format!(
                    "Substitute the reactions: shear is linear in each zone with slope −w and drops by P at x = a. {zero_note} The bending moment is largest where shear crosses zero, so solve V(x*) = 0 and substitute x* into M(x)."
                ),
                vec![
                    format!(
                        "V_1(x) = R_A − w·x = {} − {}·x   (0 ≤ x < {} {})",
                        svg::fmt(r_a, 2),
                        svg::fmt(w, 2),
                        svg::fmt(a, 3),
                        len_unit
                    ),
                    format!(
                        "M_1(x) = R_A·x − ½·w·x² = {}·x − {}·x²",
                        svg::fmt(r_a, 2),
                        svg::fmt(0.5 * w, 2)
                    ),
                    format!(
                        "V_2(x) = R_A − P − w·x = {} − {}·x   ({} < x ≤ {} {})",
                        svg::fmt(r_a - p, 2),
                        svg::fmt(w, 2),
                        svg::fmt(a, 3),
                        svg::fmt(l, 2),
                        len_unit
                    ),
                    format!(
                        "M_2(x) = R_A·x − P·(x − a) − ½·w·x² = {}·x − {}·(x − {}) − {}·x²",
                        svg::fmt(r_a, 2),
                        svg::fmt(p, 2),
                        svg::fmt(a, 3),
                        svg::fmt(0.5 * w, 2)
                    ),
                    zero_eq.clone(),
                ],
                render_vm_equations_svg,
            ),
            (
                "5. V & M Graphs",
                "Plot V(x) and M(x) on the same x-scale directly under the beam. The shaded areas show the sign of each zone, the jump at x = a equals P, and the peak of M(x) sits directly below the zero crossing x*.".to_string(),
                vec![
                    format!(
                        "|V_max| = max(|R_A|, |R_B|) = max({}, {}) = {} {}",
                        svg::fmt(r_a, 2),
                        svg::fmt(r_b, 2),
                        svg::fmt(v_max, 2),
                        force_unit
                    ),
                    format!(
                        "M_max = M(x*) = {} {} at x* = {} {}",
                        svg::fmt(m_max, 2),
                        moment_unit,
                        svg::fmt(x_star, 3),
                        len_unit
                    ),
                    format!(
                        "M(a) = {} {};  V jumps at x = a from {} to {} {}",
                        svg::fmt(m_a, 2),
                        moment_unit,
                        svg::fmt(v_left, 2),
                        svg::fmt(v_right, 2),
                        force_unit
                    ),
                ],
                render_vm_graphs_svg,
            ),
        ];

        let sheets = math_sheets(&d);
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
                    diagram_svg_light: render(&d, &LIGHT),
                    diagram_svg_dark: render(&d, &DARK),
                    math_sheet_light: mathsheet::render(sheet, false),
                    math_sheet_dark: mathsheet::render(sheet, true),
                }
            })
            .collect();

        let formulas = vec![
            (
                "ΣF_y = 0:  R_A + R_B = P + w·L".to_string(),
                "Upward reactions are positive.".to_string(),
            ),
            (
                "ΣM_A = 0:  R_B = (P·a + ½·w·L²) / L".to_string(),
                "Counter-clockwise moments are positive about A; both loads act downward.".to_string(),
            ),
            (
                "V_1(x) = R_A − w·x;  M_1(x) = R_A·x − ½·w·x²   (0 ≤ x < a)".to_string(),
                "Cut left of the point load: shear is positive when it rotates a cut segment clockwise.".to_string(),
            ),
            (
                "V_2(x) = R_A − P − w·x;  M_2(x) = R_A·x − P·(x − a) − ½·w·x²   (a < x ≤ L)".to_string(),
                "Cut right of the point load; sagging (concave-up) bending moment is positive.".to_string(),
            ),
            (
                "|V_max| = max(|R_A|, |R_B|);  M_max = M(x*) where V(x*) = 0".to_string(),
                "x* = R_A/w (< a), x* = a (sign change across P), or x* = (R_A − P)/w (> a).".to_string(),
            ),
            (
                "1 kip = 1000 lb;  1 ft = 0.3048 m".to_string(),
                "US: kip and kip·ft; SI: kN and kN·m.".to_string(),
            ),
        ];

        GeneratedProblem {
            seed,
            course: self.course().to_string(),
            archetype_id: self.archetype_id().to_string(),
            archetype_name: self.archetype_name().to_string(),
            unit_system: unit_system.as_str().to_string(),
            prompt_text,
            givens,
            setup_svg_light: render_setup_svg(&d, &LIGHT),
            setup_svg_dark: render_setup_svg(&d, &DARK),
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
    fn beam_25_seeds_both_unit_systems() {
        let gen = BeamShearMoment;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let us = unit.is_us();
            let (len_unit, force_unit, line_unit, moment_unit) = if us {
                ("ft", "kip", "kip/ft", "kip·ft")
            } else {
                ("m", "kN", "kN/m", "kN·m")
            };
            for seed in 0..25u64 {
                let seed = 1000 + seed;
                let problem = gen.generate(seed, unit);
                assert_eq!(problem.course, "Mechanics of Materials");
                assert_eq!(problem.unit_system, unit.as_str());
                assert_eq!(problem.steps.len(), 5);
                assert_eq!(problem.checkpoints.len(), 4);
                assert_eq!(problem.setup_svg_light, gen.generate(seed, unit).setup_svg_light);

                let l = leading_f64(&problem.givens[0].1);
                let p = leading_f64(&problem.givens[1].1);
                let a = leading_f64(&problem.givens[2].1);
                let w = leading_f64(&problem.givens[3].1);
                assert!(l > 0.0 && p > 0.0 && w > 0.0);
                assert!(
                    a >= 0.25 * l - 1e-9 && a <= 0.75 * l + 1e-9,
                    "a/L outside [0.25, 0.75]: {}",
                    a / l
                );

                let cps = &problem.checkpoints;
                for cp in cps {
                    assert!(cp.expected_value.is_finite());
                    assert!(!cp.hint.is_empty());
                    assert_eq!(cp.tolerance_pct, 2.0);
                }
                let r_a = cps[0].expected_value;
                let r_b = cps[1].expected_value;
                let v_max = cps[2].expected_value;
                let m_max = cps[3].expected_value;

                // Equilibrium from the givens.
                approx(r_a + r_b, p + w * l, 1e-9, 1e-9, "ΣF_y = 0");
                approx(r_b * l, p * a + w * l * l / 2.0, 1e-9, 1e-9, "ΣM_A = 0");
                approx(r_a * l, p * (l - a) + w * l * l / 2.0, 1e-9, 1e-9, "ΣM_B = 0");
                assert!(r_a > 0.0 && r_b > 0.0, "upward reactions");
                approx(v_max, r_a.max(r_b), 1e-12, 1e-12, "|V_max| = max(R_A, R_B)");
                assert!(v_max > 0.0);

                // M_max matches the closed-form interior maximum and beats a dense sweep.
                let m_at = |x: f64| r_a * x - 0.5 * w * x * x - if x > a { p * (x - a) } else { 0.0 };
                let x_before = r_a / w;
                let v_left = r_a - w * a;
                let v_right = v_left - p;
                let m_closed = if x_before < a - 1e-12 {
                    r_a * r_a / (2.0 * w)
                } else if v_left >= -1e-12 && v_right <= 1e-12 {
                    m_at(a)
                } else {
                    let v_after = r_a - p - w * a;
                    m_at(a) + v_after * v_after / (2.0 * w)
                };
                approx(m_max, m_closed, 1e-9 * m_max.max(1.0), 1e-9, "M_max closed form");
                assert!(m_max > 0.0);
                assert!(m_at(a) <= m_max + 1e-9, "M(a) exceeds M_max");
                let steps = 400;
                for i in 0..=steps {
                    let x = l * i as f64 / steps as f64;
                    assert!(m_at(x) <= m_max + 1e-7, "sampled M({x}) exceeds M_max");
                }

                // Units and linked steps.
                assert_eq!(cps[0].unit, force_unit);
                assert_eq!(cps[1].unit, force_unit);
                assert_eq!(cps[2].unit, force_unit);
                assert_eq!(cps[3].unit, moment_unit);
                assert_eq!(cps[0].linked_step_index, 1);
                assert_eq!(cps[1].linked_step_index, 1);
                assert_eq!(cps[2].linked_step_index, 3);
                assert_eq!(cps[3].linked_step_index, 4);

                // Step titles and equations carry the substituted numbers.
                let titles: Vec<&str> = problem.steps.iter().map(|s| s.short_title.as_str()).collect();
                assert_eq!(
                    titles,
                    vec!["1. FBD", "2. ΣF / ΣM", "3. Section Cuts", "4. V(x) & M(x)", "5. V & M Graphs"]
                );
                let all_eq: String = problem
                    .steps
                    .iter()
                    .flat_map(|s| s.equations.iter())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(all_eq.contains(&format!("= {} {}", svg::fmt(r_b, 2), force_unit)));
                assert!(all_eq.contains(&format!("= {} {}", svg::fmt(r_a, 2), force_unit)));
                assert!(all_eq.contains(&format!("= {} {}", svg::fmt(v_max, 2), force_unit)));
                assert!(all_eq.contains(&format!("= {} {}", svg::fmt(m_max, 2), moment_unit)));
                assert!(problem.steps[3].equations.iter().any(|e| e.contains("x*")));
                assert!(problem.steps[4].equations.iter().any(|e| e.contains("M_max")));

                // Clean setup diagram labels (no reactions) and every step diagram.
                let need = [
                    format!("L = {} {}", svg::fmt(l, 2), len_unit),
                    format!("a = {} {}", svg::fmt(a, 3), len_unit),
                    format!("P = {} {}", svg::fmt(p, 2), force_unit),
                    format!("w = {} {}", svg::fmt(w, 2), line_unit),
                ];
                let refs: Vec<&str> = need.iter().map(|s| s.as_str()).collect();
                assert_problem_svgs(&problem, &refs);
                assert!(!problem.setup_svg_light.contains("R_A"), "setup must not spoil reactions");
                assert!(problem.steps[0].diagram_svg_light.contains("R_Ax"));
                assert!(problem.steps[0].diagram_svg_light.contains("R_By"));
                assert!(problem.steps[0].diagram_svg_light.contains(&format!("W = w·L = {} {}", svg::fmt(w * l, 2), force_unit)));
                assert!(problem.steps[1].diagram_svg_light.contains("ΣM_A = 0"));
                assert!(problem.steps[1].diagram_svg_light.contains(&format!("R_B = {} {}", svg::fmt(r_b, 2), force_unit)));
                assert!(problem.steps[2].diagram_svg_light.contains("Cut 1: 0 &lt; x &lt; a"));
                assert!(problem.steps[2].diagram_svg_light.contains("Cut 2: a &lt; x &lt; L"));
                assert!(problem.steps[2].diagram_svg_light.contains("V_1(x)"));
                assert!(problem.steps[2].diagram_svg_light.contains("M_2(x)"));
                assert!(problem.steps[3].diagram_svg_light.contains("x* = "));
                assert!(problem.steps[4].diagram_svg_light.contains("Shear V(x)"));
                assert!(problem.steps[4].diagram_svg_light.contains("Bending moment M(x)"));
                assert!(problem.steps[4].diagram_svg_light.contains(&format!("M_max = {} {}", svg::fmt(m_max, 2), moment_unit)));
                assert!(problem.steps[4].diagram_svg_light.contains("jump = P = "));
            }
        }
    }

    #[test]
    fn beam_zero_shear_branches_are_all_covered() {
        let gen = BeamShearMoment;
        let (mut left, mut kink, mut right) = (0, 0, 0);
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            for seed in 1000..1025u64 {
                let problem = gen.generate(seed, unit);
                let p = leading_f64(&problem.givens[1].1);
                let a = leading_f64(&problem.givens[2].1);
                let w = leading_f64(&problem.givens[3].1);
                let r_a = problem.checkpoints[0].expected_value;
                let x_before = r_a / w;
                let v_left = r_a - w * a;
                let v_right = v_left - p;
                if x_before < a - 1e-12 {
                    left += 1;
                } else if v_left >= -1e-12 && v_right <= 1e-12 {
                    kink += 1;
                } else {
                    right += 1;
                }
            }
        }
        assert!(left > 0, "left-of-load zero-shear branch not exercised");
        assert!(kink > 0, "sign-change-at-load branch not exercised");
        assert!(right > 0, "right-of-load zero-shear branch not exercised");
    }

    #[test]
    fn beam_deterministic_and_seed_sensitive() {
        let gen = BeamShearMoment;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let a = gen.generate(4242, unit);
            let b = gen.generate(4242, unit);
            assert_eq!(a, b, "beam generator is not deterministic");
            let c = gen.generate(4243, unit);
            assert_ne!(a.checkpoints, c.checkpoints, "beam generator ignores the seed");
        }
    }

    #[test]
    fn beam_diagrams_are_shaded_and_math_sheets_use_pad_math() {
        let gen = BeamShearMoment;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let problem = gen.generate(1000, unit);
            for svg in [&problem.setup_svg_light, &problem.setup_svg_dark] {
                for needle in [
                    "url(#gBeam)",
                    "url(#gStone)",
                    "url(#gDisk)",
                    "url(#hatchDiag)",
                    "id=\"hatchCross\"",
                    "#D63B47",
                    "#2B6CB0",
                    "Georgia",
                    "text-anchor=\"end\">A</text>",
                ] {
                    assert!(svg.contains(needle), "setup SVG missing {needle}");
                }
            }
            // Step diagrams inherit the shaded style.
            let fbd = &problem.steps[0].diagram_svg_light;
            assert!(fbd.contains("url(#gBeam)") && fbd.contains("#D63B47") && fbd.contains("#2B6CB0"));
            let cuts = &problem.steps[2].diagram_svg_light;
            assert!(cuts.contains("url(#hatchDiag)") && cuts.contains("url(#gStone)"));
            let graphs = &problem.steps[4].diagram_svg_dark;
            assert!(graphs.contains("url(#gBeam)") && graphs.contains("url(#gDisk)"));
            assert!(graphs.contains("#D63B47"));

            // Handwritten math sheets: pad grid, Kalam font, fraction bars, highlights.
            for dark in [false, true] {
                for step in &problem.steps {
                    let sheet = if dark { &step.math_sheet_dark } else { &step.math_sheet_light };
                    assert!(sheet.contains("url(#padGridMajor)") && sheet.contains("font-family=\"Kalam"));
                    assert!(sheet.contains("<tspan dy=\""), "step {} sheet uses real subscripts", step.step_number);
                    assert!(sheet.contains("fill-opacity=\"0.45\"") || sheet.contains("fill-opacity=\"0.28\""));
                }
            }
            let sheet2 = &problem.steps[1].math_sheet_light;
            assert!(sheet2.contains("fill=\"#7FD1F5\""), "sky-blue highlighter");
            let bars = sheet2
                .lines()
                .filter(|l| l.contains("<line") && l.contains("stroke-linecap=\"round\"") && l.contains("stroke-width=\"2.1\""))
                .count();
            assert!(bars >= 2, "step 2 has two stacked fraction bars, found {bars}");
            assert!(sheet2.contains("R_B = ") || sheet2.contains("R<tspan"));
            let sheet3 = &problem.steps[2].math_sheet_light;
            assert!(sheet3.lines().filter(|l| l.contains("<line") && l.contains("stroke-width=\"2.1\"")).count() >= 2);
            let sheet5 = &problem.steps[4].math_sheet_dark;
            assert!(sheet5.contains("fill=\"#F2B035\"") && sheet5.contains("fill-opacity=\"0.28\""));
            assert!(problem.steps[1].math_sheet_dark.contains("fill-opacity=\"0.28\""));
            assert_eq!(problem.steps.len(), 5);
        }
    }
}
