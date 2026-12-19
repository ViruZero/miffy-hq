//! Dynamics — Composite Rod-and-Disk Pendulum (Inertia, Work-Energy & Pin Kinetics).
//!
//! 4-step walkthrough: geometry & center of mass → parallel-axis inertia →
//! energy conservation → bottom-position FBD and pin reaction.

use super::engine::{rng_for, Checkpoint, GeneratedProblem, ProblemGenerator, SolutionStep, UnitSystem};
use super::mathsheet::{self, Sheet};
use super::svg::{self, Palette, DARK, LIGHT};
use super::svg_style;

pub struct Pendulum;

const OX: f64 = 270.0;
const OY: f64 = 44.0;
const ROD_PX: f64 = 144.0;

struct PendGeom {
    l: f64,
    r: f64,
    theta: f64,
    y_g: f64,
    i_rod: f64,
    i_disk: f64,
    i_o: f64,
    dh: f64,
    omega: f64,
    o_y: f64,
    r_px: f64,
    len_unit: &'static str,
    inertia_unit: &'static str,
    force_unit: &'static str,
    g_disp: String,
    g_unit: &'static str,
}

fn motion_color(p: &Palette) -> &'static str {
    if svg_style::is_dark(p) {
        "#63B3ED"
    } else {
        svg_style::STEEL_BLUE
    }
}

/// Stone ceiling slab + layered hanger clevis + amber-cored pin at the pivot O.
fn pivot_support(s: &mut String, p: &Palette) {
    s.push_str(&svg_style::wall(OX - 42.0, 4.0, 84.0, 12.0, p));
    // Back hanger plate (offset for depth).
    s.push_str(&format!(
        "<rect x=\"{}\" y=\"15\" width=\"17\" height=\"{}\" rx=\"3\" fill=\"url(#gStone)\" stroke=\"{}\" stroke-width=\"1.6\"/>\n",
        svg::fmt(OX - 5.5, 2),
        svg::fmt(OY - 5.0, 2),
        p.text
    ));
    // Front hanger plate.
    s.push_str(&format!(
        "<rect x=\"{}\" y=\"15\" width=\"17\" height=\"{}\" rx=\"3\" fill=\"url(#gBeam)\" stroke=\"{}\" stroke-width=\"1.8\"/>\n",
        svg::fmt(OX - 10.5, 2),
        svg::fmt(OY - 4.0, 2),
        p.text
    ));
    // Weld seam under the slab.
    s.push_str(&svg::line(OX - 17.0, 17.5, OX + 17.5, 17.5, p.text, 1.6));
    // Pin with inner amber core.
    s.push_str(&format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"7.4\" fill=\"url(#gDisk)\" stroke=\"{}\" stroke-width=\"2\"/>\n\
         <circle cx=\"{}\" cy=\"{}\" r=\"3.4\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.2\"/>\n",
        svg::fmt(OX, 2),
        svg::fmt(OY, 2),
        p.text,
        svg::fmt(OX, 2),
        svg::fmt(OY, 2),
        p.amber,
        p.bg
    ));
}

/// Draw the shaded rod + disk at `theta_deg` from vertical (0 = straight down).
/// Returns the disk center. `ghost` draws the dashed outline of a second position.
fn arm(s: &mut String, g: &PendGeom, theta_deg: f64, p: &Palette, ghost: bool) -> (f64, f64) {
    let th = theta_deg.to_radians();
    let tx = OX + ROD_PX * th.sin();
    let ty = OY + ROD_PX * th.cos();
    if ghost {
        s.push_str(&svg::dashed(OX, OY, tx, ty, p.muted, 2.2, "5 5"));
        s.push_str(&format!(
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"url(#gDisk)\" fill-opacity=\"0.25\" stroke=\"{}\" stroke-width=\"1.9\" stroke-dasharray=\"5 4\"/>\n",
            svg::fmt(tx, 2),
            svg::fmt(ty, 2),
            svg::fmt(g.r_px, 2),
            p.muted
        ));
    } else {
        s.push_str(&svg_style::rod(OX, OY, tx, ty, 7.5, p));
        s.push_str(&svg_style::disc(tx, ty, g.r_px, p));
    }
    (tx, ty)
}

/// Dashed swing arc outside the bob with an arrowhead at the lowest point,
/// showing the travel from the release angle toward the bottom.
fn swing_arc(s: &mut String, g: &PendGeom, theta_deg: f64, p: &Palette) {
    let radius = ROD_PX + g.r_px + 16.0;
    let a_rel = (90.0 - theta_deg).to_radians();
    let ex = OX + radius * a_rel.cos();
    let ey = OY + radius * a_rel.sin();
    let col = motion_color(p);
    let d = format!(
        "M {} {} A {} {} 0 0 1 {} {}",
        svg::fmt(ex, 2),
        svg::fmt(ey, 2),
        svg::fmt(radius, 2),
        svg::fmt(radius, 2),
        svg::fmt(OX, 2),
        svg::fmt(OY + radius, 2)
    );
    s.push_str(&format!(
        "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.8\" stroke-dasharray=\"5 5\" stroke-linecap=\"round\" stroke-opacity=\"0.85\"/>\n",
        d, col
    ));
    let tip_y = OY + radius;
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{} {},{}\" fill=\"{}\"/>\n",
        svg::fmt(OX - 2.0, 2),
        svg::fmt(tip_y, 2),
        svg::fmt(OX + 8.0, 2),
        svg::fmt(tip_y - 4.2, 2),
        svg::fmt(OX + 8.0, 2),
        svg::fmt(tip_y + 4.2, 2),
        col
    ));
}

fn angle_arc(s: &mut String, theta_deg: f64, r: f64, p: &Palette) {
    let th = theta_deg.to_radians();
    let ex = OX + r * th.sin();
    let ey = OY + r * th.cos();
    let d = format!(
        "M {} {} A {} {} 0 0 1 {} {}",
        svg::fmt(OX, 2),
        svg::fmt(OY + r, 2),
        svg::fmt(r, 2),
        svg::fmt(r, 2),
        svg::fmt(ex, 2),
        svg::fmt(ey, 2)
    );
    s.push_str(&svg::path(&d, "none", p.amber, 2.2));
    // Arrowhead at the release side of the angle arc.
    let tx = th.cos();
    let ty = -th.sin();
    let nx = -ty;
    let ny = tx;
    let head = 8.5;
    let hw = 3.6;
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{} {},{}\" fill=\"{}\"/>\n",
        svg::fmt(ex + tx * head, 2),
        svg::fmt(ey + ty * head, 2),
        svg::fmt(ex + nx * hw, 2),
        svg::fmt(ey + ny * hw, 2),
        svg::fmt(ex - nx * hw, 2),
        svg::fmt(ey - ny * hw, 2),
        p.amber
    ));
    let mr = (theta_deg / 2.0).to_radians();
    let lx = OX + (r + 10.0) * mr.sin() + 8.0;
    let ly = OY + (r + 10.0) * mr.cos() + 2.0;
    s.push_str(&svg::text_halo(
        lx,
        ly,
        11.5,
        700,
        p.ink,
        p.bg,
        "start",
        &format!("θ_0 = {}°", svg::fmt(theta_deg, 0)),
    ));
}

