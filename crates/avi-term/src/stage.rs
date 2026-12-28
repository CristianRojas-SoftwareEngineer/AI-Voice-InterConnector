// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Catálogo único de etapas de trabajo: por etapa, su clave, su gerundio (el
//! texto con el que se anima mientras corre), su participio (el texto de la fila
//! al terminar) y si es transitoria.

/// Una etapa de trabajo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage {
    /// Identificador de la etapa. Dos etapas con el mismo `label` son la misma
    /// etapa para el indicador: no reinician su reloj.
    pub label: &'static str,
    /// Texto de la fila en curso, fallida, interrumpida u omitida (gerundio con `…`).
    pub active: &'static str,
    /// Texto de la fila terminada (participio). `None` en las etapas que nunca
    /// afirman un resultado: no dejan fila `✓`.
    pub done: Option<&'static str>,
    /// Etapa transitoria: no deja línea al terminar ni se numera, salvo que el
    /// recorrido declarado del comando la incluya.
    pub transient: bool,
}

/// Etapa transitoria.
const fn transient(label: &'static str, active: &'static str, done: Option<&'static str>) -> Stage {
    Stage {
        label,
        active,
        done,
        transient: true,
    }
}

/// Etapa permanente.
const fn permanent(label: &'static str, active: &'static str, done: Option<&'static str>) -> Stage {
    Stage {
        label,
        active,
        done,
        transient: false,
    }
}

pub const VALIDATING: Stage = transient("validating", "Validando…", None);
pub const STARTED: Stage = transient("started", "Enviando al daemon…", None);
/// Guardado del audio sintetizado (`speech synthesize`).
pub const SAVING_AUDIO: Stage = transient("saving", "Guardando…", Some("Audio guardado"));
/// Guardado de la voz clonada (`voice clone`).
pub const SAVING_VOICE: Stage = transient("saving", "Guardando…", Some("Voz guardada"));
pub const CHECKING: Stage = transient("checking", "Buscando actualizaciones…", None);
pub const READING: Stage = permanent("reading", "Leyendo el audio…", Some("Audio leído"));
pub const CAPTURING: Stage = permanent("capturing", "Grabando…", Some("Audio grabado"));
pub const DENOISING: Stage =
    permanent("denoising", "Eliminando el ruido…", Some("Ruido eliminado"));
pub const TRANSCRIBING: Stage =
    permanent("transcribing", "Transcribiendo…", Some("Audio transcrito"));
pub const TRANSLATING: Stage = permanent("translating", "Traduciendo…", Some("Texto traducido"));
pub const SYNTHESIZING: Stage =
    permanent("synthesizing", "Sintetizando…", Some("Audio sintetizado"));
/// Detalle de la fila de `SYNTHESIZING` mientras espera; comparte su reloj.
pub const SYNTHESIS_QUEUED_DETAIL: &str = "esperando turno";
/// Detalle de la fila de `SYNTHESIZING` mientras espera; comparte su reloj.
pub const SYNTHESIS_WARMING_DETAIL: &str = "calentando el motor";
/// Detalle de la fila de `SYNTHESIZING` mientras espera; comparte su reloj.
pub const SYNTHESIS_LOADING_VOICE_DETAIL: &str = "cargando la voz";
pub const PLAYING: Stage = permanent("playing", "Reproduciendo…", Some("Audio reproducido"));
pub const CLONING: Stage = permanent("cloning", "Clonando la voz…", Some("Voz clonada"));
/// Detalle de la fila de `CLONING`: avisa de que la clonación puede tardar.
pub const CLONING_DETAIL: &str = "puede tardar varios minutos";
pub const WARMING: Stage = permanent("warming", "Calentando el motor…", Some("Motor listo"));
pub const REMOVING: Stage = permanent("removing", "Borrando…", None);
/// Transitoria: los recorridos que paran el daemon la declaran, y solo cuando había un daemon activo.
pub const STOPPING: Stage = transient("stopping", "Deteniendo el daemon…", Some("Daemon detenido"));
/// Transitoria: la parada del daemon la anuncia mientras él vacía y finaliza la sesión en vivo.
pub const DRAINING: Stage = transient("draining", "Finalizando la sesión en vivo…", None);
pub const STARTING: Stage = permanent("starting", "Iniciando el daemon…", Some("Daemon iniciado"));
pub const DOWNLOADING: Stage = permanent(
    "downloading",
    "Descargando el programa…",
    Some("Programa descargado"),
);
pub const VERIFYING: Stage = permanent(
    "verifying",
    "Verificando la descarga…",
    Some("Descarga verificada"),
);
pub const REPLACING: Stage = permanent(
    "replacing",
    "Reemplazando el programa…",
    Some("Programa reemplazado"),
);
pub const COPYING: Stage = permanent("copying", "Copiando el programa…", Some("Programa copiado"));
pub const PATH_ADD: Stage = permanent("path", "Añadiendo al PATH…", Some("Añadido al PATH"));
pub const PATH_REVERT: Stage = permanent("path", "Quitando del PATH…", Some("Quitado del PATH"));
pub const RECEIPT: Stage = permanent(
    "receipt",
    "Registrando la instalación…",
    Some("Instalación registrada"),
);
pub const STATE: Stage = permanent("state", "Borrando los datos…", Some("Datos borrados"));
pub const PROGRAM: Stage = permanent("program", "Borrando el programa…", Some("Programa borrado"));
pub const LOCKS: Stage = permanent("locks", "Borrando los bloqueos…", Some("Bloqueos borrados"));
pub const CLEANING: Stage = permanent("cleaning", "Borrando los datos…", Some("Datos borrados"));
pub const REPAIRING: Stage =
    permanent("repairing", "Borrando los restos…", Some("Restos borrados"));
