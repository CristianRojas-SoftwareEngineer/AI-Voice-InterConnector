// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Cálculo puro de la tabla de descargas: anchos, celdas, marco y variante
//! compacta. No escribe ni lee el reloj: el fotograma es función de las filas
//! y del ancho disponible, de modo que se prueba con valores fijos.
//!
//! Toda medida es `chars().count()`: los glifos de la tabla y los símbolos de
//! estado ocupan un solo carácter, así que caracteres = columnas.

use std::time::Duration;

use crate::fmt;

/// Altura máxima, en renglones, que puede ocupar la tabla o el compacto.
pub(crate) const HEIGHT_LIMIT: usize = 20;

/// Parte fija del compacto con un solo dígito de `N`: índice `n/N` (3), cuatro
/// campos de ancho máximo (5 + 10 + 11 + 19) y seis separadores; excluye el nombre.
const COMPACT_FIXED: usize = 55;

/// Mínimo de caracteres que conserva el nombre recortado en el compacto.
const COMPACT_MIN_NAME: usize = 10;

/// Anchos mínimos de las columnas con cabecera fija: `ESTADO`, `PROGRESO`,
/// `VELOCIDAD`, `TIEMPO` y `DESCARGA`. Son el mayor entre la cabecera y el
/// contenido más largo que producen los formateadores.
const FIXED_WIDTHS: [usize; 5] = [6, 8, 10, 11, 19];

const HEADERS: [&str; 7] = [
    "N°",
    "MODELO",
    "ESTADO",
    "PROGRESO",
    "VELOCIDAD",
    "TIEMPO",
    "DESCARGA",
];

/// Celda vacía.
const EMPTY: &str = "—";

/// Muestra de una descarga, tal como la mide la provisión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DownloadSample {
    pub completed: u64,
    pub total: u64,
    pub speed: u64,
    pub elapsed: Duration,
}

/// Modelo de una fila, con el tamaño que se espera descargar.
#[derive(Debug, Clone, Copy)]
pub struct DownloadModel<'a> {
    pub name: &'a str,
    /// Tamaño aproximado esperado, ya resuelto por el llamador.
    pub expected_bytes: Option<u64>,
}

/// Forma en que se dibuja la tabla de descargas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockMode {
    Table,
    Compact,
    Lines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowState {
    Pending,
    Active,
    Done,
    Failed,
}

#[derive(Debug, Clone)]
struct DownloadRow {
    name: String,
    /// Número de la fila en el recorrido (`n` de `n/N`).
    number: usize,
    expected_bytes: Option<u64>,
    sample: Option<DownloadSample>,
    state: RowState,
}

/// Filas de la descarga con su estado y la marca de contenido sin pintar.
#[derive(Debug, Clone)]
pub(crate) struct DownloadBlock {
    rows: Vec<DownloadRow>,
    /// Total de etapas del recorrido (`N` de `n/N`).
    total: usize,
    dirty: bool,
    /// El fotograma final ya quedó escrito en pantalla: no se vuelve a pintar.
    frozen: bool,
    /// El bloque ya se escribió al menos una vez en pantalla.
    introduced: bool,
    /// La última vez que se escribió fue como tabla con marco.
    table: bool,
}