/// Center-of-mass crosshair (ring + cross + core dot).
fn crosshair(s: &mut String, x: f64, y: f64, r: f64, color: &str, p: &Palette) {
    s.push_str(&format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>\n",
        svg::fmt(x, 2),
        svg::fmt(y, 2),
        svg::fmt(r * 0.55, 2),
        color,
        p.bg
    ));
    s.push_str(&format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.5\"/>\n",
        svg::fmt(x, 2),
        svg::fmt(y, 2),
        svg::fmt(r * 0.95, 2),
        color
    ));
    s.push_str(&svg::line(x - r, y, x + r, y, color, 1.8));
    s.push_str(&svg::line(x, y - r, x, y + r, color, 1.8));
    s.push_str(&format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"2.4\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.2\"/>\n",
        svg::fmt(x, 2),
        svg::fmt(y, 2),
        color,
        p.bg
    ));
}

/// Small amber center dot for component centers of mass.
fn com_dot(s: &mut String, x: f64, y: f64, p: &Palette) {
    s.push_str(&format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"4.4\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>\n",
        svg::fmt(x, 2),
        svg::fmt(y, 2),
        p.amber,
        p.bg
    ));
}

/// Thin radius arrow inside a disk with a small halo so it reads on the gradient.
fn radius_callout(s: &mut String, cx: f64, cy: f64, r: f64, p: &Palette) {
    if r < 8.0 {
        return;
    }
    let a = (-38.0f64).to_radians();
    let (dx, dy) = (a.cos(), a.sin());
    let nx = -dy;
    let ny = dx;
    let ex = cx + (r - 1.0) * dx;
    let ey = cy + (r - 1.0) * dy;
    let col = svg_style::cad(p);
    // Halo under-stroke, then the CAD arrow shaft.
    s.push_str(&svg::line(cx, cy, ex - dx * 6.0, ey - dy * 6.0, p.bg, 4.2));
    s.push_str(&svg::line(cx, cy, ex - dx * 5.0, ey - dy * 5.0, col, 1.7));
    let head = 8.0;
    let hw = 3.2;
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{} {},{}\" fill=\"{}\"/>\n",
        svg::fmt(ex, 2),
        svg::fmt(ey, 2),
        svg::fmt(ex - dx * head + nx * hw, 2),
        svg::fmt(ey - dy * head + ny * hw, 2),
        svg::fmt(ex - dx * head - nx * hw, 2),
        svg::fmt(ey - dy * head - ny * hw, 2),
        col
    ));
}

/// Clean setup diagram: stone pivot bracket, shaded rod + disk at rest and at
/// the release angle, dashed swing arc, dimensions. No solution spoilers.
fn render_setup_svg(g: &PendGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    // Length L dimension on the left of the resting arm.
    let dim_x = OX - 48.0;
    let y_tip = OY + ROD_PX;
    s.push_str(&svg::dashed(OX - 8.0, OY, dim_x - 4.0, OY, p.muted, 1.1, "3 4"));
    s.push_str(&svg::dashed(OX - g.r_px - 6.0, y_tip, dim_x - 4.0, y_tip, p.muted, 1.1, "3 4"));
    s.push_str(&svg_style::dim_v(dim_x, OY + 4.0, y_tip, "", p));
    s.push_str(&svg::text_halo(
        dim_x - 8.0,
        OY + 96.0,
        11.5,
        700,
        svg_style::cad(p),
        p.bg,
        "end",
        &format!("L = {} {}", svg::fmt(g.l, 2), g.len_unit),
    ));

    // Vertical reference line from O through the resting arm.
    s.push_str(&svg::dashed(OX, OY + 9.0, OX, y_tip + g.r_px + 8.0, p.muted, 1.2, "3 5"));

    // Dashed swing arc + ghost release position, then the solid resting arm.
    swing_arc(&mut s, g, g.theta, p);
    arm(&mut s, g, g.theta, p, true);
    arm(&mut s, g, 0.0, p, false);
    pivot_support(&mut s, p);
    s.push_str(&svg_style::serif_label(OX - 16.0, OY - 2.0, 15.0, p.ink, "end", "O"));

    // Release-angle arc and label.
    angle_arc(&mut s, g.theta, 36.0, p);

    // Radius callout on the resting disk.
    radius_callout(&mut s, OX, y_tip, g.r_px, p);
    s.push_str(&svg::text_halo(
        OX - g.r_px - 12.0,
        y_tip + 26.0,
        11.5,
        700,
        svg_style::cad(p),
        p.bg,
        "end",
        &format!("r = {} {}", svg::fmt(g.r, 2), g.len_unit),
    ));

    s.push_str(&svg::text_halo(
        280.0,
        272.0,
        11.0,
        600,
        p.muted,
        p.bg,
        "middle",
        &format!(
            "Slender rod pinned at O with a solid disk at its end · g = {} {}",
            g.g_disp, g.g_unit
        ),
    ));
    s.push_str(svg::end());
    s
}

/// Step 1: geometry and combined center of mass y_G measured down from O.
fn render_com_svg(g: &PendGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    s.push_str(&svg::text(16.0, 26.0, 11.5, 700, p.muted, "start", "Geometry: combined center"));
    s.push_str(&svg::text(16.0, 46.0, 11.5, 700, p.muted, "start", "of mass G"));

    let y_rod = OY + ROD_PX * 0.5;
    let y_tip = OY + ROD_PX;
    let y_g_px = OY + ROD_PX * (g.y_g / g.l);

    // y_G dimension on the left (guides first so the arm sits on top).
    let dx = 140.0;
    s.push_str(&svg::dashed(OX - 8.0, OY, dx - 4.0, OY, p.muted, 1.1, "3 4"));
    s.push_str(&svg::dashed(OX - 8.0, y_g_px, dx - 4.0, y_g_px, p.muted, 1.1, "3 4"));
    s.push_str(&svg_style::dim_v(dx, OY, y_g_px, "", p));
    s.push_str(&svg::text_halo(
        dx - 8.0,
        (OY + y_g_px) / 2.0 + 4.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "end",
        &format!("y_G = {} {}", svg::fmt(g.y_g, 3), g.len_unit),
    ));

    // Shaded resting arm + pivot bracket.
    arm(&mut s, g, 0.0, p, false);
    pivot_support(&mut s, p);
    s.push_str(&svg_style::serif_label(OX - 16.0, OY - 2.0, 15.0, p.ink, "end", "O"));

    // Component centers of mass on the rod and at the disk center.
    com_dot(&mut s, OX, y_rod, p);
    s.push_str(&svg::text_halo(
        OX - 12.0,
        y_rod + 4.0,
        11.0,
        700,
        p.muted,
        p.bg,
        "end",
        "rod COM (L/2)",
    ));
    com_dot(&mut s, OX, y_tip, p);
    s.push_str(&svg::text_halo(
        OX - g.r_px - 10.0,
        y_tip + 4.0,
        11.0,
        700,
        p.muted,
        p.bg,
        "end",
        "disk COM (L + r)",
    ));

    // Combined center of mass G with crosshair.
    crosshair(&mut s, OX, y_g_px, 8.0, p.sage, p);
    s.push_str(&svg::text_halo(
        OX + g.r_px + 12.0,
        y_g_px + 4.0,
        12.0,
        700,
        p.ink,
        p.bg,
        "start",
        &format!("G: y_G = {} {}", svg::fmt(g.y_g, 3), g.len_unit),
    ));

    s.push_str(&svg::text_halo(
        280.0,
        272.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "middle",
        &format!(
            "y_G = (m_r·L/2 + m_d·(L + r)) / (m_r + m_d) = {} {}",
            svg::fmt(g.y_g, 3),
            g.len_unit
        ),
    ));
    s.push_str(svg::end());
    s
}

