// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `df::net` — Red DPDFNet a 48 kHz, ejecutada directamente.
//!
//! Cada trama es el espectro de 10 ms de audio. La red estima una máscara para
//! todas las frecuencias y, para las 96 más bajas, un filtro complejo sobre cinco
//! tramas. Entrega cada trama limpia cuatro tramas después de recibirla.
//!
//! [`Network`] son los pesos, que comparten todas las secuencias de audio, y
//! [`DpdfNet`] es la memoria de una sola. Las tramas pasan de [`BLOCK`] en
//! [`BLOCK`] por cada capa, para traer sus pesos de memoria una sola vez.

use crate::df::simd::{Buffer, Kernel, Simd, Task, LANES};
use crate::df::stft::{FFT_SIZE, NB_BINS};
use crate::df::weights::Tensors;
use rustfft::num_complex::Complex32;
use std::sync::Arc;

/// Tramas que se tratan juntas.
pub const BLOCK: usize = 6;

/// Frecuencias que entran en el codificador de la máscara: todas menos la última.
const BANDS: usize = NB_BINS - 1;
/// Frecuencias bajas, que además pasan por el filtro complejo.
const LOW: usize = 96;
/// Tramas que abarcan el filtro complejo y las convoluciones que lo estiman.
const TAPS: usize = 5;
/// Tramas que ven las primeras convoluciones, y tramas que espera la máscara.
const SPAN: usize = 3;

/// Canales de cada banda.
const CHANNELS: usize = 64;
/// Tamaño de las memorias que resumen la trama entera.
const HIDDEN: usize = 256;
/// Tamaño del resumen que alimenta a los dos decodificadores.
const SUMMARY: usize = 512;
/// Bandas que quedan tras el codificador de la máscara y tras el del filtro.
const MASK_BANDS: usize = 40;
const LOW_BANDS: usize = 48;

/// Peso de la trama nueva en las medias que normalizan la entrada.
const MEAN_UPDATE: f32 = 0.02;
/// Escala del espectro dentro de la red.
const SCALE: f32 = FFT_SIZE as f32;

const SILENT_BAND: Band = [[0.0; LANES]; CHANNELS / LANES];

/// Capa densa. Los pesos van en 16 bits, en paneles que se leen seguidos.
struct Dense {
    input: usize,
    /// Con paneles de 64 salidas, para cuando solo entra una fila; si no, de 16,
    /// para tratar seis filas a la vez.
    wide: bool,
    weights: Vec<[u16; LANES]>,
    /// Una por salida, redondeadas a un múltiplo de 16.
    bias: Buffer,
}

/// Salidas de un panel ancho y de uno normal.
const WIDE_PANEL: usize = 64;
const PANEL: usize = 16;

impl Dense {
    /// `weight(output, input)` da la posición de cada peso en `weights`.
    fn new(
        input: usize,
        wide: bool,
        weights: &[u16],
        weight: impl Fn(usize, usize) -> usize,
        bias: &[f32],
    ) -> Self {
        let width = bias.len().next_multiple_of(PANEL);
        let mut packed = Vec::with_capacity(input * width / LANES);
        let mut start = 0;
        while start < width {
            let panel = panel_width(wide, width - start);
            for input in 0..input {
                for group in (start..start + panel).step_by(LANES) {
                    packed.push(std::array::from_fn(|lane| {
                        let output = group + lane;
                        if output < bias.len() {
                            weights[weight(output, input)]
                        } else {
                            0
                        }
                    }));
                }
            }
            start += panel;
        }
        let mut padded = Buffer::zeros(width);
        padded[..bias.len()].copy_from_slice(bias);
        Self {
            input,
            wide,
            weights: packed,
            bias: padded,
        }
    }

    /// Capa con los pesos ordenados por salida.
    fn load(
        tensors: &impl Tensors,
        name: &str,
        shape: &[usize],
        bias: bool,
    ) -> Result<Self, String> {
        let (output, input) = (shape[0], shape[1..].iter().product());
        let weights = tensors.half(&format!("{name}.weight"), shape)?;
        let bias = if bias {
            tensors.full(&format!("{name}.bias"), &[output])?
        } else {
            vec![0.0; output]
        };
        let position = |output, from| output * input + from;
        Ok(Self::new(input, false, &weights, position, &bias))
    }

    /// Mezcla de canales, banda a banda.
    fn mix(tensors: &impl Tensors, name: &str) -> Result<Self, String> {
        Self::load(tensors, name, &[CHANNELS, CHANNELS, 1, 1], true)
    }

    /// Calcula `rows` filas. Las de `x` empiezan cada `step` números y las de
    /// `out` van seguidas.
    fn apply(&self, kernel: Kernel, rows: usize, x: &[f32], step: usize, out: &mut [f32]) {
        kernel.run(Product {
            layer: self,
            rows,
            x,
            step,
            out,
        });
    }
}

struct Product<'a> {
    layer: &'a Dense,
    rows: usize,
    x: &'a [f32],
    step: usize,
    out: &'a mut [f32],
}

impl Task for Product<'_> {
    #[inline(always)]
    fn run<S: Simd>(self) {
        product::<S>(self.layer, self.rows, self.x, self.step, self.out);
    }
}

#[inline(always)]
fn product<S: Simd>(layer: &Dense, rows: usize, x: &[f32], step: usize, out: &mut [f32]) {
    let width = layer.bias.len();
    let mut weights = layer.weights.as_slice();
    let mut start = 0;
    while start < width {
        let size = panel_width(layer.wide, width - start);
        let (panel, rest) = weights.split_at(layer.input * size / LANES);
        let bias = &layer.bias[start..];
        if size == WIDE_PANEL {
            for row in 0..rows {
                let out = &mut out[row * width + start..];
                tile::<S, 1, { WIDE_PANEL / LANES }>(
                    panel,
                    bias,
                    &x[row * step..],
                    step,
                    out,
                    width,
                );
            }
        } else if rows < BLOCK {
            for row in 0..rows {
                let out = &mut out[row * width + start..];
                tile::<S, 1, { PANEL / LANES }>(panel, bias, &x[row * step..], step, out, width);
            }
        } else {
            // Si no salen grupos justos, el último repite filas ya hechas.
            for row in (0..rows).step_by(BLOCK) {
                let row = row.min(rows - BLOCK);
                let out = &mut out[row * width + start..];
                tile::<S, BLOCK, { PANEL / LANES }>(
                    panel,
                    bias,
                    &x[row * step..],
                    step,
                    out,
                    width,
                );
            }
        }
        weights = rest;
        start += size;
    }
}

fn panel_width(wide: bool, remaining: usize) -> usize {
    if wide && remaining >= WIDE_PANEL {
        WIDE_PANEL
    } else {
        PANEL
    }
}

