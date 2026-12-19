//! Mechanics of Materials — Multi-Segment Torsion Shaft (AB, BC, CD).
//!
//! 4-step walkthrough: whole-shaft FBD + right-hand rule → section cuts from
//! the free end D → torque diagram + shear stress → twist sum in degrees.

use super::engine::{rng_for, Checkpoint, GeneratedProblem, ProblemGenerator, SolutionStep, UnitSystem};
use super::mathsheet::{self, Sheet};
use super::svg::{self, Palette, DARK, LIGHT};
use super::svg_style;

pub struct TorsionShaft;

struct TorsionDiagram {
    xs: [f64; 4],
    hs: [f64; 3],
    l: [f64; 3],
    d: [f64; 3],
    /// Applied torques at B, C, D (positive along +x by the right-hand rule).
    t: [f64; 3],
    /// Internal torques T_AB, T_BC, T_CD.
    internal: [f64; 3],
    /// Shear stress per segment in display units (MPa or ksi).
    tau: [f64; 3],
    tau_max: f64,
    /// Signed twist of each segment in degrees.
    phi_seg_deg: [f64; 3],
    phi_total_deg: f64,
    phi_total_rad: f64,
    material: &'static str,
    g_label: String,
    len_unit: &'static str,
    dia_unit: &'static str,
    torque_unit: &'static str,
    tau_unit: &'static str,
}

fn comma_int(v: f64) -> String {
    let s = format!("{}", v.round() as i64);
    let bytes = s.as_bytes();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn joint_half_h(d: &TorsionDiagram, j: usize) -> f64 {
    match j {
        0 => d.hs[0],
        1 => d.hs[0].max(d.hs[1]),
        2 => d.hs[1].max(d.hs[2]),
        _ => d.hs[2],
    }
}

/// Curved 3D-feel torque arrow looping over a joint. `positive` curls left-to-right
/// (+x right-hand sense); `false` curls right-to-left (opposite sense).
fn draw_torque(s: &mut String, x: f64, yc: f64, half_h: f64, positive: bool, color: &str) {
    let rx = 15.0;
    let ry = half_h + 7.0;
    if positive {
        s.push_str(&svg_style::torque_arrow(x, yc, rx, ry, 196.0, 344.0, color, 3.2));
    } else {
        // Counter-clockwise over the top: 344 deg -> 270 deg -> 196 deg (sweep flag 0).
        let a0 = 344.0f64.to_radians();
        let a1 = 196.0f64.to_radians();
        let (x0, y0) = (x + rx * a0.cos(), yc + ry * a0.sin());
        let (x1, y1) = (x + rx * a1.cos(), yc + ry * a1.sin());
        s.push_str(&format!(
            "<path d=\"M {} {} A {} {} 0 0 0 {} {}\" fill=\"none\" stroke=\"{}\" stroke-width=\"3.2\" stroke-linecap=\"round\"/>\n",
            svg::fmt(x0, 2),
            svg::fmt(y0, 2),
            svg::fmt(rx, 2),
            svg::fmt(ry, 2),
            svg::fmt(x1, 2),
            svg::fmt(y1, 2),
            color
        ));
        let (mut tx, mut ty) = (rx * a1.sin(), -ry * a1.cos());
        let tl = (tx * tx + ty * ty).sqrt().max(1e-6);
        tx /= tl;
        ty /= tl;
        let head = 10.5;
        let hw = 4.8;
        let tip = (x1 + tx * head * 0.9, y1 + ty * head * 0.9);
        let bx = x1 - tx * head * 0.2;
        let by = y1 - ty * head * 0.2;
        let nx = -ty;
        let ny = tx;
        s.push_str(&format!(
            "<polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"0.8\" stroke-linejoin=\"round\"/>\n",
            svg::fmt(tip.0, 2),
            svg::fmt(tip.1, 2),
            svg::fmt(bx + nx * hw, 2),
            svg::fmt(by + ny * hw, 2),
            svg::fmt(bx - nx * hw, 2),
            svg::fmt(by - ny * hw, 2),
            color,
            color
        ));
    }
}

/// Shaded shaft with joint collars, segment names, and italic serif joint letters.
fn draw_shaft_assembly(s: &mut String, d: &TorsionDiagram, yc: f64, p: &Palette, with_wall: bool) {
    let seg_names = ["AB", "BC", "CD"];
    if with_wall {
        s.push_str(&svg_style::wall(d.xs[0] - 26.0, yc - 62.0, 30.0, 124.0, p));
    } else {
        s.push_str(&svg::dashed(d.xs[0], yc - 58.0, d.xs[0], yc + 58.0, p.muted, 1.6, "4 5"));
    }
    let dark = svg_style::is_dark(p);
    for i in 0..3 {
        let x0 = d.xs[i];
        let x1 = d.xs[i + 1];
        s.push_str(&svg_style::shaft_h(x0, x1, yc, 2.0 * d.hs[i], p));
        s.push_str(&svg::text_halo(
            (x0 + x1) / 2.0,
            yc + 4.0,
            11.0,
            700,
            p.text,
            p.bg,
            "middle",
            seg_names[i],
        ));
    }
    // Collars at the internal joints B and C.
    for j in 1..3 {
        let hh = joint_half_h(d, j);
        s.push_str(&format!(
            "<rect x=\"{}\" y=\"{}\" width=\"7\" height=\"{}\" rx=\"2.5\" fill=\"url(#gShaftH)\" stroke=\"{}\" stroke-width=\"1.5\"/>\n",
            svg::fmt(d.xs[j] - 3.5, 2),
            svg::fmt(yc - hh - 2.5, 2),
            svg::fmt(2.0 * hh + 5.0, 2),
            p.text
        ));
        s.push_str(&format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"1.3\" stroke-linecap=\"round\"/>\n",
            svg::fmt(d.xs[j] - 1.0, 2),
            svg::fmt(yc - hh, 2),
            svg::fmt(d.xs[j] - 1.0, 2),
            svg::fmt(yc + hh, 2),
            if dark { 0.35 } else { 0.8 }
        ));
    }
    // Joint letters: A left of the wall plane, B/C/D just below their joints.
    s.push_str(&svg_style::serif_label(d.xs[0] - 36.0, yc + 5.0, 15.0, p.text, "middle", "A"));
    for (k, label) in ["B", "C", "D"].iter().enumerate() {
        let j = k + 1;
        s.push_str(&svg_style::serif_label(
            d.xs[j],
            yc + joint_half_h(d, j) + 30.0,
            15.0,
            p.text,
            "middle",
            label,
        ));
    }
}

/// Applied-torque labels. B and D sit on the upper row and C on the lower row so
/// labels never collide even when a segment is short.
fn draw_applied_torque_labels(s: &mut String, d: &TorsionDiagram, p: &Palette, row_top: f64, row_low: f64) {
    let names = ["B", "C", "D"];
    for (j, name) in names.iter().enumerate() {
        let label = format!("T_{} = {} {}", name, svg::fmt_signed(d.t[j], 1), d.torque_unit);
        if j == 2 {
            s.push_str(&svg::text_halo(546.0, row_top, 12.5, 700, p.text, p.bg, "end", &label));
        } else if j == 1 {
            s.push_str(&svg::text_halo(d.xs[j + 1], row_low, 12.5, 700, p.text, p.bg, "middle", &label));
        } else {
            s.push_str(&svg::text_halo(d.xs[j + 1], row_top, 12.5, 700, p.text, p.bg, "middle", &label));
        }
    }
}