/// Step 2: parallel-axis inertia of the rod and the disk about the pin O.
fn render_inertia_svg(g: &PendGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    s.push_str(&svg::text(16.0, 26.0, 11.5, 700, p.muted, "start", "Parallel-axis theorem:"));
    s.push_str(&svg::text(16.0, 46.0, 11.5, 700, p.muted, "start", "rod + disk"));

    let y_rod = OY + ROD_PX * 0.5;
    let y_tip = OY + ROD_PX;

    // Dashed rotation axis through O.
    s.push_str(&svg::dashed(OX, OY + 10.0, OX, y_tip + g.r_px + 12.0, p.muted, 1.2, "3 5"));

    // Formula cards (left: rod, right: disk), widened for the larger labels.
    s.push_str(&svg_style::panel_rect(6.0, 76.0, 196.0, 98.0, p));
    s.push_str(&svg::text(14.0, 95.0, 10.0, 800, p.muted, "start", "ROD ABOUT PIN O"));
    s.push_str(&svg::text(14.0, 116.0, 11.0, 700, p.ink, "start", "I_rod,O = m_r·L²/3"));
    s.push_str(&svg::text(14.0, 136.0, 10.0, 600, p.muted, "start", "about end O"));
    s.push_str(&svg::text(
        14.0,
        159.0,
        12.5,
        800,
        p.ink,
        "start",
        &format!("= {} {}", svg::fmt(g.i_rod, 3), g.inertia_unit),
    ));

    s.push_str(&svg_style::panel_rect(358.0, 76.0, 196.0, 98.0, p));
    s.push_str(&svg::text(366.0, 95.0, 10.0, 800, p.muted, "start", "DISK ABOUT PIN O"));
    s.push_str(&svg::text(366.0, 116.0, 10.5, 700, p.ink, "start", "I_disk,O = ½·m_d·r²"));
    s.push_str(&svg::text(366.0, 136.0, 10.5, 700, p.ink, "start", "+ m_d·(L + r)² [offset]"));
    s.push_str(&svg::text(
        366.0,
        159.0,
        12.5,
        800,
        p.ink,
        "start",
        &format!("= {} {}", svg::fmt(g.i_disk, 3), g.inertia_unit),
    ));

    // Shaded arm + pivot bracket.
    arm(&mut s, g, 0.0, p, false);
    pivot_support(&mut s, p);
    s.push_str(&svg_style::serif_label(OX - 16.0, OY - 2.0, 15.0, p.ink, "end", "O"));
    // Rotation arrow around the pin.
    s.push_str(&svg_style::torque_arrow(
        OX,
        OY,
        28.0,
        11.0,
        18.0,
        162.0,
        motion_color(p),
        2.0,
    ));
    s.push_str(&svg::text_halo(
        OX + 34.0,
        OY + 22.0,
        10.5,
        700,
        p.muted,
        p.bg,
        "start",
        "axis O",
    ));

    // Mass element callouts.
    com_dot(&mut s, OX, y_rod, p);
    com_dot(&mut s, OX, y_tip, p);
    s.push_str(&svg::dashed(OX + 8.0, y_rod, OX + 40.0, y_rod, p.muted, 1.2, "3 4"));
    s.push_str(&svg::text_halo(
        OX + 44.0,
        y_rod + 4.0,
        11.0,
        700,
        p.muted,
        p.bg,
        "start",
        "L/2",
    ));
    s.push_str(&svg::text_halo(
        OX + g.r_px + 12.0,
        y_tip + 4.0,
        11.0,
        700,
        p.ink,
        p.bg,
        "start",
        "m_d, r",
    ));
    s.push_str(&svg::text_halo(
        OX - g.r_px - 12.0,
        y_tip + 4.0,
        11.0,
        700,
        p.muted,
        p.bg,
        "end",
        "L + r",
    ));
    radius_callout(&mut s, OX, y_tip, g.r_px, p);

    s.push_str(&svg::text_halo(
        280.0,
        272.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "middle",
        &format!(
            "I_O = I_rod,O + I_disk,O = {} {}",
            svg::fmt(g.i_o, 3),
            g.inertia_unit
        ),
    ));
    s.push_str(svg::end());
    s
}

