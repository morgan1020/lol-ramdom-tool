//! A single low-amplitude wave travels along two always-visible arrows.
use std::{f32::consts::PI, fmt::Write, sync::LazyLock};

const STEPS: usize = 72;

pub fn frame(t: f32) -> &'static [u8] {
    static FRAMES: LazyLock<Vec<String>> = LazyLock::new(|| {
        (0..STEPS)
            .map(|i| render(i as f32 / STEPS as f32))
            .collect()
    });
    FRAMES[((t.clamp(0., 1.) * STEPS as f32).round() as usize) % STEPS].as_bytes()
}

// Delay the crest along the shaft. In the 24-unit view box the crossing
// moves just over one unit, while the tips trail by less than half a unit.
fn offset(x: f32, t: f32) -> f32 {
    let u = (x - 3.) / 18.;
    let phase = ((t - 0.32 * u) / 0.68).clamp(0., 1.);
    let amplitude = 1.15 * (PI * u).sin().powi(2) + 0.42 * u.powi(4);
    amplitude * (PI * phase).sin().powi(2)
}

fn arrow(svg: &mut String, side: f32, t: f32) {
    write!(svg, r#"<path d="M3 {}"#, 12. + side * 7.).unwrap();
    // Keep the original resting curve, stroke and arrowhead shape throughout.
    for i in 1..=24 {
        let x = 3. + 0.75 * i as f32;
        let angle = PI * ((x - 6.) / 12.).clamp(0., 1.);
        let y = 12. + side * 7. * angle.cos();
        write!(svg, "L{:.2} {y:.2}", x + offset(x, t)).unwrap();
    }
    svg.push_str(r#"m-4 -4l4 4-4 4"/>"#);
}

fn render(t: f32) -> String {
    let mut svg = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#,
    );
    for side in [-1., 1.] {
        arrow(&mut svg, side, t);
    }
    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_arrows_move_gently_and_return_to_rest() {
        assert_eq!(render(0.), render(1.));
        assert!(offset(12., 0.50) > 1.1);
        assert!(offset(21., 0.66) > offset(21., 0.50));
        for i in 0..=STEPS {
            let t = i as f32 / STEPS as f32;
            let svg = render(t);
            assert_eq!(svg.matches("m-4 -4l4 4-4 4").count(), 2);
            assert!(!svg.contains("opacity"));
            assert_eq!(offset(3., t), 0.);
            assert!((0.0..=1.2).contains(&offset(12., t)));
            assert!(offset(21., t) < 0.43);
            let mut last = 3.;
            for j in 1..=24 {
                let x = 3. + 0.75 * j as f32;
                let next = x + offset(x, t);
                assert!(next > last);
                last = next;
            }
        }
    }
}
