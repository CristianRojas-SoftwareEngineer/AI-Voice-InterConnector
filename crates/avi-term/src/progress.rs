// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Indicador de etapas de trabajo, por stderr.
//!
//! Cada etapa del catálogo ([`crate::stage`]) tiene su propio reloj. Toda fila
//! de etapa se compone con una sola función ([`compose_row`]):
//! `<sangría anidada><prefijo>[n/N] <símbolo> <texto:W>  <tiempo> · <detalle>`.
//! El texto sale del catálogo según el estado (el gerundio en `●`, `✗`,
//! interrumpida y `○`, el participio en `✓`) o, en las listas de elementos
//! iguales, es el nombre del elemento en todos los estados. `W` es el ancho que
//! el registro reserva al declarar el recorrido, así que el tiempo empieza
//! siempre en la misma columna. El detalle va tras el tiempo: el subestado o el
//! progreso en curso, el resultado al terminar, `interrumpido` al cortarse, el
//! motivo en una etapa omitida.
//!
//! Una etapa permanente deja al terminar su fila `✓`; una transitoria no deja
//! nada, salvo que el recorrido declarado la numere. Con recorrido declarado, la
//! fila lleva `[n/N]` y va bajo el título de su fase; los resultados `│` y los
//! avisos `⚠` van sangrados bajo su etapa. Con terminal, la etapa en curso se
//! repinta en una sola línea debajo de las terminadas, recortada al ancho de la
//! terminal (primero se acorta el detalle y después el texto); sin terminal, una
//! etapa permanente se anuncia una vez sin tiempo ni relleno, deja un latido
//! cada 10 s y se cierra con su fila terminada, sin `\r` ni secuencias ANSI.
//! `AVI_NO_PROGRESS` (cualquier valor no vacío) silencia las líneas de etapa,
//! pero no los resultados `│` ni la línea de cierre de [`PhaseProgress::finish`].
//!
//! El modo máquina (`--json`) no cambia nada de lo que sale por stderr: solo
//! decide si los resultados salen por stdout.
//!
//! Cada transición se escribe además en el registro de ejecución
//! ([`crate::report`]), que es la fuente única del JSON y del manejador de
//! Ctrl+C. Todos los métodos toman `&self`: el estado vive tras un `Mutex`, así
//! que el indicador se comparte por referencia con el hilo que lo repinta y con
//! los receptores de eventos. Orden de cerrojos: primero el estado interno del
//! indicador y después el registro, y nunca al revés.

use std::io::IsTerminal;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::download::{
    self, BlockMode, DownloadBlock, DownloadModel, DownloadSample, DOWNLOAD_TABLE,
};
use crate::fmt;
use crate::line;
use crate::report::{self, Layout, OpenSurface, ReportGuard, Snapshot, StageOutcome, StageRecord};
use crate::stage::{self, Stage};
use crate::style::{
    color_enabled, paint_if, Stream, Tone, ACTIVE, DOT, FAIL, OK, REC, RESULT, SKIPPED,
};

/// Intervalo mínimo entre dos repintados de la línea activa.
const MIN_REPAINT: Duration = Duration::from_millis(100);
/// Cada cuánto deja un latido una etapa permanente cuando no hay terminal.
const BEAT_INTERVAL: Duration = Duration::from_secs(10);
/// Cadencia del hilo que repinta mientras se espera un trabajo bloqueante.
const WHILE_RUNNING_TICK: Duration = Duration::from_millis(250);
/// Sube el cursor una línea.
const CURSOR_UP: &str = "\x1b[1A";
/// Sangría de un resultado o un aviso bajo una etapa sin numerar.
const UNNUMBERED_INDENT: usize = 2;

/// Secuencia que sube el cursor `rows` renglones y lo lleva a la columna 0;
/// vacía si `rows` es 0, porque `CSI 0 A` equivale a subir uno.
fn up(rows: usize) -> String {
    if rows == 0 {
        String::new()
    } else {
        format!("\x1b[{rows}A\r")
    }
}

/// Secuencia que deja limpio lo que ocupa la superficie anterior antes de
/// escribir el siguiente fotograma de la tabla.
fn surface_prefix(previous: OpenSurface) -> &'static str {
    match previous {
        OpenSurface::None => "",
        OpenSurface::Line => line::CLEAR_LINE,
        OpenSurface::Block { .. } => line::ERASE_FROM_TOP,
    }
}

/// Una etapa viva.
struct Current {
    /// Id de su registro en [`report`].
    id: u64,
    label: &'static str,
    /// Texto de la fila: el gerundio del catálogo o el nombre del elemento.
    text: String,
    /// Detalle de la fila (subestado o progreso), si lo hay.
    detail: Option<String>,
    /// Ancho de la columna de texto de su fila.
    width: usize,
    /// Prefijo de su línea (`  [n/N] `), vacío si no se numera.
    prefix: String,
    /// Fase del recorrido declarado a la que pertenece, si la hay.
    phase: Option<&'static str>,
    /// Deja su línea terminada al cerrarse: el catálogo la da por permanente o
    /// el recorrido declarado la numera.
    permanent: bool,
    /// El recorrido declarado del comando la incluye.
    declared: bool,
    started: Instant,
    /// Último latido sin terminal.
    last_beat: Instant,
}

impl Current {
    /// Fila de la etapa viva con la sangría `lead` y la columna de tiempo dada.
    fn row(&self, lead: String, time: Option<RowTime>) -> Row<'_> {
        let (symbol, tone) = active_symbol(self.label);
        Row {
            lead,
            symbol,
            tone,
            text: &self.text,
            width: self.width,
            time,
            detail: self.detail.clone(),
        }
    }

    /// Fila con el tiempo transcurrido de la etapa.
    fn timed_row(&self, lead: String) -> Row<'_> {
        let elapsed = RowTime::Elapsed(fmt::duration(self.started.elapsed()));
        self.row(lead, Some(elapsed))
    }

    /// Fila del anuncio sin terminal: sin tiempo ni relleno.
    fn announce_row(&self) -> Row<'_> {
        self.row(format!("{}{}", line::nested_prefix(), self.prefix), None)
    }
}

/// Símbolo de toda fila `●` y su tono. La grabación es la única fila en curso con
/// el símbolo en rojo.
fn active_symbol(label: &str) -> (&'static str, Option<Tone>) {
    if label == stage::CAPTURING.label {
        (REC, Some(Tone::Error))
    } else {
        (ACTIVE, None)
    }
}

/// Ancho de la columna de texto de una fila: el reservado por el registro para
/// una etapa numerada, el de las etapas sin numerar si no, y nunca menos que el
/// propio texto.
fn text_column(rep: &ReportGuard, prefix: &str, text: &str) -> usize {
    let reserved = if prefix.is_empty() {
        rep.unnumbered_width()
    } else {
        rep.layout().text_width
    };
    reserved.max(text.chars().count())
}

/// Estado mutable del indicador.
struct Inner {
    /// La etapa principal: la que se pinta en la línea viva.
    current: Option<Current>,
    /// Segunda etapa viva, abierta con [`PhaseProgress::overlap`] sin cerrar la
    /// principal.
    overlapped: Option<Current>,
    /// Tabla de descargas declarada con [`PhaseProgress::download_block`].
    downloads: Option<DownloadBlock>,
    last_paint: Option<Instant>,
    /// El indicador ya se cerró con `close`, `finish` o `fail`: su `Drop` no
    /// hace nada.
    closed: bool,
}

/// Indicador de etapas de trabajo. Todo va a stderr, nunca a stdout, salvo
/// los resultados de [`PhaseProgress::result`].
pub struct PhaseProgress {
    start: Instant,
    /// stderr es una terminal con capacidad de línea viva (`TERM=dumb` no).
    tty: bool,
    /// stdout es una terminal.
    stdout_tty: bool,
    enabled: bool,
    /// Modo máquina: los resultados no salen por stdout.
    machine: bool,
    /// Modo de etapa única: cerrar una etapa permanente no escribe su línea
    /// terminada.
    single_stage: bool,
    color: bool,
    repaint_every: Duration,
    beat_every: Duration,
    /// Ancho fijado a mano; `None` consulta la terminal en cada repintado.
    width: Option<usize>,
    /// La descarga de modelos se dibuja como tabla cuando hay terminal.
    download_table: bool,
    inner: Mutex<Inner>,
}

impl PhaseProgress {
    /// Crea el indicador: captura el reloj de inicio (que fija el origen del
    /// reloj del registro si es el primero del proceso) y decide terminal,
    /// silenciado, modo máquina y color una sola vez, para que cada llamada
    /// sea barata. La línea viva y el color dependen de que stderr sea una
    /// terminal; `TERM=dumb` cuenta como sin terminal para la línea viva.
    pub fn new() -> Self {
        let start = Instant::now();
        report::lock().set_origin_if_none(start);
        let dumb = std::env::var("TERM").is_ok_and(|term| term == "dumb");
        Self {
            start,
            tty: std::io::stderr().is_terminal() && !dumb,
            stdout_tty: std::io::stdout().is_terminal(),
            enabled: !progress_silenced(),
            machine: line::machine_mode(),
            single_stage: false,
            color: color_enabled(Stream::Stderr),
            repaint_every: MIN_REPAINT,
            beat_every: BEAT_INTERVAL,
            width: None,
            download_table: DOWNLOAD_TABLE,
            inner: Mutex::new(Inner {
                current: None,
                overlapped: None,
                downloads: None,
                last_paint: None,
                closed: false,
            }),
        }
    }

    /// Indicador de pruebas con el valor de `AVI_NO_PROGRESS` y la terminal de
    /// stderr fijados a mano (la de stdout, sin terminal), para no depender del
    /// entorno del proceso. Sin límite de repintado, sin color y con 80
    /// columnas.
    #[cfg(test)]
    pub(crate) fn for_test(no_progress_value: Option<&str>, tty: bool) -> Self {
        let mut progress = Self::new();
        progress.tty = tty;
        progress.stdout_tty = false;
        progress.enabled = !silenced_by(no_progress_value);
        progress.machine = false;
        progress.color = false;
        progress.repaint_every = Duration::ZERO;
        progress.width = Some(80);
        progress
    }

    /// Activa el modo de etapa única, para un comando cuya única etapa de
    /// trabajo repetiría lo que dice el cierre: al cerrarse, una etapa
    /// permanente no escribe su línea `✓`, pero sí queda en el registro con su
    /// duración. Sin terminal se conservan el anuncio `● <texto>` y los
    /// latidos. Actúa igual con y sin `--json`.
    pub fn single_stage(mut self) -> Self {
        self.single_stage = true;
        self
    }

    /// Texto que se ha escrito hasta ahora por stderr (solo pruebas).
    #[cfg(test)]
    fn captured(&self) -> String {
        line::test_capture::err()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Toma el estado del indicador y, después, el registro: el único orden
    /// permitido.
    fn lock_both(&self) -> (MutexGuard<'_, Inner>, ReportGuard) {
        let inner = self.lock();
        (inner, report::lock())
    }

    /// Escribe `text` en stderr de una sola vez. Quien llama tiene tomada la
    /// guarda del registro.
    fn raw(&self, text: &str) {
        line::write_err(text);
    }

    /// Ancho en columnas de la terminal de stderr.
    fn columns(&self) -> usize {
        self.columns_of(Stream::Stderr)
    }

    /// Ancho en columnas de la terminal a la que va `stream`.
    fn columns_of(&self, stream: Stream) -> usize {
        self.width.unwrap_or_else(|| line::terminal_width(stream))
    }

    /// Forma en que se dibuja la tabla de descargas. Es `Lines` (una fila
    /// de etapa por modelo) con el interruptor apagado, el indicador silenciado,
    /// sin terminal o en modo anidado, y cuando el ancho o la altura no dejan
    /// sitio a la tabla ni al compacto. El ancho se lee en cada llamada.
    fn block_mode(&self, block: &DownloadBlock) -> BlockMode {
        if !self.download_table || !self.enabled || !self.tty || line::nested() {
            return BlockMode::Lines;
        }
        download::select_mode(block, self.columns())
    }

    /// Líneas del fotograma de la tabla, o `None` en modo `Lines`.
    fn block_lines(&self, block: &DownloadBlock) -> Option<Vec<String>> {
        match self.block_mode(block) {
            BlockMode::Lines => None,
            BlockMode::Table | BlockMode::Compact => download::frame(block, self.columns()),
        }
    }

    /// Dibuja el fotograma de la tabla en una sola escritura y deja el cursor en
    /// la columna 0 de su primer renglón. No escribe nada si ya está en pantalla
    /// con ese alto y sin cambios. Devuelve `true` si escribió.
    fn draw_block(
        &self,
        block: &mut DownloadBlock,
        lines: &[String],
        rep: &mut ReportGuard,
    ) -> bool {
        let rows = lines.len();
        if rep.surface() == (OpenSurface::Block { rows }) && !block.is_dirty() {
            return false;
        }
        let prefix = surface_prefix(rep.release_surface());
        let blank = self.table_lead(block);
        self.raw(&format!(
            "{prefix}{blank}{}{}",
            lines.join("\r\n"),
            up(rows - 1)
        ));
        line::open_block(rep, rows);
        block.mark_painted();
        true
    }

    /// Anota que el bloque se escribe y devuelve la línea en blanco que separa
    /// la tabla con marco del texto anterior: `"\n"` la primera vez que se
    /// escribe como tabla y nada en el resto de casos, incluido el compacto.
    fn table_lead(&self, block: &mut DownloadBlock) -> &'static str {
        let table = self.block_mode(block) == BlockMode::Table;
        if block.introduce(table) && table {
            "\n"
        } else {
            ""
        }
    }

