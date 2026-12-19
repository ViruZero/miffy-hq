//! Shared SVG helpers and theme palettes for the procedural workbench diagrams.
//!
//! Every setup diagram and every solution step uses viewBox="0 0 560 280",
//! 2 px main strokes, and the Miffy HQ light / dark theme tokens.

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: &'static str,
    pub border: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    /// Amber fill / stroke token (arrows, arcs, highlights).
    pub amber: &'static str,
    /// Small amber text: same hue as `amber`, darkened in light mode for legible contrast.
    pub ink: &'static str,
    /// Sage green token (success, cold stream, positive areas).
    pub sage: &'static str,
}

pub const LIGHT: Palette = Palette {
    bg: "#FBF7F0",
    border: "#D9CBB6",
    text: "#2B2620",
    muted: "#6B6155",
    amber: "#C98212",
    ink: "#8A5706",
    sage: "#2F855A",
};

pub const DARK: Palette = Palette {
    bg: "#141923",
    border: "#313B4F",
    text: "#F3F4F6",
    muted: "#9BA4B5",
    amber: "#F2B035",
    ink: "#F2B035",
    sage: "#48BB78",
};

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Minimum SVG label size in viewBox units. Diagrams render at about 0.9-1.15x,
/// so labels stay at or above roughly 14 px on screen.
pub const MIN_TEXT_SIZE: f64 = 16.0;

/// Compact decimal string: up to `decimals` places, trailing zeros trimmed, no negative zero.
pub fn fmt(v: f64, decimals: usize) -> String {
    let mut s = format!("{:.*}", decimals, v);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        "0".to_string()
    } else {
        s
    }
}

/// Signed compact decimal string with an explicit leading `+` for non-negative values.
pub fn fmt_signed(v: f64, decimals: usize) -> String {
    if v >= 0.0 {
        format!("+{}", fmt(v, decimals))
    } else {
        fmt(v, decimals)
    }
}

/// Opens a 560x280 diagram SVG and embeds the shared textbook `<defs>`
/// (gradients, hatch patterns, arrowhead markers) from `svg_style`.
pub fn start(p: &Palette) -> String {
    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 560 280\" width=\"560\" height=\"280\">\n<rect x=\"0\" y=\"0\" width=\"560\" height=\"280\" fill=\"{}\"/>\n",
        p.bg
    );
    s.push_str(&super::svg_style::defs(p));
    s.push_str("<g fill=\"none\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\">\n");
    s
}

pub fn end() -> &'static str {
    "</g>\n</svg>"
}

pub fn line(x1: f64, y1: f64, x2: f64, y2: f64, stroke: &str, width: f64) -> String {
    format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>\n",
        fmt(x1, 2),
        fmt(y1, 2),
        fmt(x2, 2),
        fmt(y2, 2),
        stroke,
        fmt(width, 2)
    )
}

pub fn dashed(x1: f64, y1: f64, x2: f64, y2: f64, stroke: &str, width: f64, dash: &str) -> String {
    format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\" stroke-dasharray=\"{}\"/>\n",
        fmt(x1, 2),
        fmt(y1, 2),
        fmt(x2, 2),
        fmt(y2, 2),
        stroke,
        fmt(width, 2),
        dash
    )
}

pub fn rect(x: f64, y: f64, w: f64, h: f64, fill: &str, stroke: &str, sw: f64, rx: f64) -> String {
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>\n",
        fmt(x, 2),
        fmt(y, 2),
        fmt(w, 2),
        fmt(h, 2),
        fmt(rx, 2),
        fill,
        stroke,
        fmt(sw, 2)
    )
}

pub fn circle(cx: f64, cy: f64, r: f64, fill: &str, stroke: &str, sw: f64, fill_opacity: Option<f64>) -> String {
    let op = fill_opacity
        .map(|o| format!(" fill-opacity=\"{}\"", fmt(o, 2)))
        .unwrap_or_default();
    format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"{} stroke=\"{}\" stroke-width=\"{}\"/>\n",
        fmt(cx, 2),
        fmt(cy, 2),
        fmt(r, 2),
        fill,
        op,
        stroke,
        fmt(sw, 2)
    )
}

pub fn path(d: &str, fill: &str, stroke: &str, sw: f64) -> String {
    format!(
        "<path d=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>\n",
        d,
        fill,
        stroke,
        fmt(sw, 2)
    )
}

/// Path with a translucent fill (shaded plot areas, zone tints).
pub fn path_opacity(d: &str, fill: &str, fill_opacity: f64, stroke: &str, sw: f64) -> String {
    format!(
        "<path d=\"{}\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>\n",
        d,
        fill,
        fmt(fill_opacity, 2),
        stroke,
        fmt(sw, 2)
    )
}

pub fn polygon(points: &[(f64, f64)], fill: &str) -> String {
    let pts: Vec<String> = points
        .iter()
        .map(|(x, y)| format!("{},{}", fmt(*x, 2), fmt(*y, 2)))
        .collect();
    format!(
        "<polygon points=\"{}\" fill=\"{}\" stroke=\"none\"/>\n",
        pts.join(" "),
        fill
    )
}

/// Translucent polygon (shaded areas under curves).
pub fn polygon_opacity(points: &[(f64, f64)], fill: &str, fill_opacity: f64) -> String {
    let pts: Vec<String> = points
        .iter()
        .map(|(x, y)| format!("{},{}", fmt(*x, 2), fmt(*y, 2)))
        .collect();
    format!(
        "<polygon points=\"{}\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"none\"/>\n",
        pts.join(" "),
        fill,
        fmt(fill_opacity, 2)
    )
}