/// Producto de `ROWS` filas por un panel de `GROUPS` grupos de ocho salidas. Es
/// donde se va casi todo el tiempo: los tamaños se eligen para que las sumas
/// parciales quepan en los registros.
#[inline(always)]
fn tile<S: Simd, const ROWS: usize, const GROUPS: usize>(
    panel: &[[u16; LANES]],
    bias: &[f32],
    x: &[f32],
    step: usize,
    out: &mut [f32],
    width: usize,
) {
    let (panel, _) = panel.as_chunks::<GROUPS>();
    let mut rows = [x; ROWS];
    for (index, row) in rows.iter_mut().enumerate() {
        *row = &x[index * step..][..panel.len()];
    }
    let mut start = [S::splat(0.0); GROUPS];
    let (bias, _) = bias[..GROUPS * LANES].as_chunks();
    for (sum, bias) in start.iter_mut().zip(bias) {
        *sum = S::load(bias);
    }
    let mut sums = [start; ROWS];
    for (input, halves) in panel.iter().enumerate() {
        let mut weights = start;
        for (weights, halves) in weights.iter_mut().zip(halves) {
            *weights = S::load_half(halves);
        }
        for (sums, row) in sums.iter_mut().zip(&rows) {
            let value = S::splat(row[input]);
            for (sum, weights) in sums.iter_mut().zip(weights) {
                *sum = value.mul_add(weights, *sum);
            }
        }
    }
    for (index, sums) in sums.iter().enumerate() {
        let (out, _) = out[index * width..][..GROUPS * LANES].as_chunks_mut();
        for (out, sum) in out.iter_mut().zip(sums) {
            sum.store(out);
        }
    }
}

/// Capa densa por grupos: cada grupo ve solo su trozo de la entrada.
struct Grouped {
    output: usize,
    groups: Vec<Dense>,
}

impl Grouped {
    fn load(tensors: &impl Tensors, name: &str, shape: [usize; 3]) -> Result<Self, String> {
        let [groups, input, output] = shape;
        let weights = tensors.half(&format!("{name}.weight"), &shape)?;
        let bias = tensors.full(&format!("{name}.bias"), &[groups * output])?;
        let groups = weights
            .chunks_exact(input * output)
            .zip(bias.chunks_exact(output))
            .map(|(weights, bias)| {
                Dense::new(input, true, weights, |to, from| from * output + to, bias)
            })
            .collect();
        Ok(Self { output, groups })
    }

    fn apply(&self, kernel: Kernel, x: &[f32], out: &mut [f32]) {
        kernel.run(GroupedProduct {
            layer: self,
            x,
            out,
        });
    }

    /// [`Grouped::apply`], con los negativos a cero.
    fn apply_rectified(&self, kernel: Kernel, x: &[f32], out: &mut [f32]) {
        self.apply(kernel, x, out);
        kernel.run(Rectify(out));
    }
}

struct GroupedProduct<'a> {
    layer: &'a Grouped,
    x: &'a [f32],
    out: &'a mut [f32],
}

impl Task for GroupedProduct<'_> {
    #[inline(always)]
    fn run<S: Simd>(self) {
        let Grouped { output, groups } = self.layer;
        // El grupo mayor tiene 80 salidas, ya múltiplo de 16.
        let mut padded = [0.0; 80];
        for ((group, x), out) in groups
            .iter()
            .zip(self.x.chunks_exact(groups[0].input))
            .zip(self.out.chunks_exact_mut(*output))
        {
            product::<S>(group, 1, x, 0, &mut padded);
            out.copy_from_slice(&padded[..*output]);
        }
    }
}

/// Pone a cero los números negativos.
struct Rectify<'a>(&'a mut [f32]);

impl Task for Rectify<'_> {
    #[inline(always)]
    fn run<S: Simd>(self) {
        for x in self.0.as_chunks_mut().0 {
            S::load(x).max(S::splat(0.0)).store(x);
        }
    }
}

/// Celda recurrente: actualiza una memoria con la entrada.
struct Recurrent {
    input: Dense,
    hidden: Dense,
}

impl Recurrent {
    fn load(tensors: &impl Tensors, name: &str, suffix: &str, size: usize) -> Result<Self, String> {
        let part = |part: &str, wide| -> Result<Dense, String> {
            let shape = [3 * size, size];
            let weights = tensors.half(&format!("{name}.weight_{part}{suffix}"), &shape)?;
            let bias = tensors.full(&format!("{name}.bias_{part}{suffix}"), &shape[..1])?;
            let position = |output, input| output * size + input;
            Ok(Dense::new(size, wide, &weights, position, &bias))
        };
        Ok(Self {
            input: part("ih", false)?,
            // La memoria que resume la trama avanza de una en una.
            hidden: part("hh", size == HIDDEN)?,
        })
    }

    /// Un paso de `rows` memorias independientes.
    fn step(
        &self,
        kernel: Kernel,
        rows: usize,
        x: &[f32],
        step: usize,
        hidden: &mut [f32],
        gates: &mut [f32],
    ) {
        let size = self.input.input;
        let (from_input, from_hidden) = gates.split_at_mut(gates.len() / 2);
        self.input.apply(kernel, rows, x, step, from_input);
        self.hidden.apply(kernel, rows, hidden, size, from_hidden);
        kernel.run(Update {
            size,
            hidden: &mut hidden[..rows * size],
            from_input,
            from_hidden,
        });
    }

    /// Pasos seguidos de una sola memoria, uno por trama. `out` recibe la memoria
    /// que deja cada una.
    fn sequence(
        &self,
        kernel: Kernel,
        frames: usize,
        x: &[f32],
        hidden: &mut [f32],
        out: &mut [f32],
        gates: &mut [f32],
    ) {
        let size = self.input.input;
        let (from_input, from_hidden) = gates.split_at_mut(gates.len() / 2);
        self.input.apply(kernel, frames, x, size, from_input);
        for (from_input, out) in from_input
            .chunks_exact(3 * size)
            .zip(out.chunks_exact_mut(size))
            .take(frames)
        {
            self.hidden.apply(kernel, 1, hidden, 0, from_hidden);
            kernel.run(Update {
                size,
                hidden,
                from_input,
                from_hidden,
            });
            out.copy_from_slice(hidden);
        }
    }
}

/// Nueva memoria de varias celdas de `size` números. Para cada una, las entradas
/// traen seguidas las partes de la puerta de olvido, la de actualización y el
/// candidato.
struct Update<'a> {
    size: usize,
    hidden: &'a mut [f32],
    from_input: &'a [f32],
    from_hidden: &'a [f32],
}

