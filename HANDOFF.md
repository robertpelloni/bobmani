# HANDOFF: bobmani

Current version: v0.2.31 (2026-11-19). This file was a broken symlink that GitHub could not render; it is a real file now.

## State

- Rust prototype consolidating Robert's rhythm-game fleet as 13 git submodules, with his own axum + tokio WebSocket server on top (127.0.0.1:3000).
- Code tree is v0.2.30 (2026-11-17, head before this pass: f93708f2) except the Cargo package rename `app` -> `bobmani` in 0.2.31. Docs-only honesty pass otherwise.
- 8 WebSocket actions: `ping`, `status`, `parse_sm`, `analyze_density`, `extract_audio_features`, `detect_onsets`, `predict_placement`, `calculate_ex_score`. Dashboard at `/`, plus `/health`, `/fleet`, `POST /shutdown`.
- No users, no deployment, no ONNX model shipped (`predict_placement` = labelled heuristic in normal use; real tract-onnx path is fixture-tested only).
- The individual submodule repos are still the usable entry points.

## Next step

Robert's pick: ship ddc_onset or the FFR difficulty model standalone (see TODO.md). Do not add more submodules, do not start the WASM engine, universal controller, or Bobcoin Proof-of-Play — those are vision only (VISION.md).

## Warnings

- tract-onnx debug builds blew `target/` to ~12 GB and hit the MSVC PDB limit; Cargo.toml keeps `[profile.test] debug = 1` for that reason. Do not remove it casually.
- Submodule pins have failed before (2026-11-14: bobmani's pin in the workspace repo was unpublished and had to be unstaged). Verify pins are published before staging pointers elsewhere.
- 2026-12-21: `arrowvortex/ddc_onset` and `arrowvortex/ffr-difficulty-model` nested checkouts lost their `.pack` files (only `.idx`/loose remained), so every recursive git op failed with `bad object HEAD`. Repaired addition-only by copying object packs from the root checkouts; no checkout, ref, or pin touched. Suspect an interrupted recursive fetch/clone — watch for recurrence.
- 2026-12-21: remote `ddc_onset` `main` = `d82e10a`, but this repo records `f35cf13` (absent remotely) and the nested checkout sits at `5d7572a` (absent remotely); nested `ffr-difficulty-model` sits at `b13fe4f` (absent remotely, recorded `0574a00`). Same unpublished-pin class as the 2026-11-14 incident. Do not run recursive submodule update until pins are published. `git -C arrowvortex submodule update` and `scripts/sync_submodules.py` will fail before that.

## Cycle 2026-12-21 (autopilot loop)

- Ran the full loop: context restore, git sanitization, tiers, gaps, `cargo test` 42/42 green, live HTTP + WS verification (`/health`, `/fleet`, `/`, `POST /shutdown` with clean exit; WS `ping`/`status`/invalid/`analyze_density` roundtrips all correct). No feature code changed; no version bump (tree is still the v0.2.30 code + 0.2.31 renames).
- Tree state: the 10 `M` flags on regular files are display-only (each file hashes identical across index, worktree, `HEAD`). Real deltas are submodule pin/content drift plus 5 untracked `fleet-report*`/`catchup*` notes, all left untouched.
- No Muse.ai tab existed in Edge CDP `:9222` (only Borg/HyperNexus pages), so the dual-model debate and the Muse.ai external-browser sweep did not run. No consensus was manufactured; steering stayed with local evidence and Robert's standing picks (ship one standalone tool; no WASM/universal-controller/PoP).
- Docs updated: TODO.md hygiene section (this cycle) + this handoff note. Any commit from this cycle is docs-only (these two files); pre-existing pin drift and untracked notes stay out of it.
