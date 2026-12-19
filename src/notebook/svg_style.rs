//! Shared textbook-grade 2D illustration style for all workbench diagrams.
//!
//! `svg::start(p)` embeds `defs(p)` automatically, so every setup and step SVG
//! carries the same shared `<defs>`:
//!   - gradients: `gBeam`, `gShaft`, `gShaftH`, `gRod`, `gStone`, `gDisk`,
//!     `gHot`, `gCold`
//!   - hatch patterns: `hatchDiag` (ground / light hatching), `hatchCross`
//!     (concrete / fixed walls)
//!   - arrowhead markers: `mkInk`, `mkCad`, `mkCrimson`, `mkBlue`, `mkAmber`,
//!     `mkSage` (use `marker-end="url(#mkCad)"` etc.)
//!
//! Reusable helpers below draw realistic structural details (shaded beams,
//! beveled shafts, rods, disks, stone walls, hatched ground, pin clevises with
//! inner bolt circles, roller wheels, CAD dimension lines, external-load arrows,
//! 3D-feel torque arcs and italic serif point labels).
//!
//! Color hierarchy: bold crimson `#D63B47` for concentrated external loads,
//! steel blue `#2B6CB0` for distributed loads (and cold streams), the theme
//! amber token for highlights/reactions, and clean dark CAD lines for
//! dimensions.

use super::svg::{esc, fmt, Palette};

/// Bold crimson for concentrated external loads.
pub const CRIMSON: &str = "#D63B47";
/// Steel blue for distributed loads and cold streams.
pub const STEEL_BLUE: &str = "#2B6CB0";

pub fn is_dark(p: &Palette) -> bool {
    p.bg == "#141923"
}

/// Clean dark CAD ink for dimension lines and labels.
pub fn cad(p: &Palette) -> &'static str {
    if is_dark(p) {
        "#C6CFDD"
    } else {
        "#4A433A"
    }
}

/// Opaque overlay panel color for in-diagram callouts.
pub fn panel(p: &Palette) -> &'static str {
    if is_dark(p) {
        "#1B2332"
    } else {
        "#FFFDF8"
    }
}