    /// Escribe el fotograma final de la tabla seguido de un salto de línea: el
    /// cursor queda debajo y la tabla permanece en pantalla como resultado. No
    /// hace nada si ya está congelada o si el modo es `Lines`.
    fn freeze_block(&self, block: &mut DownloadBlock, rep: &mut ReportGuard) {
        if block.is_frozen() {
            return;
        }
        let Some(lines) = self.block_lines(block) else {
            return;
        };
        let prefix = surface_prefix(rep.release_surface());
        let blank = self.table_lead(block);
        self.raw(&format!("{prefix}{blank}{}\n", lines.join("\r\n")));
        block.freeze();
    }

    /// Pinta la fila viva de la etapa en curso sobre la misma línea y publica
    /// que queda abierta. Se recorta al ancho de la terminal y sale en una sola
    /// escritura. Si la etapa es una fila de la tabla de descargas y el modo no
    /// es `Lines`, repinta la tabla en lugar de la fila, y una tabla congelada no
    /// se vuelve a pintar.
    fn paint(&self, inner: &mut Inner, rep: &mut ReportGuard) {
        let Some(current) = &inner.current else {
            return;
        };
        if let Some(block) = inner
            .downloads
            .as_mut()
            .filter(|block| block.contains(&current.text))
        {
            if block.is_frozen() {
                return;
            }
            if let Some(lines) = self.block_lines(block) {
                if self.draw_block(block, &lines, rep) {
                    inner.last_paint = Some(Instant::now());
                }
                return;
            }
        }
        let nest = line::nested_prefix();
        let columns = self.columns().saturating_sub(nest.chars().count());
        let text = fit_row(
            self.color,
            &current.timed_row(current.prefix.clone()),
            columns,
        );
        let erase = match rep.surface() {
            OpenSurface::Block { .. } => line::ERASE_FROM_TOP,
            OpenSurface::None | OpenSurface::Line => "",
        };
        self.raw(&format!("{erase}{}{nest}{text}", line::CLEAR_LINE));
        line::open_line(rep);
        inner.last_paint = Some(Instant::now());
    }

    /// ¿Ya pasó el intervalo mínimo desde el último repintado?
    fn repaint_due(&self, inner: &Inner) -> bool {
        inner
            .last_paint
            .is_none_or(|last| last.elapsed() >= self.repaint_every)
    }

    /// Línea terminada de la etapa `id` según el registro, sin salto final.
    fn done_line(&self, rep: &ReportGuard, id: u64) -> Option<String> {
        let record = rep.stage(id)?;
        stage_line(self.color, &rep.layout(), rep.unnumbered_width(), record)
    }

    /// Refleja en la tabla de descargas el cierre de la etapa `name`: deja su
    /// fila en `✓` o `✗`. Si la tabla está a la vista (dibujada o congelada), la
    /// fila no lleva línea propia: una fila intermedia repinta la tabla si
    /// el cierre la cambió, y la última fila, o una fallida, la congela. Devuelve
    /// `true` si la tabla está a la vista; en `Lines` solo actualiza el estado.
    fn settle_block_row(
        &self,
        inner: &mut Inner,
        rep: &mut ReportGuard,
        name: &str,
        failed: bool,
    ) -> bool {
        let Some(block) = inner
            .downloads
            .as_mut()
            .filter(|block| block.contains(name))
        else {
            return false;
        };
        let shown = block.is_frozen() || self.block_mode(block) != BlockMode::Lines;
        let changed = if block.is_frozen() {
            false
        } else if failed {
            block.fail(name);
            true
        } else {
            block.close_row(name)
        };
        if !shown {
            return false;
        }
        if failed || block.is_last(name) {
            self.freeze_block(block, rep);
        } else if changed {
            if let Some(lines) = self.block_lines(block) {
                self.draw_block(block, &lines, rep);
            }
        }
        true
    }

    /// Cierra una etapa en el instante `at`: una permanente deja su línea
    /// terminada (salvo en modo de etapa única), una transitoria se borra.
    fn close_one(&self, inner: &mut Inner, current: Current, rep: &mut ReportGuard, at: Instant) {
        rep.close_stage(current.id, at, None);
        if self.settle_block_row(inner, rep, &current.text, false) || !self.enabled {
            return;
        }
        if self.tty {
            line::take_surface(rep);
        }
        if self.single_stage || !current.permanent {
            return;
        }
        if let Some(line) = self.done_line(rep, current.id) {
            self.raw(&format!("{line}\n"));
        }
    }

    /// Cierra una etapa como fallida en `at` y pinta `✗ <texto> <duración>`.
    fn fail_one(&self, inner: &mut Inner, current: Current, rep: &mut ReportGuard, at: Instant) {
        rep.close_stage(current.id, at, Some(StageOutcome::Failed));
        if self.settle_block_row(inner, rep, &current.text, true) || !self.enabled {
            return;
        }
        if self.tty {
            line::take_surface(rep);
        }
        if let Some(line) = self.done_line(rep, current.id) {
            self.raw(&format!("{line}\n"));
        }
    }

    /// Cierra todas las etapas vivas.
    fn close_all(&self, inner: &mut Inner, rep: &mut ReportGuard) {
        let at = Instant::now();
        if let Some(current) = inner.current.take() {
            self.close_one(inner, current, rep, at);
        }
        if let Some(overlapped) = inner.overlapped.take() {
            self.close_one(inner, overlapped, rep, at);
        }
    }

    /// Abre una etapa viva con inicio `started` y la registra. `item` es el
    /// nombre del elemento si la etapa es de una lista y `detail` el detalle de
    /// su fila.
    fn open(
        &self,
        rep: &mut ReportGuard,
        stage: &'static Stage,
        item: Option<&str>,
        detail: Option<&str>,
        started: Instant,
    ) -> Current {
        let id = rep.open_stage(stage, started, item.map(str::to_string));
        let declared = rep.is_declared(stage.label);
        let (phase, number) = rep
            .stage(id)
            .map_or((None, None), |record| (record.phase, record.number));
        let prefix = stage_prefix(&rep.layout(), number);
        let text = item.unwrap_or(stage.active).to_string();
        Current {
            id,
            label: stage.label,
            width: text_column(rep, &prefix, &text),
            text,
            detail: detail.map(str::to_string),
            prefix,
            phase,
            permanent: !stage.transient || declared,
            declared,
            started,
            last_beat: started,
        }
    }

    /// Escribe el título de la fase de la etapa recién abierta si es la primera
    /// de su fase y el recorrido tiene al menos 2 fases.
    fn announce_phase_title(&self, rep: &mut ReportGuard, current: &Current) {
        if !self.enabled || !current.permanent {
            return;
        }
        if let Some(title) = current.phase.and_then(|phase| rep.take_phase_title(phase)) {
            self.raw(&title);
        }
    }

    /// Abre la etapa del catálogo con su gerundio y sin detalle. Si ya es la
    /// etapa en curso, conserva su reloj, recarga sus textos y borra el
    /// detalle; si es otra, cierra la actual y abre la nueva con un reloj
    /// propio.
    pub fn phase(&self, stage: &'static Stage) {
        self.open_phase(stage, None);
    }

    /// Como [`PhaseProgress::phase`], con un detalle de apertura para la fila
    /// (`esperando turno`, `reproduciendo`…). Si la etapa ya es la que está en
    /// curso, solo cambia el detalle y los textos.
    pub fn phase_detail(&self, stage: &'static Stage, detail: &str) {
        self.open_phase(stage, Some(detail));
    }

    /// Cierra siempre la etapa en curso y abre una etapa nueva de una lista de
    /// elementos iguales: la fila lleva el nombre `item` en todos sus estados y
    /// `detail` como detalle de apertura.
    pub fn phase_item(&self, stage: &'static Stage, item: &str, detail: &str) {
        let (mut inner, mut rep) = self.lock_both();
        self.close_all(&mut inner, &mut rep);
        self.start(&mut inner, &mut rep, stage, Some(item), Some(detail));
    }

    /// Cuerpo de [`PhaseProgress::phase`] y [`PhaseProgress::phase_detail`].
    fn open_phase(&self, stage: &'static Stage, detail: Option<&str>) {
        let (mut inner, mut rep) = self.lock_both();
        if let Some(current) = inner.current.as_mut() {
            if current.label == stage.label {
                current.permanent = !stage.transient || current.declared;
                rep.retext_stage(current.id, stage, current.permanent);
                let named = rep
                    .stage(current.id)
                    .is_some_and(|record| record.item.is_some());
                if !named {
                    current.text = stage.active.to_string();
                }
                current.detail = detail.map(str::to_string);
                current.width = text_column(&rep, &current.prefix, &current.text);
                if self.enabled && self.tty {
                    self.paint(&mut inner, &mut rep);
                }
                return;
            }
        }
        self.close_all(&mut inner, &mut rep);
        self.start(&mut inner, &mut rep, stage, None, detail);
    }

    /// Abre la etapa como la principal, escribe el título de su fase y pinta la
    /// fila viva o, sin terminal, su anuncio.
    fn start(
        &self,
        inner: &mut Inner,
        rep: &mut ReportGuard,
        stage: &'static Stage,
        item: Option<&str>,
        detail: Option<&str>,
    ) {
        let current = self.open(rep, stage, item, detail, Instant::now());
        self.announce_phase_title(rep, &current);
        let announce = (!self.tty && current.permanent)
            .then(|| format!("{}\n", compose_row(self.color, &current.announce_row())));
        inner.current = Some(current);
        if !self.enabled {
            return;
        }
        if self.tty {
            self.paint(inner, rep);
        } else if let Some(text) = announce {
            self.raw(&text);
        }
    }

    /// Abre una segunda etapa viva con inicio explícito `at`, sin cerrar la
    /// actual: sirve para dos etapas que corren a la vez, como la síntesis y la
    /// reproducción que empieza con la primera muestra. Si no había ninguna
    /// etapa en curso, queda como la principal.
    pub fn overlap(&self, stage: &'static Stage, at: Instant) {
        let (mut inner, mut rep) = self.lock_both();
        let already_open = [inner.current.as_ref(), inner.overlapped.as_ref()]
            .into_iter()
            .flatten()
            .any(|current| current.label == stage.label);
        if already_open {
            return;
        }
        let opened = self.open(&mut rep, stage, None, None, at);
        self.announce_phase_title(&mut rep, &opened);
        if self.enabled && !self.tty && opened.permanent {
            self.raw(&format!(
                "{}\n",
                compose_row(self.color, &opened.announce_row())
            ));
        }
        if inner.current.is_none() {
            inner.current = Some(opened);
        } else {
            inner.overlapped = Some(opened);
        }
    }

    /// Cierra una etapa concreta con un instante explícito, sin tocar la otra
    /// si hay dos vivas. Si era la principal, la segunda pasa a serlo. Si
    /// ninguna etapa viva es `stage`, no hace nada.
    pub fn end_stage_at(&self, stage: &'static Stage, at: Instant) {
        let (mut inner, mut rep) = self.lock_both();
        if inner
            .current
            .as_ref()
            .is_some_and(|c| c.label == stage.label)
        {
            if let Some(current) = inner.current.take() {
                self.close_one(&mut inner, current, &mut rep, at);
            }
            inner.current = inner.overlapped.take();
            if self.enabled && self.tty && inner.current.is_some() {
                self.paint(&mut inner, &mut rep);
            }
        } else if inner
            .overlapped
            .as_ref()
            .is_some_and(|c| c.label == stage.label)
        {
            if let Some(overlapped) = inner.overlapped.take() {
                self.close_one(&mut inner, overlapped, &mut rep, at);
            }
            if self.enabled && self.tty && inner.current.is_some() {
                self.paint(&mut inner, &mut rep);
            }
        }
    }

    /// Registra una etapa omitida durante la ejecución, con `start == end` en
    /// el instante en que se marca, y su motivo, y escribe su línea
    /// `○ <gerundio>          · <motivo>` (con el título de su fase si le toca).
    /// No abre ni cierra ninguna etapa viva.
    pub fn skip(&self, stage: &'static Stage, reason: &str) {
        self.skip_row(stage, None, reason);
    }

    /// Como [`PhaseProgress::skip`], para un elemento de una lista de etapas
    /// iguales: la fila lleva el nombre `item` en lugar del gerundio.
    pub fn skip_item(&self, stage: &'static Stage, item: &str, reason: &str) {
        self.skip_row(stage, Some(item.to_string()), reason);
    }

    fn skip_row(&self, stage: &'static Stage, item: Option<String>, reason: &str) {
        let (mut inner, mut rep) = self.lock_both();
        let at = Instant::now();
        rep.skip_stage(stage, reason, at, item);
        if !self.enabled {
            return;
        }
        let Some(record) = rep.last_shown_stage().cloned() else {
            return;
        };
        let mut text = String::new();
        if let Some(title) = record.phase.and_then(|phase| rep.take_phase_title(phase)) {
            text.push_str(&title);
        }
        if let Some(line) = stage_line(self.color, &rep.layout(), rep.unnumbered_width(), &record) {
            text.push_str(&line);
            text.push('\n');
        }
        if self.tty {
            line::take_surface(&mut rep);
        }
        self.raw(&text);
        if self.tty && inner.current.is_some() {
            self.paint(&mut inner, &mut rep);
        }
    }

