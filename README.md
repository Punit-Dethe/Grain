# Grain

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE) [![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB)](https://tauri.app/) [![Rust](https://img.shields.io/badge/Rust-backend-000000)](https://www.rust-lang.org/) [![React](https://img.shields.io/badge/React-frontend-61DAFB)](https://react.dev/)

**Work at the speed of thought.** Grain lets you talk instead of type, anywhere on your computer. Press a key, say what you want to write, and your words appear right where you're typing.

![Grain's Overview page: dictation, Agent and Prompt Record shortcuts above a list of recent transcriptions](docs/images/grain-overview.png)

[Download](https://github.com/Punit-Dethe/Grain/releases) · [Get started](#getting-started) · [Share an idea](#help-shape-where-grain-goes) · [Architecture](#architecture) · [Contribute](#contributing)

The Overview page is where Grain opens. Your shortcuts for dictation, the Agent and Prompt Record sit at the top, and everything you've said is listed below: the words exactly as you spoke them, the AI-tidied version, and the recording to play back.

It works in whatever app you're already using: email, chat, documents, code, a search box. No copying and pasting, no switching windows.

On top of that, Grain can tidy up what you said, take spoken requests like a personal assistant, and record and summarise your meetings. Speech recognition runs on your own computer, so your voice stays with you.

## What's inside

Grain does a few different jobs. Most people start with one and grow into the rest.

| If you want to…                                     | Start with                         |
| --------------------------------------------------- | ---------------------------------- |
| Write faster than you type                          | [Dictation](#dictation)            |
| Turn rough speech into polished writing             | [AI cleanup](#ai-cleanup-optional) |
| Ask for things out loud: rewrite, explain, look up  | [Agent](#agent)                    |
| Capture meetings and calls without taking notes     | [Recall](#recall-meetings)         |
| Let the Agent use your apps (with mcp), like GitHub and Notion | [Extensions](#extensions)          |
| Teach Grain your names, phrases and writing style   | [Personalize](#personalize)        |

Everything beyond plain dictation is optional. Turn on what helps you and ignore the rest; switched-off features don't run in the background.

## Dictation

The heart of Grain. One shortcut, from any app.

- **Hold or toggle.** Hold the key while you talk, or press once to start and again to stop. Your choice.
- **Fast, even for long dictation.** With models like Parakeet, a ten-minute brain dump lands moments after you stop talking, not minutes later.
- **Live text for models that support it.** Some models show your words as you speak them.
- **Runs on your computer.** Choose a speech model from the built-in catalogue and Grain downloads it once. If you prefer, you can use a cloud speech service you've set up instead.
- **"Scrap that."** Lost your train of thought? Say "scrap that" and everything before it is thrown away while you keep talking.
- **Filler word removal.** Drops the "um"s and "uh"s.
- **Never lose what you said.** If there was no text box to type into, Grain offers to copy your words so you can paste them yourself.
- **Transcribe a file.** Got an existing recording? Grain can turn it into text too.
- **History.** Every dictation is saved, searchable by date. If AI rewrote it, you can still see exactly what you originally said.

_Who it's for:_ anyone who writes a lot. It's especially handy for long emails, notes, journaling, documentation, and people for whom typing is slow or painful.

## AI cleanup (optional)

Connect an AI provider and Grain can polish your words before they're typed out: fixing grammar, adding structure, matching the tone you need.

- **Decide at the end.** You don't have to choose up front. Start talking normally; when you finish, stop with the AI key to get the polished version, or the normal key to keep your exact words. Or send everything through AI by default.
- **Tell it what to do with your words (Prompt Record).** Mid-dictation, press the Prompt Record key and speak an instruction. _Describe a bug out loud, then say "turn this into a GitHub issue."_ Grain treats the first part as the material and the second as the instruction.
- **Fits where you're writing (Context awareness).** Grain notices which app you're dictating into and adjusts. Dictate in your email and it sounds like an email; in your code editor it stays technical; in a chat app it stays casual. The Email, Work, Casual, Technical and AI chat styles are all editable, and you can make your own for specific apps.
- **Backup providers.** Add more than one provider and Grain falls back to the next if one is unavailable.

_Who it's for:_ people who think out loud but want the result to read like they sat down and wrote it.

## Agent

A voice assistant that lives on your desktop, not in a browser tab.

Press the Agent key and ask for something. Select text first and the Agent works on it: _"make this sound more confident," "translate this," "summarise this."_ With nothing selected, just ask a question.

- **Answers appear in a small notch** at the top of your screen, out of the way of your work. Open it into a full chat to keep the conversation going.
- **See my screen (optional).** Let the Agent look at the window you're in, so you can ask about what you're looking at.
- **Read replies aloud (optional).** Replies spoken in a natural voice generated on your computer. Choose from several voices.
- **Interactive answers.** Some replies come as small cards (a weather card, a list of places) instead of a wall of text. Turn this off if you prefer plain replies.
- **More with extensions.** Give the Agent tools from your apps, like GitHub or Notion. See [Extensions](#extensions).

_Who it's for:_ anyone who'd like a quick helper one keypress away, for rewriting, explaining, answering, and small tasks.

## Recall (meetings)

Record meetings, calls and lectures, and get a transcript and notes afterwards.

- **Records your voice and the other side.** Captures your microphone, your computer's audio, or both. Pause and resume any time.
- **Transcribed on your computer** once you stop, automatically if you like.
- **Who said what.** Grain can label different speakers (a one-time download).
- **Summaries.** One click (or automatically) turns a transcript into notes: what was discussed, what was decided, and who said what. Grain can also name each meeting from what was said.
- **Use your meetings in other AI apps.** Optionally let apps like Claude search and read your meeting notes.

_Who it's for:_ people in lots of calls, students, interviewers, anyone who's tired of choosing between listening and taking notes.

## Extensions

Extensions let the Agent use MCP tools: connect apps like GitHub, Notion or Linear, and the Agent can work with them for you. They're optional, and you're asked before the Agent does anything that changes something on your behalf.

- **One-click catalogue.** Pick a service from the built-in list and sign in; most connect in one click.
- **Bring your own.** Advanced users can add any compatible MCP server.

_Who it's for:_ people who want the Agent to actually get things done, not just talk.

## Personalize

- **Dictionary.** Add names, product terms and jargon so Grain spells them right. When you correct a word after dictating, Grain can offer to remember it.
- **Snippets.** Say a short phrase and Grain types saved text in its place. _Say "my address" and your full address appears._
- **Context awareness.** Choose how your writing should sound in each app (see [AI cleanup](#ai-cleanup-optional)).
- **The pill.** A small indicator shows while you're recording, with the icon of the app you're dictating into. You can change how it looks or hide it.
- **Shortcuts, sounds, light and dark mode,** start with your computer, tray icon, and how long history is kept are all in Settings.

## Private by default

- Speech recognition happens on your computer. Your voice isn't uploaded unless you choose a cloud speech service.
- AI features only use providers you set up yourself, and only when you use them.
- Features you switch off actually switch off: no hidden background work, no wasted memory.

## Help shape where Grain goes

Grain is at a very early stage, and its direction isn't set in stone. What gets built next depends a lot on what people actually want.

If there's something you wish Grain did, something that gets in your way, or a direction you think it should take, we'd genuinely love to hear it. [Open an issue](https://github.com/Punit-Dethe/Grain/issues) and tell us. Big ideas are welcome; we're open to taking Grain somewhere quite different if it's the right call.

## Getting started

1. Download Grain from [Releases](https://github.com/Punit-Dethe/Grain/releases).
2. Allow microphone access, and accessibility/input access if your computer asks for it. Grain needs this to type into other apps.
3. Pick a speech model. Grain downloads it for you.
4. Set your dictation shortcut, click into any text box, and start talking.
5. Optional: connect an AI provider under **Settings → AI** to unlock AI cleanup, the Agent and meeting summaries.

### Good to know

- **An older clipboard item gets pasted instead of your words:** open Grain, press `Ctrl+Shift+D` to show the Debug settings, then try **Reliable Paste** or increase **Paste Delay (After)**. If it keeps happening, [let us know](https://github.com/Punit-Dethe/Grain/issues) which app you were typing into.

## Architecture

Grain separates desktop presentation, capture, inference and optional AI services.

```mermaid
flowchart TD
    A[Microphone and shortcut] --> B[Rust capture coordinator]
    B --> C[Speech recognition: local or configured cloud]
    C --> D[Transcript]
    D --> E[Optional AI cleanup]
    D --> F[Text output and history]
    E --> F
    G[React desktop UI] <--> H[Tauri commands and events]
    H <--> B
```

| Component | Responsibility |
| --- | --- |
| `src/app` | React desktop interface and recording surfaces |
| `src-tauri` | Native capture, inference routing, shortcuts and tool execution |
| `crates/grain-core` | Settings, application context and pure policies |
| `crates/grain-sdk` | Shared wire types |
| `crates/grain-recall-mcp` | Optional read access to saved meetings |

For implementation details, including Flow streaming, see the [architecture guide](docs/ARCHITECTURE.md).

## For developers

Grain is built with Tauri (Rust and React) on top of [Handy](https://github.com/cjpais/handy), an open-source speech-to-text app.

Install stable Rust, Bun, Python 3.11+ and the platform-specific [build prerequisites](docs/BUILD.md) before running:

```bash
git clone https://github.com/Punit-Dethe/Grain.git
cd Grain
bun install
bun run tauri dev
```

### Quality checks

```bash
bun run lint
bun run test:unit
bun run build
bun run format:check
```

For native tests, platform-specific setup and acceptance checks, follow the build guide.

- [Architecture](docs/ARCHITECTURE.md) explains the app, capture, and inference boundaries.
- [Build guide](docs/BUILD.md) covers prerequisites, platform notes, and release builds.
- [Upstream maintenance](Upstream/UPSTREAM.md) covers the Handy integration.

## Contributing

Grain welcomes contributions to desktop usability, speech recognition, accessibility, documentation, platform compatibility and testing.

1. Browse [open issues](https://github.com/Punit-Dethe/Grain/issues) or propose an improvement before starting substantial work.
2. Fork the repository and create a focused branch from `main`.
3. Follow the [build guide](docs/BUILD.md) and preserve existing behavior.
4. Run relevant quality checks and document manual verification for native desktop changes.
5. Open a [pull request](https://github.com/Punit-Dethe/Grain/pulls) describing the change, motivation, tests and any limitations.

When reporting bugs, include your OS, Grain version, relevant settings and reproduction steps. Remove credentials, private transcripts and recordings from logs or screenshots. Avoid committing model weights or unrelated generated artifacts.

### Contributors and acknowledgments

Explore the [people contributing to Grain](https://github.com/Punit-Dethe/Grain/graphs/contributors). Grain builds on [Handy](https://github.com/cjpais/handy); see the [upstream maintenance guide](Upstream/UPSTREAM.md) for integration details.

## License

Grain is released under the [MIT License](LICENSE).