impl DownloadBlock {
    /// Una fila pendiente por modelo, en el orden recibido, numeradas de 1 a `N`
    /// con `N` el número de modelos.
    pub(crate) fn new(models: &[DownloadModel<'_>]) -> Self {
        let rows: Vec<DownloadRow> = models
            .iter()
            .enumerate()
            .map(|(index, model)| DownloadRow {
                name: model.name.to_string(),
                number: index + 1,
                expected_bytes: model.expected_bytes,
                sample: None,
                state: RowState::Pending,
            })
            .collect();
        Self {
            total: rows.len(),
            rows,
            dirty: true,
            frozen: false,
            introduced: false,
            table: false,
        }
    }

    /// Anota que el bloque se escribe en pantalla, como tabla con marco o no.
    /// Devuelve `true` la primera vez, que es cuando se separa del texto que lo
    /// precede con una línea en blanco.
    pub(crate) fn introduce(&mut self, table: bool) -> bool {
        let first = !self.introduced;
        self.introduced = true;
        self.table = table;
        first
    }

    /// `true` si el bloque quedó en pantalla como tabla con marco.
    pub(crate) fn is_table(&self) -> bool {
        self.table
    }

    /// Numera las filas como el recorrido declarado: `numbers[i]` es el número de
    /// la fila `i` y `total` el de etapas del recorrido. Con una cantidad de
    /// números distinta de la de filas conserva la numeración propia.
    pub(crate) fn numbered(mut self, numbers: &[usize], total: usize) -> Self {
        if numbers.len() == self.rows.len() {
            for (row, number) in self.rows.iter_mut().zip(numbers) {
                row.number = *number;
            }
            self.total = total;
        }
        self
    }

    /// `true` si `name` es una fila de la tabla.
    pub(crate) fn contains(&self, name: &str) -> bool {
        self.rows.iter().any(|row| row.name == name)
    }

    /// Cierra la fila `name` como terminada conservando su última muestra.
    /// Devuelve `true` si estaba pendiente o en curso y cambió.
    pub(crate) fn close_row(&mut self, name: &str) -> bool {
        let Some(row) = self.rows.iter_mut().find(|row| {
            row.name == name && matches!(row.state, RowState::Pending | RowState::Active)
        }) else {
            return false;
        };
        row.state = RowState::Done;
        self.dirty = true;
        true
    }

    /// `true` si el contenido cambió desde el último fotograma pintado.
    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Registra que el contenido actual ya está en pantalla.
    pub(crate) fn mark_painted(&mut self) {
        self.dirty = false;
    }

    /// Registra que el fotograma final quedó escrito en pantalla.
    pub(crate) fn freeze(&mut self) {
        self.frozen = true;
        self.dirty = false;
    }

    /// `true` si el fotograma final ya quedó escrito en pantalla.
    pub(crate) fn is_frozen(&self) -> bool {
        self.frozen
    }

    /// Registra la muestra de una fila y la deja en curso. Devuelve `true` si
    /// el contenido cambió (y marca la tabla como sucia). Una fila terminada o
    /// fallida no se modifica.
    pub(crate) fn set_sample(&mut self, name: &str, sample: DownloadSample) -> bool {
        let Some(row) = self.rows.iter_mut().find(|row| row.name == name) else {
            return false;
        };
        if matches!(row.state, RowState::Done | RowState::Failed) {
            return false;
        }
        let changed = row.state != RowState::Active || row.sample != Some(sample);
        row.state = RowState::Active;
        row.sample = Some(sample);
        self.dirty |= changed;
        changed
    }

    /// Cierra la fila con su muestra final.
    pub(crate) fn settle(&mut self, name: &str, sample: DownloadSample) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.name == name) {
            row.state = RowState::Done;
            row.sample = Some(sample);
            self.dirty = true;
        }
    }

    /// Marca la fila como fallida conservando su última muestra.
    pub(crate) fn fail(&mut self, name: &str) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.name == name) {
            row.state = RowState::Failed;
            self.dirty = true;
        }
    }

    /// `true` si `name` es la última fila de la tabla.
    pub(crate) fn is_last(&self, name: &str) -> bool {
        self.rows.last().is_some_and(|row| row.name == name)
    }

    /// Ancho de la columna del modelo: el nombre más largo, con mínimo 6.
    pub(crate) fn name_width(&self) -> usize {
        self.rows
            .iter()
            .map(|row| row.name.chars().count())
            .max()
            .unwrap_or(0)
            .max(HEADERS[1].chars().count())
    }

    /// Ancho del compacto en el peor caso de los formateadores, con el nombre
    /// más largo entero.
    pub(crate) fn compact_width(&self) -> usize {
        self.compact_fixed() + self.name_width()
    }

    /// Ancho mínimo con el que aún cabe el compacto: la parte fija, un
    /// separador y el nombre recortado a su mínimo.
    pub(crate) fn compact_min_width(&self) -> usize {
        self.compact_fixed() + 1 + COMPACT_MIN_NAME
    }

    /// Parte fija del compacto: crece con los dígitos de `N` porque el índice
    /// `n/N` los repite.
    fn compact_fixed(&self) -> usize {
        COMPACT_FIXED + self.index_width() - 3
    }

    /// Ancho del índice `n/N`.
    fn index_width(&self) -> usize {
        2 * digits(self.total) + 1
    }

    /// Anchos de las siete columnas de la tabla.
    fn widths(&self) -> [usize; 7] {
        let [state, progress, speed, time, download] = FIXED_WIDTHS;
        [
            self.index_width().max(HEADERS[0].chars().count()),
            self.name_width(),
            state,
            progress,
            speed,
            time,
            download,
        ]
    }

    /// Ancho de cada línea de la tabla: ocho bordes, catorce de relleno y las
    /// siete columnas.
    fn table_width(&self) -> usize {
        8 + 14 + self.widths().iter().sum::<usize>()
    }
}

