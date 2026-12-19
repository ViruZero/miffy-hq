//! Procedural handwritten engineering-pad math sheets (vector SVG).
//!
//! The walkthrough shows each step's equations as a graph-paper sheet with a
//! handwritten heading and true math layout: lowered subscripts and raised
//! superscripts via `<tspan dy="..." font-size="...">`, stacked vertical
//! fractions with a horizontal bar, tall scaling parentheses, and translucent
//! highlighter bands behind solved answers.
//!
//! Markup used by the generators:
//!   `R_A`, `τ_{max}`, `d^{3}`   subscript / superscript (`_`/`^` + char or `{...}`)
//!   `\frac{num}{den}`           stacked vertical fraction
//!   `\paren{...}`               scaling parentheses (tall around fractions)
//!   `\hl{...}`                  translucent highlighter band (bold ink, answer)
//!   `\text{...}`                smaller muted connector words
//!   `\,`                        thin space
//! Everything else is drawn literally. The font is Kalam (SIL OFL, bundled in
//! `assets/fonts/`) with a cursive fallback chain for non-handwritten systems.

use super::svg::{esc, fmt};

pub const SHEET_W: f64 = 560.0;
pub const SHEET_H: f64 = 240.0;

const FONT_FAMILY: &str = "Kalam, 'Segoe Print', 'Comic Sans MS', cursive";
const BODY_SIZE: f64 = 20.0;
const HEADING_SIZE: f64 = 20.0;
const NOTE_SIZE: f64 = 15.0;

const FRAC_SCALE: f64 = 0.84;
const SUB_SCALE: f64 = 0.66;
const SUP_SCALE: f64 = 0.62;
const WORD_SCALE: f64 = 0.82;

/// One line on an engineering-pad sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetLine {
    /// Full-size handwritten equation (20 px).
    Eq(String),
    /// Smaller muted note or unit reminder (15 px).
    Note(String),
}

/// A complete engineering-pad sheet: heading + equation lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub heading: String,
    pub lines: Vec<SheetLine>,
}

impl Sheet {
    pub fn new(heading: &str) -> Self {
        Self {
            heading: heading.to_string(),
            lines: Vec::new(),
        }
    }

    pub fn eq(mut self, markup: &str) -> Self {
        self.lines.push(SheetLine::Eq(markup.to_string()));
        self
    }

    pub fn note(mut self, markup: &str) -> Self {
        self.lines.push(SheetLine::Note(markup.to_string()));
        self
    }
}

struct Theme {
    bg: &'static str,
    grid: &'static str,
    grid_major: &'static str,
    edge: &'static str,
    ink: &'static str,
    muted: &'static str,
    accent: &'static str,
    hl: &'static str,
    hl_op: f64,
}

const LIGHT_THEME: Theme = Theme {
    bg: "#F3F8F6",
    grid: "#CFE2DD",
    grid_major: "#B2D0C8",
    edge: "#B4CEC6",
    ink: "#1F2933",
    muted: "#54666E",
    accent: "#2E7D8A",
    hl: "#7FD1F5",
    hl_op: 0.45,
};

const DARK_THEME: Theme = Theme {
    bg: "#1B2332",
    grid: "#273446",
    grid_major: "#33455C",
    edge: "#3C4E68",
    ink: "#EEF2F7",
    muted: "#A9B6C7",
    accent: "#7FD3E2",
    hl: "#F2B035",
    hl_op: 0.28,
};

fn theme(dark: bool) -> &'static Theme {
    if dark {
        &DARK_THEME
    } else {
        &LIGHT_THEME
    }
}

// ---------------------------------------------------------------------------
// Markup parser
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Text(String),
    Sub(Vec<Node>),
    Sup(Vec<Node>),
    Frac(Vec<Node>, Vec<Node>),
    Paren(Vec<Node>),
    Hl(Vec<Node>),
    Word(Vec<Node>),
}

fn parse_markup(src: &str) -> Vec<Node> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    parse_seq(&chars, &mut i, false)
}

