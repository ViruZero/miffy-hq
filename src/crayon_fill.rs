//! Live hand-colored wax fill for the updater capsule.
//!
//! Slint draws only the cream pill and its sketchy outline. The orange wax is a
//! deterministic `SharedPixelBuffer<Rgba8Pixel>` built here at 2x density: warm
//! crayon tones, paper-tooth grain, cream bites, and a rough diagonal frontier.
//! The same composition returns the crayon tip, so fresh wax always appears
//! right under the tip while it scribbles.
//!
//! Geometry is relative to the capsule interior. `ui/updater_screen.slint` owns
//! the track position, radius, and border, so the tip and specks always follow
//! the track if it moves.

use std::f32::consts::PI;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Interior of the 306 x 30 pill, inside its 2px sketchy outline.
pub const INSET_W: f32 = 302.0;
pub const INSET_H: f32 = 26.0;

/// Two texture pixels per logical pixel.
const DENSITY: f32 = 2.0;
const PIX_W: u32 = 604;
const PIX_H: u32 = 52;
const LEN: usize = (PIX_W * PIX_H * 4) as usize;
const _: () = assert!(PIX_W as f32 == INSET_W * DENSITY);
const _: () = assert!(PIX_H as f32 == INSET_H * DENSITY);

/// The leading edge leans up-right at 50 degrees, like the crayon. `x` grows as
/// `y` falls, so the frontier is a slanted stroke end, never a vertical cut.
const SLANT: f32 = 0.8391; // 1 / tan(50 degrees)
/// Row in the capsule where the wax tip touches the paper (logical px).
/// It sits high, like the reference, so the slanted edge below stays visible.
const TIP_ROW: f32 = 8.0;
/// Keep the crayon sprite inside the rounded caps at 0% and 100%.
const TIP_CLAMP: f32 = 8.0;

const TAU: f32 = 2.0 * PI;

const BASE: [f32; 3] = [236.0, 123.0, 56.0]; // #EC7B38
const LIGHT: [f32; 3] = [245.0, 155.0, 94.0]; // #F59B5E
const DEEP: [f32; 3] = [216.0, 98.0, 36.0]; // #D86224

/// One frame of the crayon bar: the wax image plus the tip and speck positions.
/// The tip is measured from the top-left of the capsule interior.
pub struct WaxFrame {
    pub image: Image,
    pub tip_dx: f32,
    pub tip_dy: f32,
    pub specks: f32,
}

struct Composition {
    front: f32,
    tip_dx: f32,
    tip_dy: f32,
    specks: f32,
    /// Strength of the just-laid wax band at the stroke end (0..1).
    wet: f32,
}

/// The pre-computed wax layer plus the reveal order of every pixel.
pub struct WaxFill {
    texture: Vec<u8>,
    /// Along-stroke position of each pixel in the 50-degree frontier space.
    reveal: Vec<f32>,
}

impl Default for WaxFill {
    fn default() -> Self {
        Self::new()
    }
}

impl WaxFill {
    pub fn new() -> Self {
        Self {
            texture: build_texture(),
            reveal: build_reveal(),
        }
    }

    /// Draw one frame. No OS window is needed, so the preview binary can use it.
    pub fn frame(&self, progress: f32, phase: f32, energy: f32) -> WaxFrame {
        let comp = self.composition(progress, phase, energy);
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(PIX_W, PIX_H);
        self.paint_with(&comp, buffer.make_mut_bytes());
        WaxFrame {
            image: Image::from_rgba8(buffer),
            tip_dx: comp.tip_dx,
            tip_dy: comp.tip_dy,
            specks: comp.specks,
        }
    }

    /// Tip position and frontier for the current bar state.
    ///
    /// The zig-zag rides the diagonal frontier, so going down also moves the
    /// tip left: a short back-and-forth coloring stroke at about 50 degrees.
    /// The phase presses the frontier forward by up to ~1px on each pass and
    /// slides the tip along it, so fresh diagonal wax really does land under
    /// the tip. The pressure breath is small: only the worked edge moves, the
    /// wax behind it stays on the paper.
    fn composition(&self, progress: f32, phase: f32, energy: f32) -> Composition {
        let p = progress.clamp(0.0, 1.0);
        let e = energy.clamp(0.0, 1.0);
        let wave = (TAU * phase).sin();
        let wave2 = (2.0 * TAU * phase + 0.9).sin();

        let pressure = 1.1 * (0.5 + 0.5 * wave) * e;
        let front = if p <= 0.0 {
            // An empty bar must stay empty, even with a live scribble.
            -1_000.0
        } else {
            -8.0 + p * (INSET_W + 38.0) + pressure
        };

        let wiggle = e * (5.4 * wave + 1.0 * wave2);
        Composition {
            front,
            tip_dx: (front - wiggle * SLANT).clamp(TIP_CLAMP, INSET_W - TIP_CLAMP),
            tip_dy: TIP_ROW + wiggle,
            specks: e * (1.0 - smoothstep(0.975, 1.0, p)),
            wet: e * (0.18 + 0.82 * (0.5 + 0.5 * wave)),
        }
    }