    /// Marca la etapa en curso como fallida y pinta `✗ <texto> <duración>`.
    /// Si había una segunda etapa viva, esta pasa a ser la principal. Sin
    /// etapa en curso no hace nada.
    pub fn fail_current(&self) {
        let (mut inner, mut rep) = self.lock_both();
        if let Some(current) = inner.current.take() {
            self.fail_one(&mut inner, current, &mut rep, Instant::now());
            inner.current = inner.overlapped.take();
        }
    }

    /// Añade ` · <texto>` a la línea terminada de la etapa en curso.
    pub fn note(&self, text: &str) {
        let (inner, mut rep) = self.lock_both();
        if let Some(current) = inner.current.as_ref() {
            rep.set_note(current.id, text);
        }
    }

    /// Como [`PhaseProgress::note`], sobre la etapa viva `stage` sea la
    /// principal o la segunda abierta con [`PhaseProgress::overlap`]. Sin ninguna
    /// etapa viva con ese identificador no hace nada.
    pub fn note_stage(&self, stage: &'static Stage, text: &str) {
        let (inner, mut rep) = self.lock_both();
        let target = [inner.current.as_ref(), inner.overlapped.as_ref()]
            .into_iter()
            .flatten()
            .find(|current| current.label == stage.label);
        if let Some(current) = target {
            rep.set_note(current.id, text);
        }
    }

    /// Declara la tabla de descargas, una fila por modelo y en ese orden, con el
    /// tamaño que se espera descargar. Cada fila lleva el número que el recorrido
    /// declarado da a su etapa `downloading`, el mismo `n/N` de las líneas de
    /// etapa; sin recorrido numerado, de 1 al número de modelos. No pinta nada:
    /// la tabla aparece con la primera etapa de una de sus filas. No hace nada
    /// con el interruptor de la tabla apagado ni con una lista vacía; entonces
    /// cada modelo sale como una fila de etapa.
    pub fn download_block(&self, models: &[DownloadModel<'_>]) {
        if !self.download_table || models.is_empty() {
            return;
        }
        let (mut inner, rep) = self.lock_both();
        let block = DownloadBlock::new(models);
        let layout = rep.layout();
        let numbers: Vec<usize> = (0..models.len())
            .map_while(|nth| rep.declared_number(stage::DOWNLOADING.label, nth))
            .collect();
        inner.downloads = Some(if layout.numbered() {
            block.numbered(&numbers, layout.total)
        } else {
            block
        });
    }

    /// Registra la muestra de la descarga del modelo `name`. No pinta: la tabla
    /// se repinta en el siguiente [`PhaseProgress::tick`] o
    /// [`PhaseProgress::live_detail`]. Sin tabla o con otro nombre no hace nada.
    pub fn download_sample(&self, name: &str, sample: DownloadSample) {
        if let Some(block) = self.lock().downloads.as_mut() {
            block.set_sample(name, sample);
        }
    }

    /// Da por terminada la descarga del modelo `name` con su muestra final: fija
    /// la nota de su línea terminada (`<bytes> · <bytes>/s`), haya o no tabla, y
    /// deja la fila en `✓`. Si es la última fila, congela la tabla en pantalla.
    pub fn download_settled(&self, name: &str, sample: DownloadSample) {
        let (mut inner, mut rep) = self.lock_both();
        let note = format!(
            "{} · {}/s",
            fmt::bytes(sample.completed),
            fmt::bytes(sample.speed)
        );
        let target = inner
            .current
            .as_ref()
            .filter(|current| current.text == name);
        if let Some(current) = target {
            rep.set_note(current.id, &note);
        }
        if let Some(block) = inner.downloads.as_mut() {
            block.settle(name, sample);
            if block.is_last(name) {
                self.freeze_block(block, &mut rep);
            }
        }
    }

    /// Cambia el detalle de la fila de la etapa viva `stage` (la principal o la
    /// segunda) sin abrir ni cerrar ninguna etapa. Repinta como mucho cada
    /// 100 ms si la etapa es la principal. Sin ninguna etapa viva con ese
    /// identificador no hace nada.
    pub fn live_detail(&self, stage: &'static Stage, detail: &str) {
        let (mut inner, mut rep) = self.lock_both();
        if let Some(overlapped) = inner
            .overlapped
            .as_mut()
            .filter(|current| current.label == stage.label)
        {
            overlapped.detail = Some(detail.to_string());
            return;
        }
        let Some(current) = inner
            .current
            .as_mut()
            .filter(|current| current.label == stage.label)
        else {
            return;
        };
        current.detail = Some(detail.to_string());
        if self.enabled && self.tty && self.repaint_due(&inner) {
            self.paint(&mut inner, &mut rep);
        }
    }

    /// Repinta la línea activa con el tiempo actualizado, como mucho cada
    /// 100 ms. Sin terminal, deja el latido de una etapa permanente si toca.
    pub fn tick(&self) {
        if !self.enabled {
            return;
        }
        let (mut inner, mut rep) = self.lock_both();
        if inner.current.is_none() {
            return;
        }
        if self.tty {
            if self.repaint_due(&inner) {
                self.paint(&mut inner, &mut rep);
            }
            return;
        }
        let beat_every = self.beat_every;
        let Some(current) = inner.current.as_mut() else {
            return;
        };
        if current.permanent && current.last_beat.elapsed() >= beat_every {
            current.last_beat = Instant::now();
            let lead = format!("{}{}", line::nested_prefix(), current.prefix);
            let text = format!("{}\n", compose_row(self.color, &current.timed_row(lead)));
            self.raw(&text);
        }
    }

    /// Cede la línea: la borra para que nada quede pegado a lo que se escriba
    /// después. Sin terminal no hay línea que ceder. Es idempotente: ceder una
    /// línea ya cedida, también la que cedió un aviso, no hace nada.
    pub fn yield_line(&self) {
        if !self.enabled || !self.tty {
            return;
        }
        let (_inner, mut rep) = self.lock_both();
        line::take_surface(&mut rep);
    }

    /// Sube el cursor una línea cuando la terminal ha hecho eco de un Enter
    /// que el usuario pulsó mientras la línea viva seguía abierta: el eco baja
    /// el cursor, y sin subir, el siguiente borrado limpiaría la línea nueva y
    /// dejaría la viva congelada encima. El llamador la invoca solo cuando
    /// leyó un Enter de un stdin que es terminal. Actúa igual con y sin
    /// `--json`. Sin terminal en stderr, silenciado o sin línea viva abierta no
    /// escribe nada.
    pub fn climb_echoed_enter(&self) {
        if !self.enabled || !self.tty {
            return;
        }
        let (_inner, rep) = self.lock_both();
        if line::surface_is_line(&rep) {
            self.raw(CURSOR_UP);
        }
    }

    /// Recupera la línea cedida: vuelve a pintar la etapa en curso, si la hay.
    pub fn reclaim(&self) {
        if !self.enabled || !self.tty {
            return;
        }
        let (mut inner, mut rep) = self.lock_both();
        if inner.current.is_some() {
            self.paint(&mut inner, &mut rep);
        }
    }

    /// Cierra la etapa en curso sin abrir otra: una permanente deja su línea
    /// terminada, una transitoria se borra. Sirve para fijar la duración de una
    /// etapa antes de una pausa que no es trabajo, como una pregunta al usuario.
    pub fn end_stage(&self) {
        let (mut inner, mut rep) = self.lock_both();
        self.close_all(&mut inner, &mut rep);
    }

    /// Abandona la etapa en curso sin dejar línea terminada, sea permanente o
    /// transitoria: borra su línea activa y la quita del registro. Sirve cuando
    /// el trabajo de la etapa no se completó (se omitió o falló) y el llamador
    /// escribe su propia línea en su lugar.
    pub fn discard_stage(&self) {
        let (mut inner, mut rep) = self.lock_both();
        if let Some(current) = inner.current.take() {
            rep.remove_stage(current.id);
            inner.current = inner.overlapped.take();
            if self.enabled && self.tty {
                line::take_surface(&mut rep);
            }
        }
    }

    /// Cierra la etapa en curso, con su línea terminada si es permanente, y
    /// escribe el resultado. El resultado queda ligado en el registro a la etapa
    /// que acaba de cerrarse y sale sangrado bajo ella (8 espacios bajo una
    /// etapa numerada, 2 bajo una sin numerar).
    ///
    /// - Si no es modo máquina, va a stdout: con terminal, `<sangría>│ <texto>`;
    ///   sin ella, `<Etiqueta>: <texto>`.
    /// - Si stdout no es una terminal o es modo máquina, además va a stderr:
    ///   con terminal, `<sangría>│ <texto>`; sin ella,
    ///   `<sangría>│ <Etiqueta>: <texto>`.
    ///
    /// `AVI_NO_PROGRESS` no silencia estas líneas.
    pub fn result(&self, label: Option<&str>, text: &str) {
        let (mut inner, mut rep) = self.lock_both();
        self.close_all(&mut inner, &mut rep);
        rep.add_result(label, text);
        let layout = rep.layout();
        let number = rep.last_shown_stage().and_then(|record| record.number);
        let indent = body_indent(&layout, number);
        if !self.machine {
            for result in result_lines(
                self.stdout_tty,
                color_enabled(Stream::Stdout),
                indent,
                label,
                text,
                self.columns_of(Stream::Stdout),
            ) {
                line::write_out_line(&result);
            }
        }
        if self.machine || !self.stdout_tty {
            // La copia por stderr lleva la barra con o sin terminal; solo con
            // terminal se ajusta al ancho, y sin ella conserva la etiqueta.
            let copy = if self.tty {
                result_lines(true, self.color, indent, None, text, self.columns())
            } else {
                let body = match label {
                    Some(label) => format!("{label}: {text}"),
                    None => text.to_string(),
                };
                vec![format!("{}{RESULT} {body}", " ".repeat(indent))]
            };
            self.raw(&format!("{}\n", copy.join("\n")));
        }
    }

    /// Ejecuta `f` en el hilo actual mientras un hilo auxiliar repinta la
    /// etapa cada 250 ms, hasta que `f` termina, también si entra en pánico.
    ///
    /// `f` y su resultado no necesitan ser `Send`: sus cierres pueden capturar
    /// objetos que solo se usan desde el hilo que los creó, como los
    /// reproductores de audio. Solo se comparte el indicador, que es `Sync`.
    pub fn while_running<T>(&self, f: impl FnOnce() -> T) -> T {
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                // Solo un `Timeout` implica que el trabajo sigue en marcha; al
                // cerrarse el canal (el emisor se suelta) se sale sin repintar.
                while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                    stopped.recv_timeout(WHILE_RUNNING_TICK)
                {
                    self.tick();
                }
            });
            // El emisor se suelta al salir del cierre, incluso por pánico.
            let _stop = stop;
            f()
        })
    }

    /// Tiempo total desde que se creó el indicador.
    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    /// Cierra la etapa en curso y devuelve el tiempo total del comando según el
    /// registro (sin las pausas por preguntas), sin línea de cierre.
    pub fn close(self) -> Duration {
        let (mut inner, mut rep) = self.lock_both();
        self.close_all(&mut inner, &mut rep);
        inner.closed = true;
        rep.snapshot().total()
    }

    /// Como [`PhaseProgress::close`], y escribe por stderr, en una sola
    /// escritura:
    /// 1. el separador, si hay al menos 2 etapas numeradas o se pintó un `✗`;
    ///    si la tabla de descargas con marco quedó en pantalla, su borde
    ///    inferior hace de separador y en su lugar va una línea en blanco;
    /// 2. la línea de cierre `✓ <acción> en <duración total>` seguida de
    ///    ` · <extra>` por cada extra;
    /// 3. el desglose por fase, si el recorrido tiene al menos 2 fases.
    ///
    /// El total es el del registro, el mismo que lleva el JSON.
    pub fn finish(self, action: &str, extras: &[String]) -> Duration {
        let (mut inner, mut rep) = self.lock_both();
        self.close_all(&mut inner, &mut rep);
        line::take_surface(&mut rep);
        inner.closed = true;
        let table_shown = inner
            .downloads
            .as_ref()
            .is_some_and(DownloadBlock::is_table);
        let snapshot = rep.snapshot();
        let elapsed = snapshot.total();
        let mut text = String::new();
        if table_shown {
            text.push('\n');
        } else if separator_due(&snapshot) {
            text.push_str(&line::rule_text());
            text.push('\n');
        }
        text.push_str(&closing_line(self.color, action, elapsed, extras));
        text.push('\n');
        if let Some(breakdown) = phase_breakdown(&snapshot) {
            text.push_str(&format!("  {breakdown}\n"));
        }
        self.raw(&text);
        elapsed
    }

    /// Termina sin cierre: si queda una etapa abierta, permanente o declarada,
    /// la registra como fallida y pinta `✗ <texto> <duración>`; si no, solo
    /// borra la línea activa.
    pub fn fail(self) {
        // El `Drop` hace el trabajo: un indicador soltado sin `close`,
        // `finish` ni `fail` equivale a `fail`.
    }

    /// Termina por una interrupción: deja las etapas vivas marcadas como
    /// interrumpidas en el registro y borra la línea activa, sin pintar nada
    /// más. Quien interrumpe pinta después, con
    /// [`line::special_closing`] (`Interrupted`), el `✗ <texto> <duración> ·
    /// interrumpido`, el separador y el cierre.
    pub fn interrupt(self) {
        let (mut inner, mut rep) = self.lock_both();
        inner.current = None;
        inner.overlapped = None;
        inner.closed = true;
        rep.interrupt_open_stages();
        if self.enabled && self.tty {
            line::take_surface(&mut rep);
        }
    }
}