fn draw_dia_labels(s: &mut String, d: &TorsionDiagram, y: f64, p: &Palette) {
    let mids = [
        (d.xs[0] + d.xs[1]) / 2.0,
        (d.xs[1] + d.xs[2]) / 2.0,
        (d.xs[2] + d.xs[3]) / 2.0,
    ];
    // When a segment is short, its diameter label shares the row with a neighbour.
    // Drop the middle segment's label one line so the three values never collide.
    let tight = (mids[1] - mids[0]) < 86.0 || (mids[2] - mids[1]) < 86.0;
    for i in 0..3 {
        let ly = if tight && i == 1 { y + 21.0 } else { y };
        s.push_str(&svg::text_halo(
            mids[i],
            ly,
            11.5,
            700,
            p.muted,
            p.bg,
            "middle",
            &format!("d = {} {}", svg::fmt(d.d[i], 2), d.dia_unit),
        ));
    }
}

/// Compact shaded shaft strip used at the top of the diagram steps.
fn draw_mini_shaft(s: &mut String, d: &TorsionDiagram, yc: f64, p: &Palette) {
    let names = ["AB", "BC", "CD"];
    s.push_str(&svg_style::wall(d.xs[0] - 16.0, yc - 20.0, 20.0, 40.0, p));
    for i in 0..3 {
        s.push_str(&svg_style::shaft_h(d.xs[i], d.xs[i + 1], yc, 14.0, p));
    }
    for j in 1..3 {
        s.push_str(&format!(
            "<rect x=\"{}\" y=\"{}\" width=\"5\" height=\"19\" rx=\"2\" fill=\"url(#gShaftH)\" stroke=\"{}\" stroke-width=\"1.2\"/>\n",
            svg::fmt(d.xs[j] - 2.5, 2),
            svg::fmt(yc - 9.5, 2),
            p.text
        ));
    }
    for i in 0..3 {
        let mid = (d.xs[i] + d.xs[i + 1]) / 2.0;
        s.push_str(&svg::text_halo(mid, yc + 3.5, 9.0, 700, p.text, p.bg, "middle", names[i]));
    }
    for (j, label) in ["A", "B", "C", "D"].iter().enumerate() {
        s.push_str(&svg_style::serif_label(d.xs[j], 18.0, 12.5, p.text, "middle", label));
    }
}

/// Clean initial diagram: fixed stone wall, shaded stepped shaft, applied torques
/// (bold crimson), CAD dimensions for every segment, and italic serif joint letters.
fn render_setup_svg(d: &TorsionDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let yc = 132.0;
    s.push_str(&svg::text(
        16.0,
        20.0,
        11.5,
        700,
        p.muted,
        "start",
        &format!("{} · G = {}", d.material, d.g_label),
    ));
    s.push_str(&svg::text(
        544.0,
        20.0,
        11.0,
        600,
        p.muted,
        "end",
        "External torques: + along +x (RH rule)",
    ));
    draw_shaft_assembly(&mut s, d, yc, p, true);
    for j in 1..4 {
        let t = d.t[j - 1];
        draw_torque(&mut s, d.xs[j], yc, joint_half_h(d, j), t >= 0.0, svg_style::CRIMSON);
    }
    draw_applied_torque_labels(&mut s, d, p, 42.0, 66.0);
    for i in 0..3 {
        s.push_str(&svg_style::dim_h(
            d.xs[i],
            d.xs[i + 1],
            220.0,
            &format!("L = {} {}", svg::fmt(d.l[i], 2), d.len_unit),
            p,
        ));
    }
    draw_dia_labels(&mut s, d, 244.0, p);
    s.push_str(svg::end());
    s
}

/// Step 1: whole-shaft FBD with the amber wall reaction T_A, crimson applied
/// torques, and the +x right-hand-rule strip.
fn render_fbd_svg(d: &TorsionDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let yc = 132.0;
    let t_a = -d.internal[0];
    s.push_str(&svg::text_halo(
        16.0,
        22.0,
        13.0,
        700,
        p.ink,
        p.bg,
        "start",
        &format!("T_A = {} {}", svg::fmt_signed(t_a, 1), d.torque_unit),
    ));
    s.push_str(&svg::text(
        544.0,
        22.0,
        11.0,
        600,
        p.muted,
        "end",
        "Whole-shaft FBD: torques + along +x (RH rule)",
    ));
    draw_shaft_assembly(&mut s, d, yc, p, false);
    // Wall reaction T_A at the released wall plane.
    draw_torque(&mut s, d.xs[0], yc, joint_half_h(d, 0), t_a >= 0.0, p.amber);
    s.push_str(&svg::text_halo(
        d.xs[0],
        yc - (joint_half_h(d, 0) + 7.0) - 9.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "middle",
        "T_A",
    ));
    for j in 1..4 {
        let t = d.t[j - 1];
        draw_torque(&mut s, d.xs[j], yc, joint_half_h(d, j), t >= 0.0, svg_style::CRIMSON);
    }
    draw_applied_torque_labels(&mut s, d, p, 42.0, 66.0);

    // Right-hand-rule strip (three compact rows so large labels stay clear).
    s.push_str(&svg_style::panel_rect(16.0, 198.0, 528.0, 72.0, p));
    s.push_str(&svg_style::torque_arrow(38.0, 218.0, 14.0, 5.5, 200.0, 340.0, p.amber, 2.2));
    s.push_str(&svg::text(60.0, 223.0, 10.5, 700, p.ink, "start", "RH rule"));
    s.push_str(&svg_style::arrow_h(218.0, 132.0, 230.0, p.text, 2.2, 5.0, 12.0));
    s.push_str(&svg::text(238.0, 223.0, 12.0, 700, p.ink, "start", "+x"));
    s.push_str(&svg::text(24.0, 243.0, 11.5, 700, p.text, "start", "Thumb along +x → fingers curl in the +T sense."));
    s.push_str(&svg::text(24.0, 264.0, 10.5, 600, p.muted, "start", "ΣT_x = 0  →  T_A = −(T_B + T_C + T_D)"));
    s.push_str(svg::end());
    s
}