/// Elige la forma según el ancho disponible (ya descontada la sangría) y la
/// altura. La tabla exige una columna libre para no provocar el ajuste
/// automático del terminal.
pub(crate) fn select_mode(block: &DownloadBlock, available: usize) -> BlockMode {
    let n = block.rows.len();
    if n + 4 <= HEIGHT_LIMIT && block.table_width() < available {
        BlockMode::Table
    } else if n <= HEIGHT_LIMIT && block.compact_min_width() <= available {
        BlockMode::Compact
    } else {
        BlockMode::Lines
    }
}

/// Líneas del fotograma, o `None` en modo `Lines`. Ninguna línea supera
/// `available`.
pub(crate) fn frame(block: &DownloadBlock, available: usize) -> Option<Vec<String>> {
    match select_mode(block, available) {
        BlockMode::Table => Some(table_frame(block)),
        BlockMode::Compact => Some(compact_frame(block, available)),
        BlockMode::Lines => None,
    }
}

#[derive(Debug, Clone, Copy)]
enum Align {
    Left,
    Center,
}

/// Rellena `text` hasta `width` caracteres. Al centrar, el espacio sobrante
/// impar va a la derecha. Un texto más ancho que `width` queda intacto.
fn cell(text: &str, width: usize, align: Align) -> String {
    let len = text.chars().count();
    let free = width.saturating_sub(len);
    let left = match align {
        Align::Left => 0,
        Align::Center => free / 2,
    };
    format!("{}{text}{}", " ".repeat(left), " ".repeat(free - left))
}

/// Línea horizontal del marco: cada tramo cubre la columna y su relleno.
fn rule(left: char, mid: char, right: char, widths: &[usize]) -> String {
    let spans: Vec<String> = widths.iter().map(|width| "─".repeat(width + 2)).collect();
    format!("{left}{}{right}", spans.join(&mid.to_string()))
}

/// Línea de celdas ya alineadas, con borde vertical en los extremos y entre ellas.
fn border_row(cells: &[String]) -> String {
    let padded: Vec<String> = cells.iter().map(|cell| format!(" {cell} ")).collect();
    format!("│{}│", padded.join("│"))
}

/// Alineación de una columna, la misma en la cabecera y en el cuerpo: `MODELO`
/// a la izquierda y el resto centrado.
fn column_align(column: usize) -> Align {
    if column == 1 {
        Align::Left
    } else {
        Align::Center
    }
}