impl Default for PhaseProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for PhaseProgress {
    fn drop(&mut self) {
        let mut inner = self.lock();
        if inner.closed {
            return;
        }
        let open = [inner.current.take(), inner.overlapped.take()];
        let mut rep = report::lock();
        let at = Instant::now();
        for current in open.into_iter().flatten() {
            if current.permanent {
                self.fail_one(&mut inner, current, &mut rep, at);
            } else {
                rep.close_stage(current.id, at, None);
            }
        }
        if self.enabled && self.tty {
            line::take_surface(&mut rep);
        }
    }
}

/// ¿Silencia el indicador el valor de `AVI_NO_PROGRESS`? Cualquier valor no
/// vacío lo silencia; el vacío y la ausencia lo dejan hablar.
fn silenced_by(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.is_empty())
}

/// ¿Pide el entorno silenciar las etapas (`AVI_NO_PROGRESS` con un valor no
/// vacío)? Lo consultan quienes escriben por stderr fuera del indicador.
pub fn progress_silenced() -> bool {
    silenced_by(std::env::var("AVI_NO_PROGRESS").ok().as_deref())
}

/// Prefijo de la línea de una etapa: `  [n/N] ` si el recorrido numera al menos 2
/// etapas y esta tiene número; vacío si no.
pub(crate) fn stage_prefix(layout: &Layout, number: Option<usize>) -> String {
    match number {
        Some(n) if layout.numbered() => format!("  [{n}/{}] ", layout.total),
        _ => String::new(),
    }
}

/// Sangría de los resultados y avisos bajo una etapa: la del prefijo si es
/// numerada (8 espacios), 2 si no.
pub(crate) fn body_indent(layout: &Layout, number: Option<usize>) -> usize {
    let prefix = stage_prefix(layout, number);
    if prefix.is_empty() {
        UNNUMBERED_INDENT
    } else {
        prefix.chars().count()
    }
}

/// Partes de una fila de etapa. Toda fila se compone con [`compose_row`].
#[derive(Debug, Clone)]
pub(crate) struct Row<'a> {
    /// Sangría anidada y prefijo `  [n/N] `, o vacío.
    pub lead: String,
    /// `●`, `✓`, `✗` u `○`, sin color.
    pub symbol: &'static str,
    /// Tono del símbolo, o `None` si va sin color.
    pub tone: Option<Tone>,
    /// Texto de la fila: gerundio, participio o nombre del elemento.
    pub text: &'a str,
    /// Ancho reservado de la columna de texto.
    pub width: usize,
    /// Columna del tiempo: la duración formateada, el hueco en blanco de una
    /// etapa omitida, o `None` en el anuncio sin terminal.
    pub time: Option<RowTime>,
    /// Detalle tras ` · `, si lo hay.
    pub detail: Option<String>,
}

/// Columna del tiempo de una fila.
#[derive(Debug, Clone)]
pub(crate) enum RowTime {
    /// Duración ya formateada, que se pinta atenuada.
    Elapsed(String),
    /// Hueco en blanco del ancho de la duración cero (`0,0 s`): la etapa
    /// omitida no tiene duración y su motivo cae en la columna del detalle.
    Blank,
}

/// Compone la fila: con columna de tiempo, `<lead><símbolo> <texto:W>  <tiempo>[ · <detalle>]`;
/// sin ella, `<lead><símbolo> <texto>[ · <detalle>]` sin relleno. El símbolo
/// lleva su tono y la duración va atenuada si `color`.
pub(crate) fn compose_row(color: bool, row: &Row<'_>) -> String {
    let symbol = match row.tone {
        Some(tone) => paint_if(color, tone, row.symbol),
        None => row.symbol.to_string(),
    };
    let mut line = format!("{}{symbol} ", row.lead);
    match &row.time {
        Some(time) => {
            let time = match time {
                RowTime::Elapsed(elapsed) => paint_if(color, Tone::Dim, elapsed),
                RowTime::Blank => " ".repeat(fmt::duration(Duration::ZERO).chars().count()),
            };
            line.push_str(&format!("{:<width$}  {time}", row.text, width = row.width));
        }
        None => line.push_str(row.text),
    }
    if let Some(detail) = &row.detail {
        line.push_str(&format!(" {DOT} {detail}"));
    }
    line
}

/// Como [`compose_row`], recortada a `columns` (se deja libre la última columna):
/// si no cabe, primero se acorta el detalle con `…` (si caben al menos ` · `, un
/// carácter y `…`; si no, se quita) y después el texto con `…`, conservando el
/// prefijo, el símbolo y el tiempo; si ni así cabe, se corta la fila entera.
pub(crate) fn fit_row(color: bool, row: &Row<'_>, columns: usize) -> String {
    let limit = columns.saturating_sub(1).max(1);
    if compose_row(false, row).chars().count() <= limit {
        return compose_row(color, row);
    }
    let bare = Row {
        detail: None,
        ..row.clone()
    };
    let base = compose_row(false, &bare).chars().count();
    // ` · `, un carácter del detalle y `…`.
    const MIN_DETAIL: usize = 5;
    if row.detail.is_some() && base + MIN_DETAIL <= limit {
        let detail = row.detail.as_deref().unwrap_or_default();
        let kept: String = detail.chars().take(limit - base - MIN_DETAIL + 1).collect();
        return compose_row(
            color,
            &Row {
                detail: Some(format!("{kept}…")),
                ..row.clone()
            },
        );
    }
    if base <= limit {
        return compose_row(color, &bare);
    }
    let text_chars = row.text.chars().count();
    let padded = if row.time.is_some() {
        row.width.max(text_chars)
    } else {
        text_chars
    };
    let room = limit.saturating_sub(base - padded);
    if room >= 2 {
        let text = if text_chars <= room {
            row.text.to_string()
        } else {
            let kept: String = row.text.chars().take(room - 1).collect();
            format!("{kept}…")
        };
        return compose_row(
            color,
            &Row {
                text: &text,
                width: 0,
                ..bare
            },
        );
    }
    compose_row(false, &bare).chars().take(limit).collect()
}

/// Línea de una etapa según su desenlace, sin salto final, o `None` si no deja
/// línea (una transitoria no declarada o una etapa sin participio que terminó
/// bien).
///
/// - Terminada: `✓ <participio> <duración> · <dato>`.
/// - Fallida: `✗ <gerundio> <duración>`.
/// - Omitida: `○ <gerundio>          · <motivo>`, con el hueco de la duración.
/// - Interrumpida: `✗ <gerundio> <duración> · interrumpido`.
///
/// En las listas de elementos el texto es siempre el nombre del elemento. Una
/// etapa numerada lleva delante `  [n/N] ` y alinea el texto al ancho reservado
/// del recorrido; una sin numerar alinea al ancho `unnumbered_width`.
pub(crate) fn stage_line(
    color: bool,
    layout: &Layout,
    unnumbered_width: usize,
    record: &StageRecord,
) -> Option<String> {
    let text = record.text()?;
    let own_prefix = stage_prefix(layout, record.number);
    let reserved = if own_prefix.is_empty() {
        unnumbered_width
    } else {
        layout.text_width
    };
    let elapsed = record
        .end
        .unwrap_or_else(Instant::now)
        .saturating_duration_since(record.start);
    let elapsed = RowTime::Elapsed(fmt::duration(elapsed));
    let (symbol, tone, time, detail) = match &record.outcome {
        StageOutcome::Transient => return None,
        StageOutcome::Ok => (OK, Tone::Ok, elapsed, record.note.clone()),
        StageOutcome::Failed => (FAIL, Tone::Error, elapsed, None),
        StageOutcome::Interrupted => (FAIL, Tone::Error, elapsed, Some("interrumpido".to_string())),
        StageOutcome::Skipped(reason) => (SKIPPED, Tone::Dim, RowTime::Blank, Some(reason.clone())),
    };
    Some(compose_row(
        color,
        &Row {
            lead: format!("{}{own_prefix}", line::nested_prefix()),
            symbol,
            tone: Some(tone),
            text,
            width: reserved.max(text.chars().count()),
            time: Some(time),
            detail,
        },
    ))
}

/// ¿Hay que pintar el separador antes del cierre? Con al menos 2 etapas
/// numeradas o si alguna etapa falló o se interrumpió.
fn separator_due(snapshot: &Snapshot) -> bool {
    let numbered = snapshot
        .stages
        .iter()
        .filter(|record| record.number.is_some() && record.outcome != StageOutcome::Transient)
        .count();
    numbered >= 2
        || snapshot.stages.iter().any(|record| {
            matches!(
                record.outcome,
                StageOutcome::Failed | StageOutcome::Interrupted
            )
        })
}

/// Duración de cada fase del recorrido, en orden, que suma exactamente el total.
///
/// Una fase va desde el inicio de su primera etapa hasta el inicio de la
/// siguiente, o hasta el total en la última. La primera arranca en el origen del
/// reloj, así que el tiempo previo a ella (las etapas transitorias) cuenta en
/// ella. Una fase sin ninguna etapa dura 0 y la anterior llega hasta la
/// siguiente fase que sí empezó.
fn phase_durations(snapshot: &Snapshot) -> Vec<(&'static str, Duration)> {
    let Some(pipeline) = &snapshot.pipeline else {
        return Vec::new();
    };
    let total = snapshot.total();
    let mut bounds = vec![total; pipeline.phases.len() + 1];
    for index in (0..pipeline.phases.len()).rev() {
        let start = if index == 0 {
            Duration::ZERO
        } else {
            let id = pipeline.phases[index].id;
            snapshot
                .stages
                .iter()
                .filter(|record| record.phase == Some(id))
                .map(|record| snapshot.relative(record.start))
                .min()
                .unwrap_or(bounds[index + 1])
        };
        bounds[index] = start.min(bounds[index + 1]);
    }
    pipeline
        .phases
        .iter()
        .enumerate()
        .map(|(index, phase)| (phase.title, bounds[index + 1] - bounds[index]))
        .collect()
}

/// Desglose por fase (`Entrada 2,9 s · Texto 0,3 s · Voz 2,9 s`), solo si el
/// recorrido tiene al menos 2 fases.
fn phase_breakdown(snapshot: &Snapshot) -> Option<String> {
    let durations = phase_durations(snapshot);
    if durations.len() < 2 {
        return None;
    }
    Some(
        durations
            .iter()
            .map(|(title, elapsed)| format!("{title} {}", fmt::duration(*elapsed)))
            .collect::<Vec<_>>()
            .join(&format!(" {DOT} ")),
    )
}

/// Línea de cierre de un comando: `✓ <acción> en <duración>` seguida de
/// ` · <extra>` por cada extra.
pub fn closing_line(color: bool, action: &str, elapsed: Duration, extras: &[String]) -> String {
    let mut line = format!(
        "{} {action} en {}",
        paint_if(color, Tone::Ok, OK),
        fmt::duration(elapsed)
    );
    for extra in extras {
        line.push_str(&format!(" {DOT} {extra}"));
    }
    line
}

/// Líneas de un resultado por stdout. Con terminal, el texto se ajusta a
/// `columns` y cada línea lleva `<sangría>│ ` delante, con el texto en negrita y
/// sin etiqueta; sin ella, una sola línea `<Etiqueta>: <texto>` para que un
/// script lo lea.
pub fn result_lines(
    stdout_tty: bool,
    color: bool,
    indent: usize,
    label: Option<&str>,
    text: &str,
    columns: usize,
) -> Vec<String> {
    if !stdout_tty {
        return vec![match label {
            Some(label) => format!("{label}: {text}"),
            None => text.to_string(),
        }];
    }
    // Sangría, barra y espacio, más una columna libre al final para que una
    // línea llena no fuerce el salto de la terminal.
    let room = columns
        .saturating_sub(indent + RESULT.chars().count() + 2)
        .max(MIN_RESULT_WIDTH);
    let pad = " ".repeat(indent);
    fmt::wrap(text, room)
        .into_iter()
        .map(|part| format!("{pad}{RESULT} {}", paint_if(color, Tone::Strong, &part)))
        .collect()
}

