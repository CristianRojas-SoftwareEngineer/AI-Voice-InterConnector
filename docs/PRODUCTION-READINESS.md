---
description: Release-readiness preset for the audit skill — the ten fixed production-readiness dimensions of ai-voice-interconnector and the fresh-read method. Read by the global `audit` skill when the lens is release readiness.
---

# Preset — Production readiness (release lens)

<!-- <user_communication> -->
Ask, confirm, and respond to the user in **Spanish** (native Spanish-speaking audience). Keep this artifact's instructions in **English** for token efficiency. Canonical policy: `<language_use_rules>` in the global `language-use-rules` skill. Keep identifiers, paths, and flags in their original form.
<!-- </user_communication> -->

<!-- <overview> -->
## Overview

This is a **project preset** consumed by the global `audit` skill, not a separate skill. When the audit lens is "is `ai-voice-interconnector` ready for its next public release, and if not, exactly what is missing?", the `audit` skill reads this file and applies the fixed ten-dimension surface below in place of a free-form target surface.

The severity scale (S0–S4), the priority scale (P0–P3), the finding fields, and the report/persistence rules are **defined in the global `audit` skill** (`<severity_taxonomy>`, `<priority_scale>`, `<report_template>`, `<persistence>`). This file does not redefine them — it only fixes *what surface to read*, *which dimensions to cover*, and *the release-specific verdict shape* layered on top of the standard report.

**Scope is always full**: all ten dimensions, no assumed prior closures. Each run re-derives project state fresh from the current repo rather than trusting a memory of a past audit. If the user names a prior audit or commit to exclude, honor that explicitly for that run, but do not assume it by default.
<!-- </overview> -->

<!-- <method> -->
## Method — gather current state before auditing

Do not rely on remembered file lists, test counts, or commit hashes from any prior run — the project drifts (e.g. test counts and doc structure change across commits). Before emitting any finding, read the **current** state:

1. `AGENTS.md` for the authoritative work policy (language, surgical changes, versioning) — use it to interpret conventions rather than hardcoding rules here.
2. The docs it points to: `README.md`, `USAGE.md`, `docs/GOAL.md` (note whether its acceptance criteria mark themselves as pending end-to-end validation), `docs/DESIGN.md`, `docs/BUILD.md`, `docs/CLI/CONTRACT.md` (normative CLI contract: commands, flags, exit codes, `--json` payloads), `docs/MANUAL-VALIDATION.md` (manual E2E procedure).
3. `src/main.rs` in full (the single binary entry point: `clap` parsing, `handle_*` dispatch, daemon/direct routing) plus every crate under `crates/*` — read the directory rather than a remembered list, which already went stale once: it omitted `avi-session`, the crate that owns the live dubbing session.
4. `packaging/bootstrap/` (`install.sh`, `install.ps1` — the only code that runs before the binary exists), `packaging/bundle-manifest.json`, `packaging/pins.json`, and every module under `crates/xtask/src/` as declared in its `main.rs` — again read the declarations rather than a remembered list, which already went stale once: it omitted `publish`, `ui`, `pins`, `headers`, `comments`, `language`, `features`, `first_party`, `alsa_symbols` and `test_registry`.
5. `.circleci/config.yml`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`.
6. `tests/` in full (`cli_golden.rs`, `self_install_contract.rs`, `contract_conformance.rs`, `bootstrap/`) — map which modules/branches have coverage and which do not; get the actual current test count from the suite, never from memory. Check `cargo xtask` gates (`doctor`, `language`, `comments`, `pins`, `features`, `licenses --check`).
7. `LICENSE`, `THIRD-PARTY-LICENSES.md`, `SOURCE-OFFER.md`, `crates/avi-store/assets/`.

For each dimension below, the guiding double question is: (a) what is **verifiably** production-ready, and (b) what gap, fragility, or debt remains? A documentation claim is not evidence; a code citation is.
<!-- </method> -->

<!-- <dimensions> -->
## Dimensions to audit

1. **CLI robustness and error handling.** Failure paths of every command (invalid input, corrupt/missing files, permissions, disk full, Ctrl+C mid-synthesis or mid-download, partial/corrupt model download, corrupted HuggingFace cache). Are error messages actionable and in a consistent language? Are exit codes coherent and documented for a programmatic consumer (subprocess from other languages — the central use case)? Check against `docs/CLI/CONTRACT.md` §9 and `crates/avi-core/src/exit_codes.rs`.

2. **Programmatic contract.** Stability and completeness of `--json` outputs (does every command that needs it offer it? is the schema stable and documented in `docs/CLI/CONTRACT.md` and `USAGE.md`?), correct streams (stdout vs. stderr), behavior without a TTY, with pipes, and with non-UTF-8 locales/encodings (especially Windows consoles). Is `CLI_SCHEMA_VERSION` vs `DAEMON_SCHEMA_VERSION` respected?

3. **Daemon.** Lifecycle under adverse conditions (port 8765 already in use, orphaned daemon after a crash, stale PID file, two concurrent instances, concurrent synthesis requests, model memory under prolonged use). Local HTTP endpoint security (loopback-only? any exposure risk?). CLI-daemon concurrency (two simultaneous `say` calls; `lifecycle_locked` behavior during `self`/`cleanup` operations).

4. **Model and on-disk state management.** Real idempotency of `setup`, detection of a corrupt or incompatible cached model version (pinned `MODEL_REVISIONS` in `crates/avi-shared/src/paths.rs`), updating the model on a new pin, offline behavior, insufficient disk space, and cleanup (is there a documented deprovisioning path for the model and user data via `cleanup`/`self uninstall`?).

5. **Real cross-platform compatibility** (beyond any already-audited UX equivalence): path assumptions (spaces, accents, OneDrive, non-standard HOME, XDG on Linux), permissions (per-user vs. per-machine install on Windows, `HKCU` handling), Apple Silicon vs. Intel, declared vs. actual minimum OS versions (glibc ≥ 2.28 per `packaging/bundle-manifest.json`, Windows 10 1903+ for the UTF-8 manifest), and hardware (CPU-only behavior on machines with little RAM; does documented performance match the worst case?).

6. **End-to-end install/uninstall UX.** Per OS, walk the full path new-user → download → install → provision → first `say` → uninstall, flagging every step where a user can get stranded without guidance. Include version upgrades (`self update` over a previous install per OS — do the model and user voices survive?).

7. **Test quality and coverage.** Which critical modules/branches lack coverage (historically hard-to-test modules, daemon error paths, `xtask` failure branches), which tests are fragile (network-, timing-, or platform-dependent), and whether CI actually exercises the platforms it claims to support (which CI job or local gate runs the suite on each OS, with which features? what goes unexercised on each OS?).

8. **Documentation as a product.** Accuracy (every command, flag, and output documented vs. actual implementation in `src/main.rs`), completeness for both audiences (end user in USAGE.md/README, programmatic integrator, packager in BUILD.md), and release-governance gaps: CHANGELOG (`## [No publicado]` discipline), versioning policy, contribution guide, bug report template, support channel.