/// Shared `<defs>` block (gradients, hatch patterns, arrowhead markers).
pub fn defs(p: &Palette) -> String {
    let d = is_dark(p);
    let (beam_hi, beam_l, beam_m, beam_d) = if d {
        ("#E8EEF6", "#B7C4D4", "#7C8DA3", "#46566C")
    } else {
        ("#FFFFFF", "#E4EAF1", "#AEBBCB", "#7A8B9E")
    };
    let (shaft_hi, shaft_l, shaft_m, shaft_d) = if d {
        ("#E2E8F0", "#93A3B8", "#5B6C84", "#2B3A4E")
    } else {
        ("#FFFFFF", "#DCE3EB", "#8E9DAF", "#4B5A6C")
    };
    let (stone_hi, stone_l, stone_d) = if d {
        ("#4E586A", "#353F50", "#222A38")
    } else {
        ("#F4E9D8", "#DCC8AB", "#B79E7F")
    };
    let (hot_hi, hot_d) = if d {
        ("#FDE2AE", "#8A4B0C")
    } else {
        ("#FFF4E3", p.ink)
    };
    let hot_m = p.amber;
    let (cold_hi, cold_m, cold_d) = if d {
        ("#7DD3FC", "#2B6CB0", "#17335A")
    } else {
        ("#EAF6FD", "#9BCBEA", "#2B6CB0")
    };
    let disk_hi = if d { "#DCE4EE" } else { "#FFFFFF" };
    let disk_m = if d { "#8A99AD" } else { "#B9C5D3" };
    let disk_d = if d { "#3F4E63" } else { "#6B7C90" };

    format!(
        "<defs>\n\
  <linearGradient id=\"gBeam\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"{beam_hi}\"/><stop offset=\"0.35\" stop-color=\"{beam_l}\"/><stop offset=\"0.72\" stop-color=\"{beam_m}\"/><stop offset=\"1\" stop-color=\"{beam_d}\"/></linearGradient>\n\
  <linearGradient id=\"gShaft\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"{shaft_m}\"/><stop offset=\"0.14\" stop-color=\"{shaft_l}\"/><stop offset=\"0.32\" stop-color=\"{shaft_hi}\"/><stop offset=\"0.55\" stop-color=\"{shaft_l}\"/><stop offset=\"0.82\" stop-color=\"{shaft_m}\"/><stop offset=\"1\" stop-color=\"{shaft_d}\"/></linearGradient>\n\
  <linearGradient id=\"gShaftH\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\">\
<stop offset=\"0\" stop-color=\"{shaft_m}\"/><stop offset=\"0.14\" stop-color=\"{shaft_l}\"/><stop offset=\"0.32\" stop-color=\"{shaft_hi}\"/><stop offset=\"0.55\" stop-color=\"{shaft_l}\"/><stop offset=\"0.82\" stop-color=\"{shaft_m}\"/><stop offset=\"1\" stop-color=\"{shaft_d}\"/></linearGradient>\n\
  <linearGradient id=\"gRod\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"{shaft_m}\"/><stop offset=\"0.30\" stop-color=\"{shaft_hi}\"/><stop offset=\"0.62\" stop-color=\"{shaft_l}\"/><stop offset=\"1\" stop-color=\"{shaft_d}\"/></linearGradient>\n\
  <linearGradient id=\"gStone\" x1=\"0\" y1=\"0\" x2=\"0.35\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"{stone_hi}\"/><stop offset=\"0.55\" stop-color=\"{stone_l}\"/><stop offset=\"1\" stop-color=\"{stone_d}\"/></linearGradient>\n\
  <linearGradient id=\"gDisk\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\">\
<stop offset=\"0\" stop-color=\"{disk_hi}\"/><stop offset=\"0.48\" stop-color=\"{disk_m}\"/><stop offset=\"1\" stop-color=\"{disk_d}\"/></linearGradient>\n\
  <linearGradient id=\"gHot\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\">\
<stop offset=\"0\" stop-color=\"{hot_hi}\"/><stop offset=\"0.55\" stop-color=\"{hot_m}\"/><stop offset=\"1\" stop-color=\"{hot_d}\"/></linearGradient>\n\
  <linearGradient id=\"gCold\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\">\
<stop offset=\"0\" stop-color=\"{cold_d}\"/><stop offset=\"0.5\" stop-color=\"{cold_m}\"/><stop offset=\"1\" stop-color=\"{cold_hi}\"/></linearGradient>\n\
  <pattern id=\"hatchDiag\" width=\"8\" height=\"8\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45)\">\
<line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"8\" stroke=\"{}\" stroke-width=\"1.4\" stroke-opacity=\"0.65\"/></pattern>\n\
  <pattern id=\"hatchCross\" width=\"9\" height=\"9\" patternUnits=\"userSpaceOnUse\">\
<path d=\"M 0 0 L 9 9 M 0 9 L 9 0\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.1\" stroke-opacity=\"0.5\"/></pattern>\n\
  <marker id=\"mkInk\" viewBox=\"0 0 10 10\" refX=\"8.6\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto\"><path d=\"M 0 0 L 10 5 L 0 10 Z\" fill=\"{}\"/></marker>\n\
  <marker id=\"mkCad\" viewBox=\"0 0 10 10\" refX=\"8.6\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto\"><path d=\"M 0 0 L 10 5 L 0 10 Z\" fill=\"{}\"/></marker>\n\
  <marker id=\"mkCrimson\" viewBox=\"0 0 10 10\" refX=\"8.6\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto\"><path d=\"M 0 0 L 10 5 L 0 10 Z\" fill=\"{CRIMSON}\"/></marker>\n\
  <marker id=\"mkBlue\" viewBox=\"0 0 10 10\" refX=\"8.6\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto\"><path d=\"M 0 0 L 10 5 L 0 10 Z\" fill=\"{STEEL_BLUE}\"/></marker>\n\
  <marker id=\"mkAmber\" viewBox=\"0 0 10 10\" refX=\"8.6\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto\"><path d=\"M 0 0 L 10 5 L 0 10 Z\" fill=\"{}\"/></marker>\n\
  <marker id=\"mkSage\" viewBox=\"0 0 10 10\" refX=\"8.6\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto\"><path d=\"M 0 0 L 10 5 L 0 10 Z\" fill=\"{}\"/></marker>\n\
</defs>\n",
        p.muted,
        p.muted,
        p.text,
        cad(p),
        p.amber,
        p.sage,
    )
}

