//! `exp` and `ln` that give the same bits on every machine.
//!
//! The reader must repeat the guesses of the writer exactly, and the ones of the system's math library differ between
//! systems. These use only sums, products and divisions, which IEEE 754 defines to the last bit.

use std::f32::consts::{LN_2, LOG2_E};

/// e to the power of `x`, for `x` up to about 80; very small results stop at 2 to the power of -40.
#[inline]
pub fn exp(x: f32) -> f32 {
    let x = (x * LOG2_E).max(-40.0);
    let whole = x.floor();
    let part = x - whole;
    let power = f32::from_bits(((whole as i32 + 127) as u32) << 23);
    power * (1.0 + part * (LN_2 + part * (0.240_227 + part * (0.055_504 + part * 0.009_618))))
}

/// Natural logarithm of a positive number.
#[inline]
pub fn ln(x: f32) -> f32 {
    let bits = x.to_bits();
    let exponent = (bits >> 23) as i32 - 127;
    let part = f32::from_bits((bits & 0x7F_FFFF) | 0x3F80_0000);
    let t = (part - 1.0) / (part + 1.0);
    let q = t * t;
    exponent as f32 * LN_2 + 2.0 * t * (1.0 + q * (0.333_333_3 + q * (0.2 + q * (0.142_857 + q * 0.111_111))))
}

/// From a score in log-odds to a chance between 0 and 1.
#[inline]
pub fn chance(score: f32) -> f32 {
    if score > 0.0 {
        1.0 / (1.0 + exp(-score))
    } else {
        let e = exp(score);
        e / (1.0 + e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_to_the_real_ones() {
        for i in -200..200 {
            let x = i as f32 / 10.0;
            assert!((exp(x) / x.exp() - 1.0).abs() < 1e-3, "exp {x}");
            let y = x.exp();
            assert!((ln(y) - y.ln()).abs() < 1e-3, "ln {y}");
        }
    }
}
