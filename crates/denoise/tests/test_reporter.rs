// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Test de reportería — verifica el resultado por archivo del envelope único y el
//! resumen.

use denoise::cli::{BatchSummary, FileReport, ItemStatus};

#[test]
fn test_file_report_is_parseable() {
    let file = FileReport {
        input: "input.mp4".to_string(),
        output: "output.mp4".to_string(),
        status: ItemStatus::Ok,
        message: "completado".to_string(),
    };

    let serialized = serde_json::to_string(&file).expect("Serialización JSON exitosa");
    let deserialized: serde_json::Value =
        serde_json::from_str(&serialized).expect("JSON parseable");

    assert_eq!(deserialized["input"], "input.mp4");
    assert_eq!(deserialized["output"], "output.mp4");
    assert_eq!(deserialized["status"], "ok");
    assert_eq!(deserialized["message"], "completado");
    let mut keys: Vec<&str> = deserialized
        .as_object()
        .expect("el reporte de archivo es un objeto")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["input", "message", "output", "status"]);
}

#[test]
fn test_summary_correct() {
    let summary = BatchSummary {
        ok: 4,
        failed: 1,
        skipped: 2,
    };

    let serialized = serde_json::to_string(&summary).expect("Serialización JSON exitosa");
    let deserialized: serde_json::Value =
        serde_json::from_str(&serialized).expect("JSON parseable");

    assert_eq!(deserialized["ok"], 4);
    assert_eq!(deserialized["failed"], 1);
    assert_eq!(deserialized["skipped"], 2);
}

#[test]
fn test_status_names_are_kebab_case() {
    for (status, name) in [
        (ItemStatus::Ok, "ok"),
        (ItemStatus::Failed, "failed"),
        (ItemStatus::Skipped, "skipped"),
        (ItemStatus::DryRun, "dry-run"),
    ] {
        let file = FileReport {
            input: "a.mp4".to_string(),
            output: "b.mp4".to_string(),
            status,
            message: String::new(),
        };
        let serialized = serde_json::to_string(&file).unwrap();
        assert!(!serialized.contains("\x1b["));
        assert!(
            serialized.contains(&format!(r#""status":"{name}""#)),
            "{serialized}"
        );
    }
}
