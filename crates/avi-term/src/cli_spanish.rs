// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Ayuda y errores de `clap` en español, para el binario del producto y para
//! `xtask`.

use clap::error::{ContextKind, ErrorKind};

/// Localiza un árbol de comandos: plantilla con `Uso:`, encabezados
/// `Opciones`/`Argumentos`/`Comandos`, flags propios `-h/--help` y, si el
/// comando declara versión, `-V/--version`, subcomando `help` deshabilitado y
/// anotaciones `[por defecto: …]`/`[valores posibles: …]` derivadas de los
/// valores reales. Se aplica recursivamente a cada subcomando.
pub fn localize_command(cmd: clap::Command) -> clap::Command {
    let has_version = cmd.get_version().is_some();
    let mut cmd = cmd
        .help_template("{before-help}{about-with-newline}\nUso: {usage}\n\n{all-args}{after-help}")
        .subcommand_help_heading("Comandos")
        .subcommand_value_name("COMANDO")
        .disable_help_subcommand(true)
        .disable_help_flag(true)
        .arg(
            clap::Arg::new("help")
                .short('h')
                .long("help")
                .action(clap::ArgAction::Help)
                .help("Muestra la ayuda"),
        );
    if has_version {
        cmd = cmd.disable_version_flag(true).arg(
            clap::Arg::new("version")
                .short('V')
                .long("version")
                .action(clap::ArgAction::Version)
                .help("Muestra la versión"),
        );
    }
    cmd.mut_args(localize_arg).mut_subcommands(localize_command)
}

/// Localiza un argumento: encabezado `Argumentos`/`Opciones` salvo encabezado
/// propio, y anotaciones en español derivadas de los valores reales (solo si
/// recibe valor y no las ocultaba ya).
fn localize_arg(arg: clap::Arg) -> clap::Arg {
    let mut arg = arg;
    if arg.get_help_heading().is_none() {
        let heading = if arg.is_positional() {
            "Argumentos"
        } else {
            "Opciones"
        };
        arg = arg.help_heading(heading);
    }
    if !arg.get_action().takes_values()
        || arg.is_hide_default_value_set()
        || arg.is_hide_possible_values_set()
    {
        return arg;
    }
    let defaults: Vec<String> = arg
        .get_default_values()
        .iter()
        .map(|v| v.to_string_lossy().into_owned())
        .collect();
    let possible: Vec<String> = arg
        .get_possible_values()
        .iter()
        .filter(|pv| !pv.is_hide_set())
        .map(|pv| pv.get_name().to_string())
        .collect();
    if defaults.is_empty() && possible.is_empty() {
        return arg;
    }
    let mut help = arg.get_help().map(|h| h.to_string()).unwrap_or_default();
    for (label, values) in [("por defecto", defaults), ("valores posibles", possible)] {
        if values.is_empty() {
            continue;
        }
        if !help.is_empty() {
            help.push(' ');
        }
        help.push_str(&format!("[{label}: {}]", values.join(", ")));
    }
    arg.hide_default_value(true)
        .hide_possible_values(true)
        .help(help)
}

/// Texto en español de un rechazo de `clap`, sin prefijo ni sugerencias. Los
/// tipos que añada `clap` reciben un mensaje genérico.
pub fn rejection_message(err: &clap::Error) -> String {
    let param = |k: ContextKind| err.get(k).map(|v| v.to_string()).unwrap_or_default();
    match err.kind() {
        ErrorKind::UnknownArgument => {
            format!("argumento inesperado '{}'", param(ContextKind::InvalidArg))
        }
        ErrorKind::InvalidValue => {
            let base = format!(
                "valor inválido '{}' para '{}'",
                param(ContextKind::InvalidValue),
                param(ContextKind::InvalidArg)
            );
            let valid = param(ContextKind::ValidValue);
            if valid.is_empty() {
                base
            } else {
                format!("{base}, valores posibles: {valid}")
            }
        }
        ErrorKind::ValueValidation => {
            let base = format!(
                "valor inválido '{}' para '{}'",
                param(ContextKind::InvalidValue),
                param(ContextKind::InvalidArg)
            );
            match std::error::Error::source(err).map(|cause| cause.to_string()) {
                Some(cause) if !cause.is_empty() => format!("{base}: {cause}"),
                _ => base,
            }
        }
        ErrorKind::MissingRequiredArgument => {
            format!(
                "faltan argumentos obligatorios: {}",
                param(ContextKind::InvalidArg)
            )
        }
        ErrorKind::InvalidSubcommand => {
            format!(
                "subcomando no reconocido '{}'",
                param(ContextKind::InvalidSubcommand)
            )
        }
        ErrorKind::MissingSubcommand => "falta un subcomando".to_string(),
        ErrorKind::ArgumentConflict => {
            format!(
                "el argumento '{}' no se puede usar junto con '{}'",
                param(ContextKind::InvalidArg),
                param(ContextKind::PriorArg)
            )
        }
        ErrorKind::TooManyValues | ErrorKind::TooFewValues | ErrorKind::WrongNumberOfValues => {
            format!(
                "cantidad de valores incorrecta para '{}'",
                param(ContextKind::InvalidArg)
            )
        }
        ErrorKind::NoEquals => {
            format!(
                "'{}' requiere '=' para asignar su valor",
                param(ContextKind::InvalidArg)
            )
        }
        ErrorKind::InvalidUtf8 => "los argumentos no son UTF-8 válido".to_string(),
        ErrorKind::Io => "no se pudo escribir la salida de la CLI".to_string(),
        ErrorKind::Format => "los argumentos no tienen un formato válido".to_string(),
        _ => "no se pudieron interpretar los argumentos".to_string(),
    }
}

