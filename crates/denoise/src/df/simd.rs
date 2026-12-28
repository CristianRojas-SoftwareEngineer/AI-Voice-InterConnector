// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `df::simd` — Cuentas sobre ocho números a la vez, según el procesador.
//!
//! Las cuentas de cada capa se escriben una sola vez, como una [`Task`] sobre
//! [`Simd`]. [`Kernel::run`] las ejecuta con AVX2 en x64 y con NEON en ARM64. Las
//! pruebas tienen además una forma sin instrucciones especiales, que es la
//! referencia con la que se comparan las otras.

use avi_shared::cpu::{ensure_supported, UnsupportedCpu};

/// Números que se tratan a la vez.
pub const LANES: usize = 8;

/// Ocho números en coma flotante de 32 bits. Las cuentas solo son rápidas dentro
/// de la función que activa las instrucciones, de ahí los `inline(always)`.
pub trait Simd: Copy {
    fn splat(value: f32) -> Self;
    fn load(from: &[f32; LANES]) -> Self;
    /// Carga ocho números guardados en 16 bits.
    fn load_half(from: &[u16; LANES]) -> Self;
    fn store(self, to: &mut [f32; LANES]);
    fn add(self, other: Self) -> Self;
    fn sub(self, other: Self) -> Self;
    fn mul(self, other: Self) -> Self;
    fn div(self, other: Self) -> Self;
    /// `self * factor + term`.
    fn mul_add(self, factor: Self, term: Self) -> Self;
    fn max(self, other: Self) -> Self;
    fn min(self, other: Self) -> Self;

    /// Suma de los ocho números.
    #[inline(always)]
    fn sum(self) -> f32 {
        let mut values = [0.0; LANES];
        self.store(&mut values);
        values.iter().sum()
    }
}

/// Cuentas de una capa. `run` lleva `inline(always)`, y conviene que sea corta:
/// en una función enorme el compilador reparte mal los registros.
pub trait Task {
    fn run<S: Simd>(self);
}

/// Forma de hacer las cuentas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kernel {
    #[cfg(target_arch = "x86_64")]
    Avx2,
    #[cfg(target_arch = "aarch64")]
    Neon,
    /// Referencia de las otras formas.
    #[cfg(test)]
    Portable,
}

impl Kernel {
    /// La de este procesador, o el rechazo si le faltan las instrucciones que exige
    /// el programa.
    pub fn detect() -> Result<Self, UnsupportedCpu> {
        ensure_supported()?;
        #[cfg(target_arch = "x86_64")]
        let kernel = Self::Avx2;
        #[cfg(target_arch = "aarch64")]
        let kernel = Self::Neon;
        Ok(kernel)
    }