pub fn text(x: f64, y: f64, size: f64, weight: u32, fill: &str, anchor: &str, content: &str) -> String {
    let size = size.max(MIN_TEXT_SIZE);
    format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"Segoe UI, Arial, Helvetica, sans-serif\" font-size=\"{}\" font-weight=\"{}\" fill=\"{}\" stroke=\"none\" text-anchor=\"{}\">{}</text>\n",
        fmt(x, 2),
        fmt(y, 2),
        fmt(size, 2),
        weight,
        fill,
        anchor,
        esc(content)
    )
}

/// Text with a background-colored halo so it stays legible over strokes and fills.
pub fn text_halo(
    x: f64,
    y: f64,
    size: f64,
    weight: u32,
    fill: &str,
    halo: &str,
    anchor: &str,
    content: &str,
) -> String {
    let size = size.max(MIN_TEXT_SIZE);
    format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"Segoe UI, Arial, Helvetica, sans-serif\" font-size=\"{}\" font-weight=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"3\" stroke-linejoin=\"round\" paint-order=\"stroke\" text-anchor=\"{}\">{}</text>\n",
        fmt(x, 2),
        fmt(y, 2),
        fmt(size, 2),
        weight,
        fill,
        halo,
        anchor,
        esc(content)
    )
}

/// Polyline path (`M ... L ...`) through points; empty string when fewer than 2 points.
pub fn polyline_path(points: &[(f64, f64)]) -> String {
    if points.len() < 2 {
        return String::new();
    }
    let mut d = format!("M {} {}", fmt(points[0].0, 2), fmt(points[0].1, 2));
    for (x, y) in &points[1..] {
        d.push_str(&format!(" L {} {}", fmt(*x, 2), fmt(*y, 2)));
    }
    d
}

/// Curved arrow along a circular arc. The arc takes the short way round from
/// `start_deg` to `end_deg` (screen angles: 0° right, 90° down).
pub fn arc_arrow(cx: f64, cy: f64, r: f64, start_deg: f64, end_deg: f64, color: &str, width: f64) -> String {
    let a0 = start_deg.to_radians();
    let a1 = end_deg.to_radians();
    let (x0, y0) = (cx + r * a0.cos(), cy + r * a0.sin());
    let (x1, y1) = (cx + r * a1.cos(), cy + r * a1.sin());
    let delta = (end_deg - start_deg).rem_euclid(360.0);
    let sweep = if delta <= 180.0 { 1 } else { 0 };
    let mut out = path(
        &format!(
            "M {} {} A {} {} 0 0 {} {} {}",
            fmt(x0, 2),
            fmt(y0, 2),
            fmt(r, 2),
            fmt(r, 2),
            sweep,
            fmt(x1, 2),
            fmt(y1, 2)
        ),
        "none",
        color,
        width,
    );
    let dir = if sweep == 1 { 1.0 } else { -1.0 };
    let tx = -a1.sin() * dir;
    let ty = a1.cos() * dir;
    let tip = (x1 + tx * 9.0, y1 + ty * 9.0);
    let nx = -ty;
    let ny = tx;
    out.push_str(&polygon(
        &[(x1 + nx * 4.5, y1 + ny * 4.5), (x1 - nx * 4.5, y1 - ny * 4.5), tip],
        color,
    ));
    out
}

/// Closed polygon path from points (used for shaded areas under curves).
pub fn closed_path(points: &[(f64, f64)]) -> String {
    if points.is_empty() {
        return String::new();
    }
    let mut d = format!("M {} {}", fmt(points[0].0, 2), fmt(points[0].1, 2));
    for (x, y) in &points[1..] {
        d.push_str(&format!(" L {} {}", fmt(*x, 2), fmt(*y, 2)));
    }
    d.push_str(" Z");
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_helpers_clamp_to_minimum_readable_size() {
        assert_eq!(MIN_TEXT_SIZE, 16.0);
        let small = text(10.0, 20.0, 9.0, 600, "#2B2620", "start", "x");
        assert!(small.contains("font-size=\"16\""), "small text clamps to the minimum");
        let small_halo = text_halo(10.0, 20.0, 10.5, 700, "#2B2620", "#FBF7F0", "start", "y");
        assert!(small_halo.contains("font-size=\"16\""), "small halo text clamps to the minimum");
        let big = text(10.0, 20.0, 18.0, 600, "#2B2620", "start", "z");
        assert!(big.contains("font-size=\"18\""), "larger sizes are kept");
    }

    #[test]
    fn all_diagram_text_meets_minimum_size() {
        use super::super::engine::{generators, UnitSystem};
        for gen in generators() {
            for unit in [UnitSystem::Si, UnitSystem::Us] {
                let problem = gen.generate(1000, unit);
                let mut svgs = vec![problem.setup_svg_light, problem.setup_svg_dark];
                for step in &problem.steps {
                    svgs.push(step.diagram_svg_light.clone());
                    svgs.push(step.diagram_svg_dark.clone());
                }
                for svg in svgs {
                    let mut rest = svg.as_str();
                    while let Some(i) = rest.find("font-size=\"") {
                        rest = &rest[i + 11..];
                        let end = rest.find('"').expect("font-size attribute is closed");
                        let v: f64 = rest[..end].parse().expect("font-size is numeric");
                        assert!(v >= MIN_TEXT_SIZE, "diagram text size {v} is below the minimum");
                    }
                }
            }
        }
    }
}