impl Task for Update<'_> {
    #[inline(always)]
    fn run<S: Simd>(self) {
        let size = self.size;
        for ((hidden, from_input), from_hidden) in self
            .hidden
            .chunks_exact_mut(size)
            .zip(self.from_input.chunks_exact(3 * size))
            .zip(self.from_hidden.chunks_exact(3 * size))
        {
            let part = |index: usize| {
                let range = index * size..(index + 1) * size;
                let (x, _) = from_input[range.clone()].as_chunks();
                let (hidden, _) = from_hidden[range].as_chunks();
                x.iter().zip(hidden)
            };
            for (((hidden, reset), keep), new) in hidden
                .as_chunks_mut()
                .0
                .iter_mut()
                .zip(part(0))
                .zip(part(1))
                .zip(part(2))
            {
                let reset = sigmoid(S::load(reset.0).add(S::load(reset.1)));
                let keep = sigmoid(S::load(keep.0).add(S::load(keep.1)));
                let new = tanh(reset.mul_add(S::load(new.1), S::load(new.0)));
                keep.mul_add(S::load(hidden).sub(new), new).store(hidden);
            }
        }
    }
}

/// Sigmoide, con la aproximación racional de Eigen (MPL-2.0).
#[inline(always)]
fn sigmoid<S: Simd>(x: S) -> S {
    let x = x.min(S::splat(18.0)).max(S::splat(-18.0));
    let square = x.mul(x);
    let mut above = S::splat(4.370_31e-11);
    for term in [1.156_273_3e-7, 6.085_748_6e-5, 8.513_771e-3, 2.482_879_5e-1] {
        above = above.mul_add(square, S::splat(term));
    }
    let mut below = S::splat(6.102_474e-13);
    for term in [
        5.761_021_4e-9,
        6.291_068e-6,
        1.701_988_2e-3,
        1.168_176_6e-1,
        9.931_519e-1,
    ] {
        below = below.mul_add(square, S::splat(term));
    }
    let value = above.mul(x).div(below).add(S::splat(0.5));
    value.max(S::splat(0.0)).min(S::splat(1.0))
}

/// Tangente hiperbólica, con la aproximación racional de Eigen (MPL-2.0).
#[inline(always)]
fn tanh<S: Simd>(x: S) -> S {
    let x = x.min(S::splat(9.0)).max(S::splat(-9.0));
    let square = x.mul(x);
    let mut above = S::splat(-2.760_768_5e-16);
    for term in [
        2.000_188e-13,
        -8.604_672e-11,
        5.122_297_1e-8,
        1.485_722_4e-5,
        6.372_619_3e-4,
        4.893_524_6e-3,
    ] {
        above = above.mul_add(square, S::splat(term));
    }
    let mut below = S::splat(1.198_258_4e-6);
    for term in [1.185_347_1e-4, 2.268_434_6e-3, 4.893_525e-3] {
        below = below.mul_add(square, S::splat(term));
    }
    above.mul(x).div(below)
}

/// Canales de una banda, de ocho en ocho.
type Band = [[f32; LANES]; CHANNELS / LANES];

#[inline(always)]
fn bands(x: &[f32]) -> &[Band] {
    x.as_chunks().0.as_chunks().0
}

#[inline(always)]
fn bands_mut(x: &mut [f32]) -> &mut [Band] {
    x.as_chunks_mut().0.as_chunks_mut().0
}

/// Normalización de los canales de cada banda.
struct Norm {
    scale: Buffer,
    bias: Buffer,
}

impl Norm {
    fn load(tensors: &impl Tensors, name: &str) -> Result<Self, String> {
        Ok(Self {
            scale: buffer(tensors.full(&format!("{name}.weight"), &[CHANNELS])?),
            bias: buffer(tensors.full(&format!("{name}.bias"), &[CHANNELS])?),
        })
    }

    /// Normaliza cada banda de `x` y la suma a `into`.
    fn add(&self, kernel: Kernel, x: &[f32], into: &mut [f32]) {
        kernel.run(Normalize {
            layer: self,
            x,
            into,
        });
    }
}

struct Normalize<'a> {
    layer: &'a Norm,
    x: &'a [f32],
    into: &'a mut [f32],
}

impl Task for Normalize<'_> {
    #[inline(always)]
    fn run<S: Simd>(self) {
        let (scale, bias) = (&bands(&self.layer.scale)[0], &bands(&self.layer.bias)[0]);
        for (x, into) in bands(self.x).iter().zip(bands_mut(self.into)) {
            let mut total = S::splat(0.0);
            for x in x {
                total = total.add(S::load(x));
            }
            let mean = S::splat(total.sum() / CHANNELS as f32);
            let mut squares = S::splat(0.0);
            for x in x {
                let centered = S::load(x).sub(mean);
                squares = centered.mul_add(centered, squares);
            }
            let factor = S::splat(1.0 / (squares.sum() / CHANNELS as f32 + 1e-5).sqrt());
            for (group, into) in into.iter_mut().enumerate() {
                let value = S::load(&x[group]).sub(mean).mul(factor);
                let value = value.mul_add(S::load(&scale[group]), S::load(&bias[group]));
                S::load(into).add(value).store(into);
            }
        }
    }
}

/// Bloque doble: recorre las bandas de cada trama en los dos sentidos y después
/// el tiempo en cada banda.
struct DualPath {
    across: [Recurrent; 2],
    across_out: Dense,
    across_norm: Norm,
    along: Recurrent,
    along_out: Dense,
    along_norm: Norm,
}

impl DualPath {
    fn load(tensors: &impl Tensors, name: &str) -> Result<Self, String> {
        let across = format!("{name}.intra_gru");
        let dense = |part: &str, input| {
            let name = format!("{name}.{part}");
            Dense::load(tensors, &name, &[CHANNELS, input], true)
        };
        Ok(Self {
            across: [
                Recurrent::load(tensors, &across, "_l0", CHANNELS)?,
                Recurrent::load(tensors, &across, "_l0_reverse", CHANNELS)?,
            ],
            across_out: dense("fc_intra", 2 * CHANNELS)?,
            across_norm: Norm::load(tensors, &format!("{name}.ln_intra"))?,
            along: Recurrent::load(tensors, &format!("{name}.inter_gru.grucell"), "", CHANNELS)?,
            along_out: dense("fc_inter", CHANNELS)?,
            along_norm: Norm::load(tensors, &format!("{name}.ln_inter"))?,
        })
    }

