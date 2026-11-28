#![allow(dead_code)]
// Scoring formula shared by the plugin and the host's native baseline (bench).
// Plain types only, so the same file compiles inside and outside the component.

#[derive(Clone, Copy)]
pub struct Weights {
    pub distance_per_10km: f32,
    pub rating: f32,
}

pub const V1: Weights = Weights { distance_per_10km: 1.0, rating: 1.0 };
pub const V2: Weights = Weights { distance_per_10km: 0.5, rating: 2.0 };

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn score(
    w: Weights,
    b_level: u8, b_subjects: u64, b_gender: u8, b_lat: f32, b_lon: f32,
    c_level: u8, c_subjects: u64, c_gender: u8, c_lat: f32, c_lon: f32, c_load: f32, c_rating: f32,
) -> f32 {
    let mut s = 0.0f32;
    if c_level >= b_level {
        s += 2.0;
    } else {
        s -= 3.0 * (b_level - c_level) as f32;
    }
    s += (c_subjects & b_subjects).count_ones() as f32 * 1.5;
    if b_gender != 0 && c_gender == b_gender {
        s += 1.0;
    }
    // Equirectangular distance in km (good enough at agency scale).
    let dlat = c_lat - b_lat;
    let dlon = (c_lon - b_lon) * ((b_lat + c_lat) * 0.5 * 0.017_453_3).cos();
    let km = (dlat * dlat + dlon * dlon).sqrt() * 111.2;
    s -= km / 10.0 * w.distance_per_10km;
    s -= c_load * 2.0;
    s += c_rating * w.rating;
    s
}