/// Shaded horizontal beam segment drawn behind loads/reactions (centerline `yc`).
pub fn beam(x1: f64, x2: f64, yc: f64, thick: f64, p: &Palette) -> String {
    let y = yc - thick / 2.0;
    let d = is_dark(p);
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" fill=\"#000000\" fill-opacity=\"{}\"/>\n\
         <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" fill=\"url(#gBeam)\" stroke=\"{}\" stroke-width=\"1.8\"/>\n\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>\n\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#000000\" stroke-opacity=\"{}\" stroke-width=\"1.2\"/>\n",
        fmt(x1 + 2.0, 2),
        fmt(y + 3.0, 2),
        fmt(x2 - x1, 2),
        fmt(thick, 2),
        if d { 0.35 } else { 0.12 },
        fmt(x1, 2),
        fmt(y, 2),
        fmt(x2 - x1, 2),
        fmt(thick, 2),
        p.text,
        fmt(x1 + 6.0, 2),
        fmt(y + thick * 0.26, 2),
        fmt(x2 - 6.0, 2),
        fmt(y + thick * 0.26, 2),
        if d { 0.30 } else { 0.75 },
        fmt(x1 + 4.0, 2),
        fmt(y + thick - 1.6, 2),
        fmt(x2 - 4.0, 2),
        fmt(y + thick - 1.6, 2),
        if d { 0.35 } else { 0.16 },
    )
}

/// Beveled horizontal cylindrical shaft segment (gradient runs across its thickness).
pub fn shaft_h(x1: f64, x2: f64, yc: f64, thick: f64, p: &Palette) -> String {
    let y = yc - thick / 2.0;
    let d = is_dark(p);
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" fill=\"#000000\" fill-opacity=\"{}\"/>\n\
         <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" fill=\"url(#gShaft)\" stroke=\"{}\" stroke-width=\"1.8\"/>\n\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"/>\n",
        fmt(x1 + 2.0, 2),
        fmt(y + 3.0, 2),
        fmt(x2 - x1, 2),
        fmt(thick, 2),
        if d { 0.35 } else { 0.12 },
        fmt(x1, 2),
        fmt(y, 2),
        fmt(x2 - x1, 2),
        fmt(thick, 2),
        p.text,
        fmt(x1 + 5.0, 2),
        fmt(y + thick * 0.27, 2),
        fmt(x2 - 5.0, 2),
        fmt(y + thick * 0.27, 2),
        if d { 0.45 } else { 0.85 },
        fmt((thick * 0.07).max(1.2), 2),
    )
}

/// Shaded rod between two arbitrary points (rounded ends, metallic gradient).
pub fn rod(x1: f64, y1: f64, x2: f64, y2: f64, thick: f64, p: &Palette) -> String {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 {
        return String::new();
    }
    let ang = dy.atan2(dx).to_degrees();
    let mx = (x1 + x2) / 2.0;
    let my = (y1 + y2) / 2.0;
    let d = is_dark(p);
    format!(
        "<g transform=\"rotate({} {} {})\">\n\
         <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"#000000\" fill-opacity=\"{}\"/>\n\
         <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"url(#gRod)\" stroke=\"{}\" stroke-width=\"1.8\"/>\n\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"/>\n\
         </g>\n",
        fmt(ang, 3),
        fmt(mx, 2),
        fmt(my, 2),
        fmt(mx - len / 2.0 + 1.5, 2),
        fmt(my - thick / 2.0 + 2.5, 2),
        fmt(len, 2),
        fmt(thick, 2),
        fmt(thick / 2.0, 2),
        if d { 0.30 } else { 0.12 },
        fmt(mx - len / 2.0, 2),
        fmt(my - thick / 2.0, 2),
        fmt(len, 2),
        fmt(thick, 2),
        fmt(thick / 2.0, 2),
        p.text,
        fmt(mx - len / 2.0 + 4.0, 2),
        fmt(my - thick * 0.20, 2),
        fmt(mx + len / 2.0 - 4.0, 2),
        fmt(my - thick * 0.20, 2),
        if d { 0.45 } else { 0.85 },
        fmt((thick * 0.12).max(1.0), 2),
    )
}