9. **Licensing and compliance.** Coherence of the project's MPL-2.0 license vs. THIRD-PARTY-LICENSES.md attributions (the generated inventory and notices regions) vs. what the release archives (`tar.gz`/`.zip`) actually bundle; GPL obligations of the bundled FFmpeg executable (SOURCE-OFFER.md and the FFmpeg source assets of the Release); the license checks (`cargo xtask headers --check`, `licenses --check`, `source-offer --check`); implications of voice cloning without watermark (is there a responsible-use notice?).

10. **Supply chain and CI.** Dependency pinning (is `Cargo.lock` committed and are native toolchains pinned via `packaging/pins.json` and `cargo xtask pins --check`? do tooling pins cover every external binary downloaded — ONNX Runtime bundle, FFmpeg bundle, evolutivex-voice-engine bundle — and does each one verify its SHA-256 before use?), build reproducibility (`sccache`, `target` cache discipline), unsigned artifacts (a known limitation — assess whether its documented mitigation is enough for a release), and what automated post-build validation exists (any smoke test of the staged binary in CI via `cargo xtask package`, or does it only compile and publish?).
<!-- </dimensions> -->

<!-- <format_and_gate> -->
## Release-specific report shape and gate

Layer these on top of the standard index report defined in the global `audit` skill `<report_template>` — do **not** redefine the finding fields, the S0–S4 severity scale, or the P0–P3 priority scale here; reuse them. Findings keep the global `Sx-NN` IDs (severity-derived), **not** a per-dimension `R-NN` scheme.

For each of the ten dimensions:

- First, the **[LISTO]** verdict with evidence of what is production-ready (be specific: which file/mechanism guarantees it).
- Then the open findings for that dimension, each classified with S0–S4 (by impact) and given a recommended P0–P3, with `file:line` evidence and the concrete user or integrator scenario that suffers it.

Close the report with:

- (a) the standard summary table of all findings ordered by severity (S4 first), carrying the priority column and the Estado column (resolution status; see the global `audit` skill);
- (b) the **release gate**: the minimal list of S4 + S3 findings that must be resolved before releasing;
- (c) a justified **global maturity recommendation** (listo / listo-con-reservas / no listo).

**Persistence** follows the global `audit` skill `<persistence>`: write to `docs/reviews/RELEASE-READINESS.md`, prefixed with the audit date and the current commit short hash (`git rev-parse --short HEAD`) so the run is tied to the state it audited. The report carries no history of prior runs: the owner removes it once every finding is closed. This preset does not change the closing gate: the `audit` skill still ends at its routing gate (verify more / proceed to `create-plan` / stop) — this remains a diagnostic, never a plan.
<!-- </format_and_gate> -->