fn parse_seq(chars: &[char], i: &mut usize, in_group: bool) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    let mut buf = String::new();
    macro_rules! flush {
        () => {
            if !buf.is_empty() {
                out.push(Node::Text(std::mem::take(&mut buf)));
            }
        };
    }
    while *i < chars.len() {
        let c = chars[*i];
        match c {
            '}' if in_group => {
                *i += 1;
                break;
            }
            '\\' => {
                flush!();
                if let Some(n) = parse_command(chars, i) {
                    out.push(n);
                }
            }
            '_' | '^' => {
                flush!();
                *i += 1;
                let inner = parse_script_arg(chars, i);
                if c == '_' {
                    out.push(Node::Sub(inner));
                } else {
                    out.push(Node::Sup(inner));
                }
            }
            '{' => {
                flush!();
                *i += 1;
                let inner = parse_seq(chars, i, true);
                out.extend(inner);
            }
            _ => {
                buf.push(c);
                *i += 1;
            }
        }
    }
    flush!();
    out
}

fn parse_group(chars: &[char], i: &mut usize) -> Vec<Node> {
    while *i < chars.len() && chars[*i] == ' ' {
        *i += 1;
    }
    if *i < chars.len() && chars[*i] == '{' {
        *i += 1;
        parse_seq(chars, i, true)
    } else if *i < chars.len() {
        let ch = chars[*i];
        *i += 1;
        vec![Node::Text(ch.to_string())]
    } else {
        Vec::new()
    }
}

fn parse_script_arg(chars: &[char], i: &mut usize) -> Vec<Node> {
    if *i < chars.len() && chars[*i] == '{' {
        *i += 1;
        parse_seq(chars, i, true)
    } else if *i < chars.len() {
        let ch = chars[*i];
        *i += 1;
        vec![Node::Text(ch.to_string())]
    } else {
        Vec::new()
    }
}