/// Shaded circular disk (pendulum bob, weight, roller wheel) with a hub ring.
pub fn disc(cx: f64, cy: f64, r: f64, p: &Palette) -> String {
    let d = is_dark(p);
    format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"#000000\" fill-opacity=\"{}\"/>\n\
         <circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"url(#gDisk)\" stroke=\"{}\" stroke-width=\"2\"/>\n\
         <circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"1.5\"/>\n\
         <circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" fill-opacity=\"0.22\" stroke=\"{}\" stroke-width=\"1.4\"/>\n",
        fmt(cx + 2.0, 2),
        fmt(cy + 3.0, 2),
        fmt(r, 2),
        if d { 0.35 } else { 0.12 },
        fmt(cx, 2),
        fmt(cy, 2),
        fmt(r, 2),
        p.text,
        fmt(cx, 2),
        fmt(cy, 2),
        fmt(r - 3.2, 2),
        if d { 0.35 } else { 0.80 },
        fmt(cx, 2),
        fmt(cy, 2),
        fmt((r * 0.24).max(2.6), 2),
        p.text,
        p.text,
    )
}

/// Fixed wall / concrete block: stone gradient + cross-hatch overlay + bevel.
pub fn wall(x: f64, y: f64, w: f64, h: f64, p: &Palette) -> String {
    let d = is_dark(p);
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"url(#gStone)\" stroke=\"{}\" stroke-width=\"2\"/>\n\
         <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"url(#hatchCross)\" stroke=\"none\"/>\n\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"1.6\"/>\n",
        fmt(x, 2),
        fmt(y, 2),
        fmt(w, 2),
        fmt(h, 2),
        p.text,
        fmt(x, 2),
        fmt(y, 2),
        fmt(w, 2),
        fmt(h, 2),
        fmt(x + 2.5, 2),
        fmt(y + 2.5, 2),
        fmt(x + w - 2.5, 2),
        fmt(y + 2.5, 2),
        if d { 0.22 } else { 0.65 },
    )
}

/// Hatched ground band below the horizontal line `y` from `x1` to `x2`.
pub fn ground(x1: f64, x2: f64, y: f64, p: &Palette) -> String {
    let h = 12.0;
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"url(#hatchDiag)\" stroke=\"none\"/>\n\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"2.2\" stroke-linecap=\"round\"/>\n\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1.6\"/>\n\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1.6\"/>\n",
        fmt(x1, 2),
        fmt(y, 2),
        fmt(x2 - x1, 2),
        fmt(h, 2),
        fmt(x1, 2),
        fmt(y, 2),
        fmt(x2, 2),
        fmt(y, 2),
        p.text,
        fmt(x1, 2),
        fmt(y, 2),
        fmt(x1, 2),
        fmt(y + h, 2),
        p.text,
        fmt(x2, 2),
        fmt(y, 2),
        fmt(x2, 2),
        fmt(y + h, 2),
        p.text,
    )
}

/// Textbook pin support: ground, base plate, layered clevis plates, pin with inner bolt circle.
pub fn pin_support(x: f64, y: f64, p: &Palette, sc: f64) -> String {
    let s = sc;
    let d = is_dark(p);
    let mut out = String::new();
    out.push_str(&ground(x - 25.0 * s, x + 25.0 * s, y + 34.0 * s, p));
    // Base plate.
    out.push_str(&format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"1.5\" fill=\"url(#gBeam)\" stroke=\"{}\" stroke-width=\"{}\"/>\n",
        fmt(x - 21.0 * s, 2),
        fmt(y + 28.0 * s, 2),
        fmt(42.0 * s, 2),
        fmt(6.0 * s, 2),
        p.text,
        fmt(1.8 * s, 2)
    ));
    // Back clevis plate, offset right for depth.
    let tri = |dx: f64| {
        format!(
            "M {} {} L {} {} L {} {} Z",
            fmt(x + dx, 2),
            fmt(y + 2.0 * s, 2),
            fmt(x - 13.0 * s + dx, 2),
            fmt(y + 28.0 * s, 2),
            fmt(x + 13.0 * s + dx, 2),
            fmt(y + 28.0 * s, 2)
        )
    };
    out.push_str(&format!(
        "<path d=\"{}\" fill=\"url(#gStone)\" fill-opacity=\"0.9\" stroke=\"{}\" stroke-width=\"{}\" stroke-linejoin=\"round\"/>\n",
        tri(3.5 * s),
        p.text,
        fmt(1.6 * s, 2)
    ));
    // Front clevis plate.
    out.push_str(&format!(
        "<path d=\"{}\" fill=\"url(#gBeam)\" stroke=\"{}\" stroke-width=\"{}\" stroke-linejoin=\"round\"/>\n",
        tri(0.0),
        p.text,
        fmt(1.8 * s, 2)
    ));
    // Inner bevel.
    out.push_str(&format!(
        "<path d=\"M {} {} L {} {} L {} {}\" fill=\"none\" stroke=\"#FFFFFF\" stroke-opacity=\"{}\" stroke-width=\"{}\" stroke-linejoin=\"round\"/>\n",
        fmt(x, 2),
        fmt(y + 7.0 * s, 2),
        fmt(x - 8.5 * s, 2),
        fmt(y + 25.0 * s, 2),
        fmt(x + 8.5 * s, 2),
        fmt(y + 25.0 * s, 2),
        if d { 0.28 } else { 0.75 },
        fmt(1.2 * s, 2)
    ));
    // Pin + inner bolt circle.
    let (px, py) = (x, y + 15.5 * s);
    out.push_str(&format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"#F8FAFC\" stroke=\"{}\" stroke-width=\"{}\"/>\n\
         <circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" stroke=\"none\"/>\n",
        fmt(px, 2),
        fmt(py, 2),
        fmt(5.4 * s, 2),
        p.text,
        fmt(1.8 * s, 2),
        fmt(px, 2),
        fmt(py, 2),
        fmt(2.1 * s, 2),
        p.text
    ));
    out
}

