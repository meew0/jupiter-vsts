//! The convolver against a convolution written out in full.

use std::sync::Arc;

use ananke::dsp::conv::Convolver;
use ananke::dsp::design::Designer;

fn random(n: usize, mut seed: u32) -> Vec<f32> {
    (0..n)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        })
        .collect()
}

fn direct(x: &[f32], h: &[f32], n: usize) -> f64 {
    (0..h.len().min(n + 1)).map(|k| h[k] as f64 * x[n - k] as f64).sum()
}

#[test]
fn matches_a_direct_convolution() {
    let designer = Designer::new();
    for len in [1, 40, 64, 65, 500, 513, 4096, 4100, 13000] {
        let h = random(len, 77 + len as u32);
        let x = random(30000, 5);
        let mut conv = Convolver::new(designer.ffts(), 16384);
        conv.set(Arc::new(designer.ffts().kernel(&h)));
        let mut worst = 0.0f64;
        for n in 0..x.len() {
            let tail = conv.tail();
            let y = conv.push(x[n], tail);
            if n % 37 == 0 || n > x.len() - 300 {
                worst = worst.max((y as f64 - direct(&x, &h, n)).abs());
            }
        }
        assert!(worst < 2e-3 * (len as f64).sqrt(), "length {len}: off by {worst}");
    }
}

#[test]
fn changes_kernels_without_a_jump() {
    let designer = Designer::new();
    let mut conv = Convolver::new(designer.ffts(), 16384);
    let (a, b) = (random(9000, 1), random(12000, 2));
    conv.set(Arc::new(designer.ffts().kernel(&a)));
    let x = random(40000, 3);
    let mut out = Vec::new();
    for n in 0..x.len() {
        if n == 15000 {
            assert!(conv.set(Arc::new(designer.ffts().kernel(&b))).is_none());
        }
        let tail = conv.tail();
        out.push(conv.push(x[n], tail));
    }
    // Before the change it is the first kernel, well after it the second.
    assert!((out[14000] as f64 - direct(&x, &a, 14000)).abs() < 0.3);
    assert!((out[39000] as f64 - direct(&x, &b, 39000)).abs() < 0.3);
    assert!(conv.take_retired().is_some());
}