    /// `x` son las bandas de cada trama, todas seguidas, y `state` la memoria de
    /// cada banda.
    fn apply(
        &self,
        kernel: Kernel,
        frames: usize,
        x: &mut [f32],
        state: &mut [f32],
        scratch: &mut Scratch,
    ) {
        let Scratch {
            gates, both, rows, ..
        } = scratch;
        let size = state.len();
        let bands = size / CHANNELS;
        for (direction, across) in self.across.iter().enumerate() {
            // El recorrido de cada trama es independiente: avanzan a la vez.
            let mut hidden = [0.0; BLOCK * CHANNELS];
            for step in 0..bands {
                let band = [step, bands - 1 - step][direction];
                across.step(
                    kernel,
                    frames,
                    &x[band * CHANNELS..],
                    size,
                    &mut hidden,
                    gates,
                );
                for (frame, hidden) in hidden.chunks_exact(CHANNELS).take(frames).enumerate() {
                    let at = (2 * (frame * bands + band) + direction) * CHANNELS;
                    both[at..at + CHANNELS].copy_from_slice(hidden);
                }
            }
        }
        for (x, both) in x
            .chunks_exact_mut(size)
            .zip(both.chunks_exact(2 * size))
            .take(frames)
        {
            self.across_out
                .apply(kernel, bands, both, 2 * CHANNELS, rows);
            self.across_norm.add(kernel, rows, x);
        }
        for x in x.chunks_exact_mut(size).take(frames) {
            for (x, state) in x
                .chunks(BLOCK * CHANNELS)
                .zip(state.chunks_mut(BLOCK * CHANNELS))
            {
                self.along
                    .step(kernel, x.len() / CHANNELS, x, CHANNELS, state, gates);
            }
            self.along_out.apply(kernel, bands, state, CHANNELS, rows);
            self.along_norm.add(kernel, rows, x);
        }
    }
}

/// Convolución de tres bandas dentro de cada canal. Con varios núcleos, sus
/// salidas se intercalan y multiplican las bandas.
struct Depthwise {
    kernels: Vec<Buffer>,
    stride: usize,
}

impl Depthwise {
    fn load(tensors: &impl Tensors, names: &[String], stride: usize) -> Result<Self, String> {
        let kernels = names.iter().map(|name| {
            let weights = tensors.full(&format!("{name}.weight"), &[CHANNELS, 1, 1, 3])?;
            Ok(by_channel(&weights, 3))
        });
        Ok(Self {
            kernels: kernels.collect::<Result<_, String>>()?,
            stride,
        })
    }

    fn apply(&self, kernel: Kernel, x: &[f32], out: &mut [f32]) {
        kernel.run(Convolve {
            layer: self,
            x,
            out,
        });
    }
}

struct Convolve<'a> {
    layer: &'a Depthwise,
    x: &'a [f32],
    out: &'a mut [f32],
}

impl Task for Convolve<'_> {
    #[inline(always)]
    fn run<S: Simd>(self) {
        let Depthwise { kernels, stride } = self.layer;
        let x = bands(self.x);
        for (band, out) in (0..x.len())
            .step_by(*stride)
            .zip(bands_mut(self.out).chunks_exact_mut(kernels.len()))
        {
            let [before, at, after] = around(x, band);
            for (kernel, out) in kernels.iter().zip(out) {
                let weights = bands(kernel);
                let (first, second, third) = (&weights[0], &weights[1], &weights[2]);
                for (group, out) in out.iter_mut().enumerate() {
                    let sum = S::load(&at[group]).mul(S::load(&second[group]));
                    let sum = S::load(&before[group]).mul_add(S::load(&first[group]), sum);
                    let sum = S::load(&after[group]).mul_add(S::load(&third[group]), sum);
                    sum.store(out);
                }
            }
        }
    }
}

/// La banda `band` y sus dos vecinas, que en los extremos son silencio.
#[inline(always)]
fn around(x: &[Band], band: usize) -> [&Band; 3] {
    let silent = &SILENT_BAND;
    [
        if band == 0 { silent } else { &x[band - 1] },
        &x[band],
        x.get(band + 1).unwrap_or(silent),
    ]
}

/// Pesos de un núcleo de `size` posiciones por canal, reordenados para leer
/// juntos todos los canales de cada posición.
fn by_channel(weights: &[f32], size: usize) -> Buffer {
    let channels = weights.len() / size;
    let mut kernel = Buffer::zeros(weights.len());
    for (channel, weights) in weights.chunks_exact(size).enumerate() {
        for (position, weight) in weights.iter().enumerate() {
            kernel[position * channels + channel] = *weight;
        }
    }
    kernel
}

fn buffer(values: Vec<f32>) -> Buffer {
    let mut buffer = Buffer::zeros(values.len());
    buffer.copy_from_slice(&values);
    buffer
}

/// Suma a `sums` los productos de dos vectores iguales, de un múltiplo de 32.
#[inline(always)]
fn accumulate<S: Simd>(sums: &mut [S; 4], x: &[[f32; LANES]], weights: &[[f32; LANES]]) {
    let (x, _) = x.as_chunks::<4>();
    let (weights, _) = weights.as_chunks::<4>();
    for (x, weights) in x.iter().zip(weights) {
        for ((sum, x), weights) in sums.iter_mut().zip(x).zip(weights) {
            *sum = S::load(x).mul_add(S::load(weights), *sum);
        }
    }
}

#[inline(always)]
fn total<S: Simd>(sums: [S; 4]) -> f32 {
    let [a, b, c, d] = sums;
    a.add(b).add(c.add(d)).sum()
}

/// Atajo del codificador al decodificador: escala cada canal, corta en cero y
/// suma.
struct Skip {
    scale: Buffer,
    bias: Buffer,
}

impl Skip {
    fn load(tensors: &impl Tensors, name: &str) -> Result<Self, String> {
        let scale = tensors.full(&format!("{name}.weight"), &[CHANNELS, 1, 1, 1])?;
        Ok(Self {
            scale: buffer(scale),
            bias: buffer(tensors.full(&format!("{name}.bias"), &[CHANNELS])?),
        })
    }

    fn add(&self, kernel: Kernel, x: &[f32], into: &mut [f32]) {
        kernel.run(AddSkip {
            layer: self,
            x,
            into,
        });
    }
}

struct AddSkip<'a> {
    layer: &'a Skip,
    x: &'a [f32],
    into: &'a mut [f32],
}

impl Task for AddSkip<'_> {
    #[inline(always)]
    fn run<S: Simd>(self) {
        let (scale, bias) = (&bands(&self.layer.scale)[0], &bands(&self.layer.bias)[0]);
        for (x, into) in bands(self.x).iter().zip(bands_mut(self.into)) {
            for (group, into) in into.iter_mut().enumerate() {
                let value =
                    S::load(&x[group]).mul_add(S::load(&scale[group]), S::load(&bias[group]));
                S::load(into).add(value.max(S::splat(0.0))).store(into);
            }
        }
    }
}

/// Paso del decodificador de la máscara: suma el atajo, multiplica las bandas y
/// mezcla los canales.
struct Up {
    skip: Skip,
    spread: Depthwise,
    mix: Dense,
}