/// Textbook roller support: pinned triangular bracket over two roller wheels on hatched ground.
pub fn roller_support(x: f64, y: f64, p: &Palette, sc: f64) -> String {
    let s = sc;
    let mut out = String::new();
    out.push_str(&ground(x - 27.0 * s, x + 27.0 * s, y + 41.0 * s, p));
    // Pinned bracket.
    let tri = format!(
        "M {} {} L {} {} L {} {} Z",
        fmt(x, 2),
        fmt(y + 2.0 * s, 2),
        fmt(x - 12.0 * s, 2),
        fmt(y + 27.0 * s, 2),
        fmt(x + 12.0 * s, 2),
        fmt(y + 27.0 * s, 2)
    );
    out.push_str(&format!(
        "<path d=\"{}\" fill=\"url(#gBeam)\" stroke=\"{}\" stroke-width=\"{}\" stroke-linejoin=\"round\"/>\n",
        tri,
        p.text,
        fmt(1.8 * s, 2)
    ));
    let (px, py) = (x, y + 15.0 * s);
    out.push_str(&format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"#F8FAFC\" stroke=\"{}\" stroke-width=\"{}\"/>\n\
         <circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" stroke=\"none\"/>\n",
        fmt(px, 2),
        fmt(py, 2),
        fmt(5.0 * s, 2),
        p.text,
        fmt(1.8 * s, 2),
        fmt(px, 2),
        fmt(py, 2),
        fmt(2.0 * s, 2),
        p.text
    ));
    // Base bar + two roller wheels resting on the ground line.
    out.push_str(&format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"1.5\" fill=\"url(#gBeam)\" stroke=\"{}\" stroke-width=\"{}\"/>\n",
        fmt(x - 16.0 * s, 2),
        fmt(y + 27.0 * s, 2),
        fmt(32.0 * s, 2),
        fmt(5.0 * s, 2),
        p.text,
        fmt(1.7 * s, 2)
    ));
    for dx in [-8.5, 8.5] {
        let (wx, wy, wr) = (x + dx * s, y + 36.0 * s, 5.0 * s);
        out.push_str(&format!(
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"url(#gDisk)\" stroke=\"{}\" stroke-width=\"{}\"/>\n\
             <circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" stroke=\"none\"/>\n",
            fmt(wx, 2),
            fmt(wy, 2),
            fmt(wr, 2),
            p.text,
            fmt(1.8 * s, 2),
            fmt(wx, 2),
            fmt(wy, 2),
            fmt(1.7 * s, 2),
            p.text
        ));
    }
    out
}

