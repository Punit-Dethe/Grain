# Grain contributor instructions

Grain is a local, low-RAM speech-to-text desktop app built with Rust/Tauri and
React/TypeScript. Prioritize correctness, memory and CPU use, then maintainability.

## Working in the repository

- Plan before editing. Start exploration with the code-review graph's
  `get_minimal_context_tool` and follow its suggestions. Use minimal detail and
  about five graph calls per task. Use the graph for search, refactor previews,
  impact analysis, and review before falling back to repository reads.
- Review changes with `detect_changes_tool` and `get_review_context_tool`.
  Use `rtk` for shell commands when it is installed.
- Keep edits scoped and preserve unrelated local work. Grain is pre-alpha.
  Retire obsolete Grain contracts directly while preserving current security
  checks, protocol support, and first-party behavior.
- Keep resources alive only while needed. Reuse the existing pipeline for small
  features and release owned resources explicitly.

## Architecture

- Put Grain behavior in owned modules under `src-tauri/src/` or `crates/`.
  Keep the Handy-derived backend under `src-tauri/src/handy/` aligned with
  upstream. Mark integration hooks with `[GRAIN]`.
- Grain owns `src/`. Review upstream frontend changes for relevant backend
  knowledge and port that knowledge into Rust. Follow the
  [upstream runbook](Upstream/UPSTREAM.md) and
  [divergence policy](Upstream/UPSTREAM-DIVERGENCE.md) for upstream work.
- Use Tauri commands from the frontend to Rust and Tauri events from Rust to
  the frontend. See the [architecture guide](docs/ARCHITECTURE.md).

## Verification

- Use the [build guide](docs/BUILD.md) for platform setup and run relevant
  type checks, lint, tests, builds, parity checks, and Rust checks.
- Keep UI 2.0 overhaul work on `ui/grain-2.0` until the user requests the merge.
- Verify visual changes in the real Tauri app. Use
  [the maintained Agent harness](tests/agent-harness/README.md) for automated
  acceptance with isolated profiles, scoped credentials, owned-process cleanup,
  and recorded evidence. Browser replicas and mock Tauri shims are out of scope.
  Give the user the real run commands for visual approval at the end of each UI phase.

## Handoff

- Commit and push completed changes using the existing Git identity. Omit AI
  signatures and co-author trailers.
- Keep the project database closed on a cold start unless the user asks to
  resume or mentions a past bug. Consult it if past context is needed to
  unblock active work.
- Log architecture decisions, hard bug resolutions, core discoveries, and
  cross-agent handoffs. Use an accurate domain, up to three keywords, an
  anchor of up to five words, and at most three concise sentences.
