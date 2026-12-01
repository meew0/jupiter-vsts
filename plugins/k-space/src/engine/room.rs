//! Where the listener is: inside the bore, standing in the magnet room, or behind the window
//! of the control room.

struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], pos: 0 }
    }

    #[inline]
    fn read(&self) -> f32 {
        self.buf[self.pos]
    }

    #[inline]
    fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

const N_FDN: usize = 8;
/// Delay times in milliseconds for a small, hard, RF-shielded room.
const FDN_MS: [f32; N_FDN] = [13.7, 17.9, 22.3, 26.9, 31.1, 37.3, 41.9, 47.7];

pub struct Room {
    sr: f32,
    tube: [Delay; 2],
    tube_lp: [f32; 2],
    fdn: [Delay; N_FDN],
    damp: [f32; N_FDN],
    muffle: [[f32; 2]; 2],
    /// Smoothed controls.
    listen: f32,
    amount: f32,
}

impl Room {
    pub fn new(sr: f32) -> Self {
        let ms = |t: f32| (t * 1e-3 * sr) as usize;
        Self {
            sr,
            // The bore is an open tube around 1.6 m long; the head isn't in the middle.
            tube: [Delay::new(ms(3.1)), Delay::new(ms(3.7))],
            tube_lp: [0.0; 2],
            fdn: FDN_MS.map(|t| Delay::new(ms(t))),
            damp: [0.0; N_FDN],
            muffle: [[0.0; 2]; 2],
            listen: 0.3,
            amount: 0.3,
        }
    }

    pub fn reset(&mut self) {
        self.tube.iter_mut().for_each(Delay::clear);
        self.fdn.iter_mut().for_each(Delay::clear);
        self.tube_lp = [0.0; 2];
        self.damp = [0.0; N_FDN];
        self.muffle = [[0.0; 2]; 2];
    }

    /// `listen`: 0 inside the bore, 0.5 in the magnet room, 1 in the control room.
    /// `amount`: how reverberant the room is.
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32, listen: f32, amount: f32) -> (f32, f32) {
        self.listen += 0.001 * (listen - self.listen);
        self.amount += 0.001 * (amount - self.amount);
        let listen = self.listen;

        // Inside the bore: a short, boxy resonance on top of the direct sound.
        let in_bore = (1.0 - 2.0 * listen).max(0.0);
        let mut x = [l, r];
        for ch in 0..2 {
            let d = self.tube[ch].read();
            self.tube_lp[ch] += 0.45 * (d - self.tube_lp[ch]);
            let fb = x[ch] + 0.55 * self.tube_lp[ch];
            self.tube[ch].write(fb);
            x[ch] += in_bore * 0.6 * self.tube_lp[ch];
        }

        // The room: a small feedback delay network.
        let mut taps = [0.0f32; N_FDN];
        let mut sum = 0.0;
        for i in 0..N_FDN {
            taps[i] = self.fdn[i].read();
            sum += taps[i];
        }
        let decay = 0.80 + 0.14 * self.amount;
        let house = sum * (2.0 / N_FDN as f32);
        for i in 0..N_FDN {
            let input = if i % 2 == 0 { x[0] } else { x[1] };
            let v = taps[i] - house;
            self.damp[i] += 0.55 * (v - self.damp[i]);
            self.fdn[i].write(input * 0.35 + self.damp[i] * decay + 1e-20);
        }
        let wet_l = taps[0] - taps[2] + taps[4] - taps[6];
        let wet_r = taps[1] - taps[3] + taps[5] - taps[7];
        // You hear more of the room once you step out of the bore.
        let send = self.amount * (0.25 + 0.75 * (2.0 * listen).min(1.0));
        let mut y = [x[0] + send * 0.5 * wet_l, x[1] + send * 0.5 * wet_r];

        // Behind the wall: only the low end makes it through.
        let wall = ((listen - 0.55) / 0.45).clamp(0.0, 1.0);
        if wall > 0.0 {
            let fc = 16000.0 * (220.0f32 / 16000.0).powf(wall);
            let k = 1.0 - (-std::f32::consts::TAU * fc / self.sr).exp();
            for ch in 0..2 {
                let [a, b] = self.muffle[ch];
                let a2 = a + k * (y[ch] - a);
                let b2 = b + k * (a2 - b);
                self.muffle[ch] = [a2, b2];
                y[ch] = b2 * (1.0 + 1.5 * wall);
            }
        } else {
            self.muffle = [[y[0]; 2], [y[1]; 2]];
        }
        (y[0], y[1])
    }
}