/// Horizontal CAD dimension line with end ticks, double arrowheads and a centered label above.
pub fn dim_h(x1: f64, x2: f64, y: f64, label: &str, p: &Palette) -> String {
    let col = cad(p);
    let head = 7.0;
    let hh = 3.2;
    let mut s = String::new();
    for x in [x1, x2] {
        s.push_str(&format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>\n",
            fmt(x, 2),
            fmt(y - 5.0, 2),
            fmt(x, 2),
            fmt(y + 6.0, 2),
            col
        ));
    }
    s.push_str(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>\n",
        fmt(x1 + head * 0.7, 2),
        fmt(y, 2),
        fmt(x2 - head * 0.7, 2),
        fmt(y, 2),
        col
    ));
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\"/>\n",
        fmt(x1, 2),
        fmt(y, 2),
        fmt(x1 + head, 2),
        fmt(y - hh, 2),
        fmt(x1 + head, 2),
        fmt(y + hh, 2),
        col
    ));
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\"/>\n",
        fmt(x2, 2),
        fmt(y, 2),
        fmt(x2 - head, 2),
        fmt(y - hh, 2),
        fmt(x2 - head, 2),
        fmt(y + hh, 2),
        col
    ));
    s.push_str(&super::svg::text_halo(
        (x1 + x2) / 2.0,
        y - 7.0,
        12.5,
        700,
        col,
        p.bg,
        "middle",
        label,
    ));
    s
}

/// Vertical CAD dimension line with end ticks, double arrowheads and a label to the right.
pub fn dim_v(x: f64, y1: f64, y2: f64, label: &str, p: &Palette) -> String {
    let col = cad(p);
    let head = 7.0;
    let hh = 3.2;
    let mut s = String::new();
    for y in [y1, y2] {
        s.push_str(&format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>\n",
            fmt(x - 5.0, 2),
            fmt(y, 2),
            fmt(x + 6.0, 2),
            fmt(y, 2),
            col
        ));
    }
    s.push_str(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>\n",
        fmt(x, 2),
        fmt(y1 + head * 0.7, 2),
        fmt(x, 2),
        fmt(y2 - head * 0.7, 2),
        col
    ));
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\"/>\n",
        fmt(x, 2),
        fmt(y1, 2),
        fmt(x - hh, 2),
        fmt(y1 + head, 2),
        fmt(x + hh, 2),
        fmt(y1 + head, 2),
        col
    ));
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\"/>\n",
        fmt(x, 2),
        fmt(y2, 2),
        fmt(x - hh, 2),
        fmt(y2 - head, 2),
        fmt(x + hh, 2),
        fmt(y2 - head, 2),
        col
    ));
    s.push_str(&super::svg::text_halo(
        x + 9.0,
        (y1 + y2) / 2.0 + 4.0,
        12.0,
        700,
        col,
        p.bg,
        "start",
        label,
    ));
    s
}

/// Vertical force arrow with a crisp filled arrowhead (crimson external loads, etc.).
pub fn arrow_v(
    x: f64,
    y_from: f64,
    y_to: f64,
    color: &str,
    width: f64,
    half_w: f64,
    head_h: f64,
) -> String {
    let dir = if y_to >= y_from { 1.0 } else { -1.0 };
    let base = y_to - dir * head_h;
    format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"/>\n\
         <polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"0.8\" stroke-linejoin=\"round\"/>\n",
        fmt(x, 2),
        fmt(y_from, 2),
        fmt(x, 2),
        fmt(base, 2),
        color,
        fmt(width, 2),
        fmt(x - half_w, 2),
        fmt(base, 2),
        fmt(x + half_w, 2),
        fmt(base, 2),
        fmt(x, 2),
        fmt(y_to, 2),
        color,
        color
    )
}

/// Horizontal force arrow with a crisp filled arrowhead.
pub fn arrow_h(
    y: f64,
    x_from: f64,
    x_to: f64,
    color: &str,
    width: f64,
    half_h: f64,
    head_w: f64,
) -> String {
    let dir = if x_to >= x_from { 1.0 } else { -1.0 };
    let base = x_to - dir * head_w;
    format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"/>\n\
         <polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"0.8\" stroke-linejoin=\"round\"/>\n",
        fmt(x_from, 2),
        fmt(y, 2),
        fmt(base, 2),
        fmt(y, 2),
        color,
        fmt(width, 2),
        fmt(base, 2),
        fmt(y - half_h, 2),
        fmt(base, 2),
        fmt(y + half_h, 2),
        fmt(x_to, 2),
        fmt(y, 2),
        color,
        color
    )
}

/// Distributed load: thick rail plus evenly spaced arrows (steel blue by convention).
pub fn uw_load(
    x1: f64,
    x2: f64,
    y_top: f64,
    y_bottom: f64,
    count: usize,
    color: &str,
) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"2.6\" stroke-linecap=\"round\"/>\n",
        fmt(x1, 2),
        fmt(y_top, 2),
        fmt(x2, 2),
        fmt(y_top, 2),
        color
    ));
    let n = count.max(2);
    let down = y_bottom >= y_top;
    for i in 0..n {
        let t = i as f64 / (n - 1) as f64;
        let x = x1 + 7.0 + (x2 - x1 - 14.0) * t;
        let (from, to) = if down {
            (y_top + 2.0, y_bottom)
        } else {
            (y_top - 2.0, y_bottom)
        };
        s.push_str(&arrow_v(x, from, to, color, 1.7, 4.0, 9.0));
    }
    s
}

