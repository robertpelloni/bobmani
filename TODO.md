# TODO: bobmani

Current version: v0.2.31 (2026-11-19). This file was a broken symlink that GitHub could not render; it is a real file now.

## Actually next (undecided — Robert's pick)

- [ ] Ship ONE tool standalone (ddc_onset or the FFR difficulty model) so a chart maker can use it without cloning the 13-submodule tree. This is the only item that makes bobmani a product.
- [ ] Decide the hymnmania question (open since 2026-10-26): fold hymnmania into bobmani, or keep it a separate repo that is only a submodule here.

## Not built

- [ ] Broadcast WebSocket results to all connected clients — replies in `src/server.rs` are per-connection only.
- [ ] Ship an ONNX placement model with the repo — `predict_placement` currently falls back to the labelled onset heuristic in normal use (real inference only when a model file is supplied; the test fixture proves that path).

## Done and verified in the code (v0.2.30 tree)

- [x] 8 WebSocket actions: `ping`, `status`, `parse_sm`, `analyze_density`, `extract_audio_features`, `detect_onsets`, `predict_placement`, `calculate_ex_score`.
- [x] Single-page dashboard at `/`, `/health`, `/fleet`, `POST /shutdown`, graceful shutdown (Ctrl-C / dashboard Quit), graceful port-conflict exit.
- [x] Verification loop: concurrent-client probe, WS edge-input tests, six-component build check.

## Vision only — do NOT check these off as planned work

- [ ] Core-Mani WASM Engine
- [ ] Universal Rhythm Controller
- [ ] Bobcoin Proof-of-Play / matchmaking / fitness telemetry

## Hygiene findings (cycle 2026-12-21 — verified live this pass)

- [x] `cargo test`: 42/42 green (21 lib + 21 bin). Live routes verified against a local run: `/health`, `/fleet`, `/`, `POST /shutdown` (server exited cleanly), plus WS roundtrips for `ping`, `status`, invalid payload (clean `error`, no panic), and `analyze_density`.
- [x] Repaired corrupt nested object stores under `arrowvortex/` (`ddc_onset` and `ffr-difficulty-model` had `.idx` without `.pack`, so `HEAD` was unresolvable and every recursive git op failed with `bad object HEAD`). Fixed addition-only by copying packs from the root checkouts; no checkout, ref, or pin touched. Working-tree backups in `%TEMP%/bobmani-nested-backup-*`.
- [ ] Remote pin gaps (blocked, needs Robert): `ddc_onset` recorded pin `f35cf13` is NOT on GitHub (remote `main` = `d82e10a`); nested checkouts sit at unpublished `5d7572a` / `b13fe4f`; root `ddc` and `pianogame` pins drift from their checkouts; `arrowvortex` carries staged nested-pin changes; nested `lib/ddc` was never initialized. Until pins are published, `scripts/sync_submodules.py` (recursive update) cannot pass — do not run it blindly.
- [ ] Muse.ai/Edge dual-QA sweep not run: Edge CDP `:9222` is reachable but exposes no Muse.ai tab, and no server was running at cycle start. The local HTTP + WS roundtrips above are green instead.
- [ ] The 10 `M` flags on regular files are display-only: every flagged file hashes identical across index, worktree, and `HEAD` (verified per file). Real tree deltas are submodule pin/content drift only.