/// Estima el filtro complejo a partir de cinco tramas de las bandas bajas.
struct FilterPath {
    /// Un núcleo por mitad de los canales, con cinco salidas cada uno.
    kernels: [Buffer; 2],
    mix: Vec<f32>,
    bias: Vec<f32>,
}

/// Coeficientes del filtro de cada banda baja: los de `filters`, acotados entre −1
/// y 1, más los que salen de sus cinco tramas.
struct EstimateFilters<'a> {
    path: &'a FilterPath,
    features: [&'a Buffer; TAPS],
    filters: &'a mut [f32],
}

impl Task for EstimateFilters<'_> {
    #[inline(always)]
    fn run<S: Simd>(self) {
        let FilterPath { kernels, mix, bias } = self.path;
        for value in self.filters.as_chunks_mut().0 {
            tanh(S::load(value)).store(value);
        }
        let features = self.features.map(|features| bands(features));
        let (filters, _) = self.filters.as_chunks_mut::<{ 2 * TAPS }>();
        for (band, filter) in filters.iter_mut().enumerate() {
            let mut parts = [0.0; 2 * TAPS];
            for (index, part) in parts.iter_mut().enumerate() {
                let (side, out) = (index / TAPS, index % TAPS);
                let half = CHANNELS / LANES / 2;
                let weights = &kernels[side].as_chunks().0[out * TAPS * half..][..TAPS * half];
                let mut sums = [S::splat(0.0); 4];
                for (x, weights) in features.iter().zip(weights.chunks_exact(half)) {
                    accumulate(&mut sums, &x[band][side * half..][..half], weights);
                }
                *part = total(sums);
            }
            for ((filter, weights), bias) in filter
                .iter_mut()
                .zip(mix.as_chunks::<{ 2 * TAPS }>().0)
                .zip(bias)
            {
                let mut value = *bias;
                for (part, weight) in parts.iter().zip(weights) {
                    value += part * weight;
                }
                *filter += value.max(0.0);
            }
        }
    }
}

/// Máscara de cada banda: una convolución de tres bandas que junta los canales.
struct EstimateMask<'a> {
    kernel: &'a Buffer,
    bias: f32,
    x: &'a [f32],
    mask: &'a mut [f32],
}

impl Task for EstimateMask<'_> {
    #[inline(always)]
    fn run<S: Simd>(self) {
        let (x, weights) = (bands(self.x), bands(self.kernel));
        for (band, mask) in self.mask.iter_mut().enumerate() {
            let mut sums = [S::splat(0.0); 4];
            for (x, weights) in around(x, band).iter().zip(weights) {
                accumulate(&mut sums, *x, weights);
            }
            *mask = self.bias + total(sums);
        }
        for mask in self.mask.as_chunks_mut().0 {
            sigmoid(S::load(mask)).store(mask);
        }
    }
}

/// Pesos de la red, listos para usar. No cambian: los comparten todas las
/// secuencias de audio.
pub struct Network {
    kernel: Kernel,
    band_deviation: Vec<f32>,
    band_mean: Vec<f32>,
    low_mean: Vec<f32>,
    band_in: Dense,
    band_down: [(Depthwise, Dense); 3],
    band_blocks: [DualPath; 2],
    low_in: [Dense; 2],
    low_mix: Dense,
    low_down: (Depthwise, Dense),
    low_blocks: [DualPath; 2],
    band_summary: Grouped,
    low_summary: Grouped,
    summary_in: Grouped,
    summary: Recurrent,
    summary_out: Grouped,
    mask_in: Grouped,
    mask: [Recurrent; 2],
    mask_out: Grouped,
    mask_bands: Grouped,
    mask_up: [Up; 3],
    mask_skip: Skip,
    mask_kernel: Buffer,
    mask_bias: f32,
    filter_in: Grouped,
    filter: [Recurrent; 2],
    filter_skip: Grouped,
    filter_out: Grouped,
    filter_path: FilterPath,
}

impl Network {
    pub fn load(kernel: Kernel, tensors: &impl Tensors) -> Result<Self, String> {
        let down = |name: &str, stride| -> Result<_, String> {
            Ok((
                Depthwise::load(tensors, &[format!("{name}.0")], stride)?,
                Dense::mix(tensors, &format!("{name}.1"))?,
            ))
        };
        let up = |index: usize, kernels: usize| -> Result<_, String> {
            let name = format!("erb_dec.convt{index}");
            let kernels: Vec<_> = (0..kernels)
                .map(|k| format!("{name}.0.convs.{k}"))
                .collect();
            Ok(Up {
                skip: Skip::load(tensors, &format!("erb_dec.conv{index}p.0"))?,
                spread: Depthwise::load(tensors, &kernels, 1)?,
                mix: Dense::mix(tensors, &format!("{name}.1"))?,
            })
        };
        let blocks = |name: &str| -> Result<_, String> {
            Ok([
                DualPath::load(tensors, &format!("enc.{name}.blocks.0"))?,
                DualPath::load(tensors, &format!("enc.{name}.blocks.1"))?,
            ])
        };
        let low_in = |part: usize| {
            let name = format!("enc.df_conv0.1.convs.{part}");
            Dense::load(tensors, &name, &[CHANNELS / 2, 1, 3, SPAN], false)
        };
        let recurrent =
            |name: &str| Recurrent::load(tensors, &format!("{name}.grucell"), "", HIDDEN);
        let grouped = |name: &str, shape| Grouped::load(tensors, name, shape);
        let filter_kernel = |part: usize| -> Result<_, String> {
            let name = format!("df_dec.df_convp.1.convs.{part}.weight");
            let shape = [TAPS, CHANNELS / 2, TAPS, 1];
            let weights = tensors.full(&name, &shape)?;
            let mut kernel = Buffer::zeros(weights.len());
            let size = weights.len() / TAPS;
            for (out, weights) in weights.chunks_exact(size).enumerate() {
                kernel[out * size..][..size].copy_from_slice(&by_channel(weights, TAPS));
            }
            Ok(kernel)
        };
        Ok(Self {
            kernel,
            band_deviation: tensors.full("erb_norm.std", &[NB_BINS])?,
            band_mean: tensors.full("erb_norm.init", &[NB_BINS])?,
            low_mean: tensors.full("spec_norm.init", &[LOW])?,
            band_in: Dense::load(tensors, "enc.erb_conv0.1", &[CHANNELS, 1, 3, SPAN], true)?,
            band_down: [
                down("enc.erb_conv1", 3)?,
                down("enc.erb_conv2", 2)?,
                down("enc.erb_conv3", 2)?,
            ],
            band_blocks: blocks("dprnn_erb")?,
            low_in: [low_in(0)?, low_in(1)?],
            low_mix: Dense::mix(tensors, "enc.df_conv0.2")?,
            low_down: down("enc.df_conv1", 2)?,
            low_blocks: blocks("dprnn_df")?,
            band_summary: grouped("enc.erb_fc_emb.0", [32, 80, 16])?,
            low_summary: grouped("enc.df_fc_emb.0", [32, 96, 16])?,
            summary_in: grouped("enc.emb_gru.linear_in.0", [16, 64, 16])?,
            summary: recurrent("enc.emb_gru.gru.0")?,
            summary_out: grouped("enc.emb_gru.linear_out.0", [16, 16, 32])?,
            mask_in: grouped("erb_dec.emb_gru.linear_in.0", [16, 32, 16])?,
            mask: [
                recurrent("erb_dec.emb_gru.gru.0")?,
                recurrent("erb_dec.emb_gru.gru.1")?,
            ],
            mask_out: grouped("erb_dec.emb_gru.linear_out.0", [16, 16, 32])?,
            mask_bands: grouped("erb_dec.erb_fc_emb.0", [32, 16, 80])?,
            mask_up: [up(3, 2)?, up(2, 2)?, up(1, 3)?],
            mask_skip: Skip::load(tensors, "erb_dec.conv0p.0")?,
            mask_kernel: by_channel(
                &tensors.full("erb_dec.conv0_out.0.weight", &[1, CHANNELS, 1, 3])?,
                3,
            ),
            mask_bias: tensors.full("erb_dec.conv0_out.0.bias", &[1])?[0],
            filter_in: grouped("df_dec.df_gru.linear_in.0", [8, 64, 32])?,
            filter: [
                recurrent("df_dec.df_gru.gru.0")?,
                recurrent("df_dec.df_gru.gru.1")?,
            ],
            filter_skip: grouped("df_dec.df_skip", [16, 32, 16])?,
            filter_out: grouped("df_dec.df_out.0", [16, 16, 60])?,
            filter_path: FilterPath {
                kernels: [filter_kernel(0)?, filter_kernel(1)?],
                mix: tensors.full("df_dec.df_convp.2.weight", &[2 * TAPS, 2 * TAPS, 1, 1])?,
                bias: tensors.full("df_dec.df_convp.2.bias", &[2 * TAPS])?,
            },
        })
    }
}