fn arc_arrow_impl(
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    start_deg: f64,
    end_deg: f64,
    color: &str,
    width: f64,
    clockwise: bool,
) -> String {
    let a0 = start_deg.to_radians();
    let a1 = end_deg.to_radians();
    let (x0, y0) = (cx + rx * a0.cos(), cy + ry * a0.sin());
    let (x1, y1) = (cx + rx * a1.cos(), cy + ry * a1.sin());
    let delta = if clockwise {
        (end_deg - start_deg).rem_euclid(360.0)
    } else {
        (start_deg - end_deg).rem_euclid(360.0)
    };
    let large = if delta > 180.0 { 1 } else { 0 };
    let sweep = if clockwise { 1 } else { 0 };
    let mut s = String::new();
    s.push_str(&format!(
        "<path d=\"M {} {} A {} {} 0 {} {} {} {}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"/>\n",
        fmt(x0, 2),
        fmt(y0, 2),
        fmt(rx, 2),
        fmt(ry, 2),
        large,
        sweep,
        fmt(x1, 2),
        fmt(y1, 2),
        color,
        fmt(width, 2)
    ));
    let (mut tx, mut ty) = if clockwise {
        (-rx * a1.sin(), ry * a1.cos())
    } else {
        (rx * a1.sin(), -ry * a1.cos())
    };
    let tl = (tx * tx + ty * ty).sqrt().max(1e-6);
    tx /= tl;
    ty /= tl;
    let head = 11.0;
    let hw = 5.0;
    let tip = (x1 + tx * head * 0.9, y1 + ty * head * 0.9);
    let bx = x1 - tx * head * 0.2;
    let by = y1 - ty * head * 0.2;
    let nx = -ty;
    let ny = tx;
    s.push_str(&format!(
        "<polygon points=\"{},{} {},{}, {},{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"0.8\" stroke-linejoin=\"round\"/>\n",
        fmt(tip.0, 2),
        fmt(tip.1, 2),
        fmt(bx + nx * hw, 2),
        fmt(by + ny * hw, 2),
        fmt(bx - nx * hw, 2),
        fmt(by - ny * hw, 2),
        color,
        color
    ));
    s
}

/// Elliptical torque/twist arrow that runs clockwise on screen (increasing angle:
/// 0° right, 90° down, 180° left, 270° up). `ry < rx` gives a 3D perspective ring.
pub fn torque_arrow(
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    start_deg: f64,
    end_deg: f64,
    color: &str,
    width: f64,
) -> String {
    arc_arrow_impl(cx, cy, rx, ry, start_deg, end_deg, color, width, true)
}

/// Same as `torque_arrow` but runs counter-clockwise on screen.
#[cfg(test)]
pub fn torque_arrow_ccw(
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    start_deg: f64,
    end_deg: f64,
    color: &str,
    width: f64,
) -> String {
    arc_arrow_impl(cx, cy, rx, ry, start_deg, end_deg, color, width, false)
}

/// Italic serif point label (A, B, C, D, O) like a textbook figure.
pub fn serif_label(x: f64, y: f64, size: f64, fill: &str, anchor: &str, content: &str) -> String {
    let size = size.max(super::svg::MIN_TEXT_SIZE);
    format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"Georgia, 'Times New Roman', serif\" font-style=\"italic\" font-weight=\"700\" font-size=\"{}\" fill=\"{}\" stroke=\"none\" text-anchor=\"{}\">{}</text>\n",
        fmt(x, 2),
        fmt(y, 2),
        fmt(size, 2),
        fill,
        anchor,
        esc(content)
    )
}