    /// Copy the visible wax into a fresh RGBA buffer. Painted wax is a stable
    /// function of the frontier, so only the stroke end moves every frame.
    fn paint_with(&self, comp: &Composition, out: &mut [u8]) {
        debug_assert_eq!(out.len(), LEN);
        out.fill(0);
        let front = comp.front;
        if front < -100.0 {
            return;
        }
        let wet = comp.wet * 0.30;
        for py in 0..PIX_H as usize {
            let row = py * PIX_W as usize;
            let out_row = row * 4;
            for px in 0..PIX_W as usize {
                let i = row + px;
                let behind = front - self.reveal[i];
                // Soft, 1.7-pixel wax end at the stroke frontier.
                let cover = (behind * 1.18 + 0.5).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                // 0..255 alpha, not a normalized value.
                let alpha = self.texture[i * 4 + 3] as f32 * cover;
                if alpha < 0.5 {
                    continue;
                }
                // The last ~4px are still wet, so they pulse with each pass.
                let fresh = smoothstep(3.8, 0.3, behind) * wet;
                let o = out_row + px * 4;
                out[o] = (self.texture[i * 4] as f32
                    + (LIGHT[0] - self.texture[i * 4] as f32) * fresh)
                    .round() as u8;
                out[o + 1] = (self.texture[i * 4 + 1] as f32
                    + (LIGHT[1] - self.texture[i * 4 + 1] as f32) * fresh)
                    .round() as u8;
                out[o + 2] = (self.texture[i * 4 + 2] as f32
                    + (LIGHT[2] - self.texture[i * 4 + 2] as f32) * fresh)
                    .round() as u8;
                out[o + 3] = alpha as u8;
            }
        }
    }
}

fn build_reveal() -> Vec<f32> {
    let mut reveal = vec![0.0f32; (PIX_W * PIX_H) as usize];
    for py in 0..PIX_H {
        let ly = (py as f32 + 0.5) / DENSITY;
        // Broad lobes make the stroke end wander by about two pixels.
        let lobe = (value_noise(ly * 0.42, 0.5, 131) - 0.5) * 3.6;
        // Two wax tails poke ahead and one notch stays behind.
        let tails = 3.1 * gaussian((ly - 7.2) / 1.7)
            + 2.4 * gaussian((ly - 19.4) / 1.5)
            - 1.8 * gaussian((ly - 13.0) / 1.2);
        for px in 0..PIX_W {
            let lx = (px as f32 + 0.5) / DENSITY;
            let grain = (hash01(px as i32, py as i32, 151) - 0.5) * 1.1;
            reveal[(py * PIX_W + px) as usize] =
                lx + (TIP_ROW - ly) * SLANT + lobe + grain - tails;
        }
    }
    reveal
}

