# Notes for syncing Handy into Grain

Grain is kept in step with [Handy](https://github.com/cjpais/handy) by
[tether](https://github.com/Punit-Dethe/tether), an external tool. Nothing in
`.tether/` is shipped or built; it is tether's policy and records, plus these
notes on Grain contracts a sync must respect.

Start with [`../AGENT.md`](../AGENT.md) (the loop) and `tether status`.

| Note                                                 | Read it when upstream changes                                     |
| ---------------------------------------------------- | ----------------------------------------------------------------- |
| [DEVIATIONS.md](DEVIATIONS.md)                       | anything: what Grain does differently on purpose                  |
| [OVERLAY-MAINTENANCE.md](OVERLAY-MAINTENANCE.md)     | recording windows, microphone readiness, capture, pill settings   |
| [LLM-FALLBACK.md](LLM-FALLBACK.md)                   | the LLM client or post-processing transport                       |
| [LOCAL-TRANSCRIPTION.md](LOCAL-TRANSCRIPTION.md)     | transcription engines or model loading                            |
| [DICTATION-CONVERGENCE.md](DICTATION-CONVERGENCE.md) | dictation flow or the model catalogue                             |
| [AGENT-TEXT-CONTEXT.md](AGENT-TEXT-CONTEXT.md)       | settings that touch text context                                  |
| [DEFERRED-PORTS.md](DEFERRED-PORTS.md)               | the queue of reviewed Handy fixes not ported yet (`[port_audit]`) |
| [AUDIT-LOST-HUNKS.md](AUDIT-LOST-HUNKS.md)           | Handy edits the old rerere cache swallowed in 2026-09/10 syncs    |

Install tether once:

```bash
cargo install --locked --git https://github.com/Punit-Dethe/tether tether
tether doctor
```

Grain's own seams with the Handy tree are checked by
`python scripts/grain_seams.py`.