/// Step 3: energy conservation from the release angle to the bottom position.
fn render_energy_svg(g: &PendGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    s.push_str(&svg::text(16.0, 26.0, 11.0, 700, p.muted, "start", "Energy conservation:"));
    s.push_str(&svg::text(16.0, 46.0, 11.0, 700, p.muted, "start", "T₁ + V₁ = T₂ + V₂"));
    let y_g_px = OY + ROD_PX * (g.y_g / g.l);
    let y_bot = OY + y_g_px;

    // Datum through the lowest position of G.
    s.push_str(&svg::dashed(56.0, y_bot, 520.0, y_bot, p.amber, 1.6, "6 4"));
    s.push_str(&svg::text_halo(
        44.0,
        y_bot - 6.0,
        10.5,
        700,
        p.ink,
        p.bg,
        "start",
        "datum (lowest G)",
    ));

    // Energy balance card (left), below the two-line title.
    s.push_str(&svg_style::panel_rect(8.0, 56.0, 192.0, 100.0, p));
    s.push_str(&svg::text(16.0, 74.0, 10.0, 800, p.muted, "start", "ENERGY BALANCE"));
    s.push_str(&svg::text(16.0, 95.0, 11.0, 700, p.text, "start", "T₁ = 0  (from rest)"));
    s.push_str(&svg::text(16.0, 115.0, 11.0, 700, p.text, "start", "V₁ = m_tot·g·Δh"));
    s.push_str(&svg::text(16.0, 135.0, 11.0, 700, p.text, "start", "T₂ = ½·I_O·ω²"));

    // Dashed swing arc + ghost release arm, then the resting arm and pivot.
    swing_arc(&mut s, g, g.theta, p);
    arm(&mut s, g, g.theta, p, true);
    arm(&mut s, g, 0.0, p, false);
    pivot_support(&mut s, p);
    s.push_str(&svg_style::serif_label(OX - 16.0, OY - 2.0, 15.0, p.ink, "end", "O"));

    let th = g.theta.to_radians();
    let x_rel = OX + y_g_px * th.sin();
    let y_rel = OY + y_g_px * th.cos();
    // G_1 (release) and G_2 (bottom) markers.
    crosshair(&mut s, x_rel, y_rel, 6.0, p.amber, p);
    s.push_str(&svg::text_halo(
        x_rel + 9.0,
        y_rel - 7.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "start",
        "G_1",
    ));
    crosshair(&mut s, OX, y_bot, 6.5, p.sage, p);
    let g2_y = if y_bot > 220.0 { y_bot - 6.0 } else { y_bot + 4.0 };
    s.push_str(&svg::text_halo(
        OX - g.r_px - 12.0,
        g2_y,
        11.5,
        700,
        p.ink,
        p.bg,
        "end",
        "G_2",
    ));

    // Height drop Δh between the two G positions.
    let tip_x = OX + ROD_PX * th.sin();
    let xd = (x_rel + 16.0).max(tip_x + g.r_px + 10.0).min(520.0);
    s.push_str(&svg::dashed(x_rel + 5.0, y_rel, xd, y_rel, p.muted, 1.1, "3 4"));
    s.push_str(&svg::dashed(OX + g.r_px + 6.0, y_bot, xd, y_bot, p.muted, 1.1, "3 4"));
    s.push_str(&svg_style::dim_v(xd, y_rel, y_bot, "", p));
    let dh_txt = format!("Δh = {} {}", svg::fmt(g.dh, 3), g.len_unit);
    let approx_w = dh_txt.chars().count() as f64 * 8.6;
    let mid_y = (y_rel + y_bot) / 2.0 + 4.0;
    if xd + 8.0 + approx_w <= 548.0 {
        s.push_str(&svg::text_halo(xd + 8.0, mid_y, 11.5, 700, p.ink, p.bg, "start", &dh_txt));
    } else {
        s.push_str(&svg::text_halo(xd - 8.0, mid_y, 11.5, 700, p.ink, p.bg, "end", &dh_txt));
    }

    s.push_str(&svg::text_halo(
        280.0,
        272.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "middle",
        &format!("m_tot·g·Δh = ½·I_O·ω²   →   ω = {} rad/s", svg::fmt(g.omega, 3)),
    ));
    s.push_str(svg::end());
    s
}

/// Step 4: bottom-position FBD with weight, pin reaction and centripetal acceleration.
fn render_bottom_fbd_svg(g: &PendGeom, p: &Palette) -> String {
    let mut s = svg::start(p);
    s.push_str(&svg::text(16.0, 24.0, 11.5, 700, p.muted, "start", "Bottom position FBD"));
    s.push_str(&svg::text_halo(
        548.0,
        28.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "end",
        &format!("ω = {} rad/s", svg::fmt(g.omega, 3)),
    ));

    let y_g_px = OY + ROD_PX * (g.y_g / g.l);

    // Kinetics card (left).
    s.push_str(&svg_style::panel_rect(6.0, 92.0, 230.0, 112.0, p));
    s.push_str(&svg::text(14.0, 110.0, 10.0, 800, p.muted, "start", "ΣF_y = m_tot·a_n"));
    s.push_str(&svg::text(14.0, 132.0, 10.5, 700, p.text, "start", "O_y − W = m_tot·ω²·y_G"));
    s.push_str(&svg::text(14.0, 154.0, 10.5, 700, p.text, "start", "O_y = m_tot·(g + ω²·y_G)"));
    s.push_str(&svg::text(
        14.0,
        182.0,
        13.0,
        800,
        p.ink,
        "start",
        &format!("O_y = {} {}", svg::fmt(g.o_y, 2), g.force_unit),
    ));

    // Shaded arm + pivot bracket.
    arm(&mut s, g, 0.0, p, false);
    pivot_support(&mut s, p);
    s.push_str(&svg_style::serif_label(OX - 16.0, OY - 2.0, 15.0, p.ink, "end", "O"));

    // Combined center of mass G.
    crosshair(&mut s, OX, y_g_px, 8.0, p.sage, p);
    s.push_str(&svg_style::serif_label(OX - 12.0, y_g_px + 5.0, 13.0, p.sage, "end", "G"));

    // Pin reaction O_y upward at O (amber).
    s.push_str(&svg_style::arrow_v(OX, OY + 2.0, OY - 22.0, p.amber, 3.0, 6.5, 12.0));
    s.push_str(&svg::text_halo(OX + 14.0, OY - 4.0, 12.0, 700, p.ink, p.bg, "start", "O_y"));
    // Horizontal reaction O_x (zero by symmetry at the bottom).
    s.push_str(&svg::dashed(OX - 9.0, OY, OX - 38.0, OY, p.muted, 1.8, "4 3"));
    s.push_str(&svg::text_halo(
        OX - 44.0,
        OY + 4.0,
        10.5,
        700,
        p.muted,
        p.bg,
        "end",
        "O_x = 0",
    ));

    // Weight W = (m_r + m_d)·g downward at G (bold crimson).
    let w_end = (y_g_px + 56.0).min(244.0);
    s.push_str(&svg::line(OX, y_g_px + 4.0, OX, w_end - 12.0, p.bg, 5.4));
    s.push_str(&svg_style::arrow_v(
        OX,
        y_g_px + 6.0,
        w_end,
        svg_style::CRIMSON,
        3.0,
        6.5,
        13.0,
    ));
    s.push_str(&svg::text_halo(
        OX + g.r_px + 14.0,
        w_end - 6.0,
        12.0,
        700,
        svg_style::CRIMSON,
        p.bg,
        "start",
        "W = (m_r + m_d)·g",
    ));

    // Centripetal acceleration a_n = ω²·y_G upward toward O (steel blue).
    let an_end = (y_g_px - 50.0).max(OY + 24.0);
    s.push_str(&svg::line(OX, y_g_px - 4.0, OX, an_end + 10.0, p.bg, 5.4));
    s.push_str(&svg_style::arrow_v(
        OX,
        y_g_px - 6.0,
        an_end,
        motion_color(p),
        2.6,
        5.8,
        11.5,
    ));
    s.push_str(&svg::text_halo(
        OX + g.r_px + 14.0,
        y_g_px - 26.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "start",
        "a_n = ω²·y_G",
    ));

    s.push_str(&svg::text_halo(
        280.0,
        272.0,
        11.5,
        700,
        p.ink,
        p.bg,
        "middle",
        &format!(
            "O_y = (m_r + m_d)·(g + ω²·y_G) = {} {}",
            svg::fmt(g.o_y, 2),
            g.force_unit
        ),
    ));
    s.push_str(svg::end());
    s
}