/// Step 2: three section cuts from the free end D through CD, BC and AB. Each
/// card pairs the cut equilibrium with a shaded free-body shaft, an amber cut
/// plane plus internal torque, and crimson applied torques at the joints.
fn render_cuts_svg(d: &TorsionDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let joint_names = ["B", "C", "D"];
    let seg_names = ["AB", "BC", "CD"];
    let rows: [(usize, &str, String, Vec<(usize, f64)>); 3] = [
        (
            2,
            "Cut CD — free body from the cut to D",
            format!("T_CD = T_D = {} {}", svg::fmt_signed(d.internal[2], 1), d.torque_unit),
            vec![(2, 488.0)],
        ),
        (
            1,
            "Cut BC — free body from the cut to D",
            format!("T_BC = T_C + T_D = {} {}", svg::fmt_signed(d.internal[1], 1), d.torque_unit),
            vec![(1, 424.0), (2, 510.0)],
        ),
        (
            0,
            "Cut AB — free body from the cut to D",
            format!("T_AB = T_B + T_C + T_D = {} {}", svg::fmt_signed(d.internal[0], 1), d.torque_unit),
            vec![(0, 392.0), (1, 450.0), (2, 508.0)],
        ),
    ];
    let panel_bg = svg_style::panel(p);
    for (r, (seg, heading, result, joints)) in rows.iter().enumerate() {
        let y0 = 6.0 + r as f64 * 90.0;
        let yc = y0 + 52.0;
        let x_cut = 330.0;
        let x_end = joints.last().map(|(_, x)| *x).unwrap_or(510.0);
        s.push_str(&svg_style::panel_rect(10.0, y0, 540.0, 86.0, p));
        s.push_str(&svg::text(22.0, y0 + 19.0, 11.0, 700, p.ink, "start", heading));
        s.push_str(&svg::text_halo(22.0, y0 + 44.0, 12.0, 700, p.text, panel_bg, "start", result));
        s.push_str(&svg::text(22.0, y0 + 66.0, 10.0, 600, p.muted, "start", "ΣT_x = 0 on the piece from the cut to D"));

        // Shaded free-body shaft from the cut plane to the free end D.
        s.push_str(&svg_style::shaft_h(x_cut, x_end, yc, 14.0, p));
        for (_, xj) in joints.iter().take(joints.len().saturating_sub(1)) {
            s.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"5\" height=\"19\" rx=\"2\" fill=\"url(#gShaftH)\" stroke=\"{}\" stroke-width=\"1.2\"/>\n",
                svg::fmt(xj - 2.5, 2),
                svg::fmt(yc - 9.5, 2),
                p.text
            ));
        }
        // Cut plane: amber face plate with cut-side hatch ticks.
        s.push_str(&format!(
            "<rect x=\"{}\" y=\"{}\" width=\"4\" height=\"30\" rx=\"1.5\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>\n",
            svg::fmt(x_cut - 3.0, 2),
            svg::fmt(yc - 15.0, 2),
            p.amber,
            p.text
        ));
        for k in 0..4 {
            let yy = yc - 12.0 + k as f64 * 8.0;
            s.push_str(&svg::line(x_cut - 4.0, yy + 4.0, x_cut - 11.0, yy, p.amber, 1.4));
        }
        // Internal torque on the cut face (amber) and label.
        draw_torque(&mut s, x_cut, yc, 7.0, d.internal[*seg] >= 0.0, p.amber);
        s.push_str(&svg::text_halo(
            x_cut,
            yc - 27.0,
            11.0,
            700,
            p.ink,
            panel_bg,
            "middle",
            &format!("T_{}", seg_names[*seg]),
        ));
        // Applied torques at the joints to the right (bold crimson), symbol labels only.
        for (ti, xj) in joints {
            draw_torque(&mut s, *xj, yc, 7.0, d.t[*ti] >= 0.0, svg_style::CRIMSON);
            s.push_str(&svg::text_halo(
                *xj,
                yc - 27.0,
                11.0,
                700,
                p.text,
                panel_bg,
                "middle",
                &format!("T_{}", joint_names[*ti]),
            ));
        }
    }
    s.push_str(svg::end());
    s
}

/// Step 3: shaded internal-torque diagram T(x) aligned with the shaft, plus a
/// shear-stress bar chart τ(x) with the governing segment highlighted.
fn render_torque_stress_svg(d: &TorsionDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let names = ["AB", "BC", "CD"];
    draw_mini_shaft(&mut s, d, 44.0, p);

    // ---- Internal torque diagram T(x) ----
    s.push_str(&svg::text(
        24.0,
        82.0,
        11.5,
        700,
        p.muted,
        "start",
        &format!("Torque diagram T(x) [{}]", d.torque_unit),
    ));
    let y_t = 138.0;
    let t_max_abs = d.internal.iter().fold(0.0f64, |a, v| a.max(v.abs())).max(1e-9);
    let t_scale = t_max_abs * 1.12;
    let yt = |v: f64| y_t - v / t_scale * 30.0;
    s.push_str(&svg::line(d.xs[0] - 6.0, y_t, d.xs[3] + 8.0, y_t, svg_style::cad(p), 1.5));
    s.push_str(&svg::text(d.xs[0] - 12.0, y_t + 4.0, 10.5, 600, p.muted, "end", "0"));
    s.push_str(&svg::dashed(d.xs[0], 70.0, d.xs[0], y_t + 6.0, p.muted, 1.2, "3 5"));
    for i in 0..3 {
        if d.internal[i].abs() < 1e-9 {
            continue;
        }
        let x0 = d.xs[i] + 3.0;
        let x1 = d.xs[i + 1] - 3.0;
        let yv = yt(d.internal[i]);
        let (top, bottom) = if d.internal[i] >= 0.0 { (yv, y_t) } else { (y_t, yv) };
        let fill = if d.internal[i] >= 0.0 { p.amber } else { svg_style::STEEL_BLUE };
        let op = if d.internal[i] >= 0.0 { 0.28 } else { 0.22 };
        let bar = format!(
            "M {} {} L {} {} L {} {} L {} {} Z",
            svg::fmt(x0, 2),
            svg::fmt(top, 2),
            svg::fmt(x1, 2),
            svg::fmt(top, 2),
            svg::fmt(x1, 2),
            svg::fmt(bottom, 2),
            svg::fmt(x0, 2),
            svg::fmt(bottom, 2)
        );
        s.push_str(&svg::path_opacity(&bar, fill, op, fill, 1.8));
        let label = format!("{} {}", svg::fmt_signed(d.internal[i], 1), d.torque_unit);
        // Negative bars hang below the axis; their label sits just above it.
        let ly = if d.internal[i] >= 0.0 { yv - 6.0 } else { y_t - 8.0 };
        s.push_str(&svg::text_halo(
            (d.xs[i] + d.xs[i + 1]) / 2.0,
            ly,
            12.0,
            700,
            p.ink,
            p.bg,
            "middle",
            &label,
        ));
    }

    // ---- Shear-stress distribution τ(x): governing segment highlighted ----
    let y_s = 254.0;
    s.push_str(&svg::text(
        24.0,
        190.0,
        11.5,
        700,
        p.muted,
        "start",
        &format!("Shear stress τ(x) [{}]", d.tau_unit),
    ));
    s.push_str(&svg::line(d.xs[0] - 6.0, y_s, d.xs[3] + 8.0, y_s, svg_style::cad(p), 1.5));
    s.push_str(&svg::text(d.xs[0] - 12.0, y_s + 4.0, 10.5, 600, p.muted, "end", "0"));
    let tau_span = d.tau_max.max(1e-9);
    for i in 0..3 {
        let x0 = d.xs[i] + 3.0;
        let x1 = d.xs[i + 1] - 3.0;
        let h = (d.tau[i] / tau_span) * 36.0;
        let top = y_s - h;
        let is_max = (d.tau[i] - d.tau_max).abs() < 1e-9;
        let fill = if is_max { p.amber } else { svg_style::STEEL_BLUE };
        let op = if is_max { 0.30 } else { 0.16 };
        let bar = format!(
            "M {} {} L {} {} L {} {} L {} {} Z",
            svg::fmt(x0, 2),
            svg::fmt(top, 2),
            svg::fmt(x1, 2),
            svg::fmt(top, 2),
            svg::fmt(x1, 2),
            svg::fmt(y_s, 2),
            svg::fmt(x0, 2),
            svg::fmt(y_s, 2)
        );
        s.push_str(&svg::path_opacity(&bar, fill, op, fill, 1.8));
        let mid = (d.xs[i] + d.xs[i + 1]) / 2.0;
        let value_label = if is_max {
            format!("τ_max = {} {}", svg::fmt(d.tau[i], 2), d.tau_unit)
        } else {
            format!("{} {}", svg::fmt(d.tau[i], 2), d.tau_unit)
        };
        if is_max {
            // The long governing-stress label sits on the panel title row so it
            // never collides with a neighbouring segment's value label.
            s.push_str(&svg::text_halo(546.0, 190.0, 12.0, 700, p.ink, p.bg, "end", &value_label));
        } else {
            s.push_str(&svg::text_halo(
                mid,
                top - 5.0,
                12.0,
                700,
                p.ink,
                p.bg,
                "middle",
                &value_label,
            ));
        }
        s.push_str(&svg::text(mid, y_s + 15.0, 10.5, 600, p.muted, "middle", names[i]));
    }
    s.push_str(svg::end());
    s
}