/// Ancho mínimo del texto de un resultado con terminal, para que una terminal
/// muy estrecha no lo parta carácter a carácter.
const MIN_RESULT_WIDTH: usize = 20;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::test_capture::{err, normalize, out};
    use crate::line::CLEAR_LINE;
    use crate::report::{OpenSurface, PhaseSpec, Pipeline};
    use crate::stage;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// ¿Hay alguna superficie abierta en el registro?
    fn surface_open() -> bool {
        report::lock().surface() != OpenSurface::None
    }

    fn lines_of(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    fn voice_pipeline() -> Pipeline {
        Pipeline::new(vec![
            PhaseSpec {
                id: "input",
                title: "Entrada",
                stages: vec![&stage::CAPTURING],
            },
            PhaseSpec {
                id: "text",
                title: "Texto",
                stages: vec![&stage::TRANSCRIBING, &stage::TRANSLATING],
            },
            PhaseSpec {
                id: "voice",
                title: "Voz",
                stages: vec![&stage::SYNTHESIZING, &stage::PLAYING],
            },
        ])
    }

    fn record(
        done: Option<&'static str>,
        number: Option<usize>,
        outcome: StageOutcome,
    ) -> StageRecord {
        let start = Instant::now();
        StageRecord {
            id: 0,
            label: "x",
            active: "Sintetizando…",
            done,
            item: None,
            phase: None,
            number,
            start,
            end: Some(start + Duration::from_millis(1400)),
            outcome,
            note: None,
        }
    }

    /// Ejecuta un recorrido completo de tres fases y devuelve lo que salió por
    /// stderr y por stdout, con los tiempos normalizados.
    fn run_dub(machine: bool, tty: bool, stdout_tty: bool) -> (String, String) {
        let _g = report::test_guard();
        line::set_machine_mode(machine);
        report::declare(voice_pipeline());
        line::context("Doblaje es → en · voz default");
        let mut progress = PhaseProgress::for_test(None, tty);
        progress.machine = machine;
        progress.stdout_tty = stdout_tty;
        progress.phase(&stage::VALIDATING);
        progress.phase(&stage::CAPTURING);
        progress.end_stage();
        progress.phase(&stage::TRANSCRIBING);
        progress.result(Some("Transcripción"), "Hola, mi nombre es Cristian.");
        progress.phase(&stage::TRANSLATING);
        line::warn("traducción con baja confianza");
        progress.result(Some("Traducción"), "Hello, my name is Cristian.");
        progress.phase(&stage::SYNTHESIZING);
        progress.note("primer audio 0,6 s");
        progress.overlap(&stage::PLAYING, Instant::now());
        progress.end_stage_at(&stage::SYNTHESIZING, Instant::now());
        progress.finish("Doblaje completado", &["primer audio 0,6 s".to_string()]);
        (normalize(&err()), normalize(&out()))
    }

    #[test]
    fn stage_line_formats_every_outcome() {
        // La guarda serializa con las pruebas que activan el modo anidado, que es
        // estado global y antepondría su sangría a las líneas de esta prueba.
        let _g = report::test_guard();
        let layout = Layout {
            total: 5,
            phases: 3,
            text_width: 19,
        };
        let done = Some("Audio sintetizado");
        let numbered = |outcome| stage_line(false, &layout, 12, &record(done, Some(4), outcome));
        assert_eq!(
            numbered(StageOutcome::Ok).as_deref(),
            Some("  [4/5] ✓ Audio sintetizado    1,4 s")
        );
        assert_eq!(
            numbered(StageOutcome::Failed).as_deref(),
            Some("  [4/5] ✗ Sintetizando…        1,4 s")
        );
        assert_eq!(
            numbered(StageOutcome::Interrupted).as_deref(),
            Some("  [4/5] ✗ Sintetizando…        1,4 s · interrumpido")
        );
        assert_eq!(
            numbered(StageOutcome::Skipped("ya existía".into())).as_deref(),
            Some("  [4/5] ○ Sintetizando…              · ya existía"),
            "el motivo cae en la columna del detalle"
        );
        assert_eq!(numbered(StageOutcome::Transient), None);
        assert_eq!(
            stage_line(false, &layout, 12, &record(None, Some(4), StageOutcome::Ok)),
            None,
            "una etapa sin participio no deja fila terminada"
        );
        let mut with_note = record(Some("Audio leído"), None, StageOutcome::Ok);
        with_note.note = Some("52,0 MB".into());
        assert_eq!(
            stage_line(false, &layout, 12, &with_note).as_deref(),
            Some("✓ Audio leído   1,4 s · 52,0 MB")
        );
        assert_eq!(
            stage_line(
                true,
                &layout,
                12,
                &record(Some("Ok"), None, StageOutcome::Ok)
            )
            .as_deref(),
            Some("\x1b[32m✓\x1b[0m Ok            \x1b[2m1,4 s\x1b[0m")
        );
        let single = Layout {
            total: 1,
            phases: 1,
            text_width: 17,
        };
        assert_eq!(
            stage_line(false, &single, 12, &record(done, Some(1), StageOutcome::Ok)).as_deref(),
            Some("✓ Audio sintetizado  1,4 s"),
            "con una sola etapa numerada no hay [n/N]"
        );
        let mut item = record(done, Some(4), StageOutcome::Interrupted);
        item.item = Some("parakeet-tdt-v3".into());
        assert_eq!(
            stage_line(false, &layout, 12, &item).as_deref(),
            Some("  [4/5] ✗ parakeet-tdt-v3      1,4 s · interrumpido"),
            "el nombre del elemento ancla la fila en cualquier estado"
        );
    }

    #[test]
    fn closing_line_joins_the_extras() {
        assert_eq!(
            closing_line(false, "Doblaje listo", Duration::from_secs(12), &[]),
            "✓ Doblaje listo en 12,0 s"
        );
        assert_eq!(
            closing_line(
                false,
                "Doblaje listo",
                Duration::from_secs(12),
                &["primer audio 1,2 s".to_string(), "RTF 0,5".to_string()]
            ),
            "✓ Doblaje listo en 12,0 s · primer audio 1,2 s · RTF 0,5"
        );
    }

    #[test]
    fn result_lines_depend_on_stdout_being_a_terminal() {
        assert_eq!(result_lines(false, false, 8, None, "hola", 80), ["hola"]);
        assert_eq!(
            result_lines(false, false, 8, Some("Texto"), "hola", 80),
            ["Texto: hola"]
        );
        assert_eq!(
            result_lines(true, false, 8, None, "hola", 80),
            ["        │ hola"]
        );
        assert_eq!(
            result_lines(true, false, 2, Some("Texto"), "hola", 80),
            ["  │ hola"],
            "con terminal no hay etiqueta"
        );
        assert_eq!(
            result_lines(true, true, 2, None, "hola", 80),
            ["  │ \x1b[1mhola\x1b[0m"]
        );
    }

    /// `result` escribe el texto largo ajustado al ancho de la terminal, con la
    /// barra en cada línea, tanto en stdout como en la copia de stderr; la copia
    /// sin terminal sigue siendo una línea con su etiqueta.
    #[test]
    fn result_wraps_on_stdout_and_on_the_stderr_copy_only_with_a_terminal() {
        let _g = report::test_guard();
        report::declare(voice_pipeline());
        let long = "uno dos tres cuatro cinco seis siete ocho nueve diez once doce";
        let wrapped = [
            "        │ uno dos tres cuatro cinco",
            "        │ seis siete ocho nueve diez",
            "        │ once doce",
        ];
        let mut progress = PhaseProgress::for_test(None, true);
        progress.width = Some(40);
        progress.stdout_tty = true;
        progress.phase(&stage::TRANSCRIBING);
        progress.result(Some("Transcripción"), long);
        assert_eq!(lines_of(&normalize(&out())), wrapped);

        let mut progress = PhaseProgress::for_test(None, false);
        progress.width = Some(40);
        progress.stdout_tty = false;
        progress.phase(&stage::TRANSCRIBING);
        progress.result(Some("Transcripción"), long);
        assert!(
            err().contains(&format!("│ Transcripción: {long}\n")),
            "{}",
            err()
        );
    }

    /// Con terminal, un texto largo se ajusta al ancho y cada línea de
    /// continuación repite la sangría y la barra; sin terminal sigue siendo una
    /// sola línea.
    #[test]
    fn a_long_result_wraps_to_the_width_with_the_bar_on_every_line() {
        let text = "uno dos tres cuatro cinco seis siete ocho nueve diez";
        let lines = result_lines(true, false, 4, None, text, 30);
        assert_eq!(
            lines,
            [
                "    │ uno dos tres cuatro",
                "    │ cinco seis siete ocho",
                "    │ nueve diez"
            ]
        );
        assert!(
            lines.iter().all(|line| line.chars().count() <= 29),
            "{lines:?}"
        );
        assert_eq!(
            result_lines(false, false, 4, Some("Texto"), text, 30),
            [format!("Texto: {text}")]
        );
    }

    /// Estructura completa de tres fases sin terminal: cabecera, mapa, títulos,
    /// `[n/N]`, `│` con etiqueta por stderr, `⚠` bajo su etapa, separador,
    /// cierre y desglose.
    #[test]
    fn three_phases_render_the_full_structure() {
        let (stderr, stdout) = run_dub(false, false, false);
        let expected = [
            "Doblaje es → en · voz default",
            "Entrada → Texto → Voz",
            "",
            "Entrada",
            "  [1/5] ● Grabando…",
            "  [1/5] ✓ Audio grabado      <t>",
            "",
            "Texto",
            "  [2/5] ● Transcribiendo…",
            "  [2/5] ✓ Audio transcrito   <t>",
            "        │ Transcripción: Hola, mi nombre es Cristian.",
            "  [3/5] ● Traduciendo…",
            "        ⚠ traducción con baja confianza.",
            "  [3/5] ✓ Texto traducido    <t>",
            "        │ Traducción: Hello, my name is Cristian.",
            "",
            "Voz",
            "  [4/5] ● Sintetizando…",
            "  [5/5] ● Reproduciendo…",
            "  [4/5] ✓ Audio sintetizado  <t> · primer audio <t>",
            "  [5/5] ✓ Audio reproducido  <t>",
            "──────────────────────────────────────────────────",
            "✓ Doblaje completado en <t> · primer audio <t>",
            "  Entrada <t> · Texto <t> · Voz <t>",
        ];
        assert_eq!(lines_of(&stderr), expected, "{stderr}");
        assert_eq!(
            lines_of(&stdout),
            [
                "Transcripción: Hola, mi nombre es Cristian.",
                "Traducción: Hello, my name is Cristian."
            ]
        );
    }

    /// El stderr es idéntico con y sin modo máquina, en los dos modos de
    /// terminal.
    #[test]
    fn machine_mode_leaves_stderr_untouched() {
        for tty in [false, true] {
            for stdout_tty in [false, true] {
                let normal = run_dub(false, tty, stdout_tty).0;
                let (machine, machine_out) = run_dub(true, tty, stdout_tty);
                // En modo máquina stdout lleva el JSON, no los resultados: la
                // copia por stderr es la de «stdout sin terminal», así que solo
                // coincide con el modo normal cuando stdout tampoco es terminal.
                assert_eq!(machine_out, "", "tty={tty}");
                if !stdout_tty {
                    assert_eq!(normal, machine, "tty={tty}");
                } else {
                    assert!(machine.contains("        │ "), "{machine}");
                    // Salvo las líneas `│`, el stderr es el mismo.
                    let without_results = |text: &str| {
                        text.lines()
                            .filter(|line| !line.contains('│'))
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    assert_eq!(without_results(&normal), without_results(&machine));
                }
            }
        }
    }

    /// `result` en sus cuatro combinaciones de terminal.
    #[test]
    fn result_goes_to_the_channels_each_combination_asks_for() {
        for (tty, stdout_tty) in [(false, false), (true, false), (false, true), (true, true)] {
            let (stderr, stdout) = run_dub(false, tty, stdout_tty);
            let in_stderr = stderr.contains("        │ ");
            let labelled = stderr.contains("        │ Transcripción: ");
            match (tty, stdout_tty) {
                (false, false) => {
                    assert!(labelled, "{stderr}");
                    assert!(stdout.contains("Transcripción: Hola"), "{stdout}");
                }
                (true, false) => {
                    assert!(in_stderr && !labelled, "{stderr}");
                    assert!(stdout.contains("Transcripción: Hola"), "{stdout}");
                }
                (false, true) | (true, true) => {
                    assert!(!in_stderr, "{stderr}");
                    assert!(stdout.contains("        │ Hola, mi nombre"), "{stdout}");
                }
            }
        }
    }

    /// Con dos fases y una sola etapa declarada por fase se numera `[1/2]` y
    /// `[2/2]`; con una sola fase no hay título ni mapa ni desglose.
    #[test]
    fn a_single_phase_has_numbers_but_no_titles_map_or_breakdown() {
        let _g = report::test_guard();
        report::declare(Pipeline::new(vec![PhaseSpec {
            id: "voice",
            title: "Voz",
            stages: vec![&stage::SYNTHESIZING, &stage::PLAYING],
        }]));
        line::context("Lectura en voz alta es · voz default");
        let progress = PhaseProgress::for_test(None, false);
        progress.phase(&stage::SYNTHESIZING);
        progress.phase(&stage::PLAYING);
        progress.finish("Lectura completada", &[]);
        assert_eq!(
            lines_of(&normalize(&err())),
            [
                "Lectura en voz alta es · voz default",
                "",
                "  [1/2] ● Sintetizando…",
                "  [1/2] ✓ Audio sintetizado  <t>",
                "  [2/2] ● Reproduciendo…",
                "  [2/2] ✓ Audio reproducido  <t>",
                "──────────────────────────────────────────────────",
                "✓ Lectura completada en <t>",
            ]
        );
    }

    /// Sin recorrido declarado las etapas no se numeran y alinean a 12 como
    /// mínimo.
    #[test]
    fn without_a_pipeline_stages_are_unnumbered_and_aligned() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, false);
        progress.phase(&stage::READING);
        progress.phase(&stage::TRANSCRIBING);
        progress.finish("Listo", &[]);
        assert_eq!(
            lines_of(&normalize(&err())),
            [
                "● Leyendo el audio…",
                "✓ Audio leído        <t>",
                "● Transcribiendo…",
                "✓ Audio transcrito   <t>",
                "✓ Listo en <t>"
            ]
        );
    }

    /// Sin terminal, una etapa permanente se anuncia una vez y deja su línea
    /// terminada; una transitoria no escribe nada.
    #[test]
    fn permanent_stage_without_tty_announces_once_and_leaves_a_done_line() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, false);
        progress.phase(&stage::VALIDATING);
        progress.phase(&stage::READING);
        progress.tick();
        progress.phase(&stage::READING);
        assert_eq!(lines_of(&progress.captured()), ["● Leyendo el audio…"]);
        progress.phase(&stage::TRANSCRIBING);
        let text = progress.captured();
        let all = lines_of(&text);
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(normalize(&all[1]), "✓ Audio leído        <t>");
        assert_eq!(all[2], "● Transcribiendo…");
        assert!(!text.contains('\r') && !text.contains('\x1b'));
    }

    /// `○` con su motivo, con el título de su fase si le toca, y `✗` al fallar.
    #[test]
    fn skipped_and_failed_stages_leave_their_symbols() {
        let _g = report::test_guard();
        report::declare(Pipeline::new(vec![
            PhaseSpec {
                id: "text",
                title: "Texto",
                stages: vec![&stage::TRANSLATING],
            },
            PhaseSpec {
                id: "save",
                title: "Guardado",
                stages: vec![&stage::SAVING_AUDIO],
            },
        ]));
        let progress = PhaseProgress::for_test(None, false);
        progress.skip(&stage::TRANSLATING, "ya existía");
        progress.phase(&stage::SAVING_AUDIO);
        progress.fail_current();
        assert_eq!(
            lines_of(&normalize(&err())),
            [
                "Texto",
                "  [1/2] ○ Traduciendo…           · ya existía",
                "",
                "Guardado",
                "  [2/2] ● Guardando…",
                "  [2/2] ✗ Guardando…       <t>",
            ]
        );
        let snap = report::snapshot();
        assert_eq!(
            snap.stages[0].outcome,
            StageOutcome::Skipped("ya existía".into())
        );
        assert_eq!(snap.stages[1].outcome, StageOutcome::Failed);
    }

    /// En modo anidado, las etapas, los avisos y el anuncio sin terminal llevan
    /// delante 8 espacios, y la línea viva con terminal también.
    #[test]
    fn nested_mode_indents_stages_warnings_and_the_live_line() {
        let _g = report::test_guard();
        line::set_nested(true);
        let indent = " ".repeat(8);

        // Sin ninguna etapa mostrada, el aviso sale como `Aviso:` con la sangría.
        line::warn("antes de las etapas");
        let progress = PhaseProgress::for_test(None, false);
        progress.phase(&stage::CAPTURING);
        progress.end_stage();
        progress.phase(&stage::TRANSCRIBING);
        progress.fail_current();
        line::warn("bajo la etapa");
        let text = normalize(&err());
        let lines = lines_of(&text);
        assert_eq!(lines[0], format!("{indent}Aviso: antes de las etapas."));
        assert_eq!(lines[1], format!("{indent}● Grabando…"));
        assert_eq!(lines[2], format!("{indent}✓ Audio grabado  <t>"));
        assert_eq!(lines[3], format!("{indent}● Transcribiendo…"));
        assert_eq!(lines[4], format!("{indent}✗ Transcribiendo…   <t>"));
        assert_eq!(lines[5], format!("{indent}  ⚠ bajo la etapa."));

        // Con terminal, la fila viva empieza por la sangría, sin número, y
        // descuenta su ancho.
        report::lock().reset();
        line::reset_for_tests();
        line::set_nested(true);
        let mut live = PhaseProgress::for_test(None, true);
        live.phase(&stage::CAPTURING);
        live.live_detail(&stage::CAPTURING, "0:05 / 0:40");
        let painted = normalize(&live.captured());
        assert!(
            painted.ends_with(&format!(
                "\r\x1b[2K{indent}● Grabando…      <t> · 0:05 / 0:40"
            )),
            "{painted:?}"
        );
        live.width = Some(30);
        live.live_detail(
            &stage::CAPTURING,
            "un detalle vivo muy largo que no cabe en el ancho",
        );
        let clipped = live.captured();
        let last = clipped.rsplit("\r\x1b[2K").next().unwrap_or_default();
        assert!(last.starts_with(&indent), "{last:?}");
        assert!(last.chars().count() <= 29, "{last:?}");
        let _ = live.close();
    }

    /// El desglose por fase suma exactamente el total y las transitorias
    /// previas cuentan en la primera.
    #[test]
    fn the_breakdown_adds_up_to_the_total() {
        let _g = report::test_guard();
        report::declare(voice_pipeline());
        let progress = PhaseProgress::for_test(None, false);
        progress.phase(&stage::VALIDATING);
        std::thread::sleep(Duration::from_millis(20));
        progress.phase(&stage::CAPTURING);
        std::thread::sleep(Duration::from_millis(20));
        progress.phase(&stage::TRANSCRIBING);
        std::thread::sleep(Duration::from_millis(20));
        progress.phase(&stage::SYNTHESIZING);
        std::thread::sleep(Duration::from_millis(20));
        progress.end_stage();
        let snap = report::snapshot();
        let parts = phase_durations(&snap);
        assert_eq!(parts.len(), 3);
        assert_eq!(
            parts.iter().map(|(_, d)| *d).sum::<Duration>(),
            snap.total()
        );
        assert!(parts[0].1 >= Duration::from_millis(40), "{parts:?}");
        let _ = progress.close();
    }

    #[test]
    fn discard_stage_leaves_no_done_line() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, false);
        progress.phase(&stage::DENOISING);
        progress.discard_stage();
        progress.phase(&stage::DENOISING);
        progress.end_stage();
        let all = lines_of(&progress.captured());
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(all[0], "● Eliminando el ruido…");
        assert_eq!(all[1], "● Eliminando el ruido…");
        assert_eq!(normalize(&all[2]), "✓ Ruido eliminado       <t>");
        assert_eq!(report::snapshot().stages.len(), 1);
    }

    #[test]
    fn end_stage_closes_the_current_stage_once() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, false);
        progress.phase(&stage::PLAYING);
        progress.end_stage();
        progress.end_stage();
        let before = progress.captured();
        assert_eq!(lines_of(&before).len(), 2, "{before}");
        let _ = progress.close();
        assert_eq!(err(), before, "cerrar después no repite la línea terminada");
    }

    /// En modo de etapa única, cerrar una etapa permanente no escribe su línea
    /// `✓`, con o sin terminal y con o sin modo máquina; sin terminal queda el
    /// anuncio. La etapa queda en el registro.
    #[test]
    fn single_stage_closes_without_its_line_in_every_mode() {
        let _g = report::test_guard();
        for tty in [false, true] {
            for machine in [false, true] {
                for use_end_stage in [false, true] {
                    let mut progress = PhaseProgress::for_test(None, tty).single_stage();
                    progress.machine = machine;
                    progress.phase(&stage::TRANSLATING);
                    if use_end_stage {
                        progress.end_stage();
                    }
                    let _ = progress.close();
                    let text = err();
                    assert!(!text.contains('✓'), "tty={tty} machine={machine}: {text}");
                    if !tty {
                        assert_eq!(text, "● Traduciendo…\n");
                    }
                    assert!(report::snapshot().stages[0].end.is_some());
                    report::lock().reset();
                    line::reset_for_tests();
                }
            }
        }
    }

    /// Una etapa transitoria declarada en el recorrido deja su fila `✓` con el
    /// participio.
    #[test]
    fn a_declared_transient_stage_leaves_its_done_row() {
        let _g = report::test_guard();
        report::declare(Pipeline::new(vec![PhaseSpec {
            id: "stop",
            title: "Parada",
            stages: vec![&stage::STOPPING, &stage::STARTING],
        }]));
        let progress = PhaseProgress::for_test(None, false);
        progress.phase(&stage::STOPPING);
        progress.note("pid 4242");
        progress.phase(&stage::STARTING);
        assert_eq!(
            lines_of(&normalize(&progress.captured())),
            [
                "  [1/2] ● Deteniendo el daemon…",
                "  [1/2] ✓ Daemon detenido        <t> · pid 4242",
                "  [2/2] ● Iniciando el daemon…"
            ]
        );
        assert_eq!(report::snapshot().stages[0].outcome, StageOutcome::Ok);
    }

    /// El mismo `label` conserva el reloj, recarga el texto y cambia el
    /// detalle.
    #[test]
    fn same_label_keeps_the_clock_and_replaces_the_detail() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, false);
        progress.phase_detail(&stage::SYNTHESIZING, "esperando turno");
        let started = progress.lock().current.as_ref().unwrap().started;
        std::thread::sleep(Duration::from_millis(5));
        progress.phase_detail(&stage::SYNTHESIZING, "calentando el motor");
        let current_started = progress.lock().current.as_ref().unwrap().started;
        assert_eq!(current_started, started, "el reloj no se reinicia");
        assert_eq!(
            progress.lock().current.as_ref().unwrap().detail.as_deref(),
            Some("calentando el motor")
        );
        progress.phase(&stage::SYNTHESIZING);
        assert_eq!(progress.lock().current.as_ref().unwrap().detail, None);
        assert_eq!(
            lines_of(&progress.captured()),
            ["● Sintetizando… · esperando turno"],
            "el mismo label no vuelve a anunciar la etapa"
        );
    }

    #[test]
    fn permanent_stage_without_tty_beats_when_due() {
        let _g = report::test_guard();
        let mut progress = PhaseProgress::for_test(None, false);
        progress.beat_every = Duration::ZERO;
        progress.phase(&stage::DOWNLOADING);
        progress.tick();
        progress.tick();
        assert_eq!(
            lines_of(&normalize(&progress.captured())),
            [
                "● Descargando el programa…",
                "● Descargando el programa…  <t>",
                "● Descargando el programa…  <t>"
            ]
        );
        drop(progress);
        let mut quiet = PhaseProgress::for_test(None, false);
        quiet.beat_every = Duration::from_secs(3600);
        report::lock().reset();
        line::reset_for_tests();
        quiet.phase(&stage::DOWNLOADING);
        quiet.tick();
        assert_eq!(lines_of(&quiet.captured()).len(), 1);
    }

    /// Con terminal, la etapa se pinta sobre la misma línea y una transitoria
    /// se borra sin dejar nada.
    #[test]
    fn tty_paints_in_place_and_clears_a_transient_stage() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, true);
        progress.phase(&stage::VALIDATING);
        assert!(surface_open());
        progress.phase(&stage::READING);
        let text = progress.captured();
        assert!(text.starts_with("\r\x1b[2K● Validando…    0,"), "{text:?}");
        assert!(!text.contains('✓'), "{text:?}");
        progress.tick();
        let _ = progress.close();
        assert!(!surface_open());
    }

    #[test]
    fn tty_permanent_stage_is_replaced_by_its_done_line() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, true);
        progress.phase(&stage::READING);
        progress.phase(&stage::TRANSCRIBING);
        assert!(progress.captured().contains("\r\x1b[2K✓ Audio leído "));
        let _ = progress.close();
    }

    #[test]
    fn yield_line_is_idempotent_and_reclaim_paints_again() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, true);
        progress.phase(&stage::READING);
        progress.yield_line();
        progress.yield_line();
        let text = progress.captured();
        assert_eq!(text.matches("● Leyendo").count(), 1);
        assert_eq!(
            text.matches(CLEAR_LINE).count(),
            2,
            "pintar + ceder una vez"
        );
        assert!(!surface_open());
        progress.reclaim();
        assert!(surface_open());
        assert_eq!(progress.captured().matches("● Leyendo").count(), 2);
        let _ = progress.close();
    }

    #[test]
    fn a_console_warning_takes_the_line_and_tick_reopens_it() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, true);
        progress.phase(&stage::READING);
        assert!(surface_open());
        line::warn("prueba de cesión por aviso");
        assert!(!surface_open());
        progress.yield_line();
        assert_eq!(progress.captured().matches(CLEAR_LINE).count(), 2);
        progress.tick();
        assert!(surface_open());
        let _ = progress.close();
    }

    /// Declara dos modelos descargados como lista de elementos.
    fn declare_downloads() {
        report::declare(Pipeline::new(vec![PhaseSpec {
            id: "models",
            title: "Modelos",
            stages: vec![&stage::DOWNLOADING, &stage::DOWNLOADING],
        }]));
        let names = ["parakeet-tdt-v3", "qwen3-tts-0.6b-base"].map(String::from);
        report::declare_items(&stage::DOWNLOADING, &names);
    }

    /// Una lista de elementos pinta el nombre en todos los estados, con el
    /// gerundio en minúscula como detalle, y la fila interrumpida lo conserva.
    #[test]
    fn list_rows_keep_the_item_name_in_every_state() {
        let _g = report::test_guard();
        declare_downloads();
        let progress = PhaseProgress::for_test(None, false);
        progress.phase_item(&stage::DOWNLOADING, "parakeet-tdt-v3", "descargando");
        progress.note("670 MB · 36,9 MB/s");
        progress.phase_item(&stage::DOWNLOADING, "qwen3-tts-0.6b-base", "descargando");
        progress.interrupt();
        line::special_closing(line::SpecialClosing::Interrupted);
        assert_eq!(
            lines_of(&normalize(&err())),
            [
                "  [1/2] ● parakeet-tdt-v3 · descargando",
                "  [1/2] ✓ parakeet-tdt-v3      <t> · 670 MB · 36,9 MB/s",
                "  [2/2] ● qwen3-tts-0.6b-base · descargando",
                "  [2/2] ✗ qwen3-tts-0.6b-base  <t> · interrumpido",
                "──────────────────────────────────────────────────",
                "Interrumpido en <t>",
            ]
        );
        let snap = report::snapshot();
        assert_eq!(snap.stages[0].item.as_deref(), Some("parakeet-tdt-v3"));
        assert_eq!(snap.stages[1].item.as_deref(), Some("qwen3-tts-0.6b-base"));
    }

    /// Un elemento omitido y uno fallido llevan su nombre y la rejilla.
    #[test]
    fn skipped_and_failed_list_rows_keep_the_item_name() {
        let _g = report::test_guard();
        declare_downloads();
        let progress = PhaseProgress::for_test(None, false);
        progress.skip_item(&stage::DOWNLOADING, "parakeet-tdt-v3", "ya descargado");
        progress.phase_item(&stage::DOWNLOADING, "qwen3-tts-0.6b-base", "descargando");
        progress.fail_current();
        assert_eq!(
            lines_of(&normalize(&err())),
            [
                "  [1/2] ○ parakeet-tdt-v3            · ya descargado",
                "  [2/2] ● qwen3-tts-0.6b-base · descargando",
                "  [2/2] ✗ qwen3-tts-0.6b-base  <t>",
            ]
        );
    }

    /// Con terminal, `live_detail` repinta el detalle de la fila viva y el
    /// recorte conserva el prefijo, el símbolo y el tiempo: primero cede el
    /// detalle y después el texto.
    #[test]
    fn the_live_row_is_clipped_keeping_the_time() {
        let _g = report::test_guard();
        declare_downloads();
        let mut progress = PhaseProgress::for_test(None, true);
        progress.width = Some(100);
        progress.phase_item(&stage::DOWNLOADING, "parakeet-tdt-v3", "descargando");
        let detail = "descargando · 40 % · 233 KB/670 MB · 83 KB/s";
        progress.live_detail(&stage::DOWNLOADING, detail);
        let text = progress.captured();
        let last = text.rsplit(CLEAR_LINE).next().unwrap_or_default();
        assert_eq!(last.chars().count(), 83, "{last:?}");
        assert_eq!(
            normalize(last),
            "  [1/2] ● parakeet-tdt-v3      <t> · descargando · 40 % · 233 KB/670 MB · 83 KB/s"
        );
        progress.width = Some(45);
        progress.live_detail(&stage::DOWNLOADING, detail);
        let text = progress.captured();
        let last = text.rsplit(CLEAR_LINE).next().unwrap_or_default();
        assert_eq!(last.chars().count(), 44, "{last:?}");
        assert_eq!(last, "  [1/2] ● parakeet-tdt-v3      0,0 s · desc…");
        progress.width = Some(38);
        progress.live_detail(&stage::DOWNLOADING, detail);
        let text = progress.captured();
        let last = text.rsplit(CLEAR_LINE).next().unwrap_or_default();
        assert_eq!(last, "  [1/2] ● parakeet-tdt-v3      0,0 s");
        progress.width = Some(20);
        progress.live_detail(&stage::DOWNLOADING, detail);
        let text = progress.captured();
        let last = text.rsplit(CLEAR_LINE).next().unwrap_or_default();
        assert_eq!(last, "  [1/2] ● p…  0,0 s");
        let _ = progress.close();
    }

    /// Sin terminal, `live_detail` no escribe nada.
    #[test]
    fn live_detail_writes_nothing_without_a_terminal() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, false);
        progress.phase(&stage::DOWNLOADING);
        let before = progress.captured();
        progress.live_detail(&stage::DOWNLOADING, "descargando · 40 %");
        assert_eq!(progress.captured(), before);
    }

    /// El símbolo de la grabación es rojo solo con color; el resto de filas
    /// `●` va sin color.
    #[test]
    fn the_recording_symbol_is_red_only_with_color() {
        let _g = report::test_guard();
        let mut progress = PhaseProgress::for_test(None, true);
        progress.color = true;
        progress.phase(&stage::CAPTURING);
        let text = progress.captured();
        let last = text.rsplit(CLEAR_LINE).next().unwrap_or_default();
        assert!(last.starts_with("\x1b[31m●\x1b[0m Grabando…"), "{last:?}");
        progress.phase(&stage::READING);
        let text = progress.captured();
        let last = text.rsplit(CLEAR_LINE).next().unwrap_or_default();
        assert!(last.starts_with("● Leyendo el audio…"), "{last:?}");
        let _ = progress.close();

        report::lock().reset();
        line::reset_for_tests();
        let mut plain = PhaseProgress::for_test(None, true);
        plain.color = false;
        plain.phase(&stage::CAPTURING);
        let text = plain.captured();
        let last = text.rsplit(CLEAR_LINE).next().unwrap_or_default();
        assert!(last.starts_with("● Grabando…"), "{last:?}");
        assert!(!last.contains('\x1b'), "{last:?}");
        let _ = plain.close();
    }

    /// Tras el eco de un Enter el indicador sube una línea antes de borrar,
    /// con y sin modo máquina; sin terminal no escribe nada.
    #[test]
    fn climb_echoed_enter_moves_up_before_clearing_in_every_mode() {
        let _g = report::test_guard();
        for machine in [false, true] {
            let mut progress = PhaseProgress::for_test(None, true);
            progress.machine = machine;
            progress.phase(&stage::CAPTURING);
            progress.live_detail(&stage::CAPTURING, "máximo 0:40");
            progress.climb_echoed_enter();
            progress.phase(&stage::VALIDATING);
            assert!(
                progress
                    .captured()
                    .contains("\x1b[1A\r\x1b[2K✓ Audio grabado"),
                "machine={machine}: {:?}",
                progress.captured()
            );
            let _ = progress.close();
            report::lock().reset();
            line::reset_for_tests();
        }
        let plain = PhaseProgress::for_test(None, false);
        plain.phase(&stage::CAPTURING);
        plain.climb_echoed_enter();
        assert!(!plain.captured().contains("\x1b[1A"));
    }

    /// `AVI_NO_PROGRESS` silencia las líneas de etapa y los latidos, también con
    /// terminal, pero no los `│` ni el cierre.
    #[test]
    fn no_progress_silences_the_stage_lines_only() {
        let _g = report::test_guard();
        for tty in [true, false] {
            report::lock().reset();
            line::reset_for_tests();
            let progress = PhaseProgress::for_test(Some("1"), tty);
            progress.phase(&stage::READING);
            progress.tick();
            progress.yield_line();
            progress.reclaim();
            progress.phase(&stage::TRANSCRIBING);
            progress.live_detail(&stage::TRANSCRIBING, "x");
            assert_eq!(err(), "", "tty = {tty}");
            progress.result(Some("Texto"), "hola");
            let expected = if tty {
                "  │ hola\n"
            } else {
                "  │ Texto: hola\n"
            };
            assert_eq!(err(), expected);
            progress.finish("Listo", &[]);
            assert!(err().ends_with("✓ Listo en 0,0 s\n"), "{}", err());
        }
    }

    #[test]
    fn empty_no_progress_value_does_not_silence() {
        assert!(!silenced_by(Some("")));
        assert!(!silenced_by(None));
        assert!(silenced_by(Some("0")));
        assert!(silenced_by(Some("1")));
    }

    #[test]
    fn close_and_drop_leave_no_open_line() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, true);
        progress.phase(&stage::READING);
        let elapsed = progress.close();
        assert!(elapsed < Duration::from_secs(60));
        assert!(!surface_open());

        let abandoned = PhaseProgress::for_test(None, true);
        abandoned.phase(&stage::READING);
        assert!(surface_open());
        abandoned.fail();
        assert!(!surface_open());
    }

    /// `fail` pinta `✗` con el gerundio de la etapa y la registra como fallida.
    #[test]
    fn fail_paints_the_failure_line_instead_of_the_done_line() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, true);
        progress.phase(&stage::READING);
        progress.fail();
        let text = err();
        assert!(!text.contains('✓'), "{text:?}");
        assert!(text.contains("✗ Leyendo el audio…"), "{text:?}");
        assert!(!surface_open());
        assert_eq!(report::snapshot().stages[0].outcome, StageOutcome::Failed);
    }

    #[test]
    fn while_running_ticks_during_the_work_and_returns_its_value() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, false);
        let not_send = std::rc::Rc::new(7u32);
        assert_eq!(progress.while_running(|| *not_send + 1), 8);
    }

    #[test]
    fn while_running_ticks_during_long_work_and_stops_after() {
        let _g = report::test_guard();
        let mut progress = PhaseProgress::for_test(None, false);
        progress.beat_every = Duration::ZERO;
        progress.phase(&stage::DOWNLOADING);
        let value = progress.while_running(|| {
            std::thread::sleep(WHILE_RUNNING_TICK * 2 + Duration::from_millis(100));
            3u32
        });
        assert_eq!(value, 3);
        let beats = |p: &PhaseProgress| p.captured().matches("● Descargando el programa…").count();
        let at_return = beats(&progress);
        assert!(
            at_return >= 1,
            "el trabajo largo debe repintar: {at_return}"
        );
        std::thread::sleep(WHILE_RUNNING_TICK + Duration::from_millis(100));
        assert_eq!(beats(&progress), at_return, "ningún repintado tras volver");
    }

    #[test]
    fn while_running_stops_the_helper_when_the_work_panics() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, false);
        let ticks = AtomicUsize::new(0);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            progress.while_running(|| {
                ticks.fetch_add(1, Ordering::Relaxed);
                panic!("trabajo fallido");
            })
        }));
        assert!(outcome.is_err());
        assert_eq!(ticks.load(Ordering::Relaxed), 1);
    }

    const FIVE: [&str; 5] = [
        "opus-mt-es-en",
        "opus-mt-en-es",
        "parakeet-tdt-v3",
        "dpdfnet8",
        "qwen3-tts-0.6b-base",
    ];

    /// Muestra con 4,9 s transcurridos.
    fn sample(completed: u64, total: u64, speed: u64) -> DownloadSample {
        DownloadSample {
            completed,
            total,
            speed,
            elapsed: Duration::from_millis(4900),
        }
    }

    fn five_models() -> Vec<DownloadModel<'static>> {
        FIVE.iter()
            .map(|name| DownloadModel {
                name,
                expected_bytes: None,
            })
            .collect()
    }

    /// Indicador con terminal de 100 columnas, donde la tabla de cinco modelos
    /// (98 columnas) cabe.
    fn table_progress() -> PhaseProgress {
        let mut progress = PhaseProgress::for_test(None, true);
        progress.width = Some(100);
        progress
    }

    /// Declara cinco etapas de descarga numeradas, una por modelo.
    fn declare_five() {
        report::declare(Pipeline::new(vec![PhaseSpec {
            id: "models",
            title: "Modelos",
            stages: vec![&stage::DOWNLOADING; 5],
        }]));
        let names = FIVE.map(String::from);
        report::declare_items(&stage::DOWNLOADING, &names);
    }

    /// Con un recorrido que antepone el borrado a las cinco descargas, las filas
    /// de la tabla llevan el mismo `n/N` que sus líneas de etapa: de `2/6` a `6/6`.
    #[test]
    fn rows_follow_the_numbering_of_the_declared_journey() {
        let _g = report::test_guard();
        let mut stages = vec![&stage::PURGING];
        stages.extend(std::iter::repeat_n(&stage::DOWNLOADING, 5));
        report::declare(Pipeline::new(vec![PhaseSpec {
            id: "models",
            title: "Modelos",
            stages,
        }]));
        report::declare_items(&stage::DOWNLOADING, &FIVE.map(String::from));
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.download_sample(FIVE[0], DownloadSample::default());
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        let text = progress.captured();
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert!(lines[3].starts_with("│ 2/6 │ opus-mt-es-en"), "{lines:?}");
        assert!(
            lines[7].starts_with("│ 6/6 │ qwen3-tts-0.6b-base"),
            "{lines:?}"
        );
    }

    /// Fotograma que corresponde al estado actual de la tabla, con sus líneas
    /// unidas por `\r\n`.
    fn expected_frame(progress: &PhaseProgress) -> String {
        let block = progress.lock().downloads.clone().expect("tabla declarada");
        download::frame(&block, progress.columns())
            .expect("la tabla cabe")
            .join("\r\n")
    }

    /// Último fotograma escrito: lo que sigue al último borrado desde arriba.
    fn last_frame(text: &str) -> &str {
        text.rsplit(line::ERASE_FROM_TOP).next().unwrap_or_default()
    }

    fn surface() -> OpenSurface {
        report::lock().surface()
    }

    /// La primera pintura de la tabla deja una línea en blanco sobre ella, escribe
    /// el fotograma entero y devuelve el cursor a su primer renglón.
    #[test]
    fn the_first_frame_ends_above_the_cursor() {
        let _g = report::test_guard();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.download_sample(FIVE[0], DownloadSample::default());
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        let text = progress.captured();
        assert_eq!(text, format!("\n{}\x1b[8A\r", expected_frame(&progress)));
        assert_eq!(text.matches('\n').count(), 9);
        let text = text.trim_start_matches('\n').to_string();
        assert_eq!(surface(), OpenSurface::Block { rows: 9 });
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert!(
            lines[3].contains("…") && lines[3].contains("0,0 s"),
            "{lines:?}"
        );
        assert!(lines[4].contains('-'), "{lines:?}");
    }

    /// Un fotograma nuevo borra desde la primera fila y se redibuja entero.
    #[test]
    fn a_tick_erases_from_the_top_and_redraws() {
        let _g = report::test_guard();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        let before = progress.captured().len();
        progress.download_sample(FIVE[0], sample(1_000_000, 10_000_000, 2_000_000));
        progress.tick();
        let text = progress.captured();
        let added = &text[before..];
        assert_eq!(added.matches(line::ERASE_FROM_TOP).count(), 1);
        assert_eq!(
            added,
            format!(
                "{}{}\x1b[8A\r",
                line::ERASE_FROM_TOP,
                expected_frame(&progress)
            )
        );
        assert_eq!(surface(), OpenSurface::Block { rows: 9 });
    }

    /// Sin contenido nuevo, el repintado no escribe nada.
    #[test]
    fn a_clean_tick_writes_nothing() {
        let _g = report::test_guard();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        progress.download_sample(FIVE[0], sample(1_000_000, 10_000_000, 2_000_000));
        progress.tick();
        let before = progress.captured();
        progress.tick();
        progress.download_sample(FIVE[0], sample(1_000_000, 10_000_000, 2_000_000));
        progress.tick();
        assert_eq!(progress.captured(), before);
    }

    /// Cerrar una fila intermedia deja la tabla en pantalla, con esa fila en
    /// `✓`, sin ninguna línea terminada suelta.
    #[test]
    fn closing_a_row_keeps_the_block() {
        let _g = report::test_guard();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        progress.download_settled(FIVE[0], sample(82_500_000, 82_500_000, 16_900_000));
        progress.end_stage();
        progress.download_sample(FIVE[1], sample(0, 0, 0));
        progress.phase_item(&stage::DOWNLOADING, FIVE[1], "descargando");
        let text = progress.captured();
        assert!(!text.contains(CLEAR_LINE), "{text:?}");
        assert!(!text.contains("✓ opus-mt-es-en"), "{text:?}");
        let last = last_frame(&text);
        let lines: Vec<&str> = last.split("\r\n").collect();
        assert!(
            lines[3].contains('✓') && lines[3].contains("100 %"),
            "{lines:?}"
        );
        assert!(lines[4].contains('…'), "{lines:?}");
        assert_eq!(surface(), OpenSurface::Block { rows: 9 });
    }

    /// Una fila intermedia cerrada con `end_stage`, sin haber sido asentada,
    /// repinta la tabla con esa fila en `✓`.
    #[test]
    fn ending_an_unsettled_row_repaints_it_as_done() {
        let _g = report::test_guard();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.download_sample(FIVE[0], sample(5_000_000, 5_000_000, 1_000_000));
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        progress.end_stage();
        let text = progress.captured();
        let lines: Vec<&str> = last_frame(&text).split("\r\n").collect();
        assert!(
            lines[3].contains('✓') && lines[3].contains("100 %"),
            "{lines:?}"
        );
        assert!(!text.contains(CLEAR_LINE), "{text:?}");
        assert_eq!(surface(), OpenSurface::Block { rows: 9 });
    }

    /// Asentar la última fila congela la tabla y deja el cursor debajo.
    #[test]
    fn the_last_row_freezes() {
        let _g = report::test_guard();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.phase_item(&stage::DOWNLOADING, FIVE[4], "descargando");
        progress.download_settled(FIVE[4], sample(82_500_000, 82_500_000, 16_900_000));
        let text = progress.captured();
        assert!(text.ends_with('\n'), "{text:?}");
        assert_eq!(surface(), OpenSurface::None);
        let last = last_frame(&text);
        assert_eq!(last, format!("{}\n", expected_frame(&progress)));
        let lines: Vec<&str> = last.split("\r\n").collect();
        assert!(
            lines[7].contains('✓') && lines[7].contains("100 %"),
            "{lines:?}"
        );
        progress.tick();
        progress.end_stage();
        assert_eq!(progress.captured(), text);
    }

    /// Una fila fallida congela la tabla con `✗`.
    #[test]
    fn a_failed_row_freezes_with_the_cross() {
        let _g = report::test_guard();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.download_sample(FIVE[1], sample(1_000_000, 10_000_000, 2_000_000));
        progress.phase_item(&stage::DOWNLOADING, FIVE[1], "descargando");
        progress.fail_current();
        let text = progress.captured();
        assert!(text.ends_with('\n'), "{text:?}");
        assert_eq!(surface(), OpenSurface::None);
        let last = last_frame(&text);
        let lines: Vec<&str> = last.split("\r\n").collect();
        assert!(lines[4].contains('✗'), "{lines:?}");
        assert!(!text.contains(CLEAR_LINE), "{text:?}");
    }

    /// Un aviso borra la tabla, se escribe, y el siguiente repintado la dibuja
    /// de nuevo entera desde una línea limpia.
    #[test]
    fn a_warning_takes_the_block_and_tick_redraws_it() {
        let _g = report::test_guard();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        line::warn("prueba de aviso");
        assert_eq!(surface(), OpenSurface::None);
        progress.tick();
        assert_eq!(surface(), OpenSurface::Block { rows: 9 });
        let text = progress.captured();
        let first = text.find('╭').expect("primer fotograma");
        let erase = text.find(line::ERASE_FROM_TOP).expect("borrado del aviso");
        let (_, tail) = text
            .split_once("prueba de aviso.\n")
            .expect("el aviso se escribe");
        assert!(first < erase, "{text:?}");
        assert_eq!(tail, format!("{}\x1b[8A\r", expected_frame(&progress)));
    }

    /// `finish` cede la tabla viva antes de escribir la línea en blanco que
    /// sustituye a la regla y el cierre.
    #[test]
    fn finish_takes_the_block_before_the_closing() {
        let _g = report::test_guard();
        declare_five();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        progress.end_stage();
        progress.phase_item(&stage::DOWNLOADING, FIVE[1], "descargando");
        progress.finish("Listo", &[]);
        let text = err();
        assert!(
            text.ends_with(&format!("{}\n✓ Listo en 0,0 s\n", line::ERASE_FROM_TOP)),
            "{text:?}"
        );
        assert_eq!(surface(), OpenSurface::None);
    }

    /// Con la tabla con marco en pantalla, su borde inferior hace de separador:
    /// tras ella van una línea en blanco y el cierre, sin la regla de 50.
    #[test]
    fn a_frozen_table_is_followed_by_a_blank_line_and_the_closing() {
        let _g = report::test_guard();
        declare_five();
        let progress = table_progress();
        progress.download_block(&five_models());
        progress.phase_item(&stage::DOWNLOADING, FIVE[4], "descargando");
        progress.download_settled(FIVE[4], sample(82_500_000, 82_500_000, 16_900_000));
        progress.finish("Listo", &[]);
        let text = err();
        assert!(text.ends_with("╯\n\n✓ Listo en 0,0 s\n"), "{text:?}");
    }

    /// La forma compacta no lleva línea en blanco ni sustituye la regla: se
    /// pinta pegada al texto anterior y el cierre conserva su separador.
    #[test]
    fn the_compact_form_keeps_the_rule_and_adds_no_blank_lines() {
        let _g = report::test_guard();
        declare_five();
        let mut progress = PhaseProgress::for_test(None, true);
        progress.width = Some(80);
        progress.download_block(&five_models());
        for name in FIVE {
            progress.phase_item(&stage::DOWNLOADING, name, "descargando");
            progress.download_settled(name, sample(82_500_000, 82_500_000, 16_900_000));
            progress.end_stage();
        }
        assert!(
            progress.captured().starts_with("1/5 opus-mt-es-en"),
            "{:?}",
            progress.captured()
        );
        progress.finish("Listo", &[]);
        let text = err();
        assert!(
            text.ends_with(&format!("\n{}\n✓ Listo en 0,0 s\n", line::rule_text())),
            "{text:?}"
        );
    }

    /// Con un ancho que no admite ni el compacto no se escribe la tabla: cada
    /// modelo sale como una fila de etapa con su `✓` y su nota.
    #[test]
    fn narrow_terminal_never_emits_the_block() {
        let _g = report::test_guard();
        declare_five();
        let mut progress = PhaseProgress::for_test(None, true);
        progress.width = Some(65);
        progress.download_block(&five_models());
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        let text = progress.captured();
        assert!(!text.contains('╭'), "{text:?}");
        assert!(text.contains(CLEAR_LINE), "{text:?}");
        assert!(text.contains("[1/5] ● opus-mt-es-en"), "{text:?}");
        progress.download_settled(FIVE[0], sample(82_500_000, 82_500_000, 16_900_000));
        progress.end_stage();
        let text = normalize(&progress.captured());
        assert!(
            text.contains("[1/5] ✓ opus-mt-es-en") && text.contains("82,5 MB · 16,9 MB/s"),
            "{text:?}"
        );
        assert!(!text.contains('╭'), "{text:?}");
    }

    /// El modo anidado y `AVI_NO_PROGRESS` nunca escriben la tabla.
    #[test]
    fn nested_or_silenced_never_emits_the_block() {
        let _g = report::test_guard();
        line::set_nested(true);
        let mut nested = PhaseProgress::for_test(None, true);
        nested.width = Some(200);
        nested.download_block(&five_models());
        nested.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        let text = nested.captured();
        assert!(!text.contains('╭'), "{text:?}");
        assert!(!text.contains(line::ERASE_FROM_TOP), "{text:?}");
        assert!(text.contains(CLEAR_LINE), "{text:?}");
        drop(nested);
        line::set_nested(false);

        report::lock().reset();
        line::reset_for_tests();
        let mut silenced = PhaseProgress::for_test(Some("1"), true);
        silenced.width = Some(200);
        silenced.download_block(&five_models());
        silenced.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        silenced.download_sample(FIVE[0], sample(1, 2, 3));
        silenced.tick();
        silenced.download_settled(FIVE[4], sample(82_500_000, 82_500_000, 16_900_000));
        assert_eq!(err(), "");
    }

    /// Con el interruptor apagado cada modelo es una fila de etapa con su `✓`.
    #[test]
    fn the_switch_off_restores_one_line_per_model() {
        let _g = report::test_guard();
        let mut progress = table_progress();
        progress.download_table = false;
        progress.download_block(&five_models());
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        progress.download_settled(FIVE[0], sample(82_500_000, 82_500_000, 16_900_000));
        progress.end_stage();
        let text = progress.captured();
        assert!(
            text.starts_with(&format!("{CLEAR_LINE}● opus-mt-es-en")),
            "{text:?}"
        );
        assert!(text.contains("✓ opus-mt-es-en"), "{text:?}");
        assert!(!text.contains('╭'), "{text:?}");
        assert!(!text.contains(line::ERASE_FROM_TOP), "{text:?}");
    }

    /// La nota de la línea terminada conserva su formato, haya o no tabla.
    #[test]
    fn settled_note_keeps_todays_format() {
        let _g = report::test_guard();
        let progress = PhaseProgress::for_test(None, false);
        progress.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        progress.download_settled(FIVE[0], sample(82_500_000, 82_500_000, 16_900_000));
        progress.end_stage();
        let snapshot = report::snapshot();
        assert_eq!(
            snapshot.stages[0].note.as_deref(),
            Some("82,5 MB · 16,9 MB/s")
        );
        assert!(
            normalize(&progress.captured())
                .ends_with("✓ opus-mt-es-en  <t> · 82,5 MB · 16,9 MB/s\n"),
            "{:?}",
            progress.captured()
        );
    }

    /// Una fila pendiente muestra el tamaño esperado, o una raya sin él.
    #[test]
    fn pending_rows_show_the_expected_size() {
        let _g = report::test_guard();
        let progress = table_progress();
        let models: Vec<DownloadModel<'_>> = FIVE
            .iter()
            .map(|name| DownloadModel {
                name,
                expected_bytes: (*name == FIVE[4]).then_some(2_516_106_051),
            })
            .collect();
        progress.download_block(&models);
        progress.phase_item(&stage::DOWNLOADING, FIVE[4], "descargando");
        let text = progress.captured();
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert!(lines[7].contains("— / 2,5 GB"), "{lines:?}");
        assert!(
            !lines[6].contains('/') || !lines[6].contains(" GB"),
            "{lines:?}"
        );
        assert!(
            lines[6].trim_end_matches(['│', ' ']).ends_with('—'),
            "{lines:?}"
        );
    }

    /// Subir tras el eco de un Enter solo tiene sentido con una fila abierta.
    #[test]
    fn climb_echoed_enter_only_moves_with_a_line() {
        let _g = report::test_guard();
        let progress = table_progress();
        progress.phase(&stage::CAPTURING);
        progress.climb_echoed_enter();
        assert!(progress.captured().ends_with(CURSOR_UP));
        progress.end_stage();

        report::lock().reset();
        line::reset_for_tests();
        let block = table_progress();
        block.download_block(&five_models());
        block.phase_item(&stage::DOWNLOADING, FIVE[0], "descargando");
        let before = block.captured();
        block.climb_echoed_enter();
        assert_eq!(block.captured(), before);
    }
}
