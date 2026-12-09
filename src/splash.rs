use std::f32::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct SplashFrame {
    pub miffy_x: f32,
    pub miffy_y: f32,
    pub miffy_scale: f32,
    pub in_front: bool,       // false = behind tree trunk, true = cleared trunk & running to camera
    pub walk_frame: i32,      // 0 = idle, 1 = walk_1, 2 = walk_2
    pub title_opacity: f32,
    pub overlay_opacity: f32,
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn eval_splash(progress: f32) -> SplashFrame {
    let p = progress.clamp(0.0, 1.0);
    let trunk_x = 0.42;

    let (miffy_x, miffy_y, miffy_scale, in_front, walk_frame) = if p < 0.06 {
        // Hidden cleanly behind the solid tree trunk
        (trunk_x, 0.79, 0.25, false, 0)
    } else if p < 0.24 {
        // Quick peek right from behind the trunk
        let local = (p - 0.06) / 0.18;
        let peek = (local * PI).sin();
        (trunk_x + 0.095 * peek, 0.79 - 0.01 * peek, 0.26, false, 0)
    } else if p < 0.28 {
        // Quick duck behind trunk
        (trunk_x, 0.79, 0.25, false, 0)
    } else if p < 0.45 {
        // Quick peek left from behind the trunk
        let local = (p - 0.28) / 0.17;
        let peek = (local * PI).sin();
        (trunk_x - 0.095 * peek, 0.79 - 0.01 * peek, 0.26, false, 0)
    } else if p < 0.60 {
        // Run OUT around the right edge of the tree (still behind trunk until clear!)
        let local = (p - 0.45) / 0.15;
        let ease = smoothstep(0.0, 1.0, local);
        let x = trunk_x + 0.155 * ease; // 0.42 -> 0.575 (fully clears the right edge of trunk)
        let hop = (local * 3.0 * PI).sin().abs() * 0.022;
        let stride = if ((local * 6.0) as i32) % 2 == 0 { 1 } else { 2 };
        (x, 0.79 + 0.015 * ease - hop, 0.26 + 0.03 * ease, false, stride)
    } else {
        // Clear of the tree (in front): curve to dead center and sprint straight into the camera!
        let local = ((p - 0.60) / 0.36).clamp(0.0, 1.0);
        let ease_x = smoothstep(0.0, 0.65, local);
        let zoom = local * local; // accelerating camera-rush perspective
        let x = 0.575 - 0.075 * ease_x; // curves smoothly to 0.50 (dead center)
        let hop = (local * 6.0 * PI).sin().abs() * 0.032 * (1.0 - 0.25 * local);
        let y = 0.805 + 0.38 * zoom - hop;
        let scale = 0.29 + 0.74 * zoom; // rushes right into the lens
        let stride = if ((local * 10.0) as i32) % 2 == 0 { 1 } else { 2 };
        (x, y, scale, true, stride)
    };

    let title_opacity = smoothstep(0.56, 0.72, p) * (1.0 - smoothstep(0.84, 0.98, p));
    let overlay_opacity = 1.0 - smoothstep(0.76, 1.0, p);

    SplashFrame {
        miffy_x,
        miffy_y,
        miffy_scale,
        in_front,
        walk_frame,
        title_opacity,
        overlay_opacity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_splash_peeks_runs_around_tree_then_zooms_camera() {
        let right = eval_splash(0.15);
        assert!(!right.in_front && right.miffy_x > 0.48);
        let left = eval_splash(0.36);
        assert!(!left.in_front && left.miffy_x < 0.36);
        let around = eval_splash(0.58);
        assert!(!around.in_front && around.miffy_x > 0.54);
        let rush = eval_splash(0.85);
        assert!(rush.in_front && (rush.miffy_x - 0.50).abs() < 0.01 && rush.miffy_scale > 0.55);
        assert!(eval_splash(1.0).overlay_opacity <= 0.01);
    }
}