impl ProblemGenerator for Pendulum {
    fn course(&self) -> &'static str {
        "Dynamics"
    }

    fn archetype_id(&self) -> &'static str {
        "dyn.rod_disk_pendulum"
    }

    fn archetype_name(&self) -> &'static str {
        "Composite Rod-and-Disk Pendulum"
    }

    fn short_name(&self) -> &'static str {
        "Rod-Disk Pendulum"
    }

    fn generate(&self, seed: u64, unit_system: UnitSystem) -> GeneratedProblem {
        let mut rng = rng_for(seed, self.archetype_id());
        let us = unit_system.is_us();
        let (len_unit, inertia_unit, force_unit, g_unit) = if us {
            ("ft", "slug·ft²", "lb", "ft/s²")
        } else {
            ("m", "kg·m²", "N", "m/s²")
        };
        let g: f64 = if us { 32.2 } else { 9.81 };
        let g_disp = if us { "32.2".to_string() } else { "9.81".to_string() };

        let l: f64 = if us {
            rng.pick_copied(&[3.0, 4.0, 5.0, 6.0][..])
        } else {
            rng.pick_copied(&[0.8, 1.0, 1.2, 1.5, 1.8, 2.0][..])
        };
        let theta: f64 = rng.pick_copied(&[45.0, 60.0, 75.0, 90.0][..]);
        let ratio: f64 = rng.pick_copied(&[0.12, 0.18, 0.24, 0.30][..]);
        // Round the radius to 2 decimals for clean givens, then keep r/L within [0.12, 0.30].
        let r: f64 = ((l * ratio * 100.0).round() / 100.0)
            .max((l * 0.12 * 100.0).ceil() / 100.0)
            .min((l * 0.30 * 100.0).floor() / 100.0);

        let (m_r, m_d, w_r, w_d) = if us {
            let w_r = rng.pick_copied(&[4.0, 6.0, 8.0, 10.0][..]);
            let w_d = rng.pick_copied(&[6.0, 9.0, 12.0, 15.0, 20.0][..]);
            (w_r / g, w_d / g, w_r, w_d)
        } else {
            let m_r = rng.pick_copied(&[2.0, 2.5, 3.0, 4.0, 5.0][..]);
            let m_d = rng.pick_copied(&[3.0, 4.0, 5.0, 6.0, 8.0][..]);
            (m_r, m_d, 0.0, 0.0)
        };
        let m_tot = m_r + m_d;

        let y_g = (m_r * l / 2.0 + m_d * (l + r)) / m_tot;
        let i_rod = m_r * l * l / 3.0;
        let i_disk = 0.5 * m_d * r * r + m_d * (l + r) * (l + r);
        let i_o = i_rod + i_disk;
        let dh = y_g * (1.0 - theta.to_radians().cos());
        let omega = (2.0 * m_tot * g * dh / i_o).sqrt();
        let o_y = m_tot * (g + omega * omega * y_g);

        let givens = if us {
            vec![
                (
                    "Rod".to_string(),
                    format!(
                        "W_r = {} lb (m = {} slug) · L = {} ft",
                        svg::fmt(w_r, 1),
                        svg::fmt(m_r, 4),
                        svg::fmt(l, 2)
                    ),
                ),
                (
                    "Disk".to_string(),
                    format!(
                        "W_d = {} lb (m = {} slug) · r = {} ft",
                        svg::fmt(w_d, 1),
                        svg::fmt(m_d, 4),
                        svg::fmt(r, 2)
                    ),
                ),
                (
                    "Release angle".to_string(),
                    format!("θ_0 = {}° from vertical", svg::fmt(theta, 0)),
                ),
                ("Gravity".to_string(), format!("g = {} ft/s²", g_disp)),
            ]
        } else {
            vec![
                (
                    "Rod".to_string(),
                    format!("m_r = {} kg · L = {} m", svg::fmt(m_r, 1), svg::fmt(l, 2)),
                ),
                (
                    "Disk".to_string(),
                    format!("m_d = {} kg · r = {} m", svg::fmt(m_d, 1), svg::fmt(r, 2)),
                ),
                (
                    "Release angle".to_string(),
                    format!("θ_0 = {}° from vertical", svg::fmt(theta, 0)),
                ),
                ("Gravity".to_string(), format!("g = {} m/s²", g_disp)),
            ]
        };

        let prompt_text = if us {
            format!(
                "A slender rod of weight W_r = {} lb and length L = {} ft is pinned at O and carries a solid disk of weight W_d = {} lb and radius r = {} ft at its free end. The pendulum is released from rest at θ_0 = {}° from the vertical (g = 32.2 ft/s²). Find the center-of-mass distance y_G, the moment of inertia I_O about the pin, the angular velocity ω at the bottom position, and the pin reaction O_y there.",
                svg::fmt(w_r, 1),
                svg::fmt(l, 2),
                svg::fmt(w_d, 1),
                svg::fmt(r, 2),
                svg::fmt(theta, 0)
            )
        } else {
            format!(
                "A slender rod of mass m_r = {} kg and length L = {} m is pinned at O and carries a solid disk of mass m_d = {} kg and radius r = {} m at its free end. The pendulum is released from rest at θ_0 = {}° from the vertical (g = 9.81 m/s²). Find the center-of-mass distance y_G, the moment of inertia I_O about the pin, the angular velocity ω at the bottom position, and the pin reaction O_y there.",
                svg::fmt(m_r, 1),
                svg::fmt(l, 2),
                svg::fmt(m_d, 1),
                svg::fmt(r, 2),
                svg::fmt(theta, 0)
            )
        };

        let checkpoints = vec![
            Checkpoint::new(
                "Moment of inertia about the pin O",
                "I_O",
                i_o,
                inertia_unit,
                "Add the rod about its end (m_r·L²/3) and the disk about O (½·m_d·r² + m_d·(L + r)²). Do not forget the parallel-axis term for the disk.",
                1,
            ),
            Checkpoint::new(
                "Center-of-mass distance from O",
                "y_G",
                y_g,
                len_unit,
                "Weight each part's center-of-mass position: the rod at L/2 and the disk at L + r. Divide by the total mass.",
                0,
            ),
            Checkpoint::new(
                "Angular velocity at the bottom",
                "omega",
                omega,
                "rad/s",
                "Energy conservation: m_tot·g·Δh = ½·I_O·ω² with Δh = y_G·(1 − cos θ_0). Released from rest means T_1 = 0.",
                2,
            ),
            Checkpoint::new(
                "Pin reaction at the bottom",
                "O_y",
                o_y,
                force_unit,
                "At the bottom the acceleration is centripetal, a_n = ω²·y_G upward: O_y − (m_r + m_d)·g = (m_r + m_d)·ω²·y_G.",
                3,
            ),
        ];

        let g_disp_s = g_disp.clone();
        let step_specs: Vec<(&str, String, Vec<String>, fn(&PendGeom, &Palette) -> String)> = vec![
            (
                "1. Geometry & COM",
                "Measure y_G downward from the pin O along the rod. The rod's center of mass is at L/2 and the disk's center of mass is at L + r. Weight each position by its mass to locate the combined center of mass G.".to_string(),
                vec![
                    "y_G = (m_r·(L/2) + m_d·(L + r)) / (m_r + m_d)".to_string(),
                    format!(
                        "y_G = ({}·{}/2 + {}·({} + {})) / ({} + {})",
                        svg::fmt(m_r, 3),
                        svg::fmt(l, 2),
                        svg::fmt(m_d, 3),
                        svg::fmt(l, 2),
                        svg::fmt(r, 2),
                        svg::fmt(m_r, 3),
                        svg::fmt(m_d, 3)
                    ),
                    format!("y_G = {} {}", svg::fmt(y_g, 3), len_unit),
                ],
                render_com_svg,
            ),
            (
                "2. Parallel-Axis I_O",
                "Add the inertia of each part about the pin O. The rod about its end is m_r·L²/3. The disk uses the parallel-axis theorem: its centroidal inertia ½·m_d·r² plus m_d·(L + r)² for the offset from the disk center to O.".to_string(),
                vec![
                    "I_O = m_r·L²/3 + [½·m_d·r² + m_d·(L + r)²]".to_string(),
                    format!(
                        "I_rod,O = {}·{}²/3 = {} {}",
                        svg::fmt(m_r, 3),
                        svg::fmt(l, 2),
                        svg::fmt(i_rod, 3),
                        inertia_unit
                    ),
                    format!(
                        "I_disk,O = ½·{}·{}² + {}·({} + {})² = {} {}",
                        svg::fmt(m_d, 3),
                        svg::fmt(r, 2),
                        svg::fmt(m_d, 3),
                        svg::fmt(l, 2),
                        svg::fmt(r, 2),
                        svg::fmt(i_disk, 3),
                        inertia_unit
                    ),
                    format!(
                        "I_O = {} + {} = {} {}",
                        svg::fmt(i_rod, 3),
                        svg::fmt(i_disk, 3),
                        svg::fmt(i_o, 3),
                        inertia_unit
                    ),
                ],
                render_inertia_svg,
            ),
            (
                "3. Energy Conservation",
                "Take the datum at the lowest position of G. Released from rest, the pendulum starts with zero kinetic energy and potential energy m_tot·g·Δh, where Δh = y_G·(1 − cos θ_0). At the bottom all of it is rotational kinetic energy ½·I_O·ω².".to_string(),
                vec![
                    format!(
                        "Δh = y_G·(1 − cos θ_0) = {}·(1 − cos {}°) = {} {}",
                        svg::fmt(y_g, 3),
                        svg::fmt(theta, 0),
                        svg::fmt(dh, 3),
                        len_unit
                    ),
                    "m_tot·g·Δh = ½·I_O·ω²   →   ω = √(2·m_tot·g·Δh / I_O)".to_string(),
                    format!(
                        "ω = √(2·{}·{}·{} / {}) = {} rad/s",
                        svg::fmt(m_tot, 3),
                        svg::fmt(g, 2),
                        svg::fmt(dh, 3),
                        svg::fmt(i_o, 3),
                        svg::fmt(omega, 3)
                    ),
                ],
                render_energy_svg,
            ),
            (
                "4. Bottom FBD & O_y",
                "At the bottom position G moves on a circle of radius y_G about O, so its acceleration is centripetal: a_n = ω²·y_G upward. Newton's second law in the vertical direction gives O_y − (m_r + m_d)·g = (m_r + m_d)·ω²·y_G.".to_string(),
                vec![
                    "ΣF_y = m_tot·a_n:   O_y − m_tot·g = m_tot·ω²·y_G".to_string(),
                    format!(
                        "O_y = (m_r + m_d)·(g + ω²·y_G) = {}·({} + {}²·{})",
                        svg::fmt(m_tot, 3),
                        svg::fmt(g, 2),
                        svg::fmt(omega, 3),
                        svg::fmt(y_g, 3)
                    ),
                    format!("O_y = {} {}", svg::fmt(o_y, 2), force_unit),
                ],
                render_bottom_fbd_svg,
            ),
        ];

        let diag = PendGeom {
            l,
            r,
            theta,
            y_g,
            i_rod,
            i_disk,
            i_o,
            dh,
            omega,
            o_y,
            r_px: ROD_PX * r / l,
            len_unit,
            inertia_unit,
            force_unit,
            g_disp: g_disp_s,
            g_unit,
        };

        let inertia_markup = if us { "slug·ft^{2}" } else { "kg·m^{2}" };
        let sheet_specs: Vec<Sheet> = vec![
            Sheet::new("1) Center of Mass — Locate Point G")
                .eq("y_G = \\frac{m_r (L/2) + m_d (L + r)}{m_r + m_d}")
                .eq(&format!(
                    "y_G = \\frac{{{}·({}/2) + {}·({} + {})}}{{{} + {}}}",
                    svg::fmt(m_r, 3),
                    svg::fmt(l, 2),
                    svg::fmt(m_d, 3),
                    svg::fmt(l, 2),
                    svg::fmt(r, 2),
                    svg::fmt(m_r, 3),
                    svg::fmt(m_d, 3)
                ))
                .eq(&format!("y_G = \\hl{{{} {}}}", svg::fmt(y_g, 3), len_unit))
                .note("Rod COM at L/2; disk COM at L + r, both measured from O."),
            Sheet::new("2) Moment of Inertia — Parallel Axis")
                .eq(&format!(
                    "I_{{rod,O}} = \\frac{{m_r L^{{2}}}}{{3}} = {} {}",
                    svg::fmt(i_rod, 3),
                    inertia_markup
                ))
                .eq(&format!(
                    "I_{{disk,O}} = \\frac{{1}}{{2}}m_d r^{{2}} + m_d(L+r)^{{2}} = {} {}",
                    svg::fmt(i_disk, 3),
                    inertia_markup
                ))
                .eq(&format!(
                    "I_O = {} + {} = \\hl{{{} {}}}",
                    svg::fmt(i_rod, 3),
                    svg::fmt(i_disk, 3),
                    svg::fmt(i_o, 3),
                    inertia_markup
                ))
                .note("Parallel-axis term for the disk uses d = L + r from pin O."),
            Sheet::new("3) Energy Balance — Angular Speed ω")
                .eq(&format!(
                    "Δh = y_G(1 − cos θ_0) = {}·(1 − cos {}°) = {} {}",
                    svg::fmt(y_g, 3),
                    svg::fmt(theta, 0),
                    svg::fmt(dh, 3),
                    len_unit
                ))
                .eq(&format!(
                    "ω^{{2}} = \\frac{{2 m_{{tot}} g Δh}}{{I_O}} = \\frac{{2({})·{}·{}}}{{{}}}",
                    svg::fmt(m_tot, 3),
                    svg::fmt(g, 2),
                    svg::fmt(dh, 3),
                    svg::fmt(i_o, 3)
                ))
                .eq(&format!("ω = \\hl{{{} rad/s}}", svg::fmt(omega, 3)))
                .note("Released from rest: T_1 = 0; datum at the lowest position of G."),
            Sheet::new("4) Bottom Position — Pin Reaction O_y")
                .eq("ΣF_y = m_{tot} a_n:   O_y − m_{tot} g = m_{tot} ω^{2} y_G")
                .eq(&format!(
                    "O_y = m_{{tot}} g \\paren{{1 + \\frac{{ω^{{2}} y_G}}{{g}}}} = \\hl{{{} {} (↑)}}",
                    svg::fmt(o_y, 2),
                    force_unit
                ))
                .eq(&format!(
                    "O_y = {}·({} + {}·{}) = \\hl{{{} {} (↑)}}",
                    svg::fmt(m_tot, 3),
                    svg::fmt(g, 2),
                    svg::fmt(omega * omega, 2),
                    svg::fmt(y_g, 3),
                    svg::fmt(o_y, 2),
                    force_unit
                ))
                .note("Reaction O_y acts upward at pin O; weight acts downward at G."),
        ];
        let steps: Vec<SolutionStep> = step_specs
            .iter()
            .enumerate()
            .map(|(i, (title, explanation, equations, render))| {
                let sheet = &sheet_specs[i];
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

        let mut formulas = vec![
            (
                "y_G = (m_r·L/2 + m_d·(L + r)) / (m_r + m_d)".to_string(),
                "Distance from the pin O down to the combined center of mass.".to_string(),
            ),
            (
                "I_rod,O = m_r·L² / 3".to_string(),
                "Slender rod about one end.".to_string(),
            ),
            (
                "I_disk,O = ½·m_d·r² + m_d·(L + r)²".to_string(),
                "Parallel-axis theorem: centroidal inertia plus m·d².".to_string(),
            ),
            (
                "I_O = I_rod,O + I_disk,O".to_string(),
                "Total moment of inertia about the pin.".to_string(),
            ),
            (
                "Δh = y_G·(1 − cos θ_0);   m_tot·g·Δh = ½·I_O·ω²".to_string(),
                "Energy conservation from rest at θ_0 to the bottom position.".to_string(),
            ),
            (
                "O_y = (m_r + m_d)·(g + ω²·y_G)".to_string(),
                "Bottom position: a_n = ω²·y_G upward, so O_y − W = m_tot·a_n.".to_string(),
            ),
        ];
        if us {
            formulas.push((
                "US: m = W / g (slugs);   g = 32.2 ft/s²".to_string(),
                "Convert weights in pounds to mass in slugs before using the inertia and energy equations.".to_string(),
            ));
        }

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
    fn pendulum_25_seeds_both_unit_systems() {
        let gen = Pendulum;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let us = unit.is_us();
            let (len_unit, inertia_unit, force_unit) = if us {
                ("ft", "slug·ft²", "lb")
            } else {
                ("m", "kg·m²", "N")
            };
            let mut saw_45 = false;
            let mut saw_90 = false;
            for seed in 0..25u64 {
                let seed = 700 + seed;
                let problem = gen.generate(seed, unit);
                assert_eq!(problem.course, "Dynamics");
                assert_eq!(problem.unit_system, unit.as_str());
                assert_eq!(problem.steps.len(), 4);
                assert_eq!(problem.checkpoints.len(), 4);
                assert_eq!(problem.givens.len(), 4);
                assert_eq!(problem.setup_svg_light, gen.generate(seed, unit).setup_svg_light);

                // Parse givens: rod, disk, release angle, gravity.
                let rod_first = leading_f64(problem.givens[0].1.split('=').nth(1).unwrap());
                let l = leading_f64(problem.givens[0].1.split("L =").nth(1).unwrap());
                let disk_first = leading_f64(problem.givens[1].1.split('=').nth(1).unwrap());
                let r = leading_f64(problem.givens[1].1.split("r =").nth(1).unwrap());
                let theta = leading_f64(problem.givens[2].1.split('=').nth(1).unwrap());
                let g = leading_f64(problem.givens[3].1.split("g =").nth(1).unwrap());
                assert!(l > 0.0 && r > 0.0);
                assert!((45.0..=90.0).contains(&theta), "theta {theta} out of range");
                if theta == 45.0 {
                    saw_45 = true;
                }
                if theta == 90.0 {
                    saw_90 = true;
                }
                let ratio = r / l;
                assert!(
                    (0.12 - 1e-9..=0.30 + 1e-9).contains(&ratio),
                    "r/L = {ratio} out of [0.12, 0.30]"
                );
                approx(g, if us { 32.2 } else { 9.81 }, 0.0, 1e-9, "g");
                let (m_r, m_d) = if us {
                    assert!(problem.givens[0].1.contains("slug"));
                    (rod_first / g, disk_first / g)
                } else {
                    (rod_first, disk_first)
                };
                let m_tot = m_r + m_d;

                // Recompute every checkpoint from the givens.
                let y_g = (m_r * l / 2.0 + m_d * (l + r)) / m_tot;
                let i_rod = m_r * l * l / 3.0;
                let i_disk = 0.5 * m_d * r * r + m_d * (l + r) * (l + r);
                let i_o = i_rod + i_disk;
                let dh = y_g * (1.0 - theta.to_radians().cos());
                let omega = (2.0 * m_tot * g * dh / i_o).sqrt();
                let o_y = m_tot * (g + omega * omega * y_g);

                let cps = &problem.checkpoints;
                for cp in cps {
                    assert!(cp.expected_value.is_finite());
                    assert!(!cp.hint.is_empty());
                    assert_eq!(cp.tolerance_pct, 2.0);
                }
                assert_eq!(cps[0].symbol, "I_O");
                assert_eq!(cps[1].symbol, "y_G");
                assert_eq!(cps[2].symbol, "omega");
                assert_eq!(cps[3].symbol, "O_y");
                assert_eq!(cps[0].unit, inertia_unit);
                assert_eq!(cps[1].unit, len_unit);
                assert_eq!(cps[2].unit, "rad/s");
                assert_eq!(cps[3].unit, force_unit);
                assert_eq!(cps[0].linked_step_index, 1);
                assert_eq!(cps[1].linked_step_index, 0);
                assert_eq!(cps[2].linked_step_index, 2);
                assert_eq!(cps[3].linked_step_index, 3);

                approx(cps[0].expected_value, i_o, 1e-9, 1e-9, "I_O");
                approx(cps[1].expected_value, y_g, 1e-9, 1e-9, "y_G");
                approx(cps[2].expected_value, omega, 1e-9, 1e-9, "omega");
                approx(cps[3].expected_value, o_y, 1e-9, 1e-9, "O_y");
                assert!(y_g > l / 2.0, "combined COM lies below the rod midpoint");
                assert!(y_g < l + r, "combined COM lies above the disk center");
                assert!(omega > 0.0);
                assert!(o_y > m_tot * g, "pin reaction exceeds the static weight at the bottom");

                // Energy conservation: potential energy lost equals kinetic energy gained.
                let pe = m_tot * g * dh;
                let ke = 0.5 * i_o * omega * omega;
                approx(pe, ke, 1e-9, 1e-9, "energy conservation");
                // Kinetics: O_y - W = m_tot * omega^2 * y_G.
                approx(o_y - m_tot * g, m_tot * omega * omega * y_g, 1e-9, 1e-9, "normal kinetics");

                // Step titles, equations and diagram labels.
                let titles: Vec<&str> = problem.steps.iter().map(|s| s.short_title.as_str()).collect();
                assert_eq!(
                    titles,
                    vec!["1. Geometry & COM", "2. Parallel-Axis I_O", "3. Energy Conservation", "4. Bottom FBD & O_y"]
                );
                assert!(problem.steps[0].equations[2].contains(&format!("y_G = {} {}", svg::fmt(y_g, 3), len_unit)));
                assert!(problem.steps[1].equations[3].contains(&format!("= {} {}", svg::fmt(i_o, 3), inertia_unit)));
                assert!(problem.steps[2].equations[2].contains(&format!("= {} rad/s", svg::fmt(omega, 3))));
                assert!(problem.steps[3].equations[2].contains(&format!("O_y = {} {}", svg::fmt(o_y, 2), force_unit)));

                let need = [
                    format!("L = {} {}", svg::fmt(l, 2), len_unit),
                    format!("r = {} {}", svg::fmt(r, 2), len_unit),
                    format!("θ_0 = {}°", svg::fmt(theta, 0)),
                    format!("g = {}", svg::fmt(g, 2)),
                ];
                let refs: Vec<&str> = need.iter().map(|s| s.as_str()).collect();
                assert_problem_svgs(&problem, &refs);
                assert!(!problem.setup_svg_light.contains("y_G"), "setup must not spoil y_G");
                assert!(!problem.setup_svg_light.contains("I_O"), "setup must not spoil I_O");
                assert!(problem.steps[0].diagram_svg_light.contains("rod COM (L/2)"));
                assert!(problem.steps[0].diagram_svg_light.contains(&format!("y_G = {} {}", svg::fmt(y_g, 3), len_unit)));
                assert!(problem.steps[1].diagram_svg_light.contains("Parallel-axis theorem"));
                assert!(problem.steps[1].diagram_svg_light.contains(&format!("I_O = I_rod,O + I_disk,O = {} {}", svg::fmt(i_o, 3), inertia_unit)));
                assert!(problem.steps[2].diagram_svg_light.contains("datum (lowest G)"));
                assert!(problem.steps[2].diagram_svg_light.contains(&format!("Δh = {} {}", svg::fmt(dh, 3), len_unit)));
                assert!(problem.steps[2].diagram_svg_light.contains(&format!("ω = {} rad/s", svg::fmt(omega, 3))));
                assert!(problem.steps[3].diagram_svg_light.contains("O_y"));
                assert!(problem.steps[3].diagram_svg_light.contains("a_n = ω²·y_G"));
                assert!(problem.steps[3].diagram_svg_light.contains(&format!("= {} {}", svg::fmt(o_y, 2), force_unit)));
            }
            assert!(saw_45 && saw_90, "test seeds should cover 45° and 90° releases");
        }
    }

    #[test]
    fn pendulum_deterministic_and_seed_sensitive() {
        let gen = Pendulum;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let a = gen.generate(9001, unit);
            let b = gen.generate(9001, unit);
            assert_eq!(a, b, "pendulum generator is not deterministic");
            let c = gen.generate(9002, unit);
            assert_ne!(a.checkpoints, c.checkpoints, "pendulum generator ignores the seed");
        }
    }

    #[test]
    fn pendulum_diagrams_and_math_sheets_use_textbook_style() {
        let gen = Pendulum;
        for unit in [UnitSystem::Si, UnitSystem::Us] {
            let problem = gen.generate(703, unit);
            let setup = &problem.setup_svg_light;
            assert!(setup.contains("<defs>") && setup.contains("id=\"gRod\"") && setup.contains("id=\"gDisk\""));
            assert!(setup.contains("url(#gRod)") && setup.contains("url(#gDisk)"));
            assert!(setup.contains("url(#gStone)") && setup.contains("url(#hatchCross)"), "shaded ceiling bracket");
            assert!(setup.contains("font-family=\"Georgia"), "italic serif pivot label");
            let step4 = &problem.steps[3].diagram_svg_light;
            assert!(step4.contains(svg_style::CRIMSON), "weight arrow is crimson");
            assert!(
                step4.matches(&format!("fill=\"{}\"", svg_style::CRIMSON)).count() >= 2,
                "crimson weight shaft arrowhead and label"
            );
            assert!(step4.contains("url(#gRod)") && step4.contains("url(#gDisk)"));
            let step3 = &problem.steps[2].diagram_svg_light;
            assert!(
                step3.contains("#63B3ED") || step3.contains(svg_style::STEEL_BLUE),
                "swing arc uses the steel-blue motion accent"
            );
            for (i, step) in problem.steps.iter().enumerate() {
                assert!(!step.heading.is_empty(), "step {i} heading");
                let light = &step.math_sheet_light;
                assert!(light.contains("url(#padGridMajor)"), "step {i} pad grid");
                assert!(
                    light.contains("fill=\"#7FD1F5\"") && light.contains("fill-opacity=\"0.45\""),
                    "step {i} highlighter band"
                );
                assert!(light.contains("<tspan dy="), "step {i} lowered scripts");
                assert!(
                    light.matches("<line").count() >= 1 && light.contains("stroke-linecap=\"round\"/>"),
                    "step {i} stacked fraction bar"
                );
                assert!(!light.contains('_') && !light.contains('^'), "step {i} raw script markup");
                let dark = &step.math_sheet_dark;
                assert!(dark.contains("#1B2332") && dark.contains("#EEF2F7") && dark.contains("#F2B035"));
                assert!(dark.contains("fill-opacity=\"0.28\""), "step {i} dark amber highlighter");
            }
        }
    }
}
