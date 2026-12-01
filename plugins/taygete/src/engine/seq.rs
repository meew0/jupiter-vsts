//! Sequencer timing helpers: groove templates and deterministic hashing for step chance.

use crate::model::{Groove, GrooveKind};

/// Warps a position within a period so that its midpoint moves later by `d` steps.
fn warp(p: f32, period: f32, d: f32) -> f32 {
    let half = period * 0.5;
    if p < half {
        p * (half + d) / half
    } else {
        half + d + (p - half) * (half - d) / half
    }
}

const DRUNK: [f32; 16] = [
    0.0, 0.62, -0.35, 0.81, -0.12, 0.44, -0.7, 0.28, 0.1, -0.52, 0.9, -0.2, 0.36, -0.84, 0.55, -0.4,
];

/// Returns (timing offset in steps, velocity multiplier) for a step index within the bar.
pub fn groove_offset(g: Groove, step: usize) -> (f32, f32) {
    let a = g.amount.clamp(0.0, 1.0);
    if a <= 0.0 {
        return (0.0, 1.0);
    }
    let s = step as f32;
    match g.kind {
        GrooveKind::Straight => (0.0, 1.0),
        GrooveKind::Swing16 => {
            let p = s % 2.0;
            (warp(p, 2.0, a * 0.34) - p, 1.0)
        }
        GrooveKind::Swing8 => {
            let p = s % 4.0;
            (warp(p, 4.0, a * 0.67) - p, 1.0)
        }
        GrooveKind::Shuffle => {
            let p = s % 2.0;
            let vel = if step % 2 == 1 { 1.0 - 0.4 * a } else { 1.0 };
            (warp(p, 2.0, a * 0.34) - p, vel)
        }
        GrooveKind::LaidBack => {
            let off = if step % 8 == 4 {
                0.28
            } else if step % 4 != 0 {
                0.12
            } else {
                0.0
            };
            (off * a, 1.0)
        }
        GrooveKind::Pushed => {
            let off = if step % 4 == 2 {
                -0.2
            } else if step % 2 == 1 {
                -0.12
            } else {
                0.0
            };
            (off * a, 1.0)
        }
        GrooveKind::Drunk => {
            let d = DRUNK[step % 16];
            (d * 0.3 * a, 1.0 - 0.25 * a * DRUNK[(step + 5) % 16].abs())
        }
        GrooveKind::Tight => {
            let vel = if step % 4 == 0 {
                1.0
            } else if step % 2 == 0 {
                1.0 - 0.25 * a
            } else {
                1.0 - 0.5 * a
            };
            (0.0, vel)
        }
    }
}

pub fn hash3(a: u32, b: u32, c: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ c.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}