fn parse_command(chars: &[char], i: &mut usize) -> Option<Node> {
    *i += 1; // consume the backslash
    let mut name = String::new();
    while *i < chars.len() && chars[*i].is_ascii_alphabetic() {
        name.push(chars[*i]);
        *i += 1;
    }
    match name.as_str() {
        "frac" => {
            let a = parse_group(chars, i);
            let b = parse_group(chars, i);
            Some(Node::Frac(a, b))
        }
        "paren" => Some(Node::Paren(parse_group(chars, i))),
        "hl" => Some(Node::Hl(parse_group(chars, i))),
        "text" => Some(Node::Word(parse_group(chars, i))),
        "quad" => Some(Node::Text("  ".to_string())),
        _ => {
            if name.is_empty() {
                if *i < chars.len() {
                    let ch = chars[*i];
                    *i += 1;
                    if ch == ',' {
                        return Some(Node::Text(" ".to_string()));
                    }
                    return Some(Node::Text(ch.to_string()));
                }
                None
            } else {
                Some(Node::Text(name))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Measurement (handwriting-aware character widths)
// ---------------------------------------------------------------------------

fn char_em(c: char) -> f64 {
    match c {
        ' ' => 0.27,
        'i' | 'l' | 'I' | 'j' | '.' | ',' | ':' | ';' | '!' | '\'' | '|' => 0.27,
        'f' | 't' | 'r' | '(' | ')' | '[' | ']' | '-' | '−' | '→' | '←' | '/' => 0.39,
        'm' | 'w' | 'M' | 'W' | 'Σ' | 'Δ' | 'Ω' | '≤' | '≥' => 0.84,
        '0'..='9' => 0.57,
        'A'..='Z' => 0.69,
        'a'..='c' | 'e' | 'k' | 's' | 'u' | 'v' | 'x' | 'y' | 'z' => 0.51,
        'd' | 'g' | 'h' | 'n' | 'o' | 'p' | 'q' => 0.56,
        '=' | '+' | '×' | '·' | '±' => 0.61,
        '↑' | '↓' => 0.60,
        _ => 0.57,
    }
}

fn est_w(s: &str, size: f64, bold: bool) -> f64 {
    let em: f64 = s.chars().map(char_em).sum();
    em * size * if bold { 1.04 } else { 1.0 }
}

fn has_frac(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| match n {
        Node::Frac(..) => true,
        Node::Sub(v) | Node::Sup(v) | Node::Paren(v) | Node::Hl(v) | Node::Word(v) => has_frac(v),
        Node::Text(_) => false,
    })
}

fn measure(nodes: &[Node], size: f64) -> f64 {
    nodes
        .iter()
        .map(|n| match n {
            Node::Text(s) => est_w(s, size, false),
            Node::Sub(v) => measure(v, size * SUB_SCALE) + 0.02 * size,
            Node::Sup(v) => measure(v, size * SUP_SCALE) + 0.02 * size,
            Node::Frac(a, b) => measure(a, size * FRAC_SCALE)
                .max(measure(b, size * FRAC_SCALE))
                + 0.70 * size,
            Node::Paren(v) => {
                let w = 0.26 * size;
                2.0 * w + 4.0 + measure(v, size)
            }
            Node::Hl(v) => measure(v, size) * 1.04 + 0.24 * size,
            Node::Word(v) => measure(v, size * WORD_SCALE),
        })
        .sum()
}

fn plain_text(nodes: &[Node]) -> Option<String> {
    let mut s = String::new();
    for n in nodes {
        match n {
            Node::Text(t) => s.push_str(t),
            _ => return None,
        }
    }
    Some(s)
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunKind {
    Base,
    Sub,
    Sup,
}

fn emit_run(
    items: &[(String, RunKind)],
    x: f64,
    y: f64,
    size: f64,
    color: &str,
    bold: bool,
    out: &mut String,
) -> f64 {
    let weight = if bold { 700 } else { 400 };
    let mut s = format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" fill=\"{}\" xml:space=\"preserve\">",
        fmt(x, 2),
        fmt(y, 2),
        FONT_FAMILY,
        fmt(size, 2),
        weight,
        color
    );
    let mut advance = 0.0;
    let mut cur_dy = 0.0;
    for (idx, (text, kind)) in items.iter().enumerate() {
        let (target_dy, fs) = match kind {
            RunKind::Base => (0.0, size),
            RunKind::Sub => (0.20 * size, size * SUB_SCALE),
            RunKind::Sup => (-0.42 * size, size * SUP_SCALE),
        };
        if idx == 0 && *kind == RunKind::Base {
            s.push_str(&esc(text));
        } else {
            let delta = target_dy - cur_dy;
            s.push_str(&format!(
                "<tspan dy=\"{}\" font-size=\"{}\">{}</tspan>",
                fmt(delta, 2),
                fmt(fs, 2),
                esc(text)
            ));
        }
        advance += est_w(text, fs, bold);
        if *kind != RunKind::Base {
            advance += 0.02 * size;
        }
        cur_dy = target_dy;
    }
    s.push_str("</text>\n");
    out.push_str(&s);
    x + advance
}

fn render_frac(
    a: &[Node],
    b: &[Node],
    x: f64,
    y: f64,
    size: f64,
    color: &str,
    bold: bool,
    th: &Theme,
    out: &mut String,
) -> f64 {
    let fs = size * FRAC_SCALE;
    let wa = measure(a, fs);
    let wb = measure(b, fs);
    let inner = wa.max(wb);
    let w = inner + 0.70 * size;
    let cx = x + w / 2.0;
    let bar_y = y - 0.30 * size;
    let num_y = bar_y - 0.26 * fs;
    let den_y = bar_y + 0.94 * fs;
    render_nodes(a, cx - wa / 2.0, num_y, fs, color, bold, th, out);
    render_nodes(b, cx - wb / 2.0, den_y, fs, color, bold, th, out);
    let half = (inner + 0.34 * size) / 2.0;
    out.push_str(&format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"/>\n",
        fmt(cx - half, 2),
        fmt(bar_y, 2),
        fmt(cx + half, 2),
        fmt(bar_y, 2),
        color,
        fmt((size * 0.105).max(1.8), 2)
    ));
    x + w
}

fn render_paren(
    v: &[Node],
    x: f64,
    y: f64,
    size: f64,
    color: &str,
    bold: bool,
    th: &Theme,
    out: &mut String,
) -> f64 {
    let tall = has_frac(v);
    let w = 0.26 * size;
    let top = y - if tall { 1.18 } else { 0.84 } * size;
    let bot = y + if tall { 0.46 } else { 0.24 } * size;
    let sw = (size * 0.095).max(1.7);
    let h = bot - top;
    let left = format!(
        "M {} {} C {} {}, {} {}, {} {}",
        fmt(x + w, 2),
        fmt(top, 2),
        fmt(x - 0.35 * w, 2),
        fmt(top + h * 0.20, 2),
        fmt(x - 0.35 * w, 2),
        fmt(bot - h * 0.20, 2),
        fmt(x + w, 2),
        fmt(bot, 2)
    );
    out.push_str(&format!(
        "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"/>\n",
        left,
        color,
        fmt(sw, 2)
    ));
    let ix = x + w + 2.0;
    let end = render_nodes(v, ix, y, size, color, bold, th, out);
    let rx = end + 2.0 + w;
    let right = format!(
        "M {} {} C {} {}, {} {}, {} {}",
        fmt(rx - w, 2),
        fmt(top, 2),
        fmt(rx + 0.35 * w, 2),
        fmt(top + h * 0.20, 2),
        fmt(rx + 0.35 * w, 2),
        fmt(bot - h * 0.20, 2),
        fmt(rx - w, 2),
        fmt(bot, 2)
    );
    out.push_str(&format!(
        "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"/>\n",
        right,
        color,
        fmt(sw, 2)
    ));
    rx + 1.0
}

fn render_hl(
    v: &[Node],
    x: f64,
    y: f64,
    size: f64,
    th: &Theme,
    out: &mut String,
) -> f64 {
    // Highlighted answers render bold (1.04x wider), so the band must match.
    let inner = measure(v, size) * 1.04;
    let tall = has_frac(v);
    let x0 = x - 0.12 * size;
    let x1 = x + inner + 0.16 * size;
    let top = y - if tall { 1.14 } else { 0.62 } * size;
    let h = if tall { 1.86 } else { 0.98 } * size;
    out.push_str(&format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\" fill-opacity=\"{}\"/>\n",
        fmt(x0, 2),
        fmt(top, 2),
        fmt(x1 - x0, 2),
        fmt(h, 2),
        fmt(0.24 * size, 2),
        th.hl,
        fmt(th.hl_op, 2)
    ));
    let end = render_nodes(v, x, y, size, th.ink, true, th, out);
    end + 0.12 * size
}

fn render_nodes(
    nodes: &[Node],
    x: f64,
    y: f64,
    size: f64,
    color: &str,
    bold: bool,
    th: &Theme,
    out: &mut String,
) -> f64 {
    let mut cx = x;
    let mut i = 0;
    while i < nodes.len() {
        match &nodes[i] {
            Node::Text(_) | Node::Sub(_) | Node::Sup(_) => {
                let mut items: Vec<(String, RunKind)> = Vec::new();
                while i < nodes.len() {
                    match &nodes[i] {
                        Node::Text(t) => {
                            items.push((t.clone(), RunKind::Base));
                            i += 1;
                        }
                        Node::Sub(v) => {
                            if let Some(t) = plain_text(v) {
                                items.push((t, RunKind::Sub));
                                i += 1;
                            } else {
                                break;
                            }
                        }
                        Node::Sup(v) => {
                            if let Some(t) = plain_text(v) {
                                items.push((t, RunKind::Sup));
                                i += 1;
                            } else {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                if !items.is_empty() {
                    cx = emit_run(&items, cx, y, size, color, bold, out);
                    continue;
                }
                match &nodes[i] {
                    Node::Sub(v) => {
                        cx = render_nodes(v, cx, y + 0.22 * size, size * SUB_SCALE, color, bold, th, out);
                        i += 1;
                    }
                    Node::Sup(v) => {
                        cx = render_nodes(v, cx, y - 0.42 * size, size * SUP_SCALE, color, bold, th, out);
                        i += 1;
                    }
                    _ => {
                        i += 1;
                    }
                }
            }
            Node::Frac(a, b) => {
                cx = render_frac(a, b, cx, y, size, color, bold, th, out);
                i += 1;
            }
            Node::Paren(v) => {
                cx = render_paren(v, cx, y, size, color, bold, th, out);
                i += 1;
            }
            Node::Hl(v) => {
                cx = render_hl(v, cx, y, size, th, out);
                i += 1;
            }
            Node::Word(v) => {
                cx = render_nodes(v, cx, y, size * WORD_SCALE, th.muted, bold, th, out);
                i += 1;
            }
        }
    }
    cx
}

/// Render one engineering-pad sheet to a self-contained 560x240 SVG string.
pub fn render(sheet: &Sheet, dark: bool) -> String {
    let th = theme(dark);
    let mut out = String::new();
    let w = fmt(SHEET_W, 0);
    let h = fmt(SHEET_H, 0);
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\n"
    ));
    // 18 px graph-paper grid with a slightly stronger major grid every 90 px.
    out.push_str(&format!(
        "<defs>\n\
         <pattern id=\"padGrid\" width=\"18\" height=\"18\" patternUnits=\"userSpaceOnUse\">\
         <path d=\"M 18 0 L 0 0 0 18\" fill=\"none\" stroke=\"{}\" stroke-width=\"1\"/></pattern>\n\
         <pattern id=\"padGridMajor\" width=\"90\" height=\"90\" patternUnits=\"userSpaceOnUse\">\
         <rect width=\"90\" height=\"90\" fill=\"url(#padGrid)\"/>\
         <path d=\"M 90 0 L 0 0 0 90\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.3\"/></pattern>\n\
         </defs>\n",
        th.grid, th.grid_major
    ));
    out.push_str(&format!(
        "<rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" fill=\"{}\"/>\n\
         <rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" fill=\"url(#padGridMajor)\"/>\n",
        th.bg
    ));
    // Notebook margin line.
    out.push_str(&format!(
        "<line x1=\"16\" y1=\"0\" x2=\"16\" y2=\"{h}\" stroke=\"{}\" stroke-width=\"1.4\" stroke-opacity=\"0.55\"/>\n",
        th.accent
    ));

    // Heading + hand-drawn double underline.
    let left = 30.0;
    let heading = parse_markup(&sheet.heading);
    let hw = measure(&heading, HEADING_SIZE);
    render_nodes(&heading, left, 35.0, HEADING_SIZE, th.ink, true, th, &mut out);
    let ux0 = left;
    let ux1 = (left + hw + 8.0).min(SHEET_W - 22.0);
    let span = (ux1 - ux0).max(40.0);
    let uy = 42.0;
    let u1 = format!(
        "M {} {} C {} {}, {} {}, {} {}",
        fmt(ux0, 2),
        fmt(uy, 2),
        fmt(ux0 + span * 0.32, 2),
        fmt(uy - 1.6, 2),
        fmt(ux0 + span * 0.68, 2),
        fmt(uy + 1.7, 2),
        fmt(ux1, 2),
        fmt(uy - 0.5, 2)
    );
    let vx1 = ux0 + span * 0.72;
    let u2 = format!(
        "M {} {} C {} {}, {} {}, {} {}",
        fmt(ux0 + 4.0, 2),
        fmt(uy + 3.2, 2),
        fmt(ux0 + (vx1 - ux0) * 0.35, 2),
        fmt(uy + 2.4, 2),
        fmt(ux0 + (vx1 - ux0) * 0.70, 2),
        fmt(uy + 4.2, 2),
        fmt(vx1, 2),
        fmt(uy + 3.0, 2)
    );
    out.push_str(&format!(
        "<path d=\"{u1}\" fill=\"none\" stroke=\"{}\" stroke-width=\"2.4\" stroke-linecap=\"round\"/>\n\
         <path d=\"{u2}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-opacity=\"0.6\"/>\n",
        th.accent, th.accent
    ));

    // Equation lines.
    let mut top = 52.0;
    for line in &sheet.lines {
        match line {
            SheetLine::Eq(markup) => {
                let nodes = parse_markup(markup);
                let frac = has_frac(&nodes);
                let box_h = if frac { 50.0 } else { 36.0 };
                let base = top + if frac { 27.0 } else { 25.0 };
                debug_assert!(
                    left + measure(&nodes, BODY_SIZE) <= SHEET_W - 6.0,
                    "math-sheet line overflows the pad: {markup}"
                );
                render_nodes(&nodes, left, base, BODY_SIZE, th.ink, false, th, &mut out);
                top += box_h;
            }
            SheetLine::Note(markup) => {
                let nodes = parse_markup(markup);
                debug_assert!(
                    left + measure(&nodes, NOTE_SIZE) <= SHEET_W - 6.0,
                    "math-sheet note overflows the pad: {markup}"
                );
                render_nodes(&nodes, left, top + 20.0, NOTE_SIZE, th.muted, false, th, &mut out);
                top += 28.0;
            }
        }
    }

    // Subtle card edge (the UI clips this to rounded corners).
    out.push_str(&format!(
        "<rect x=\"0.75\" y=\"0.75\" width=\"{}\" height=\"{}\" rx=\"10\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.5\"/>\n",
        fmt(SHEET_W - 1.5, 2),
        fmt(SHEET_H - 1.5, 2),
        th.edge
    ));
    out.push_str("</svg>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_sheet() -> Sheet {
        Sheet::new("2) Equilibrium Equations — Reactions at A & B")
            .eq("ΣM_A = 0:\\quad R_B · L = P · a + W · \\frac{L}{2}")
            .eq("R_B = \\frac{P · a + W · \\frac{L}{2}}{L} = \\hl{22.5 kN (↑)}")
            .eq("ΣF_y = 0:\\quad R_A = P + W − R_B = \\hl{17.5 kN (↑)}")
            .note("Positive reactions act upward; moments are taken about pin A.")
    }

    #[test]
    fn sheet_light_mode_uses_pad_palette_grid_fraction_and_highlighter() {
        let svg = render(&sample_sheet(), false);
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 560 240\""));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains("#F3F8F6"), "light pad background");
        assert!(svg.contains("#1F2933"), "light ink");
        assert!(svg.contains("#7FD1F5") && svg.contains("fill-opacity=\"0.45\""), "sky highlighter band");
        assert!(svg.contains("url(#padGridMajor)") && svg.contains("width=\"18\" height=\"18\""), "18px grid");
        assert!(svg.contains("<text"), "handwritten text");
        assert!(svg.contains("font-family=\"Kalam"), "Kalam handwriting font");
        // Subscripts/superscripts become real lowered tspans, never underscores.
        assert!(svg.contains("<tspan dy=\"") && svg.contains("font-size="), "tspan scripts");
        assert!(!svg.contains('_'), "no raw underscore subscripts");
        // Stacked fractions draw a horizontal bar line (including nested fractions).
        assert!(svg.lines().filter(|l| l.contains("stroke-linecap=\"round\"") && l.contains("<line")).count() >= 3, "fraction bars");
        // Tall scaling parentheses around the compound fraction.
        assert!(svg.contains("<path d=\"M "), "scaling parentheses");
        // Highlight bands behind the answers.
        assert!(svg.matches("fill=\"#7FD1F5\"").count() >= 2, "two highlighted answers");
        for bad in ["NaN", "inf", "undefined", "\\frac", "\\paren", "\\hl", "\\quad", ">quad<", "_{", "^{"] {
            assert!(!svg.contains(bad), "unexpected token {bad:?} in sheet");
        }
    }

    #[test]
    fn sheet_dark_mode_uses_blueprint_palette_and_amber_highlighter() {
        let svg = render(&sample_sheet(), true);
        assert!(svg.contains("#1B2332"), "dark slate blueprint background");
        assert!(svg.contains("#EEF2F7"), "off-white ink");
        assert!(svg.contains("#F2B035") && svg.contains("fill-opacity=\"0.28\""), "amber highlighter band");
        assert!(svg.contains("url(#padGridMajor)"));
        assert!(!svg.contains("#7FD1F5"), "no light highlighter in dark mode");
    }

    #[test]
    fn superscripts_and_word_markup_render_cleanly() {
        let sheet = Sheet::new("4) Twist Sum")
            .eq("J_i = \\frac{π · d_i^{4}}{32}  →  J_{AB} = 1.57 × 10^{6} mm^{4}")
            .eq("φ_{D/A} = \\paren{\\frac{T·L}{J·G}}_{sum} = \\hl{0.82° (T)}")
            .note("\\text{Use } N·mm, mm^{4}, MPa \\text{ consistently.}");
        let svg = render(&sheet, false);
        assert!(svg.contains("font-size=\"12.4\""), "superscript size uses 0.62 scale");
        assert!(!svg.contains('^') && !svg.contains('_'));
        assert!(!svg.contains("\\text"));
        let dark = render(&sheet, true);
        assert_ne!(svg, dark);
    }

    #[test]
    fn markup_parser_handles_groups_and_escapes() {
        let nodes = parse_markup("A_{max} + b^{2} + \\frac{1}{2} + \\hl{x}");
        assert!(matches!(nodes[0], Node::Text(_)));
        assert!(matches!(nodes[1], Node::Sub(_)));
        assert!(matches!(nodes[3], Node::Sup(_)));
        assert!(matches!(nodes[5], Node::Frac(..)));
        assert!(matches!(nodes[7], Node::Hl(_)));
        // Measurement grows with content and font size.
        let a = measure(&parse_markup("R_A + R_B"), 20.0);
        let b = measure(&parse_markup("R_A"), 20.0);
        assert!(a > b * 2.0);
    }
}