/// Red con la memoria de una sola secuencia de audio.
pub struct DpdfNet {
    network: Arc<Network>,
    memory: Memory,
    frames: Vec<Frame>,
    block: Block,
    scratch: Scratch,
}

/// Lo que la red recuerda de una trama a la siguiente. Las memorias de varias
/// tramas son circulares: `seen` dice dónde cae cada una.
struct Memory {
    seen: usize,
    band_mean: Vec<f32>,
    low_mean: Vec<f32>,
    /// Entradas normalizadas, con un cero a cada lado.
    bands: Vec<[f32; BANDS + 2]>,
    low: Vec<[[f32; LOW + 2]; 2]>,
    band_blocks: [Buffer; 2],
    low_blocks: [Buffer; 2],
    summary: Buffer,
    mask: [Buffer; 2],
    filter: [Buffer; 2],
    low_features: Vec<Buffer>,
    spectra: Vec<[Complex32; NB_BINS]>,
    masked: Vec<[Complex32; NB_BINS]>,
    filters: Vec<Buffer>,
}

/// Lo que el codificador de una trama deja para sus decodificadores.
struct Frame {
    bands: [Buffer; 4],
    low: Buffer,
}

/// Lo que recorre las capas recurrentes: todas las tramas del bloque seguidas.
struct Block {
    bands: Buffer,
    low: Buffer,
    summary: Buffer,
    x: Buffer,
    mask: Buffer,
    filter: Buffer,
}

struct Scratch {
    gates: Buffer,
    both: Buffer,
    rows: Buffer,
    a: Buffer,
    b: Buffer,
}

/// Bandas a la salida de cada paso del codificador de la máscara.
const BAND_STEPS: [usize; 4] = [BANDS, BANDS / 3, BANDS / 6, MASK_BANDS];

impl DpdfNet {
    pub fn new(network: Arc<Network>) -> Self {
        let pair = |len| [Buffer::zeros(len), Buffer::zeros(len)];
        let memory = Memory {
            seen: 0,
            band_mean: network.band_mean.clone(),
            low_mean: network.low_mean.clone(),
            bands: vec![[0.0; BANDS + 2]; SPAN],
            low: vec![[[0.0; LOW + 2]; 2]; SPAN],
            band_blocks: pair(MASK_BANDS * CHANNELS),
            low_blocks: pair(LOW_BANDS * CHANNELS),
            summary: Buffer::zeros(HIDDEN),
            mask: pair(HIDDEN),
            filter: pair(HIDDEN),
            low_features: (0..TAPS).map(|_| Buffer::zeros(LOW * CHANNELS)).collect(),
            spectra: vec![[Complex32::default(); NB_BINS]; SPAN],
            masked: vec![[Complex32::default(); NB_BINS]; TAPS],
            filters: (0..SPAN).map(|_| Buffer::zeros(LOW * 2 * TAPS)).collect(),
        };
        let frame = || Frame {
            bands: BAND_STEPS.map(|bands| Buffer::zeros(bands * CHANNELS)),
            low: Buffer::zeros(LOW * CHANNELS),
        };
        Self {
            network,
            memory,
            frames: (0..BLOCK).map(|_| frame()).collect(),
            block: Block {
                bands: Buffer::zeros(BLOCK * MASK_BANDS * CHANNELS),
                low: Buffer::zeros(BLOCK * LOW_BANDS * CHANNELS),
                summary: Buffer::zeros(BLOCK * SUMMARY),
                x: Buffer::zeros(BLOCK * HIDDEN),
                mask: Buffer::zeros(BLOCK * HIDDEN),
                filter: Buffer::zeros(BLOCK * HIDDEN),
            },
            scratch: Scratch {
                gates: Buffer::zeros(2 * BLOCK * 3 * HIDDEN),
                both: Buffer::zeros(BLOCK * LOW_BANDS * 2 * CHANNELS),
                rows: Buffer::zeros(LOW_BANDS * CHANNELS),
                a: Buffer::zeros(BANDS * CHANNELS),
                b: Buffer::zeros(BANDS * CHANNELS),
            },
        }
    }

