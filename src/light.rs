//! v1.38.96, LIGHT ships (Stereosourcil, 01/01: "revoir ce qui est considéré comme léger, base toi sur le vaisseau Stereo",
//! "y a le thrust/weight"): by the thrust-to-weight ratio Shipworks shows. From the design files and the engines' thrust in
//! Libraries/OL.seria: Stereo 4.78, Lightning 7.1, Hound 4.4; then Stereo Mk2 3.6, Mk3 3.4 (17 plates), Gladiator 3.0,
//! Paladin 2.6. LIGHT leaves a Stereo some weight to spare.

/// Creature: strategic (Shipworks) thrust-to-weight ratio (boost.rs).
const OFF_STRATEGIC_TWR: usize = 0x160c;
const LIGHT: f32 = 4.0;

pub(crate) unsafe fn ratio(ship: usize) -> f32 {
    std::ptr::read_unaligned((ship + OFF_STRATEGIC_TWR) as *const f32)
}

fn light(ratio: f32) -> bool {
    ratio.is_finite() && ratio >= LIGHT
}

pub(crate) unsafe fn is_light(ship: usize) -> bool {
    light(ratio(ship))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_a_stereo() {
        assert!(light(4.78) && light(7.1) && !light(3.64) && !light(3.35) && !light(f32::NAN));
    }
}