/// Opaque overlay panel (rounded card) for in-diagram annotations / equation callouts.
pub fn panel_rect(x: f64, y: f64, w: f64, h: f64, p: &Palette) -> String {
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"8\" fill=\"{}\" fill-opacity=\"0.95\" stroke=\"{}\" stroke-width=\"1.2\"/>\n",
        fmt(x, 2),
        fmt(y, 2),
        fmt(w, 2),
        fmt(h, 2),
        panel(p),
        p.border
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notebook::svg::{DARK, LIGHT};

    #[test]
    fn defs_include_gradients_patterns_and_markers_for_both_themes() {
        for (p, dark) in [(&LIGHT, false), (&DARK, true)] {
            let d = defs(p);
            for id in [
                "gBeam", "gShaft", "gShaftH", "gRod", "gStone", "gDisk", "gHot", "gCold",
                "hatchDiag", "hatchCross", "mkInk", "mkCad", "mkCrimson", "mkBlue", "mkAmber",
                "mkSage",
            ] {
                assert!(d.contains(&format!("id=\"{id}\"")), "missing defs id {id}");
            }
            assert!(d.contains(CRIMSON), "crimson load token");
            assert!(d.contains(STEEL_BLUE), "steel-blue load token");
            assert!(!d.contains("NaN"));
            if dark {
                assert!(d.contains("#F2B035"));
            } else {
                assert!(d.contains("#C98212") && d.contains("#8A5706"));
            }
        }
    }

    #[test]
    fn structural_helpers_draw_shaded_details() {
        let pin = pin_support(70.0, 132.0, &LIGHT, 1.0);
        assert!(pin.contains("url(#hatchDiag)") && pin.contains("<circle"));
        assert!(pin.matches("<circle").count() >= 2, "pin + inner bolt circle");
        let roller = roller_support(490.0, 132.0, &DARK, 1.0);
        assert!(roller.matches("url(#gDisk)").count() >= 2, "two roller wheels");
        let b = beam(70.0, 490.0, 132.0, 14.0, &LIGHT);
        assert!(b.contains("url(#gBeam)"));
        let s = shaft_h(100.0, 400.0, 140.0, 22.0, &DARK);
        assert!(s.contains("url(#gShaft)") && s.contains("#FFFFFF"));
        let r = rod(10.0, 10.0, 100.0, 60.0, 12.0, &LIGHT);
        assert!(r.contains("rotate(") && r.contains("url(#gRod)"));
        let w = wall(60.0, 90.0, 30.0, 110.0, &LIGHT);
        assert!(w.contains("url(#gStone)") && w.contains("url(#hatchCross)"));
        let g = ground(40.0, 120.0, 180.0, &DARK);
        assert!(g.contains("url(#hatchDiag)"));
        let d = disc(200.0, 200.0, 26.0, &LIGHT);
        assert!(d.contains("url(#gDisk)"));
    }

    #[test]
    fn dimension_load_and_torque_helpers_are_clean() {
        let dim = dim_h(70.0, 490.0, 246.0, "L = 6 m", &LIGHT);
        assert_eq!(dim.matches("<polygon").count(), 2, "double arrowheads");
        assert!(dim.contains("L = 6 m"));
        let dv = dim_v(420.0, 100.0, 220.0, "h = 2 m", &DARK);
        assert_eq!(dv.matches("<polygon").count(), 2);
        let uw = uw_load(70.0, 490.0, 68.0, 114.0, 13, STEEL_BLUE);
        assert!(uw.contains(STEEL_BLUE) && uw.matches("<polygon").count() == 13);
        let ta = torque_arrow(280.0, 110.0, 30.0, 12.0, 200.0, 340.0, CRIMSON, 3.0);
        assert!(ta.contains(" A ") && ta.contains("<polygon"));
        let tccw = torque_arrow_ccw(280.0, 110.0, 30.0, 12.0, 340.0, 200.0, CRIMSON, 3.0);
        assert!(tccw.contains(" A 30 12 0 0 0 "), "140 deg ccw arc: large=0, sweep=0");
        let tccw_big = torque_arrow_ccw(280.0, 110.0, 30.0, 12.0, 400.0, 120.0, CRIMSON, 3.0);
        assert!(tccw_big.contains(" A 30 12 0 1 0 "), "280 deg ccw arc: large=1, sweep=0");
        assert!(ta.contains(" A 30 12 0 0 1 "), "short cw arc uses sweep flag 1");
        let lbl = serif_label(70.0, 188.0, 15.0, "#2B2620", "middle", "A");
        assert!(lbl.contains("Georgia") && lbl.contains("italic") && lbl.contains(">A</text>"));
        let small = serif_label(70.0, 188.0, 9.0, "#2B2620", "middle", "B");
        assert!(small.contains("font-size=\"16\""), "serif labels clamp to the minimum text size");
    }
}