    #[inline]
    pub fn run(self, task: impl Task) {
        match self {
            // SAFETY: `detect` solo da esta forma si el procesador tiene las tres
            // extensiones.
            #[cfg(target_arch = "x86_64")]
            Self::Avx2 => unsafe { x86::run(task) },
            // SAFETY: todo procesador ARM64 con las instrucciones que exige `detect`
            // tiene NEON.
            #[cfg(target_arch = "aarch64")]
            Self::Neon => unsafe { arm::run(task) },
            #[cfg(test)]
            Self::Portable => task.run::<portable::Portable>(),
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::{Simd, Task, LANES};
    use std::arch::x86_64::*;

    #[target_feature(enable = "avx2,fma,f16c")]
    pub fn run(task: impl Task) {
        task.run::<Avx2>();
    }

    // SAFETY de todo el bloque: el tipo no sale de este módulo y solo lo usa `run`,
    // que ya exige las extensiones. Los punteros vienen de matrices completas.
    #[derive(Clone, Copy)]
    struct Avx2(__m256);

    impl Simd for Avx2 {
        #[inline(always)]
        fn splat(value: f32) -> Self {
            Self(unsafe { _mm256_set1_ps(value) })
        }
        #[inline(always)]
        fn load(from: &[f32; LANES]) -> Self {
            Self(unsafe { _mm256_loadu_ps(from.as_ptr()) })
        }
        #[inline(always)]
        fn load_half(from: &[u16; LANES]) -> Self {
            Self(unsafe { _mm256_cvtph_ps(_mm_loadu_si128(from.as_ptr().cast())) })
        }
        #[inline(always)]
        fn store(self, to: &mut [f32; LANES]) {
            unsafe { _mm256_storeu_ps(to.as_mut_ptr(), self.0) }
        }
        #[inline(always)]
        fn add(self, other: Self) -> Self {
            Self(unsafe { _mm256_add_ps(self.0, other.0) })
        }
        #[inline(always)]
        fn sub(self, other: Self) -> Self {
            Self(unsafe { _mm256_sub_ps(self.0, other.0) })
        }
        #[inline(always)]
        fn mul(self, other: Self) -> Self {
            Self(unsafe { _mm256_mul_ps(self.0, other.0) })
        }
        #[inline(always)]
        fn div(self, other: Self) -> Self {
            Self(unsafe { _mm256_div_ps(self.0, other.0) })
        }
        #[inline(always)]
        fn mul_add(self, factor: Self, term: Self) -> Self {
            Self(unsafe { _mm256_fmadd_ps(self.0, factor.0, term.0) })
        }
        #[inline(always)]
        fn max(self, other: Self) -> Self {
            Self(unsafe { _mm256_max_ps(self.0, other.0) })
        }
        #[inline(always)]
        fn min(self, other: Self) -> Self {
            Self(unsafe { _mm256_min_ps(self.0, other.0) })
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod arm {
    use super::{Simd, Task, LANES};
    use std::arch::aarch64::*;

    #[target_feature(enable = "neon")]
    pub fn run(task: impl Task) {
        task.run::<Neon>();
    }

    // SAFETY de todo el bloque: el tipo no sale de este módulo y solo lo usa `run`,
    // que ya exige NEON. Los punteros recorren matrices completas de ocho.
    #[derive(Clone, Copy)]
    struct Neon(float32x4_t, float32x4_t);

    impl Simd for Neon {
        #[inline(always)]
        fn splat(value: f32) -> Self {
            let all = unsafe { vdupq_n_f32(value) };
            Self(all, all)
        }
        #[inline(always)]
        fn load(from: &[f32; LANES]) -> Self {
            unsafe { Self(vld1q_f32(from.as_ptr()), vld1q_f32(from.as_ptr().add(4))) }
        }
        #[inline(always)]
        fn load_half(from: &[u16; LANES]) -> Self {
            unsafe {
                let halves = vreinterpretq_f16_u16(vld1q_u16(from.as_ptr()));
                Self(
                    vcvt_f32_f16(vget_low_f16(halves)),
                    vcvt_high_f32_f16(halves),
                )
            }
        }
        #[inline(always)]
        fn store(self, to: &mut [f32; LANES]) {
            unsafe {
                vst1q_f32(to.as_mut_ptr(), self.0);
                vst1q_f32(to.as_mut_ptr().add(4), self.1);
            }
        }
        #[inline(always)]
        fn add(self, other: Self) -> Self {
            unsafe { Self(vaddq_f32(self.0, other.0), vaddq_f32(self.1, other.1)) }
        }
        #[inline(always)]
        fn sub(self, other: Self) -> Self {
            unsafe { Self(vsubq_f32(self.0, other.0), vsubq_f32(self.1, other.1)) }
        }
        #[inline(always)]
        fn mul(self, other: Self) -> Self {
            unsafe { Self(vmulq_f32(self.0, other.0), vmulq_f32(self.1, other.1)) }
        }
        #[inline(always)]
        fn div(self, other: Self) -> Self {
            unsafe { Self(vdivq_f32(self.0, other.0), vdivq_f32(self.1, other.1)) }
        }
        #[inline(always)]
        fn mul_add(self, factor: Self, term: Self) -> Self {
            unsafe {
                Self(
                    vfmaq_f32(term.0, self.0, factor.0),
                    vfmaq_f32(term.1, self.1, factor.1),
                )
            }
        }
        #[inline(always)]
        fn max(self, other: Self) -> Self {
            unsafe { Self(vmaxq_f32(self.0, other.0), vmaxq_f32(self.1, other.1)) }
        }
        #[inline(always)]
        fn min(self, other: Self) -> Self {
            unsafe { Self(vminq_f32(self.0, other.0), vminq_f32(self.1, other.1)) }
        }
    }
}

/// Cuentas corrientes, sin instrucciones especiales.
#[cfg(test)]
mod portable {
    use super::{Simd, LANES};

    /// Diferencia entre los exponentes de 32 y de 16 bits: 127 − 15.
    const TWO_TO_112: f32 = f32::from_bits((127 + 112) << 23);

    #[derive(Clone, Copy)]
    pub struct Portable([f32; LANES]);

    impl Portable {
        fn zip(self, other: Self, operation: impl Fn(f32, f32) -> f32) -> Self {
            let mut result = self;
            for (value, other) in result.0.iter_mut().zip(other.0) {
                *value = operation(*value, other);
            }
            result
        }
    }

    impl Simd for Portable {
        fn splat(value: f32) -> Self {
            Self([value; LANES])
        }
        fn load(from: &[f32; LANES]) -> Self {
            Self(*from)
        }
        /// Mueve el exponente y la mantisa a su sitio y corrige el exponente con un
        /// producto exacto. Vale para todo número finito, también los más pequeños.
        fn load_half(from: &[u16; LANES]) -> Self {
            let mut result = [0.0; LANES];
            for (value, half) in result.iter_mut().zip(from) {
                let half = u32::from(*half);
                let magnitude = f32::from_bits((half & 0x7fff) << 13) * TWO_TO_112;
                *value = f32::from_bits(magnitude.to_bits() | (half & 0x8000) << 16);
            }
            Self(result)
        }
        fn store(self, to: &mut [f32; LANES]) {
            *to = self.0;
        }
        fn add(self, other: Self) -> Self {
            self.zip(other, |a, b| a + b)
        }
        fn sub(self, other: Self) -> Self {
            self.zip(other, |a, b| a - b)
        }
        fn mul(self, other: Self) -> Self {
            self.zip(other, |a, b| a * b)
        }
        fn div(self, other: Self) -> Self {
            self.zip(other, |a, b| a / b)
        }
        fn mul_add(self, factor: Self, term: Self) -> Self {
            self.mul(factor).add(term)
        }
        /// Conserva un valor no válido, como ARM64. AVX2 lo cambia por el otro, y sin
        /// esto una cuenta mala solo se vería al probar en ARM64.
        fn max(self, other: Self) -> Self {
            self.zip(other, |a, b| if a > b || a.is_nan() { a } else { b })
        }
        /// Conserva un valor no válido, como `max`.
        fn min(self, other: Self) -> Self {
            self.zip(other, |a, b| if a < b || a.is_nan() { a } else { b })
        }
    }
}

/// Números seguidos en memoria, alineados para que ninguna carga de ocho cruce
/// una línea de caché.
pub struct Buffer {
    groups: Vec<Group>,
    len: usize,
}

#[repr(C, align(32))]
#[derive(Clone, Copy)]
struct Group([f32; LANES]);

impl Buffer {
    pub fn zeros(len: usize) -> Self {
        Self {
            groups: vec![Group([0.0; LANES]); len.div_ceil(LANES)],
            len,
        }
    }
}

impl std::ops::Deref for Buffer {
    type Target = [f32];

    fn deref(&self) -> &[f32] {
        // SAFETY: `Group` son ocho `f32` sin relleno y hay `len` o más.
        unsafe { std::slice::from_raw_parts(self.groups.as_ptr().cast(), self.len) }
    }
}

impl std::ops::DerefMut for Buffer {
    fn deref_mut(&mut self) -> &mut [f32] {
        // SAFETY: como en `deref`, y el préstamo es exclusivo.
        unsafe { std::slice::from_raw_parts_mut(self.groups.as_mut_ptr().cast(), self.len) }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// La forma de este procesador y la de referencia.
    pub(crate) fn available() -> [Kernel; 2] {
        [Kernel::detect().unwrap(), Kernel::Portable]
    }

    /// Valor exacto de un número de 16 bits.
    fn decode(half: u16) -> f64 {
        let sign = if half >> 15 == 1 { -1.0 } else { 1.0 };
        let exponent = i32::from(half >> 10 & 31);
        let mantissa = f64::from(half & 1023) / 1024.0;
        sign * if exponent == 0 {
            mantissa * 2.0_f64.powi(-14)
        } else {
            (1.0 + mantissa) * 2.0_f64.powi(exponent - 15)
        }
    }

    struct LoadHalf<'a>(&'a [u16; LANES], &'a mut [f32; LANES]);

    impl Task for LoadHalf<'_> {
        #[inline(always)]
        fn run<S: Simd>(self) {
            S::load_half(self.0).store(self.1);
        }
    }

    #[test]
    fn every_finite_half_loads_exactly() {
        let finite: Vec<u16> = (0..=u16::MAX).filter(|h| h >> 10 & 31 != 31).collect();
        for kernel in available() {
            for halves in finite.as_chunks::<LANES>().0 {
                let mut loaded = [0.0; LANES];
                kernel.run(LoadHalf(halves, &mut loaded));
                for (value, half) in loaded.iter().zip(halves) {
                    assert_eq!(f64::from(*value), decode(*half), "{kernel:?}, {half:#06x}");
                }
            }
        }
    }

    /// Una fila por operación, sobre dos entradas.
    struct Operations<'a>([&'a [f32; LANES]; 2], &'a mut [[f32; LANES]; 9]);

    impl Task for Operations<'_> {
        #[inline(always)]
        fn run<S: Simd>(self) {
            let [a, b] = self.0.map(S::load);
            let results = [
                a.add(b),
                a.sub(b),
                a.mul(b),
                a.div(b),
                a.mul_add(b, S::splat(3.0)),
                a.max(b),
                a.min(b),
                S::splat(a.sum()),
                a,
            ];
            for (result, out) in results.iter().zip(self.1) {
                result.store(out);
            }
        }
    }

    /// Con enteros pequeños no hay redondeo que distinga una forma de otra.
    #[test]
    fn every_kernel_gives_the_same_results() {
        let a = [1.0, -2.0, 3.0, -4.0, 5.0, -6.0, 7.0, -8.0];
        let b = [2.0, 4.0, -8.0, -16.0, 1.0, 2.0, 4.0, 8.0];
        for kernel in available() {
            let mut out = [[0.0; LANES]; 9];
            kernel.run(Operations([&a, &b], &mut out));
            let each = |operation: fn(f32, f32) -> f32| {
                std::array::from_fn::<_, LANES, _>(|lane| operation(a[lane], b[lane]))
            };
            let expected = [
                each(|a, b| a + b),
                each(|a, b| a - b),
                each(|a, b| a * b),
                each(|a, b| a / b),
                each(|a, b| a * b + 3.0),
                each(f32::max),
                each(f32::min),
                [-4.0; LANES],
                a,
            ];
            assert_eq!(out, expected, "{kernel:?}");
        }
    }
}
