//! Levels from 0 to 500%, the way the sound engine understands them.

pub const MAX: f32 = 500.0;

/// What a level multiplies sound with. Below 100% in a curve that suits the ear.
pub fn strength(level: f32) -> f32 {
    let x = level / 100.0;
    if level <= 100.0 { x * x } else { x }
}

/// The level that has this strength.
fn level_of(strength: f32) -> f32 {
    100.0 * if strength <= 1.0 { strength.max(0.0).sqrt() } else { strength }
}

/// The level that is this much quieter or louder.
pub fn shifted(level: f32, db: f32) -> f32 {
    level_of(strength(level) * 10.0_f32.powf(db / 20.0)).min(MAX)
}

/// One step louder or quieter. Stops at 100% on the way, so nobody passes it by accident.
pub fn step(level: f32, by: f32) -> f32 {
    let next = level + by;
    if (level < 100.0 && next > 100.0) || (level > 100.0 && next < 100.0) {
        100.0
    } else {
        next.clamp(0.0, MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_stop_at_100_in_both_directions() {
        assert_eq!(step(98.0, 5.0), 100.0);
        assert_eq!(step(103.0, -5.0), 100.0);
        assert_eq!(step(100.0, 5.0), 105.0);
        assert_eq!(step(100.0, -5.0), 95.0);
        assert_eq!((step(498.0, 5.0), step(2.0, -5.0)), (500.0, 0.0));
    }

    #[test]
    fn shifting_means_the_same_on_both_sides_of_100() {
        for level in [20.0, 80.0, 100.0, 150.0, 400.0] {
            assert!((shifted(level, 0.0) - level).abs() < 0.01);
            let db = 20.0 * (strength(shifted(level, -6.0)) / strength(level)).log10();
            assert!((db + 6.0).abs() < 0.01, "{level}: {db}");
        }
        assert_eq!(shifted(0.0, -6.0), 0.0);
    }
}