fn table_frame(block: &DownloadBlock) -> Vec<String> {
    let widths = block.widths();
    let header: Vec<String> = HEADERS
        .iter()
        .zip(widths)
        .enumerate()
        .map(|(column, (text, width))| cell(text, width, column_align(column)))
        .collect();
    let mut lines = vec![
        rule('╭', '┬', '╮', &widths),
        border_row(&header),
        rule('├', '┼', '┤', &widths),
    ];
    for row in &block.rows {
        let texts = [
            format!("{}/{}", row.number, block.total),
            row.name.clone(),
            state_cell(row),
            progress_cell(row),
            speed_cell(row),
            time_cell(row),
            download_cell(row),
        ];
        let cells: Vec<String> = texts
            .iter()
            .zip(widths)
            .enumerate()
            .map(|(column, (text, width))| cell(text, width, column_align(column)))
            .collect();
        lines.push(border_row(&cells));
    }
    lines.push(rule('╰', '┴', '╯', &widths));
    lines
}

fn compact_frame(block: &DownloadBlock, available: usize) -> Vec<String> {
    // Con el peor caso fuera de `available`, solo se recorta el nombre; el
    // hueco deja una columna libre.
    let gap = (block.compact_width() >= available)
        .then(|| available.saturating_sub(1 + block.compact_fixed()));
    block
        .rows
        .iter()
        .map(|row| {
            let name = match gap {
                Some(gap) if row.name.chars().count() > gap => {
                    let kept: String = row.name.chars().take(gap - 1).collect();
                    format!("{kept}…")
                }
                _ => row.name.clone(),
            };
            [
                format!("{}/{}", row.number, block.total),
                name,
                state_cell(row),
                progress_cell(row),
                speed_cell(row),
                time_cell(row),
                download_cell(row),
            ]
            .join(" ")
        })
        .collect()
}

fn state_cell(row: &DownloadRow) -> String {
    match row.state {
        RowState::Pending => "-",
        RowState::Active => "…",
        RowState::Done => "✓",
        RowState::Failed => "✗",
    }
    .to_string()
}

fn progress_cell(row: &DownloadRow) -> String {
    let sample = row.sample.unwrap_or_default();
    match row.state {
        RowState::Done => "100 %".to_string(),
        RowState::Active if sample.total > 0 => {
            let percent = (u128::from(sample.completed) * 100 / u128::from(sample.total)).min(100);
            format!("{percent} %")
        }
        _ => EMPTY.to_string(),
    }
}

fn speed_cell(row: &DownloadRow) -> String {
    let speed = row.sample.unwrap_or_default().speed;
    if row.state == RowState::Pending || speed == 0 {
        EMPTY.to_string()
    } else {
        format!("{}/s", fmt::bytes(speed))
    }
}

fn time_cell(row: &DownloadRow) -> String {
    match (row.state, row.sample) {
        (RowState::Pending, _) | (_, None) => EMPTY.to_string(),
        (_, Some(sample)) => fmt::duration(sample.elapsed),
    }
}

fn download_cell(row: &DownloadRow) -> String {
    let sample = row.sample.unwrap_or_default();
    match row.state {
        RowState::Pending => match row.expected_bytes {
            Some(expected) => format!("{EMPTY} / {}", fmt::bytes(expected)),
            None => EMPTY.to_string(),
        },
        RowState::Active if sample.total > 0 => {
            format!(
                "{} / {}",
                fmt::bytes(sample.completed),
                fmt::bytes(sample.total)
            )
        }
        RowState::Active | RowState::Done | RowState::Failed => fmt::bytes(sample.completed),
    }
}

