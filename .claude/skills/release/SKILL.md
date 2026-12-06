---
name: release
description: Manual release cut and publication with a new v* tag (cargo xtask cut + commit/tag/push + CHANGELOG + SOURCE-OFFER + build-all). Activate on bump/release/publish, creating a v* tag, cutting changelog/source-offer, publishing a minor/patch version, a failed tag pipeline or a tag with no pipeline. Requires explicit user confirmation; do not start autonomously. Keywords: release, bump, publish, tag, changelog, source-offer, build-all, vX.Y.Z.
---

# Release — Version cut and publication

<!-- <overview> -->
Skill for the release cut and publication of `AI-Voice-InterConnector`. They are two operations with different risks and are run by different commands:

- `cargo xtask cut X.Y.Z` **cuts**: validates in memory, runs the gates and writes the version into six files. It creates no commits, tags or pushes.
- `cargo xtask publish X.Y.Z --message-file <path>` **publishes the cut**: commit of the six files, annotated tag, push of `main` and push of the tag, in that fixed order, each step skipped if git already has it. This skill writes the commit message and then follows `build-all` through to the Release.

The cut:

- pre-validates the repository state before running any gate;
- computes the six contents in memory and aborts without writing if anything does not add up;
- writes the version into 5 carriers (the inventory and the notices of `THIRD-PARTY-LICENSES.md` do not depend on the crate's own version: they already come verified as a prior gate);
- **promotes** the curated `## [No publicado]` section of the CHANGELOG to `## [X.Y.Z] — date`, without generating content from `git log`;
- leaves a record in the git directory that allows resuming or undoing an interrupted cut, distinguishing its own bytes from those of others.

This skill orchestrates the whole process: confirm with the user, check the environment, run the cut, publish it with `cargo xtask publish`, and follow `build-all` through to the published Release. The cleanup of `target/` happens only after verifying the Release. The canonical reference of commands, scope and criteria is `docs/RELEASING.md`; both documents must stay coherent. If the user demands checking the process from scratch, the cleanup and provisioning step is mandatory before the cut, even if a provisioning already happened in this session.

**Branch model:** trunk-based on `main`. The cut happens on `main`; `build-all` runs only on `v*` tags. There is no prior remote gate: the local validation of the cut is the gate.
<!-- </overview> -->

<!-- <user_communication> -->
Preguntar, confirmar y responder al usuario en español.
<!-- </user_communication> -->

<!-- <activation> -->
## When to activate

- The user asks for `bump`, `release`, `cut the changelog`, `create a v* tag`, `publish a version`, or mentions an `X.Y.Z` version.
- The user wants to publish a minor or a patch.
<!-- </activation> -->

<!-- <workflow> -->
## Workflow

### 0. Explicit confirmation (mandatory gate)

Ask for explicit confirmation with the `X.Y.Z` version and the authorization of the push of `main` and the push of the tag. Do not run the cut, `commit`, `tag` or `push` without an explicit `yes`.

If the user only mentions a failed tag, asks to investigate or asks about the release, do not start the cut: offer the skill only when they confirm they want a new tag.

### 1. Validate the version

- Check the `X.Y.Z` format. If no version was given, ask with options: patch, minor or major.
- Get the latest tag with `git describe --tags --abbrev=0`. It helps to anticipate the comparison link of the promotion.

### 2. Verify the curation and the tree state

Open `CHANGELOG.md` and confirm that `## [No publicado]`:

- exists and reflects all notable changes since the last tag;
- has an introductory paragraph (observed need → proposal and value) and grouped bullets: `feat→Añadido`, `fix→Corregido`, `refactor/perf/build/docs→Cambiado`, `!→Notas de release`;
- keeps no `<!-- TODO: curar -->` markers.

If curation is missing, complete it and **commit it** before the cut. The own `cargo xtask cut` also requires a clean tree and at least one commit since the last tag; the changes prior to the bump must be committed before invoking it.

**What the step 4 command checks.** `cargo xtask cut` aborts, without touching files, in any of these cases. It checks them itself, and each one receives the environment it needs; **do not repeat them by hand**.

- the tree has uncommitted changes, including untracked ones;
- there are no commits since the last tag;
- the version is not greater than the last tag or is not canonical `X.Y.Z`;
- the `## [No publicado]` section is missing, repeated or keeps `<!-- TODO: curar -->`;
- an external download of the packaging or the source offer does not respond: the first and cheapest gate checks every one with a `HEAD` request, so a build withdrawn by its provider is caught here and not with the tag already pushed;
- the inventory or the notices of `THIRD-PARTY-LICENSES.md` are not in sync with the distributed dependencies (they are regenerated with `cargo xtask licenses`);
- the code does not pass `cargo fmt --all --check`;
- `cargo clippy --all-targets -- -D warnings` or its `--features full` variant reports warnings;
- `cargo nextest` is missing or its version does not match the pin in `packaging/pins.json`;
- the resource test gate fails: the last and slowest one, which also runs the tests marked `#[ignore]` (models, engine, real installation) with `nextest`. It requires the models provisioned with `cargo xtask bootstrap --models --yes`; the gate re-ensures ONNX Runtime and FFmpeg with the same function as `bootstrap`, so after it it downloads nothing.

The prevalidations and the plan validation run before any gate: a version, curation or carrier error appears in seconds and does not run the suite. If the cut is interrupted mid-write, the next invocation recognizes the state and completes or undoes it; do not undo it by hand.

**Only to reproduce a resource gate failure**, run `cargo xtask resource-gate`: it runs the same gate, with the same environment, without prevalidating the tree or cutting a version. Never run it as a step before the cut: the cut already runs the gate and repeating it duplicates the slowest suite. Do not rebuild it with a `cargo test` and variables by hand: an incomplete environment makes the gate fail for environment reasons, not product ones.

### 3. Preflight and resources

Before any heavy gate, verify and fix:

- clean tree, last tag and `X.Y.Z` format;
- curated CHANGELOG: `[No publicado]`, ToC with `—`, comparison link;
- `ort-bundle/`, `ffmpeg-bundle/`, `engine-bundle/` bundles with their `LICENSE`;
- provisioned models;
- toolchain and disk space.

If something is missing, provision with `cargo xtask bootstrap --models --yes` and retry; do not launch the suite.

If the user demands checking the bootstrap from scratch, do not claim that `clean --all` starts without a product binary: its app layer delegates to `self uninstall` and needs that binary. Use this sequence to test the app cleanup and then the truly cold provisioning. If the first `clean --repo` closes with «Limpieza programada» on Windows, wait for the process to exit, check that `target/` and `target.removal-failed.log` disappeared and only then continue:

```bash
cargo xtask clean --repo --dry-run
cargo xtask clean --repo --yes
cargo build --package ai-voice-interconnector  # seed binary for self uninstall
cargo xtask clean --app --dry-run
cargo xtask clean --app --yes
cargo xtask clean --repo --dry-run
cargo xtask clean --repo --yes                 # remove the seed before the cold bootstrap
```

Close `rust-analyzer` and product/xtask processes before each repo cleanup. Do not continue on Windows until checking that `target/` and `target.removal-failed.log` disappeared. The repo cleanup can compile and delete the `xtask` that is running; the later seed is only so that `--app` invokes `self uninstall`. `xtask` must be recompiled when running each subsequent Cargo command. The two `--repo` layers do not touch global caches of Cargo, `rustup`, MSYS2 nor `CARGO_HOME/bin`.

If a rehearsal from scratch is not requested, keep the already verified resources. In both cases, provision with the official command, which ensures ONNX Runtime, FFmpeg, the engine and the models:

```bash
cargo xtask bootstrap --models --yes
```

`bootstrap` may list `sccache` as a missing recommendation; without `--system` it does not block the process. It requires the command to finish with code 0. The cold compilation of the models step compiles only `ai-voice-interconnector`, not the workspace: this way it does not try to relink `xtask.exe` while it is running. The watchdog observes the heartbeats of the `TransferObserver` only when bytes advance per file or xet group; it does not use the tree size, because hf-hub can pre-extend blobs. An error reading the child's stderr tries to terminate and collect it, and reports the cause and any cleanup failure. If any command fails during a rehearsal from scratch, stop, fix the cause and restart from the cleanup; do not repeat partially nor move on to the cut. In a normal preparation, keep already verified resources and fix/retry the failed step before continuing.

Verify separately the bootstrap resources and the installed diagnosis:

```bash
cargo xtask verify-resources --json
```

The resource gate must finish with exit 0 and emit a single object with `ok: true`, all models of `MODEL_REVISIONS` intact, FFmpeg and ONNX Runtime correct, without `*.incomplete`, nor pending residues. Do not use `doctor` as a checker of this bootstrap: it is integral and in `unmanaged` it must fail due to absence of receipt/PATH. `doctor` with exit 0 is required in the E2E of the published artifact, installed and launched from a new terminal. If a gate is not met, do not run the cut. If `verify-resources` gives `ok: false` right after a `bootstrap` finished with code 0, it is a defect of the `xtask` tools: report it to the user and stop the cut; do not go around it with other commands (`resource-gate`, `cargo xtask ffmpeg` or others).

### 4. Run the cut

```bash
cargo xtask cut X.Y.Z
```

The command requires a clean tree and commits since the last tag, which is what was just verified in step 2. It prevalidates the version, the curation and the six carriers before running a single gate, and only writes if everything is valid; the gates are licenses, format and clippy, and the full suite with the pinned resources. Review the diff when finished; the release commit comes in step 5, not before running this command.

Expected output:

```
corte X.Y.Z aplicado en 6 archivos; revisa el diff y publica con `cargo xtask publish X.Y.Z --message-file <ruta>`
```

The six files are `src/main.rs` (`VERSION`), `Cargo.toml` (`package.version`), `Cargo.lock` (record of `ai-voice-interconnector`), `tests/golden/cli_version.json`, `SOURCE-OFFER.md` (versioned MPL-2.0 §3.2 notice) and `CHANGELOG.md` (section promoted from `[No publicado]` + index + comparison link). `git diff --name-only` must return exactly those six and `git diff --cached` must be empty.

If the cut is interrupted, run the same command again: it recognizes the record, completes what is missing or undoes it entirely. Do not revert by hand unless the command itself tells you to because it detected foreign bytes.

Review the CHANGELOG diff. It must meet three things:

- the header became `## [X.Y.Z] — date`;
- the index entry points to the GitHub anchor, `#XYZ--AAAA-MM-DD`;
- the comparison link definition exists.

Do not run `fmt`, `clippy`, the suite nor `cargo xtask changelog --check` again after the cut: the first three already ran inside the command, and the promoted CHANGELOG stops meeting the `[No publicado]` condition that `changelog --check` requires until the tag exists.

### 5. Commit, tag and push

Write the commit message with the `conventional-commits` skill into a file **outside the working tree** (for example in `$CLAUDE_JOB_DIR/tmp` or the system temp directory). Its first line must be exactly `release: vX.Y.Z`, followed by a blank line and the three headers `Propósito`, `Objetivos` and `Resumen de cambios`, in that order. Then run:

```bash
cargo xtask publish X.Y.Z --message-file <path>
```

The command checks before touching anything: version, message format, branch `main`, `VERSION` in `src/main.rs` and the promoted CHANGELOG. Then it commits only the six files of the cut, creates the annotated tag, pushes `main` and then the tag (never `--tags`). Each step checks with git whether it already happened, so if the command is interrupted, run **the same command again**: it skips what is done and continues.

It aborts, without overwriting anything, if the pending changes are not exactly the six files, if the index has staged changes, or if the local or remote tag points to another commit. If `publish-metadata` of a previous release moved `main` on the remote, the push is rejected: run `git pull --ff-only` and repeat.

### 6. Verify pipeline and release

```bash
# Locate the pipeline of the exact tag, not the project's latest
curl -s -H "Circle-Token: $CIRCLE_TOKEN" \
  https://circleci.com/api/v2/project/gh/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/pipeline \
  | jq '[.items[] | select(.vcs.tag == "vX.Y.Z") | {id, vcs}]'

# The build-all workflow of that pipeline must finish in success
curl -s -H "Circle-Token: $CIRCLE_TOKEN" \
  https://circleci.com/api/v2/pipeline/{pipeline-id}/workflow | jq '.items[] | {name, status}'
```

Select by exact `vcs.tag` and by the tagged revision; `.items[0]` may be the attempt of a different tag or a `main` pipeline. The `publish-release` job verifies the thirteen assets twice with `cargo xtask release-assets`: the `artifacts/` directory before `gh release create` (`--dir`) and the published Release afterwards (`--check` on the `gh release view` JSON). It fails with a non-zero code naming each missing, extra or repeated asset, and a failure of either check stops `publish-metadata`. Confirm that `publish-release` finished in success; do not repeat the check by hand.

Failure recovery:

- **A gate or a build fails** (nothing was published): the same number is reused, no `X.Y.Z+1` is cut. Fix with new commits, fold the fix into the `## [X.Y.Z]` section of the CHANGELOG (the cut cannot run again over an already promoted CHANGELOG; check it with `cargo xtask changelog --check`), delete the tag and the Release if it exists, and recreate the tag on the corrected `HEAD`:
  ```bash
  gh release delete vX.Y.Z --yes   # only if CircleCI got to publish it
  git tag -d vX.Y.Z && git push origin :refs/tags/vX.Y.Z
  ```
  Then run `cargo xtask publish X.Y.Z --message-file <path>` again with a clean tree: it recognizes the release commit already in the history, skips the commit, recreates the tag on the corrected `HEAD` and pushes `main` and the tag.
- **The published Release has a defect:** it is only fixed with new commits and a new tag; the same revision is not re-tagged.

### 7. Clean `target/`

Only after verifying the published Release, close the daemon, `rust-analyzer` and other processes that keep files open. Review and run the repo layer of the official cleaner:

```bash
cargo xtask clean --repo --dry-run
cargo xtask clean --repo --yes
```

If the closure is «Limpieza programada», do not close the process until verifying that `target/` disappeared and no `target.removal-failed.log` remains.

The release closes an already validated work cycle, so emptying `target/` here removes everything accumulated since the previous release. No other mechanism covers this point: the cut is a direct commit on `main`, not a merge, so it does not trigger `post-merge`, and `cargo xtask clean --prune` deliberately keeps the artifacts of obsolete hashes, where the copies accumulate. It goes at the end so as not to slow down the validation nor the retries from step 2.

<!-- </workflow> -->

<!-- <verification> -->
## Verification checklist

- Do these files have the same `X.Y.Z` version: `src/main.rs` (`const VERSION`), `Cargo.toml`, `Cargo.lock`, `tests/golden/cli_version.json`, `SOURCE-OFFER.md` and `CHANGELOG.md`?
- Does `CHANGELOG.md` have `## [X.Y.Z] — AAAA-MM-DD` without `TODO: curar`, with its index entry pointing to the GitHub anchor and with the `compare` link?
- Did `cargo xtask cut` finish with code 0 and did `git diff --name-only` return exactly the six files?
- Did `cargo xtask publish` finish with code 0 (commit, tag, push of `main` and push of the tag), did `build-all` finish in success, including the `publish-release` job that verifies the Release's thirteen assets before and after publishing?
- Was `target/` removed via `cargo xtask clean --repo --yes` after verifying the Release and was it checked that no `target.removal-failed.log` remains?
<!-- </verification> -->