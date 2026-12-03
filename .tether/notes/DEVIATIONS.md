# Deliberate deviations from Handy

Do NOT "fix" these back to upstream. Each change in a Handy-derived file also
says why in a `[GRAIN]` comment, which `tether map` collects into the
divergence map.

- **Identity/rebrand**: `com.grain.app`. Grain's updater is owned by
  `grain_update.rs` with Grain's release policy; do not merge Handy's updater
  endpoint, signing identity, or frontend flow into it.
- **Frontend/backend decoupling**: frontend→backend is Tauri commands only,
  backend→frontend is events only. The frontend must stay destroyable.
- **Frontend freeze (2026-07-31)**: `src/` is Grain-owned — `merge=ours` plus
  tether's owned area and review gate, because `merge=ours` only wins
  conflicts. Everything genuinely valuable in upstream's frontend commits is
  _backend knowledge that happens to be written in TSX_ (which accelerators this
  host can run, which locale a system tag resolves to). Port those into Rust —
  which we still merge in full — and the freeze costs nothing. See
  [`docs/ARCHITECTURE.md`](../../docs/ARCHITECTURE.md).
- **AI text provider fallback**: `grain_llm_client.rs` owns transport;
  `grain_llm_fallback.rs` and Agent try enabled, configured providers in saved
  order when Fallback is on. Rotation, scoring, quotas and the routing crate
  are retired. Preserve the settings/transport seams in
  [LLM-FALLBACK.md](LLM-FALLBACK.md). Speech-to-text is local only; see
  [LOCAL-TRANSCRIPTION.md](LOCAL-TRANSCRIPTION.md).
- **Recording pills**: compiled `handy/overlay.rs` owns WebView window lifecycle
  and platform handling. `grain_overlay`/`grain_capture` adapt Grain capture
  paths; `src/app/overlay` owns appearance and waveform response. Upstream
  frontend files remain frozen; review behavioral changes against the owned UI.
  The [maintenance contract](OVERLAY-MAINTENANCE.md) maps readiness, streaming,
  settings, app icons, Agent capture and retired surfaces to their active owners.
  `scripts/grain_seams.py` protects module/entry wiring; runtime-port review
  includes recorder/audio-manager changes, even when the shared merge is clean.
- **Rolling transcription**: `rolling.rs` + RCSR seam revision — no upstream
  counterpart; be careful when upstream touches chunking in
  `handy/managers/transcription.rs`.
- **Grain-only subsystems**: Grain Space, context awareness,
  snippets/"scrap that", prompt record, agent. Agent automatic text-context
  modes are retired; preserve active shared readers as recorded in
  [AGENT-TEXT-CONTEXT.md](AGENT-TEXT-CONTEXT.md).
- **Tray icon**: one branded icon instead of upstream's theme × state matrix;
  the `warning` badge is honoured (`handy/tray.rs`).
- **CI**: Grain ships its own workflows; upstream workflow changes are
  ignored via `merge=ours`.
- **`tailwind.config.js`**: converged 2026-07-17 (deleted, matching upstream).

When you make a new deliberate deviation, add it here in the same commit.

## Fixes made because of Grain's architecture

Fixes in Handy-owned files made because of Grain's architecture. Do NOT send
them upstream.

| Fix                       | File                                     | Marker                   | Why Grain                                 | Why not Handy                          |
| ------------------------- | ---------------------------------------- | ------------------------ | ----------------------------------------- | -------------------------------------- |
| Resampler tail-drop drain | `handy/audio_toolkit/audio/resampler.rs` | `output_delay`           | Cloud STT clipped the tail word           | Local models tolerate missing ~30-60ms |
| Windows delete retry      | `handy/managers/history.rs`              | `remove_file_with_retry` | Rapid create→delete in dev hit file locks | Normal deletes happen hours later      |
| Per-chunk `mem::replace`  | `handy/audio_toolkit/audio/recorder.rs`  | `std::mem::replace`      | Rolling-window tightens hot path          | Batch clone is invisible on desktop    |

Hooks that would let forks stop patching Handy's files, worth raising
upstream: a per-frame sample callback in `recorder.rs` (frame + VAD decision),
a post-transcript hook in `actions.rs`, and a typed event tap in `lib.rs`.

Not upstreamable at all (product decisions, not fixes): ONNX/transcribe-rs
removal, ordered LLM fallback, recording-pill presentation, grain-core
settings, all `grain_*` modules.