/// Cantidad de dígitos decimales de `n` (al menos uno).
fn digits(n: usize) -> usize {
    n.checked_ilog10().map_or(1, |log| log as usize + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL_NAMES: [&str; 6] = [
        "opus-mt-tc-big-es-en",
        "opus-mt-tc-big-en-es",
        "parakeet-tdt-v3",
        "dpdfnet8",
        "qwen3-tts-0.6b-base",
        "silero-vad-v6.3",
    ];

    fn block_of(names: &[&str], expected: &[Option<u64>]) -> DownloadBlock {
        let models: Vec<DownloadModel<'_>> = names
            .iter()
            .zip(expected)
            .map(|(name, expected_bytes)| DownloadModel {
                name,
                expected_bytes: *expected_bytes,
            })
            .collect();
        DownloadBlock::new(&models)
    }

    fn pending_real_block() -> DownloadBlock {
        block_of(
            &REAL_NAMES,
            &[
                Some(245_042_624),
                Some(245_366_199),
                Some(670_600_000),
                Some(14_900_000),
                Some(2_500_000_000),
                Some(2_200_000),
            ],
        )
    }

    /// Las filas llevan el número que el recorrido les da, y el total del
    /// recorrido, en la tabla y en el compacto; sin números válidos conservan su
    /// propia numeración.
    #[test]
    fn rows_follow_the_numbering_of_the_journey() {
        let block = pending_real_block().numbered(&[2, 3, 4, 5, 6, 7], 7);
        let table = frame(&block, 120).expect("tabla");
        assert!(
            table[3].starts_with("│ 2/7 │ opus-mt-tc-big-es-en"),
            "{}",
            table[3]
        );
        assert!(
            table[7].starts_with("│ 6/7 │ qwen3-tts-0.6b-base"),
            "{}",
            table[7]
        );
        let compact = frame(&block, 90).expect("compacto");
        assert!(
            compact[0].starts_with("2/7 opus-mt-tc-big-es-en"),
            "{}",
            compact[0]
        );
        assert!(
            compact[4].starts_with("6/7 qwen3-tts-0.6b-base"),
            "{}",
            compact[4]
        );

        let own = pending_real_block().numbered(&[2, 3], 7);
        let table = frame(&own, 120).expect("tabla");
        assert!(
            table[3].starts_with("│ 1/6 │ opus-mt-tc-big-es-en"),
            "{}",
            table[3]
        );
    }

    fn numbered_block(count: usize) -> DownloadBlock {
        let names: Vec<String> = (0..count).map(|i| format!("modelo-{i}")).collect();
        let models: Vec<DownloadModel<'_>> = names
            .iter()
            .map(|name| DownloadModel {
                name,
                expected_bytes: None,
            })
            .collect();
        DownloadBlock::new(&models)
    }

    fn sample(completed: u64, total: u64, speed: u64, millis: u64) -> DownloadSample {
        DownloadSample {
            completed,
            total,
            speed,
            elapsed: Duration::from_millis(millis),
        }
    }

    /// Fotograma con dos filas terminadas, una en curso y dos pendientes.
    fn reference_block() -> DownloadBlock {
        let mut block = pending_real_block();
        block.settle(
            "opus-mt-tc-big-es-en",
            sample(245_042_624, 245_042_624, 16_900_000, 4_900),
        );
        block.settle(
            "opus-mt-tc-big-en-es",
            sample(245_366_199, 245_366_199, 18_200_000, 4_500),
        );
        block.set_sample(
            "parakeet-tdt-v3",
            sample(453_700_000, 670_600_000, 61_100_000, 10_100),
        );
        block
    }

    fn first_row(block: &DownloadBlock) -> &DownloadRow {
        &block.rows[0]
    }

    #[test]
    fn widths_match_the_real_models() {
        let block = pending_real_block();
        assert_eq!(block.widths(), [3, 20, 6, 8, 10, 11, 19]);
        assert_eq!(block.table_width(), 99);
        assert_eq!(block.compact_width(), 75);
        assert_eq!(block.compact_min_width(), 66);
    }

    #[test]
    fn the_frame_has_fixed_height_and_uniform_table_width() {
        let lines = frame(&pending_real_block(), 120).expect("la tabla cabe en 120 columnas");
        assert_eq!(lines.len(), 10);
        assert!(lines.iter().all(|line| line.chars().count() == 99));
        assert!(lines[0].starts_with('╭'));
        assert!(lines[9].starts_with('╰'));
    }

    #[test]
    fn the_header_is_the_reference_row() {
        let lines = frame(&pending_real_block(), 120).expect("tabla");
        assert_eq!(
            lines[1],
            "│ N°  │ MODELO               │ ESTADO │ PROGRESO │ VELOCIDAD  │   TIEMPO    │      DESCARGA       │"
        );
    }

    #[test]
    fn the_reference_frame_matches_line_by_line() {
        let lines = frame(&reference_block(), 120).expect("tabla");
        let expected = [
            "╭─────┬──────────────────────┬────────┬──────────┬────────────┬─────────────┬─────────────────────╮",
            "│ N°  │ MODELO               │ ESTADO │ PROGRESO │ VELOCIDAD  │   TIEMPO    │      DESCARGA       │",
            "├─────┼──────────────────────┼────────┼──────────┼────────────┼─────────────┼─────────────────────┤",
            "│ 1/6 │ opus-mt-tc-big-es-en │   ✓    │  100 %   │ 16,9 MB/s  │    4,9 s    │      245,0 MB       │",
            "│ 2/6 │ opus-mt-tc-big-en-es │   ✓    │  100 %   │ 18,2 MB/s  │    4,5 s    │      245,4 MB       │",
            "│ 3/6 │ parakeet-tdt-v3      │   …    │   67 %   │ 61,1 MB/s  │   10,1 s    │ 453,7 MB / 670,6 MB │",
            "│ 4/6 │ dpdfnet8             │   -    │    —     │     —      │      —      │     — / 14,9 MB     │",
            "│ 5/6 │ qwen3-tts-0.6b-base  │   -    │    —     │     —      │      —      │     — / 2,5 GB      │",
            "│ 6/6 │ silero-vad-v6.3      │   -    │    —     │     —      │      —      │     — / 2,2 MB      │",
            "╰─────┴──────────────────────┴────────┴──────────┴────────────┴─────────────┴─────────────────────╯",
        ];
        assert_eq!(lines, expected);
    }

    #[test]
    fn every_row_borders_match_the_header_borders() {
        let lines = frame(&reference_block(), 120).expect("tabla");
        let borders = |line: &str| -> Vec<usize> {
            line.chars()
                .enumerate()
                .filter(|(_, c)| *c == '│')
                .map(|(i, _)| i)
                .collect()
        };
        let header = borders(&lines[1]);
        assert_eq!(header.len(), 8);
        for line in &lines[3..9] {
            assert_eq!(borders(line), header, "{line}");
        }
    }

    #[test]
    fn odd_padding_goes_right() {
        assert_eq!(cell("N°", 3, Align::Center), "N° ");
        assert_eq!(cell("—", 8, Align::Center), "   —    ");
        assert_eq!(cell("100 %", 8, Align::Center), " 100 %  ");
        assert_eq!(cell("MODELO", 8, Align::Left), "MODELO  ");
    }

    #[test]
    fn pending_and_zero_total_cells() {
        let block = block_of(&["dpdfnet8", "otro"], &[Some(14_900_000), None]);
        let with_expected = first_row(&block);
        assert_eq!(state_cell(with_expected), "-");
        assert_eq!(progress_cell(with_expected), "—");
        assert_eq!(speed_cell(with_expected), "—");
        assert_eq!(time_cell(with_expected), "—");
        assert_eq!(download_cell(with_expected), "— / 14,9 MB");
        assert_eq!(download_cell(&block.rows[1]), "—");

        let mut block = block;
        block.set_sample("dpdfnet8", sample(0, 0, 0, 0));
        let active = first_row(&block);
        assert_eq!(state_cell(active), "…");
        assert_eq!(progress_cell(active), "—");
        assert_eq!(speed_cell(active), "—");
        assert_eq!(time_cell(active), "0,0 s");
        assert_eq!(download_cell(active), "0 B");
    }

    #[test]
    fn done_row_shows_final_size_and_average_speed() {
        let mut block = block_of(&["opus-mt-tc-big-es-en"], &[Some(245_042_624)]);
        block.settle(
            "opus-mt-tc-big-es-en",
            sample(245_042_624, 245_042_624, 16_900_000, 4_900),
        );
        let row = first_row(&block);
        assert_eq!(state_cell(row), "✓");
        assert_eq!(progress_cell(row), "100 %");
        assert_eq!(speed_cell(row), "16,9 MB/s");
        assert_eq!(time_cell(row), "4,9 s");
        assert_eq!(download_cell(row), "245,0 MB");
    }

    #[test]
    fn failed_row_keeps_transferred_bytes_without_denominator() {
        let mut block = block_of(&["opus-mt-tc-big-es-en"], &[Some(245_042_624)]);
        block.set_sample(
            "opus-mt-tc-big-es-en",
            sample(30_000_000, 245_042_624, 5_000_000, 6_000),
        );
        block.fail("opus-mt-tc-big-es-en");
        let row = first_row(&block);
        assert_eq!(state_cell(row), "✗");
        assert_eq!(progress_cell(row), "—");
        assert_eq!(speed_cell(row), "5,0 MB/s");
        assert_eq!(time_cell(row), "6,0 s");
        assert_eq!(download_cell(row), "30,0 MB");
    }

    #[test]
    fn compact_clips_the_name_then_gives_up() {
        let block = pending_real_block();

        let worst = frame(&block, 75).expect("compacto");
        assert_eq!(worst.len(), 6);
        assert_eq!(worst[0], "1/6 opus-mt-tc-big-es-… - — — — — / 245,0 MB");
        assert_eq!(worst[4], "5/6 qwen3-tts-0.6b-base - — — — — / 2,5 GB");
        assert!(worst.iter().all(|line| line.chars().count() <= 75));

        let minimum = frame(&block, 66).expect("compacto con hueco mínimo");
        assert_eq!(minimum[4], "5/6 qwen3-tts… - — — — — / 2,5 GB");
        assert!(minimum.iter().all(|line| line.chars().count() <= 66));

        assert_eq!(frame(&block, 65), None);
    }

    #[test]
    fn compact_keeps_whole_names_when_the_worst_case_fits() {
        let lines = frame(&pending_real_block(), 98).expect("compacto");
        assert_eq!(lines[4], "5/6 qwen3-tts-0.6b-base - — — — — / 2,5 GB");
    }

    #[test]
    fn table_needs_one_free_column() {
        let block = pending_real_block();
        assert_eq!(select_mode(&block, 100), BlockMode::Table);
        assert_eq!(select_mode(&block, 99), BlockMode::Compact);
    }

    #[test]
    fn height_limit_switches_to_compact() {
        assert_eq!(select_mode(&numbered_block(16), 200), BlockMode::Table);
        assert!(frame(&numbered_block(17), 200).is_some_and(|lines| lines.len() == 17));
        assert_eq!(select_mode(&numbered_block(17), 200), BlockMode::Compact);
        assert_eq!(select_mode(&numbered_block(20), 200), BlockMode::Compact);
        assert_eq!(select_mode(&numbered_block(21), 200), BlockMode::Lines);
        assert_eq!(frame(&numbered_block(21), 200), None);
    }

    #[test]
    fn compact_lines_fit_with_two_digit_counts() {
        let block = numbered_block(17);
        let available = block.compact_min_width();
        let lines = frame(&block, available).expect("compacto");
        assert!(lines.iter().all(|line| line.chars().count() <= available));
    }

    #[test]
    fn the_frame_is_pure() {
        let block = reference_block();
        assert_eq!(frame(&block, 120), frame(&block, 120));
        assert_eq!(frame(&block, 80), frame(&block, 80));
    }

    #[test]
    fn set_sample_reports_changes_and_ignores_closed_rows() {
        let mut block = block_of(&["a", "b"], &[None, None]);
        assert!(block.set_sample("a", sample(1, 10, 1, 100)));
        assert!(!block.set_sample("a", sample(1, 10, 1, 100)));
        assert!(!block.set_sample("desconocido", sample(1, 10, 1, 100)));
        block.settle("a", sample(10, 10, 1, 200));
        assert!(!block.set_sample("a", sample(2, 10, 1, 300)));
        assert!(block.is_last("b"));
        assert!(!block.is_last("a"));
    }
}