/// Transitoria: solo deja algo escrito si el equipo es lento, y es un aviso.
pub const MEASURING: Stage = transient("measuring", "Midiendo la velocidad…", None);

#[cfg(test)]
mod tests {
    use super::*;

    /// Todas las etapas del catálogo.
    fn all() -> [Stage; 31] {
        [
            VALIDATING,
            STARTED,
            SAVING_AUDIO,
            SAVING_VOICE,
            CHECKING,
            READING,
            CAPTURING,
            DENOISING,
            TRANSCRIBING,
            TRANSLATING,
            SYNTHESIZING,
            PLAYING,
            CLONING,
            WARMING,
            REMOVING,
            STOPPING,
            DRAINING,
            STARTING,
            DOWNLOADING,
            VERIFYING,
            REPLACING,
            COPYING,
            PATH_ADD,
            PATH_REVERT,
            RECEIPT,
            STATE,
            PROGRAM,
            LOCKS,
            CLEANING,
            REPAIRING,
            MEASURING,
        ]
    }

    /// Ningún texto de etapa nombra al daemon salvo las etapas que hablan de
    /// él por definición: el catálogo describe la operación, no la ruta.
    #[test]
    fn only_daemon_stages_mention_the_daemon() {
        for stage in all() {
            let mentions = stage.active.to_lowercase().contains("daemon")
                || stage
                    .done
                    .is_some_and(|done| done.to_lowercase().contains("daemon"));
            let allowed = matches!(stage.label, "started" | "stopping" | "starting");
            assert!(!mentions || allowed, "{} nombra al daemon", stage.label);
        }
        for text in [
            SYNTHESIS_QUEUED_DETAIL,
            SYNTHESIS_WARMING_DETAIL,
            SYNTHESIS_LOADING_VOICE_DETAIL,
            CLONING_DETAIL,
        ] {
            assert!(
                !text.to_lowercase().contains("daemon"),
                "{text} nombra al daemon"
            );
        }
    }

    /// Las dos etapas del PATH comparten identificador.
    #[test]
    fn path_stages_share_a_label() {
        assert_eq!(PATH_ADD.label, PATH_REVERT.label);
    }

    /// Los dos guardados comparten identificador.
    #[test]
    fn saving_stages_share_a_label() {
        assert_eq!(SAVING_AUDIO.label, SAVING_VOICE.label);
    }

    /// Solo estas etapas del catálogo son transitorias, y solo estas otras carecen
    /// de participio.
    #[test]
    fn catalog_transient_flags_and_done_texts() {
        let transients: Vec<&str> = all()
            .iter()
            .filter(|stage| stage.transient)
            .map(|stage| stage.label)
            .collect();
        assert_eq!(
            transients,
            [
                "validating",
                "started",
                "saving",
                "saving",
                "checking",
                "stopping",
                "draining",
                "measuring"
            ]
        );
        let without_done: Vec<&str> = all()
            .iter()
            .filter(|stage| stage.done.is_none())
            .map(|stage| stage.label)
            .collect();
        assert_eq!(
            without_done,
            [
                "validating",
                "started",
                "checking",
                "removing",
                "draining",
                "measuring"
            ]
        );
    }

    /// Todo gerundio termina en puntos suspensivos.
    #[test]
    fn every_active_text_ends_with_an_ellipsis() {
        for stage in all() {
            assert!(
                stage.active.ends_with('…'),
                "{} no termina en `…`",
                stage.label
            );
        }
    }
}