    /// Limpia en el sitio las tramas siguientes, [`BLOCK`] como máximo, de
    /// [`NB_BINS`] frecuencias cada una. Cuántas llegan juntas no cambia el
    /// resultado.
    pub fn process(&mut self, spectra: &mut [Complex32]) {
        let Self {
            network,
            memory,
            frames,
            block,
            scratch,
        } = self;
        let count = spectra.len() / NB_BINS;
        for (index, spectrum) in spectra.chunks_exact_mut(NB_BINS).enumerate() {
            let tick = memory.seen + index;
            network.encode(tick, spectrum, memory, &mut frames[index], scratch);
            let (low, bands) = (LOW_BANDS * CHANNELS, MASK_BANDS * CHANNELS);
            block.low[index * low..][..low].copy_from_slice(&scratch.b[..low]);
            block.bands[index * bands..][..bands].copy_from_slice(&frames[index].bands[3]);
        }
        network.recur(count, memory, block, scratch);
        for (index, spectrum) in spectra.chunks_exact_mut(NB_BINS).enumerate() {
            let tick = memory.seen + index;
            network.decode(
                tick,
                index,
                spectrum,
                memory,
                &frames[index],
                block,
                scratch,
            );
        }
        memory.seen += count;
    }
}

/// Posición de la trama que llegó `ago` tramas antes que `tick` en una memoria
/// circular de `size`.
fn slot(tick: usize, ago: usize, size: usize) -> usize {
    (tick + size - ago) % size
}

impl Network {
    /// Normaliza una trama y calcula lo que alimenta a las capas recurrentes: las
    /// bandas de la máscara quedan en `frame` y las bajas en `scratch.b`.
    fn encode(
        &self,
        tick: usize,
        spectrum: &mut [Complex32],
        memory: &mut Memory,
        frame: &mut Frame,
        scratch: &mut Scratch,
    ) {
        let kernel = self.kernel;
        let Scratch { a, b, .. } = scratch;
        let now = tick % SPAN;
        for bin in spectrum.iter_mut() {
            *bin *= 1.0 / SCALE;
        }
        for (band, bin) in spectrum.iter().enumerate() {
            let level = (bin.norm_sqr().sqrt() + 1e-10).ln() / std::f32::consts::LN_10 * 10.0;
            let mean = &mut memory.band_mean[band];
            *mean = *mean * (1.0 - MEAN_UPDATE) + level * MEAN_UPDATE;
            if band < BANDS {
                memory.bands[now][band + 1] = (level - *mean) / self.band_deviation[band];
            }
        }
        for (band, bin) in spectrum[..LOW].iter().enumerate() {
            let mean = &mut memory.low_mean[band];
            *mean = *mean * (1.0 - MEAN_UPDATE) + bin.norm_sqr().sqrt() * MEAN_UPDATE;
            let level = (*mean + 1e-12).sqrt();
            memory.low[now][0][band + 1] = bin.re / level;
            memory.low[now][1][band + 1] = bin.im / level;
        }

        // Tres tramas por tres bandas, de la más antigua a la actual.
        let past = [2, 1, 0].map(|ago| slot(tick, ago, SPAN));
        for (band, x) in a.chunks_exact_mut(3 * SPAN).take(BANDS).enumerate() {
            for (x, past) in x.chunks_exact_mut(3).zip(past) {
                x.copy_from_slice(&memory.bands[past][band..band + 3]);
            }
        }
        let [first, rest @ ..] = &mut frame.bands;
        self.band_in.apply(kernel, BANDS, a, 3 * SPAN, first);
        kernel.run(Rectify(first));
        let mut previous = first;
        for ((convolve, mix), out) in self.band_down.iter().zip(rest) {
            convolve.apply(kernel, previous, a);
            mix.apply(kernel, out.len() / CHANNELS, a, CHANNELS, out);
            kernel.run(Rectify(out));
            previous = out;
        }

        for band in 0..LOW {
            for (part, low_in) in self.low_in.iter().enumerate() {
                let mut x = [0.0; 3 * SPAN];
                for (x, past) in x.chunks_exact_mut(3).zip(past) {
                    x.copy_from_slice(&memory.low[past][part][band..band + 3]);
                }
                let out = &mut a[band * CHANNELS + part * CHANNELS / 2..];
                low_in.apply(kernel, 1, &x, 0, out);
            }
        }
        self.low_mix.apply(kernel, LOW, a, CHANNELS, &mut frame.low);
        kernel.run(Rectify(&mut frame.low));
        let (convolve, mix) = &self.low_down;
        convolve.apply(kernel, &frame.low, a);
        mix.apply(kernel, LOW_BANDS, a, CHANNELS, b);
        kernel.run(Rectify(&mut b[..LOW_BANDS * CHANNELS]));
    }

    /// Pasa todas las tramas del bloque por las capas recurrentes.
    fn recur(&self, frames: usize, memory: &mut Memory, block: &mut Block, scratch: &mut Scratch) {
        let kernel = self.kernel;
        for (layer, state) in self.band_blocks.iter().zip(&mut memory.band_blocks) {
            layer.apply(kernel, frames, &mut block.bands, state, scratch);
        }
        for (layer, state) in self.low_blocks.iter().zip(&mut memory.low_blocks) {
            layer.apply(kernel, frames, &mut block.low, state, scratch);
        }
        let gates = &mut scratch.gates;
        for ((bands, low), x) in block
            .bands
            .chunks_exact(MASK_BANDS * CHANNELS)
            .zip(block.low.chunks_exact(LOW_BANDS * CHANNELS))
            .zip(block.x.chunks_exact_mut(HIDDEN))
            .take(frames)
        {
            let mut joined = [0.0; 2 * SUMMARY];
            let (from_bands, from_low) = joined.split_at_mut(SUMMARY);
            self.band_summary.apply_rectified(kernel, bands, from_bands);
            self.low_summary.apply_rectified(kernel, low, from_low);
            self.summary_in.apply_rectified(kernel, &joined, x);
        }
        self.summary.sequence(
            kernel,
            frames,
            &block.x,
            &mut memory.summary,
            &mut block.mask,
            gates,
        );
        for ((from, summary), x) in block
            .mask
            .chunks_exact(HIDDEN)
            .zip(block.summary.chunks_exact_mut(SUMMARY))
            .zip(block.x.chunks_exact_mut(HIDDEN))
            .take(frames)
        {
            self.summary_out.apply_rectified(kernel, from, summary);
            self.mask_in.apply_rectified(kernel, summary, x);
        }
        let [first, second] = &self.mask;
        let [first_state, second_state] = &mut memory.mask;
        first.sequence(
            kernel,
            frames,
            &block.x,
            first_state,
            &mut block.filter,
            gates,
        );
        second.sequence(
            kernel,
            frames,
            &block.filter,
            second_state,
            &mut block.mask,
            gates,
        );
        for (summary, x) in block
            .summary
            .chunks_exact(SUMMARY)
            .zip(block.filter.chunks_exact_mut(HIDDEN))
            .take(frames)
        {
            self.filter_in.apply_rectified(kernel, summary, x);
        }
        let [first, second] = &self.filter;
        let [first_state, second_state] = &mut memory.filter;
        first.sequence(
            kernel,
            frames,
            &block.filter,
            first_state,
            &mut block.x,
            gates,
        );
        second.sequence(
            kernel,
            frames,
            &block.x,
            second_state,
            &mut block.filter,
            gates,
        );
    }