/// Step 4: cumulative twist diagram from the wall with per-segment twist pills.
fn render_twist_svg(d: &TorsionDiagram, p: &Palette) -> String {
    let mut s = svg::start(p);
    let names = ["AB", "BC", "CD"];
    draw_mini_shaft(&mut s, d, 42.0, p);

    s.push_str(&svg::text(
        20.0,
        88.0,
        11.5,
        700,
        p.ink,
        "start",
        "Cumulative twist φ(x) from the wall [°]",
    ));
    let y_axis = 142.0;
    let cum = [
        0.0,
        d.phi_seg_deg[0],
        d.phi_seg_deg[0] + d.phi_seg_deg[1],
        d.phi_total_deg,
    ];
    let max_abs = cum.iter().fold(0.0f64, |a, v| a.max(v.abs())).max(1e-9) * 1.15;
    let yphi = |v: f64| y_axis - v / max_abs * 34.0;
    s.push_str(&svg::line(62.0, y_axis, 500.0, y_axis, p.muted, 1.5));
    s.push_str(&svg::text(56.0, y_axis + 4.0, 10.0, 600, p.muted, "end", "0"));
    for i in 1..3 {
        s.push_str(&svg::dashed(d.xs[i], 74.0, d.xs[i], 196.0, p.muted, 1.2, "3 5"));
    }
    let pts: Vec<(f64, f64)> = (0..4).map(|i| (d.xs[i], yphi(cum[i]))).collect();
    let mut fill = vec![(d.xs[0], y_axis)];
    fill.extend_from_slice(&pts);
    fill.push((d.xs[3], y_axis));
    s.push_str(&svg::path_opacity(&svg::closed_path(&fill), p.amber, 0.18, "none", 0.0));
    s.push_str(&svg::path(&svg::polyline_path(&pts), "none", p.text, 2.2));
    for (x, y) in &pts {
        s.push_str(&svg::circle(*x, *y, 3.5, p.amber, p.bg, 1.5, None));
    }
    let dy = if d.phi_total_deg < 0.0 { 17.0 } else { -9.0 };
    s.push_str(&svg::text_halo(
        d.xs[3],
        yphi(cum[3]) + dy,
        12.0,
        700,
        p.ink,
        p.bg,
        "end",
        &format!("φ_D/A = {}°", svg::fmt(d.phi_total_deg, 2)),
    ));

    // Per-segment twist pills (fixed widths so short segments never clip their text).
    for i in 0..3 {
        let x = 42.0 + i as f64 * 162.0;
        let y = 196.0;
        s.push_str(&svg_style::panel_rect(x, y, 152.0, 46.0, p));
        s.push_str(&svg::text(
            x + 9.0,
            y + 17.0,
            9.5,
            600,
            p.muted,
            "start",
            &format!("φ_{} = T·L / (J·G)", names[i]),
        ));
        s.push_str(&svg::text(
            x + 9.0,
            y + 38.0,
            12.5,
            700,
            p.ink,
            "start",
            &format!("= {}°", svg::fmt_signed(d.phi_seg_deg[i], 2)),
        ));
    }

    s.push_str(&svg::text(
        280.0,
        268.0,
        11.5,
        700,
        p.ink,
        "middle",
        &format!(
            "φ_D/A = Σ φ_i = {} rad = {}°",
            svg::fmt(d.phi_total_rad, 4),
            svg::fmt(d.phi_total_deg, 2)
        ),
    ));
    s.push_str(svg::end());
    s
}

/// Internal torque magnitude in the base unit system (N·mm for SI, lb·in for US),
/// matching the substituted numbers used in the stress table and math sheets.
fn tau_base_mag(d: &TorsionDiagram, i: usize) -> f64 {
    let t = d.internal[i].abs();
    if d.tau_unit == "ksi" {
        t * 12.0
    } else {
        t * 1000.0
    }
}

