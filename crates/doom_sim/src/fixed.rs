//! 16.16 fixed-point arithmetic and Binary Angle Measurement (BAM) matching id-software/DOOM.

use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use serde::{Deserialize, Serialize};

pub const FRAC_BITS: u32 = 16;
pub const FRAC_UNIT: i32 = 1 << FRAC_BITS;

/// 16.16 signed fixed-point scalar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Fixed32(pub i32);

impl Fixed32 {
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(FRAC_UNIT);

    #[inline]
    pub const fn from_int(v: i32) -> Self {
        Self(v << FRAC_BITS)
    }

    #[inline]
    pub fn from_f32(v: f32) -> Self {
        Self((v * FRAC_UNIT as f32).round() as i32)
    }

    #[inline]
    pub fn from_f64(v: f64) -> Self {
        Self((v * FRAC_UNIT as f64).round() as i32)
    }

    #[inline]
    pub const fn to_int(self) -> i32 {
        self.0 >> FRAC_BITS
    }

    #[inline]
    pub fn to_f32(self) -> f32 {
        self.0 as f32 / FRAC_UNIT as f32
    }

    #[inline]
    pub fn to_f64(self) -> f64 {
        self.0 as f64 / FRAC_UNIT as f64
    }

    #[inline]
    pub const fn raw(self) -> i32 {
        self.0
    }

    #[inline]
    pub const fn abs(self) -> Self {
        Self(self.0.wrapping_abs())
    }

    #[inline]
    pub const fn fixed_mul(self, rhs: Self) -> Self {
        Self(((self.0 as i64 * rhs.0 as i64) >> FRAC_BITS) as i32)
    }

    #[inline]
    pub const fn fixed_div(self, rhs: Self) -> Self {
        if rhs.0 == 0 {
            return if self.0 < 0 { Self(i32::MIN) } else { Self(i32::MAX) };
        }
        let num = (self.0 as i64) << FRAC_BITS;
        let q = num / rhs.0 as i64;
        if q > i32::MAX as i64 {
            Self(i32::MAX)
        } else if q < i32::MIN as i64 {
            Self(i32::MIN)
        } else {
            Self(q as i32)
        }
    }
}

impl Add for Fixed32 {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self(self.0.wrapping_add(rhs.0))
    }
}

impl AddAssign for Fixed32 {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        self.0 = self.0.wrapping_add(rhs.0);
    }
}

impl Sub for Fixed32 {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self(self.0.wrapping_sub(rhs.0))
    }
}

impl SubAssign for Fixed32 {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        self.0 = self.0.wrapping_sub(rhs.0);
    }
}

impl Neg for Fixed32 {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self(self.0.wrapping_neg())
    }
}

impl Mul for Fixed32 {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: Self) -> Self {
        self.fixed_mul(rhs)
    }
}

impl Div for Fixed32 {
    type Output = Self;
    #[inline]
    fn div(self, rhs: Self) -> Self {
        self.fixed_div(rhs)
    }
}

/// Binary Angle Measurement (`0` = East, `0x4000_0000` = North, `0x8000_0000` = West).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Bam(pub u32);

impl Bam {
    pub const ZERO: Self = Self(0);
    pub const ANG45: Self = Self(0x2000_0000);
    pub const ANG90: Self = Self(0x4000_0000);
    pub const ANG180: Self = Self(0x8000_0000);
    pub const ANG270: Self = Self(0xC000_0000);

    #[inline]
    pub fn from_degrees(deg: f64) -> Self {
        let norm = deg.rem_euclid(360.0);
        Self(((norm / 360.0) * 4294967296.0).round() as u32)
    }

    #[inline]
    pub fn from_radians(rad: f64) -> Self {
        let norm = rad.rem_euclid(std::f64::consts::TAU);
        Self(((norm / std::f64::consts::TAU) * 4294967296.0).round() as u32)
    }

    #[inline]
    pub fn to_radians(self) -> f64 {
        (self.0 as f64 / 4294967296.0) * std::f64::consts::TAU
    }

    #[inline]
    pub fn to_radians_f32(self) -> f32 {
        self.to_radians() as f32
    }

    #[inline]
    pub fn to_degrees(self) -> f64 {
        (self.0 as f64 / 4294967296.0) * 360.0
    }

    #[inline]
    pub fn wrapping_add(self, delta: u32) -> Self {
        Self(self.0.wrapping_add(delta))
    }

    #[inline]
    pub fn add_signed(self, delta: i32) -> Self {
        Self(self.0.wrapping_add(delta as u32))
    }

    #[inline]
    pub fn sin_fixed(self) -> Fixed32 {
        Fixed32::from_f64(self.to_radians().sin())
    }

    #[inline]
    pub fn cos_fixed(self) -> Fixed32 {
        Fixed32::from_f64(self.to_radians().cos())
    }

    #[inline]
    pub fn sin_f32(self) -> f32 {
        self.to_radians().sin() as f32
    }

    #[inline]
    pub fn cos_f32(self) -> f32 {
        self.to_radians().cos() as f32
    }

    #[inline]
    pub fn lerp(self, other: Self, alpha: f32) -> Self {
        let diff = other.0.wrapping_sub(self.0) as i32;
        Self(self.0.wrapping_add((diff as f64 * alpha as f64).round() as u32))
    }
}