fn build_texture() -> Vec<u8> {
    let mut texture = vec![0u8; LEN];
    let radius = INSET_H * 0.5;
    for py in 0..PIX_H {
        for px in 0..PIX_W {
            let lx = (px as f32 + 0.5) / DENSITY;
            let ly = (py as f32 + 0.5) / DENSITY;

            // Layered wax: broad pressure, thin hatch strokes, paper fibers.
            let press = fbm(lx * 0.05, ly * 0.13, 11);
            let fiber = value_noise(lx * 0.8, ly * 6.0, 37);
            let tooth = hash01(px as i32, py as i32, 41);
            let hatch_shift = value_noise((lx * 0.8 + ly * 0.7) * 0.55, ly * 0.06, 23);
            // A slow warp bends the hatch so it never reads as corduroy.
            let hatch_warp = value_noise(lx * 0.09, ly * 0.14, 29) * 5.0;
            let hatch = ((lx * 0.62 + ly * 0.55) * 0.62
                + hatch_shift * 2.4
                + hatch_warp
                + press * 0.8)
                .sin()
                * 0.5
                + 0.5;
            let hatch_strength =
                0.25 + 0.75 * smoothstep(0.35, 0.75, value_noise(lx * 0.07, ly * 0.2, 47));
            // Broad wax strokes that follow the angle of the crayon.
            let streak = value_noise(lx * 0.30 - ly * 0.24, ly * 0.05, 61);

            let mut color = BASE;
            color = mix(
                color,
                LIGHT,
                smoothstep(0.42, 0.9, press) * 0.36 + fiber * 0.10 + streak * 0.20,
            );
            // Paired light and dark hatch strokes, like a crayon laid down in
            // overlapping passes.
            color = mix(
                color,
                DEEP,
                smoothstep(0.64, 0.95, hatch) * 0.32 * hatch_strength,
            );
            color = mix(
                color,
                LIGHT,
                smoothstep(0.74, 0.99, 1.0 - hatch) * 0.14 * hatch_strength,
            );
            // A few deeper, broader patches of wax.
            let patch = fbm(lx * 0.035 + 9.0, ly * 0.05, 71);
            color = mix(color, DEEP, smoothstep(0.66, 0.96, patch) * 0.16);
            // Paper tooth and grain break up the flat digital fill.
            let grain = 0.965 + tooth * 0.055 + (fiber - 0.5) * 0.045;
            color = [
                (color[0] * grain).clamp(0.0, 255.0),
                (color[1] * grain).clamp(0.0, 255.0),
                (color[2] * grain).clamp(0.0, 255.0),
            ];
            // Soften the light pressure at the very top of each stroke.
            color = mix(color, LIGHT, smoothstep(0.78, 1.0, hatch) * 0.10);

            // Cream paper shows through: sparse tooth cells and a few pinholes,
            // so the fill still reads as solid wax instead of sand.
            let mut alpha = 0.95 + 0.05 * fiber;
            let pit = smoothstep(0.96, 0.999, value_noise(lx * 0.7, ly * 0.9, 91));
            alpha -= pit * 0.14;
            if tooth > 0.992 {
                alpha *= 0.80;
            }
            let edge_y = ly.min(INSET_H - ly);
            alpha *= smoothstep(
                0.1,
                1.7,
                edge_y + (fiber - 0.5) * 1.5 + (tooth - 0.5) * 0.7,
            );
            alpha *= pill_mask(lx, ly, radius);

            let o = ((py * PIX_W + px) * 4) as usize;
            texture[o] = color[0].round() as u8;
            texture[o + 1] = color[1].round() as u8;
            texture[o + 2] = color[2].round() as u8;
            texture[o + 3] = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    texture
}

/// Signed-distance mask for the 13px radius of the capsule interior.
fn pill_mask(lx: f32, ly: f32, radius: f32) -> f32 {
    let dx = (lx - INSET_W * 0.5).abs() - (INSET_W * 0.5 - radius);
    let dy = (ly - INSET_H * 0.5).abs() - (INSET_H * 0.5 - radius);
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let sd = outside + dx.max(dy).min(0.0) - radius;
    (0.5 - sd * DENSITY).clamp(0.0, 1.0)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn gaussian(x: f32) -> f32 {
    (-x * x).exp()
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

fn hash01(x: i32, y: i32, seed: u32) -> f32 {
    let h = hash_u32(
        (x as u32)
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add((y as u32).wrapping_mul(0x85EB_CA77))
            .wrapping_add(seed),
    );
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let x0f = x.floor();
    let y0f = y.floor();
    let fx = smooth(x - x0f);
    let fy = smooth(y - y0f);
    let (x0, y0) = (x0f as i32, y0f as i32);
    let a = hash01(x0, y0, seed);
    let b = hash01(x0 + 1, y0, seed);
    let c = hash01(x0, y0 + 1, seed);
    let d = hash01(x0 + 1, y0 + 1, seed);
    let top = a + (b - a) * fx;
    let bottom = c + (d - c) * fx;
    top + (bottom - top) * fy
}

fn fbm(x: f32, y: f32, seed: u32) -> f32 {
    let mut sum = 0.0;
    let mut amplitude = 0.55;
    let mut frequency = 1.0;
    let mut norm = 0.0;
    for octave in 0..3 {
        sum += value_noise(x * frequency, y * frequency, seed + octave * 977) * amplitude;
        norm += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    sum / norm
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(progress: f32, phase: f32, energy: f32) -> Vec<u8> {
        let wax = WaxFill::new();
        let comp = wax.composition(progress, phase, energy);
        let mut out = vec![0u8; LEN];
        wax.paint_with(&comp, &mut out);
        out
    }

    fn coverage(progress: f32) -> f32 {
        let out = render(progress, 0.3, 1.0);
        let lit = out.chunks_exact(4).filter(|px| px[3] > 24).count();
        lit as f32 / (PIX_W * PIX_H) as f32
    }

    #[test]
    fn empty_bar_has_no_wax() {
        assert_eq!(coverage(0.0), 0.0);
    }

    #[test]
    fn full_bar_is_almost_fully_covered() {
        let c = coverage(1.0);
        assert!(c > 0.90, "full coverage was only {c}");
    }

    #[test]
    fn wax_grows_with_progress() {
        let half = coverage(0.5);
        assert!(half > 0.35 && half < 0.62, "half coverage was {half}");
        assert!(coverage(0.25) < half);
        assert!(half < coverage(0.75));
    }

    #[test]
    fn edge_is_slanted_and_rough() {
        let out = render(0.5, 0.3, 1.0);
        let mut edges = Vec::new();
        for py in 14..38 {
            let mut edge = None;
            for px in (0..PIX_W).rev() {
                if out[((py * PIX_W + px) * 4 + 3) as usize] > 60 {
                    edge = Some(px as i32);
                    break;
                }
            }
            edges.push(edge.expect("a half-full bar has wax in its middle rows"));
        }
        let first = *edges.first().unwrap();
        let last = *edges.last().unwrap();
        assert!(
            (first - last).abs() >= 8,
            "the frontier is not slanted: {edges:?}"
        );
        assert!(
            edges.windows(2).any(|pair| pair[0] != pair[1]),
            "the frontier is a straight cut"
        );
    }

    #[test]
    fn frame_is_deterministic() {
        assert_eq!(render(0.42, 0.31, 1.0), render(0.42, 0.31, 1.0));
    }

    #[test]
    fn wax_tracks_progress_and_scribble() {
        let wax = WaxFill::new();
        let mut previous = f32::NEG_INFINITY;
        for step in 0..=40 {
            let progress = step as f32 / 40.0;
            // Without scribble energy this is the true progress frontier.
            let front = wax.composition(progress, 0.37, 0.0).front;
            assert!(front >= previous, "progress {progress} pulled wax back");
            previous = front;
        }
        // The phase moves the edge itself, but only by a small pressure breath.
        let low = wax.composition(0.4, 0.0, 1.0).front;
        let high = wax.composition(0.4, 0.25, 1.0).front;
        assert!(high > low);
        assert!(high - low <= 1.2);
        assert_ne!(
            wax.composition(0.4, 0.2, 1.0).wet,
            wax.composition(0.4, 0.6, 1.0).wet
        );
    }

    #[test]
    fn scribble_freshens_the_stroke_end() {
        let a = render(0.45, 0.1, 1.0);
        let b = render(0.45, 0.6, 1.0);
        let count = |px: &[u8]| px.chunks_exact(4).filter(|p| p[3] > 24).count();
        let moved = count(&a).abs_diff(count(&b));
        assert!(moved < 90, "the edge moved too far with the scribble: {moved}");
        assert_ne!(a, b, "the fresh wax band did not move with the scribble");
    }

    #[test]
    fn tip_stays_inside_the_capsule() {
        let wax = WaxFill::new();
        for step in 0..60 {
            let phase = step as f32 / 60.0;
            for &(progress, energy) in &[(0.0, 0.0), (0.0, 1.0), (0.5, 1.0), (1.0, 1.0)] {
                let c = wax.composition(progress, phase, energy);
                assert!(
                    c.tip_dx >= TIP_CLAMP - 0.1 && c.tip_dx <= INSET_W - TIP_CLAMP + 0.1,
                    "tip x escaped at phase {phase}: {}",
                    c.tip_dx
                );
                assert!(
                    c.tip_dy >= 1.0 && c.tip_dy <= INSET_H - 1.0,
                    "tip y escaped at phase {phase}: {}",
                    c.tip_dy
                );
            }
        }
    }
}