impl ProblemGenerator for TorsionShaft {
    fn course(&self) -> &'static str {
        "Mechanics of Materials"
    }

    fn archetype_id(&self) -> &'static str {
        "mom.torsion_shaft"
    }

    fn archetype_name(&self) -> &'static str {
        "Multi-Segment Torsion Shaft (AB, BC, CD)"
    }

    fn short_name(&self) -> &'static str {
        "Torsion Shaft"
    }

    fn generate(&self, seed: u64, unit_system: UnitSystem) -> GeneratedProblem {
        let mut rng = rng_for(seed, self.archetype_id());
        let us = unit_system.is_us();
        let (len_unit, dia_unit, torque_unit, tau_unit) = if us {
            ("ft", "in", "lb·ft", "ksi")
        } else {
            ("m", "mm", "N·m", "MPa")
        };

        let (lens_pool, diams_pool, torques_pool): (&[f64], &[f64], &[f64]) = if us {
            (
                &[2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0][..],
                &[1.25, 1.5, 1.75, 2.0, 2.5, 3.0][..],
                &[300.0, 450.0, 600.0, 750.0, 900.0, 1200.0][..],
            )
        } else {
            (
                &[0.6, 0.8, 1.0, 1.2, 1.5, 1.8, 2.0][..],
                &[30.0, 35.0, 40.0, 45.0, 50.0, 60.0][..],
                &[60.0, 90.0, 120.0, 150.0, 180.0, 240.0][..],
            )
        };
        let l = [
            rng.pick_copied(lens_pool),
            rng.pick_copied(lens_pool),
            rng.pick_copied(lens_pool),
        ];
        let d = [
            rng.pick_copied(diams_pool),
            rng.pick_copied(diams_pool),
            rng.pick_copied(diams_pool),
        ];
        let steel = rng.next_u64() & 1 == 0;
        let t = [
            rng.sign() * rng.pick_copied(torques_pool),
            rng.sign() * rng.pick_copied(torques_pool),
            rng.sign() * rng.pick_copied(torques_pool),
        ];

        // Material in consistent base units (MPa for SI, psi for US).
        let (material, g_label, g_base) = if us {
            if steel {
                ("Steel", format!("{} ksi", comma_int(11000.0)), 11.0e6)
            } else {
                ("Aluminum", format!("{} ksi", comma_int(3800.0)), 3.8e6)
            }
        } else if steel {
            ("Steel", "75 GPa".to_string(), 75_000.0)
        } else {
            ("Aluminum", "27 GPa".to_string(), 27_000.0)
        };

        // Method of sections from the free end D.
        let (t_b, t_c, t_d) = (t[0], t[1], t[2]);
        let t_cd = t_d;
        let t_bc = t_c + t_d;
        let t_ab = t_b + t_c + t_d;
        let internal = [t_ab, t_bc, t_cd];

        // Consistent base units: SI -> N·mm / mm / mm^4 / MPa; US -> lb·in / in / in^4 / psi.
        let (t_base, l_base, d_base) = if us {
            (
                [internal[0] * 12.0, internal[1] * 12.0, internal[2] * 12.0],
                [l[0] * 12.0, l[1] * 12.0, l[2] * 12.0],
                d,
            )
        } else {
            (
                [internal[0] * 1000.0, internal[1] * 1000.0, internal[2] * 1000.0],
                [l[0] * 1000.0, l[1] * 1000.0, l[2] * 1000.0],
                d,
            )
        };
        let mut j = [0.0f64; 3];
        let mut tau_raw = [0.0f64; 3]; // MPa (SI) or psi (US)
        for i in 0..3 {
            j[i] = std::f64::consts::PI * d_base[i].powi(4) / 32.0;
            tau_raw[i] = 16.0 * t_base[i].abs() / (std::f64::consts::PI * d_base[i].powi(3));
        }
        let tau_max_raw = tau_raw[0].max(tau_raw[1]).max(tau_raw[2]);
        let tau_max = if us { tau_max_raw / 1000.0 } else { tau_max_raw }; // ksi or MPa
        let tau = if us {
            [tau_raw[0] / 1000.0, tau_raw[1] / 1000.0, tau_raw[2] / 1000.0]
        } else {
            tau_raw
        };

        let mut phi_rad = 0.0;
        let mut phi_seg_rad = [0.0f64; 3];
        for i in 0..3 {
            phi_seg_rad[i] = t_base[i] * l_base[i] / (j[i] * g_base);
            phi_rad += phi_seg_rad[i];
        }
        let phi_deg = phi_rad.to_degrees();
        let phi_seg_deg = [
            phi_seg_rad[0].to_degrees(),
            phi_seg_rad[1].to_degrees(),
            phi_seg_rad[2].to_degrees(),
        ];

        // Shaft geometry for the diagrams (x from 70 to 490, thickness scaled by diameter).
        let total_l: f64 = l.iter().sum();
        let mut xs = [70.0f64; 4];
        for i in 0..3 {
            xs[i + 1] = xs[i] + 420.0 * l[i] / total_l;
        }
        let d_max = d[0].max(d[1]).max(d[2]);
        let hs = [
            10.0 + 22.0 * d[0] / d_max,
            10.0 + 22.0 * d[1] / d_max,
            10.0 + 22.0 * d[2] / d_max,
        ];

        let (unit_t, unit_l, _unit_d, unit_j, unit_g) = if us {
            ("lb·in", "in", "in", "in⁴", "psi")
        } else {
            ("N·mm", "mm", "mm", "mm⁴", "MPa")
        };
        let g_disp = if us {
            format!("{:.1}×10⁶", g_base / 1.0e6)
        } else {
            svg::fmt(g_base, 0)
        };
        let j_dec = if us { 4 } else { 0 };

        let diag = TorsionDiagram {
            xs,
            hs,
            l,
            d,
            t,
            internal,
            tau,
            tau_max,
            phi_seg_deg,
            phi_total_deg: phi_deg,
            phi_total_rad: phi_rad,
            material,
            g_label: g_label.clone(),
            len_unit,
            dia_unit,
            torque_unit,
            tau_unit,
        };

        let checkpoints = vec![
            Checkpoint::new(
                "Internal torque in segment AB",
                "T_AB",
                t_ab,
                torque_unit,
                "Cut through AB and take the free body to the right: T_AB = T_B + T_C + T_D. Keep the sign from the +x right-hand rule.",
                1,
            ),
            Checkpoint::new(
                "Internal torque in segment BC",
                "T_BC",
                t_bc,
                torque_unit,
                "Cut through BC: only T_C and T_D lie to the right of the cut, so T_BC = T_C + T_D.",
                1,
            ),
            Checkpoint::new(
                "Maximum shear stress",
                "tau_max",
                tau_max,
                tau_unit,
                "For each segment compute τ_i = 16·|T_i| / (π·d_i³), then take the largest. Use |T_i|, not the signed torque.",
                2,
            ),
            Checkpoint::new(
                "Total angle of twist of D relative to A",
                "phi_D/A",
                phi_deg,
                "deg",
                "Add the signed segment twists: φ = Σ T_i·L_i / (J_i·G) with J_i = π·d_i⁴/32. Convert radians to degrees with 180/π.",
                3,
            ),
        ];

        let prompt_text = format!(
            "A solid circular shaft is fixed to a rigid wall at A and has three segments AB, BC, and CD with the lengths and diameters listed. External torques T_B, T_C, and T_D act at joints B, C, and D; positive torques point along +x (away from the wall) by the right-hand rule. The shaft is {} with G = {}. Determine the internal torques in AB and BC, the maximum shear stress, and the total angle of twist of D relative to A.",
            material.to_lowercase(),
            g_label
        );

        let givens = vec![
            (
                "Segment AB".to_string(),
                format!(
                    "L = {} {} · d = {} {}",
                    svg::fmt(l[0], 2),
                    len_unit,
                    svg::fmt(d[0], 2),
                    dia_unit
                ),
            ),
            (
                "Segment BC".to_string(),
                format!(
                    "L = {} {} · d = {} {}",
                    svg::fmt(l[1], 2),
                    len_unit,
                    svg::fmt(d[1], 2),
                    dia_unit
                ),
            ),
            (
                "Segment CD".to_string(),
                format!(
                    "L = {} {} · d = {} {}",
                    svg::fmt(l[2], 2),
                    len_unit,
                    svg::fmt(d[2], 2),
                    dia_unit
                ),
            ),
            (
                "Torque T_B".to_string(),
                format!("{} {}", svg::fmt_signed(t_b, 1), torque_unit),
            ),
            (
                "Torque T_C".to_string(),
                format!("{} {}", svg::fmt_signed(t_c, 1), torque_unit),
            ),
            (
                "Torque T_D".to_string(),
                format!("{} {}", svg::fmt_signed(t_d, 1), torque_unit),
            ),
            (
                "Material".to_string(),
                format!("{} · G = {}", material, g_label),
            ),
        ];

        let t_a = -t_ab;
        let j_disp = |i: usize| -> String { svg::fmt(j[i], j_dec) };
        let tau_disp = |i: usize| -> String {
            if us {
                format!("{} ksi", svg::fmt(tau[i], 2))
            } else {
                format!("{} MPa", svg::fmt(tau[i], 2))
            }
        };

        let step_specs: Vec<(&str, String, Vec<String>, fn(&TorsionDiagram, &Palette) -> String)> = vec![
            (
                "1. Shaft FBD",
                "Free the whole shaft from the wall. The wall exerts an unknown reaction torque T_A, and the applied torques T_B, T_C and T_D act at the joints. Positive torque follows the right-hand rule along +x, pointing away from the wall.".to_string(),
                vec![
                    "ΣT_x = 0:  T_A + T_B + T_C + T_D = 0".to_string(),
                    format!(
                        "T_A = −(T_B + T_C + T_D) = −({} + ({}) + ({})) = {} {}",
                        svg::fmt_signed(t_b, 1),
                        svg::fmt_signed(t_c, 1),
                        svg::fmt_signed(t_d, 1),
                        svg::fmt_signed(t_a, 1),
                        torque_unit
                    ),
                    "Right-hand rule: positive internal torque points along +x (away from the wall).".to_string(),
                ],
                render_fbd_svg,
            ),
            (
                "2. Section Cuts",
                "Cut each segment and keep the free body from the cut to the free end D. The internal torque on the cut balances the applied torques to its right, so T_CD = T_D, T_BC = T_C + T_D, and T_AB = T_B + T_C + T_D.".to_string(),
                vec![
                    format!("T_CD = T_D = {} {}", svg::fmt_signed(t_d, 1), torque_unit),
                    format!(
                        "T_BC = T_C + T_D = {} + ({}) = {} {}",
                        svg::fmt_signed(t_c, 1),
                        svg::fmt_signed(t_d, 1),
                        svg::fmt_signed(t_bc, 1),
                        torque_unit
                    ),
                    format!(
                        "T_AB = T_B + T_C + T_D = {} + ({}) + ({}) = {} {}",
                        svg::fmt_signed(t_b, 1),
                        svg::fmt_signed(t_c, 1),
                        svg::fmt_signed(t_d, 1),
                        svg::fmt_signed(t_ab, 1),
                        torque_unit
                    ),
                ],
                render_cuts_svg,
            ),
            (
                "3. Torque & Stress",
                "Plot the internal torque T(x): it is constant in each segment and jumps by the applied torque at each joint. The largest shear stress follows from τ_i = 16·|T_i| / (π·d_i³); use the magnitude of T_i so every stress is positive.".to_string(),
                vec![
                    format!(
                        "τ_AB = 16·|T_AB| / (π·d_AB³) = 16·|{}| / (π·{}³) = {}",
                        svg::fmt(t_base[0], 0),
                        svg::fmt(d_base[0], 2),
                        tau_disp(0)
                    ),
                    format!(
                        "τ_BC = 16·|T_BC| / (π·d_BC³) = 16·|{}| / (π·{}³) = {}",
                        svg::fmt(t_base[1], 0),
                        svg::fmt(d_base[1], 2),
                        tau_disp(1)
                    ),
                    format!(
                        "τ_CD = 16·|T_CD| / (π·d_CD³) = 16·|{}| / (π·{}³) = {}",
                        svg::fmt(t_base[2], 0),
                        svg::fmt(d_base[2], 2),
                        tau_disp(2)
                    ),
                    format!(
                        "τ_max = max(τ_AB, τ_BC, τ_CD) = {} {}",
                        svg::fmt(tau_max, 2),
                        tau_unit
                    ),
                ],
                render_torque_stress_svg,
            ),
            (
                "4. Twist Sum",
                "Each segment twists by φ_i = T_i·L_i / (J_i·G) with the sign of T_i. Add the three twists from the wall to the free end and convert radians to degrees; the sign follows the +x right-hand rule.".to_string(),
                vec![
                    format!(
                        "J_i = π·d_i⁴ / 32  →  J_AB = {} {}, J_BC = {} {}, J_CD = {} {}",
                        j_disp(0),
                        unit_j,
                        j_disp(1),
                        unit_j,
                        j_disp(2),
                        unit_j
                    ),
                    format!(
                        "φ_D/A = Σ T_i·L_i / (J_i·G) with T in {}, L in {}, J in {}, G = {} {}  →  {} rad",
                        unit_t,
                        unit_l,
                        unit_j,
                        g_disp,
                        unit_g,
                        svg::fmt(phi_rad, 4)
                    ),
                    format!(
                        "φ_D/A = {} rad × (180/π) = {}°",
                        svg::fmt(phi_rad, 4),
                        svg::fmt(phi_deg, 2)
                    ),
                ],
                render_twist_svg,
            ),
        ];

        let msigned = |v: f64, dec: usize| -> String {
            if v < 0.0 {
                format!("−{}", svg::fmt(v.abs(), dec))
            } else {
                format!("+{}", svg::fmt(v, dec))
            }
        };
        let tag = |v: f64| -> &'static str {
            if v >= 0.0 {
                "(T)"
            } else {
                "(C)"
            }
        };
        let tau_val = |i: usize| -> String { format!("{} {}", svg::fmt(tau[i], 2), tau_unit) };
        let tau_max_val = format!("{} {}", svg::fmt(tau_max, 2), tau_unit);
        let sheets: Vec<Sheet> = vec![
            Sheet::new("1) Shaft Free-Body — Wall Reaction T_A")
                .eq("ΣT_x = 0:   T_A + T_B + T_C + T_D = 0")
                .eq(&format!(
                    "T_A = −\\paren{{T_B + T_C + T_D}} = \\hl{{{} {} {}}}",
                    msigned(t_a, 1),
                    torque_unit,
                    tag(t_a)
                ))
                .note(&format!(
                    "T_B = {},  T_C = {},  T_D = {} {}",
                    msigned(t_b, 1),
                    msigned(t_c, 1),
                    msigned(t_d, 1),
                    torque_unit
                ))
                .note("(T) = +x by right-hand rule;  (C) = opposite sense."),
            Sheet::new("2) Method of Sections — Internal Torques")
                .eq(&format!(
                    "T_CD = T_D = \\hl{{{} {} {}}}",
                    msigned(t_cd, 1),
                    torque_unit,
                    tag(t_cd)
                ))
                .eq(&format!(
                    "T_BC = T_C + T_D = \\hl{{{} {} {}}}",
                    msigned(t_bc, 1),
                    torque_unit,
                    tag(t_bc)
                ))
                .eq(&format!(
                    "T_AB = T_B + T_C + T_D = \\hl{{{} {} {}}}",
                    msigned(t_ab, 1),
                    torque_unit,
                    tag(t_ab)
                ))
                .note(&format!(
                    "T_AB = {} + {} + {} = {} {}",
                    msigned(t_b, 1),
                    msigned(t_c, 1),
                    msigned(t_d, 1),
                    msigned(t_ab, 1),
                    torque_unit
                ))
                .note("Each cut balances the applied torques to its right."),
            Sheet::new("3) Torsion Formula — Shear Stress τ_max")
                .eq(&format!(
                    "τ_AB = \\frac{{16·|T_AB|}}{{π·d_AB^{{3}}}} = \\frac{{16·|{}|}}{{π·({})^{{3}}}} = \\hl{{{}}}",
                    svg::fmt(tau_base_mag(&diag, 0), 0),
                    svg::fmt(d_base[0], 2),
                    tau_val(0)
                ))
                .eq(&format!(
                    "τ_BC = \\frac{{16·|T_BC|}}{{π·d_BC^{{3}}}} = \\frac{{16·|{}|}}{{π·({})^{{3}}}} = \\hl{{{}}}",
                    svg::fmt(tau_base_mag(&diag, 1), 0),
                    svg::fmt(d_base[1], 2),
                    tau_val(1)
                ))
                .eq(&format!(
                    "τ_CD = \\frac{{16·|T_CD|}}{{π·d_CD^{{3}}}} = \\frac{{16·|{}|}}{{π·({})^{{3}}}} = \\hl{{{}}}",
                    svg::fmt(tau_base_mag(&diag, 2), 0),
                    svg::fmt(d_base[2], 2),
                    tau_val(2)
                ))
                .eq(&format!(
                    "τ_max = max\\paren{{τ_AB, τ_BC, τ_CD}} = \\hl{{{}}}",
                    tau_max_val
                )),
            Sheet::new("4) Twist Sum — Angle φ_{D/A}")
                .eq(&format!(
                    "φ_{{D/A}} = Σ\\paren{{\\frac{{T_i·L_i}}{{J_i·G}}}} = \\hl{{{} rad {}}}",
                    msigned(phi_rad, 4),
                    tag(phi_deg)
                ))
                .eq(&format!(
                    "φ_{{D/A}} = {} rad × \\frac{{180°}}{{π}} = \\hl{{{}° {}}}",
                    msigned(phi_rad, 4),
                    msigned(phi_deg, 2),
                    tag(phi_deg)
                ))
                .note(&format!(
                    "J_AB = {},  J_BC = {},  J_CD = {} {}",
                    j_disp(0),
                    j_disp(1),
                    j_disp(2),
                    unit_j
                ))
                .note(&format!(
                    "φ_AB = {}°,  φ_BC = {}°,  φ_CD = {}°",
                    msigned(phi_seg_deg[0], 2),
                    msigned(phi_seg_deg[1], 2),
                    msigned(phi_seg_deg[2], 2)
                ))
                .note(&format!(
                    "Use T in {}, L in {}, J in {}, G = {} {}.",
                    unit_t, unit_l, unit_j, g_disp, unit_g
                )),
        ];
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
                    diagram_svg_light: render(&diag, &LIGHT),
                    diagram_svg_dark: render(&diag, &DARK),
                    math_sheet_light: mathsheet::render(sheet, false),
                    math_sheet_dark: mathsheet::render(sheet, true),
                }
            })
            .collect();

        let formulas = if us {
            vec![
                (
                    "T_CD = T_D;  T_BC = T_C + T_D;  T_AB = T_B + T_C + T_D".to_string(),
                    "Internal torque is positive along +x away from the wall (right-hand rule).".to_string(),
                ),
                (
                    "J_i = π·d_i⁴ / 32".to_string(),
                    "Solid circular shaft. With d in inches, J is in in⁴.".to_string(),
                ),
                (
                    "τ_i = 16·|T_i| / (π·d_i³);  τ_max = max(τ_AB, τ_BC, τ_CD)".to_string(),
                    "Shear stress acts on the cross-section; use |T_i| for magnitude.".to_string(),
                ),
                (
                    "φ_D/A = Σ T_i·L_i / (J_i·G)   [rad]".to_string(),
                    "Sum the signed twists; convert to degrees and keep the sign from the +x right-hand rule.".to_string(),
                ),
                (
                    "1 rad = 180/π ≈ 57.30°;  1 ksi = 1000 psi;  1 lb·ft = 12 lb·in;  1 ft = 12 in".to_string(),
                    "Use lb·in, in⁴, and psi together for φ, then report τ in ksi.".to_string(),
                ),
                (
                    "Steel: G = 11,000 ksi;  Aluminum: G = 3,800 ksi".to_string(),
                    "Typical shear moduli; use the value stated in the givens.".to_string(),
                ),
            ]
        } else {
            vec![
                (
                    "T_CD = T_D;  T_BC = T_C + T_D;  T_AB = T_B + T_C + T_D".to_string(),
                    "Internal torque is positive along +x away from the wall (right-hand rule).".to_string(),
                ),
                (
                    "J_i = π·d_i⁴ / 32".to_string(),
                    "Solid circular shaft. With d in mm, J is in mm⁴.".to_string(),
                ),
                (
                    "τ_i = 16·|T_i| / (π·d_i³);  τ_max = max(τ_AB, τ_BC, τ_CD)".to_string(),
                    "Shear stress acts on the cross-section; use |T_i| for magnitude.".to_string(),
                ),
                (
                    "φ_D/A = Σ T_i·L_i / (J_i·G)   [rad]".to_string(),
                    "Sum the signed twists; convert to degrees and keep the sign from the +x right-hand rule.".to_string(),
                ),
                (
                    "1 rad = 180/π ≈ 57.30°;  1 MPa = 1 N/mm²;  1 N·m = 1000 N·mm".to_string(),
                    "Use N·mm, mm⁴, and MPa together for φ, then report τ in MPa.".to_string(),
                ),
                (
                    "Steel: G = 75 GPa;  Aluminum: G = 27 GPa".to_string(),
                    "Typical shear moduli; use the value stated in the givens.".to_string(),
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
            setup_svg_light: render_setup_svg(&diag, &LIGHT),
            setup_svg_dark: render_setup_svg(&diag, &DARK),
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
    fn torsion_25_seeds_both_unit_systems() {
        let gen = TorsionShaft;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let us = unit.is_us();
            let (torque_unit, tau_unit) = if us { ("lb·ft", "ksi") } else { ("N·m", "MPa") };
            let mut saw_negative = 0usize;
            let mut saw_positive = 0usize;
            for seed in 0..25u64 {
                let seed = 500 + seed;
                let problem = gen.generate(seed, unit);
                assert_eq!(problem.course, "Mechanics of Materials");
                assert_eq!(problem.unit_system, unit.as_str());
                assert_eq!(problem.steps.len(), 4);
                assert_eq!(problem.checkpoints.len(), 4);
                assert_eq!(problem.setup_svg_light, gen.generate(seed, unit).setup_svg_light);

                // Parse givens: 3 segments, 3 torques, material.
                let mut lens = [0.0; 3];
                let mut diams = [0.0; 3];
                for i in 0..3 {
                    let parts: Vec<&str> = problem.givens[i].1.split('·').collect();
                    assert_eq!(parts.len(), 2);
                    lens[i] = leading_f64(parts[0].split("L =").nth(1).unwrap());
                    diams[i] = leading_f64(parts[1].split("d =").nth(1).unwrap());
                    assert!(lens[i] > 0.0 && diams[i] > 0.0);
                }
                let t_b = leading_f64(&problem.givens[3].1);
                let t_c = leading_f64(&problem.givens[4].1);
                let t_d = leading_f64(&problem.givens[5].1);
                let material_given = &problem.givens[6].1;
                let g_val = leading_f64(material_given.split("G =").nth(1).unwrap().trim());
                assert!(material_given.starts_with("Steel") || material_given.starts_with("Aluminum"));

                let cps = &problem.checkpoints;
                for cp in cps {
                    assert!(cp.expected_value.is_finite());
                    assert!(!cp.hint.is_empty());
                    assert_eq!(cp.tolerance_pct, 2.0);
                }
                assert_eq!(cps[0].unit, torque_unit);
                assert_eq!(cps[1].unit, torque_unit);
                assert_eq!(cps[2].unit, tau_unit);
                assert_eq!(cps[3].unit, "deg");
                assert_eq!(cps[0].linked_step_index, 1);
                assert_eq!(cps[1].linked_step_index, 1);
                assert_eq!(cps[2].linked_step_index, 2);
                assert_eq!(cps[3].linked_step_index, 3);

                // Section-method identities from the givens.
                let t_cd = t_d;
                let t_bc = t_c + t_d;
                let t_ab = t_b + t_c + t_d;
                approx(cps[0].expected_value, t_ab, 1e-9, 1e-9, "T_AB");
                approx(cps[1].expected_value, t_bc, 1e-9, 1e-9, "T_BC");
                approx(cps[0].expected_value - cps[1].expected_value, t_b, 1e-9, 1e-9, "T_AB - T_BC = T_B");
                approx(cps[1].expected_value - t_cd, t_c, 1e-9, 1e-9, "T_BC - T_CD = T_C");

                // Shear stress and twist in consistent base units.
                let g_base = g_val * 1000.0;
                let (t_base, l_base, d_base) = if us {
                    (
                        [t_ab * 12.0, t_bc * 12.0, t_cd * 12.0],
                        [lens[0] * 12.0, lens[1] * 12.0, lens[2] * 12.0],
                        diams,
                    )
                } else {
                    (
                        [t_ab * 1000.0, t_bc * 1000.0, t_cd * 1000.0],
                        [lens[0] * 1000.0, lens[1] * 1000.0, lens[2] * 1000.0],
                        diams,
                    )
                };
                assert!(g_base > 0.0);
                let mut j = [0.0; 3];
                let mut tau = [0.0; 3];
                for i in 0..3 {
                    j[i] = std::f64::consts::PI * d_base[i].powi(4) / 32.0;
                    tau[i] = 16.0 * t_base[i].abs() / (std::f64::consts::PI * d_base[i].powi(3));
                    assert!(j[i] > 0.0 && tau[i] >= 0.0);
                }
                let tau_max_raw = tau[0].max(tau[1]).max(tau[2]);
                let tau_max = if us { tau_max_raw / 1000.0 } else { tau_max_raw };
                assert!(tau_max > 0.0, "positive shear stress");
                approx(cps[2].expected_value, tau_max, 1e-9, 1e-9 * tau_max.max(1.0), "tau_max");

                let mut phi_rad = 0.0;
                for i in 0..3 {
                    phi_rad += t_base[i] * l_base[i] / (j[i] * g_base);
                }
                let phi_deg = phi_rad.to_degrees();
                assert!(phi_deg.is_finite());
                approx(cps[3].expected_value, phi_deg, 1e-8, 1e-8 * phi_deg.abs().max(1.0), "phi_D/A");

                // Step titles, equations and unit-aware J formatting.
                let titles: Vec<&str> = problem.steps.iter().map(|s| s.short_title.as_str()).collect();
                assert_eq!(titles, vec!["1. Shaft FBD", "2. Section Cuts", "3. Torque & Stress", "4. Twist Sum"]);
                let unit_j = if us { "in⁴" } else { "mm⁴" };
                let j_dec = if us { 4 } else { 0 };
                for i in 0..3 {
                    let shown = format!("= {} {}", svg::fmt(j[i], j_dec), unit_j);
                    assert!(
                        problem.steps[3].equations[0].contains(&shown),
                        "step 4 must show J {shown}: {}",
                        problem.steps[3].equations[0]
                    );
                }
                if us {
                    assert!(
                        !problem.steps[3].equations[0].contains("= 0 in⁴"),
                        "US J must not round to zero: {}",
                        problem.steps[3].equations[0]
                    );
                }
                assert!(problem.steps[2]
                    .equations
                    .last()
                    .unwrap()
                    .contains(&format!("= {} {}", svg::fmt(tau_max, 2), tau_unit)));
                assert!(problem.steps[3].equations[2].contains(&format!("= {}°", svg::fmt(phi_deg, 2))));
                assert!(problem.steps[1].equations[2].contains(&format!("= {} {}", svg::fmt_signed(t_ab, 1), torque_unit)));

                if cps[0].expected_value < 0.0 || cps[1].expected_value < 0.0 {
                    saw_negative += 1;
                }
                if cps[0].expected_value > 0.0 || cps[1].expected_value > 0.0 {
                    saw_positive += 1;
                }

                // Clean setup diagram labels and every step diagram.
                let need = [
                    format!("L = {} {}", svg::fmt(lens[0], 2), if us { "ft" } else { "m" }),
                    format!("d = {} {}", svg::fmt(diams[1], 2), if us { "in" } else { "mm" }),
                    format!("T_B = {} {}", svg::fmt_signed(t_b, 1), torque_unit),
                    format!("T_C = {} {}", svg::fmt_signed(t_c, 1), torque_unit),
                    format!("T_D = {} {}", svg::fmt_signed(t_d, 1), torque_unit),
                    format!("G = {}", material_given.split("G =").nth(1).unwrap().trim()),
                ];
                let refs: Vec<&str> = need.iter().map(|s| s.as_str()).collect();
                assert_problem_svgs(&problem, &refs);
                assert!(!problem.setup_svg_light.contains("T_AB"), "setup must not spoil internal torques");
                assert!(problem.steps[0].diagram_svg_light.contains("T_A"));
                assert!(problem.steps[0].diagram_svg_light.contains("RH rule"));
                assert!(problem.steps[1].diagram_svg_light.contains("T_CD = T_D = "));
                assert!(problem.steps[1].diagram_svg_light.contains("T_AB = T_B + T_C + T_D = "));
                assert!(problem.steps[2].diagram_svg_light.contains("Torque diagram T(x)"));
                assert!(problem.steps[2].diagram_svg_light.contains("τ_max"));
                assert!(problem.steps[3].diagram_svg_light.contains("Cumulative twist"));
                assert!(problem.steps[3].diagram_svg_light.contains(&format!("φ_D/A = {}°", svg::fmt(phi_deg, 2))));
            }
            assert!(saw_negative > 0, "test seeds should include negative T_AB / T_BC");
            assert!(saw_positive > 0, "test seeds should include positive T_AB / T_BC");
        }
    }

    #[test]
    fn torsion_diagrams_are_textbook_styled_and_math_sheets_render_pad_math() {
        let gen = TorsionShaft;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let problem = gen.generate(500, unit);
            let setup = &problem.setup_svg_light;
            for needle in [
                "url(#gShaft)",
                "url(#gShaftH)",
                "url(#gStone)",
                "url(#hatchCross)",
                svg_style::CRIMSON,
                "#C98212",
            ] {
                assert!(setup.contains(needle), "setup is missing {needle}");
            }
            assert!(!setup.contains("T_AB"), "setup must not spoil internal torques");
            // Every step diagram embeds the shared defs and draws shaded shaft geometry.
            for (i, step) in problem.steps.iter().enumerate() {
                assert!(step.diagram_svg_light.contains("url(#gShaft)"), "step {i} shaded shaft (light)");
                assert!(step.diagram_svg_dark.contains("url(#gShaft)"), "step {i} shaded shaft (dark)");
            }
            let fbd = &problem.steps[0].diagram_svg_light;
            assert!(fbd.contains("T_A") && fbd.contains("RH rule"));
            assert!(fbd.contains(svg_style::CRIMSON), "FBD applied torques use crimson");
            let cuts = &problem.steps[1].diagram_svg_light;
            assert!(cuts.contains(svg_style::CRIMSON), "cut cards use crimson applied torques");
            assert!(cuts.contains("url(#gShaftH)"), "cut cards show joint collars");
            let stress = &problem.steps[2].diagram_svg_dark;
            assert!(stress.contains("Torque diagram T(x)") && stress.contains("τ_max"));
            assert!(stress.contains(svg_style::STEEL_BLUE), "negative torque block uses steel blue");
            let twist = &problem.steps[3].diagram_svg_light;
            assert!(twist.contains("Cumulative twist"));

            // Handwritten engineering-pad math sheets.
            for (i, step) in problem.steps.iter().enumerate() {
                assert!(!step.heading.is_empty(), "step {i} has no math-sheet heading");
                let light = &step.math_sheet_light;
                let dark = &step.math_sheet_dark;
                assert!(light.contains("Kalam"), "step {i} uses the handwritten font");
                assert!(light.contains("<tspan dy="), "step {i} uses real lowered subscripts");
                assert!(
                    light.contains("fill=\"#7FD1F5\"") && light.contains("fill-opacity=\"0.45\""),
                    "step {i} light highlighter band"
                );
                assert!(
                    dark.contains("fill=\"#F2B035\"") && dark.contains("fill-opacity=\"0.28\""),
                    "step {i} dark highlighter band"
                );
                assert!(!light.contains("quad"), "step {i} leaked an unsupported command");
                assert!(!light.contains('\\'), "step {i} leaked a raw backslash");
            }
            let stress_sheet = &problem.steps[2].math_sheet_light;
            assert!(
                stress_sheet.matches("stroke-width=\"2.1\"").count() >= 3,
                "stacked fraction bars in the stress sheet"
            );
            assert!(!stress_sheet.contains("τ_AB"), "stress sheet must use tspan subscripts, not raw underscores");
            let twist_sheet = &problem.steps[3].math_sheet_light;
            assert!(
                twist_sheet.matches("stroke-width=\"2.1\"").count() >= 2,
                "stacked fraction bars in the twist sheet"
            );
            assert!(twist_sheet.contains("<path d=\"M "), "tall scaling parentheses around the twist fraction");
        }
    }

    #[test]
    fn torsion_deterministic_and_seed_sensitive() {
        let gen = TorsionShaft;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let a = gen.generate(4242, unit);
            let b = gen.generate(4242, unit);
            assert_eq!(a, b, "torsion generator is not deterministic");
            let c = gen.generate(4243, unit);
            assert_ne!(a.checkpoints, c.checkpoints, "torsion generator ignores the seed");
        }
    }
}