/// Líneas que siguen al mensaje de un rechazo: las sugerencias de `clap`, el uso
/// del comando que falló y cómo pedir la ayuda. Algunos rechazos, como un valor
/// inválido, no traen uso: entonces se muestra el de `root`, para que todo error
/// incluya su línea `Uso:`.
pub fn rejection_guidance(err: &clap::Error, root: clap::Command) -> Vec<String> {
    let mut lines: Vec<String> = [
        ContextKind::SuggestedArg,
        ContextKind::SuggestedSubcommand,
        ContextKind::SuggestedValue,
    ]
    .into_iter()
    .filter_map(|kind| err.get(kind))
    .map(|suggestion| format!("sugerencia: {suggestion}"))
    .collect();
    let usage = match err.get(ContextKind::Usage) {
        Some(usage) => usage.to_string(),
        None => localize_command(root).render_usage().to_string(),
    };
    lines.push(format!(
        "Uso: {}",
        usage.strip_prefix("Usage: ").unwrap_or(&usage)
    ));
    lines.push("Para más información, ejecuta '--help'.".to_string());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> clap::Command {
        clap::Command::new("demo").version("1.2.3").subcommand(
            clap::Command::new("grabar").arg(
                clap::Arg::new("formato")
                    .long("formato")
                    .help("Formato de salida")
                    .default_value("wav")
                    .value_parser(["wav", "mp3"]),
            ),
        )
    }

    /// La versión solo se ofrece donde el comando la declara, y los valores de un
    /// argumento se anuncian en español.
    #[test]
    fn help_is_spanish_and_version_follows_the_command() {
        let mut cmd = localize_command(sample());
        cmd.build();
        let root = cmd.render_help().to_string();
        assert!(root.contains("Uso: demo"), "{root}");
        assert!(root.contains("Comandos:"), "{root}");
        assert!(root.contains("--version"), "{root}");

        let sub = cmd.find_subcommand_mut("grabar").unwrap();
        let help = sub.render_help().to_string();
        assert!(!help.contains("--version"), "{help}");
        assert!(
            help.contains("Formato de salida [por defecto: wav] [valores posibles: wav, mp3]"),
            "{help}"
        );
    }

    /// Cada tipo de rechazo tiene un mensaje en español, también los que no
    /// traen contexto.
    #[test]
    fn every_rejection_has_a_message() {
        for kind in [
            ErrorKind::UnknownArgument,
            ErrorKind::InvalidValue,
            ErrorKind::ValueValidation,
            ErrorKind::MissingRequiredArgument,
            ErrorKind::InvalidSubcommand,
            ErrorKind::MissingSubcommand,
            ErrorKind::ArgumentConflict,
            ErrorKind::TooManyValues,
            ErrorKind::TooFewValues,
            ErrorKind::WrongNumberOfValues,
            ErrorKind::NoEquals,
            ErrorKind::InvalidUtf8,
            ErrorKind::Format,
            ErrorKind::Io,
        ] {
            let err = sample().error(kind, "mensaje de clap");
            let message = rejection_message(&err);
            assert!(!message.is_empty(), "{kind:?}");
            assert!(!message.contains("mensaje de clap"), "{kind:?}: {message}");
        }
    }

    /// Un rechazo sin uso propio muestra el del comando raíz.
    #[test]
    fn guidance_always_includes_the_usage() {
        let err = localize_command(sample())
            .try_get_matches_from(["demo", "grabar", "--formato", "ogg"])
            .unwrap_err();
        assert_eq!(
            rejection_message(&err),
            "valor inválido 'ogg' para '--formato <formato>', valores posibles: wav, mp3"
        );
        let lines = rejection_guidance(&err, sample());
        assert!(lines.iter().any(|l| l.starts_with("Uso: ")), "{lines:?}");
        assert_eq!(
            lines.last().map(String::as_str),
            Some("Para más información, ejecuta '--help'.")
        );
    }
}