    /// Pasa de las capas recurrentes al espectro limpio de una trama.
    #[allow(clippy::too_many_arguments)]
    fn decode(
        &self,
        tick: usize,
        index: usize,
        spectrum: &mut [Complex32],
        memory: &mut Memory,
        frame: &Frame,
        block: &Block,
        scratch: &mut Scratch,
    ) {
        let kernel = self.kernel;
        let Scratch { a, b, .. } = scratch;

        // Máscara de todas las frecuencias.
        let mut x = [0.0; SUMMARY];
        let from = &block.mask[index * HIDDEN..][..HIDDEN];
        self.mask_out.apply_rectified(kernel, from, &mut x);
        let mut size = MASK_BANDS * CHANNELS;
        self.mask_bands.apply_rectified(kernel, &x, &mut a[..size]);
        for (up, features) in self.mask_up.iter().zip(frame.bands.iter().rev()) {
            up.skip.add(kernel, features, &mut a[..size]);
            up.spread.apply(kernel, &a[..size], b);
            size *= up.spread.kernels.len();
            up.mix.apply(kernel, size / CHANNELS, b, CHANNELS, a);
            kernel.run(Rectify(&mut a[..size]));
        }
        self.mask_skip.add(kernel, &frame.bands[0], a);
        let mut mask = [0.0; NB_BINS];
        kernel.run(EstimateMask {
            kernel: &self.mask_kernel,
            bias: self.mask_bias,
            x: a,
            mask: &mut mask[..BANDS],
        });
        mask[BANDS] = mask[BANDS - 2];

        // Filtro complejo de las frecuencias bajas.
        let mut x = [0.0; HIDDEN];
        let summary = &block.summary[index * SUMMARY..][..SUMMARY];
        self.filter_skip.apply(kernel, summary, &mut x);
        for (x, filter) in x.iter_mut().zip(&block.filter[index * HIDDEN..]) {
            *x += filter;
        }
        let filters = &mut memory.filters[tick % SPAN];
        self.filter_out.apply(kernel, &x, filters);
        memory.low_features[tick % TAPS].copy_from_slice(&frame.low);
        let past = [4, 3, 2, 1, 0].map(|ago| slot(tick, ago, TAPS));
        kernel.run(EstimateFilters {
            path: &self.filter_path,
            features: past.map(|past| &memory.low_features[past]),
            filters,
        });

        // La máscara es para la trama de hace dos, y el filtro abarca cinco tramas
        // ya enmascaradas.
        memory.spectra[tick % SPAN].copy_from_slice(spectrum);
        let delayed = &memory.spectra[slot(tick, 2, SPAN)];
        for ((masked, bin), mask) in memory.masked[tick % TAPS].iter_mut().zip(delayed).zip(mask) {
            *masked = bin * mask;
        }
        let (low, high) = spectrum.split_at_mut(LOW);
        let filters = &memory.filters[slot(tick, 2, SPAN)];
        for (band, (bin, filter)) in low
            .iter_mut()
            .zip(filters.chunks_exact(2 * TAPS))
            .enumerate()
        {
            let mut sum = Complex32::default();
            for (past, weight) in past.iter().zip(filter.chunks_exact(2)) {
                sum += memory.masked[*past][band] * Complex32::new(weight[0], weight[1]);
            }
            *bin = sum * SCALE;
        }
        let masked = &memory.masked[slot(tick, 2, TAPS)][LOW..];
        for (bin, masked) in high.iter_mut().zip(masked) {
            *bin = masked * SCALE;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::df::simd::tests::available;

    /// Números repetibles entre −1 y 1.
    struct Random(u32);

    impl Random {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
        }
    }

    /// Pesos inventados: con ellos la red no limpia, pero hace las mismas cuentas
    /// que con los de verdad, sin necesitar el modelo.
    struct Generated;

    impl Generated {
        fn random(name: &str) -> Random {
            Random(name.bytes().fold(1, |seed: u32, byte| {
                seed.wrapping_mul(31).wrapping_add(u32::from(byte))
            }))
        }
    }

    impl Tensors for Generated {
        /// Entre 0,016 y 0,25, con cualquier signo.
        fn half(&self, name: &str, shape: &[usize]) -> Result<Vec<u16>, String> {
            let mut random = Self::random(name);
            let size = shape.iter().product();
            Ok((0..size)
                .map(|_| {
                    let sign = if random.next() < 0.0 { 0x8000 } else { 0 };
                    sign | (0x2400 + (random.next() * 2_047.0) as i16) as u16
                })
                .collect())
        }

        fn full(&self, name: &str, shape: &[usize]) -> Result<Vec<f32>, String> {
            let mut random = Self::random(name);
            let size = shape.iter().product();
            let offset = match name {
                // La desviación de cada banda divide: no puede acercarse a cero.
                "erb_norm.std" => 10.0,
                // De la amplitud media se saca la raíz: no puede ser negativa.
                "spec_norm.init" => 0.5,
                _ => 0.0,
            };
            Ok((0..size).map(|_| random.next() * 0.3 + offset).collect())
        }
    }

    /// Limpia unas tramas de ruido, de `block` en `block`.
    fn run(kernel: Kernel, block: usize) -> Vec<Complex32> {
        let mut net = DpdfNet::new(Arc::new(Network::load(kernel, &Generated).unwrap()));
        let mut random = Random(7);
        let mut spectra: Vec<_> = (0..(2 * BLOCK + 3) * NB_BINS)
            .map(|_| Complex32::new(random.next(), random.next()) * 20.0)
            .collect();
        for block in spectra.chunks_mut(block * NB_BINS) {
            net.process(block);
        }
        spectra
    }

    #[test]
    fn every_kernel_agrees_within_rounding() {
        let kernels = available();
        let reference = run(Kernel::Portable, BLOCK);
        let energy: f32 = reference.iter().map(|bin| bin.norm_sqr()).sum();
        assert!(energy.is_finite() && energy > 1.0, "energía {energy}");
        for kernel in kernels {
            let error: f32 = run(kernel, BLOCK)
                .iter()
                .zip(&reference)
                .map(|(got, want)| (got - want).norm_sqr())
                .sum();
            let parity = 10.0 * (energy / error).log10();
            assert!(parity >= 60.0, "{kernel:?}: {parity:.1} dB");
        }
    }

    #[test]
    fn block_size_does_not_change_the_result() {
        for kernel in available() {
            let whole = run(kernel, BLOCK);
            for block in [1, 4] {
                assert!(
                    run(kernel, block) == whole,
                    "{kernel:?}, de {block} en {block}"
                );
            }
        }
    }
}
