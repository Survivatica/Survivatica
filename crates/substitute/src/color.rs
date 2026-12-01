//! Perceptual colour distance (OKLab).

/// A colour in OKLab: `l` in 0..=1, `a` and `b` roughly in -0.4..=0.4.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
}

fn linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

impl Lab {
    pub fn from_srgb(rgb: [u8; 3]) -> Self {
        let [r, g, b] = rgb.map(linear);
        let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
        let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
        let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
        let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
        Self {
            l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        }
    }

    pub fn distance(self, o: Lab) -> f32 {
        ((self.l - o.l).powi(2) + (self.a - o.a).powi(2) + (self.b - o.b).powi(2)).sqrt()
    }
}

/// OKLab distance at which two colours are considered 0 % alike.
const ZERO_SIMILARITY: f32 = 0.4;

/// Similarity in 0..=1 from an OKLab distance (1 = same colour).
pub fn similarity(distance: f32) -> f32 {
    (1.0 - distance / ZERO_SIMILARITY).clamp(0.0, 1.0)
}

/// Inverse of [`similarity`].
pub fn max_distance(similarity: f32) -> f32 {
    (1.0 - similarity.clamp(0.0, 1.0)) * ZERO_SIMILARITY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_and_black() {
        let w = Lab::from_srgb([255; 3]);
        let k = Lab::from_srgb([0; 3]);
        assert!((w.l - 1.0).abs() < 1e-3 && w.a.abs() < 1e-3 && w.b.abs() < 1e-3);
        assert!(k.l.abs() < 1e-3);
        assert!((w.distance(k) - 1.0).abs() < 1e-3);
        assert_eq!(similarity(0.0), 1.0);
        assert_eq!(similarity(1.0), 0.0);
        assert!((similarity(max_distance(0.75)) - 0.75).abs() < 1e-6);
    }
}
