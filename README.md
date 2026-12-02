# Cinder (v0.11.0)

> A local-first, 100% pure-Rust desktop agentic IDE, Obsidian-compatible Knowledge Vault, and GGUF model forge powered by a native `eframe` / `egui` GPU frontend (`cinder-gui`) and modular backend crates — zero Electron, zero WebView bloat, and strict network privacy controls.

Repository: <https://github.com/cruellophon/cinder_dev>

---

## Core Capabilities

- **v0.11.0 Polish, Speed & Ergonomics (`harness-*`, `cinder-gui`):**
  - **Modular Crate Architecture & Async I/O:** Split monolithic modules in `harness-tools` (`shell.rs`, `web.rs`), `harness-models` (`hardware.rs`, `vram.rs`, `vault_scan.rs`, `downloads.rs`, `server.rs`), `harness-core` (`prompt_builder.rs`, `agent_loop.rs`, `turn.rs`), `cinder-gui/src/backend/` (`mod.rs`, `snapshot.rs`, `chat_ops.rs`, `workspace_ops.rs`, `forge_ops.rs`), and `cinder-gui/src/markdown/` (`mod.rs`, `math.rs`, `highlight.rs`), paired with `OnceLock` regexes, `Arc`-shared `UiSnapshot` collections, half-eviction AST/highlight caches, and off-thread `spawn_blocking` attachment ingestion.
  - **Provider Resilience & Live Telemetry:** Adaptive local/reasoning/fast provider timeouts, OpenRouter per-token pricing extraction (`prompt_price_per_token`, `completion_price_per_token`), live mid-stream throughput updates across SSE/loopback/Anthropic/Gemini/OpenAI-compat, and Apple Silicon `vm_stat` live memory telemetry.
  - **Chat, Composer & Spend Monitor:** Smart auto-scroll with floating `↓ Latest` pill, per-session drafts/attachments, `ArrowUp`/`ArrowDown` prompt history, `★` favorite models + `Ctrl+Shift+M` quick cycler, keyboard Mode/Model navigation, focus-aware `Ctrl+F` chat find bar, bubble `Fork` & `Export .md`, `Retry` timer fix, Cloud→Local `≥75%` handoff banner, and Token Monitor live USD spend + soft budget threshold + 60-sample VRAM sparkline.
  - **Workspace, Sidebar & Stage Editor UX:** Persisted window geometry/split ratios, sidebar session Pin/Archive, clickable workspace `file:line` hyperlinks with right-click Open/Reveal/Copy actions, code block `Open in Stage`, dirty-tab close confirmation, `# Lines` / `Wrap` toggles, target-line jump, and `Send Selection to Chat`.
- **v0.10.0 Hardened & Fast (`harness-store`, `harness-net`, `harness-tools`, `harness-core`, `cinder-gui`):**
  - **Per-Session Storage & Snapshot Caching:** Splits chat transcripts into individual atomic `sessions/<id>.json` files with automatic legacy `state.json` migration, pairs with TTL-cached workspace/model snapshot scanning in `backend.rs`, and exports a secret-free **Copy Diagnostics** report in Privacy Settings alongside structured `tracing` logs.
  - **Shell & Network Hardening:** Fixes `verify_workspace("auto")` resolution across tools and streaming dispatch, adds PowerShell backtick/call-operator/alias obfuscation guards, and makes `NetworkGate` fail closed to `PrivacyMode::StrictLocal` on poisoned locks.
  - **Structure-Aware Incremental RAG & LLM `/compact`:** Chunks knowledge-base documents by Markdown headings and code boundaries with incremental mtime+size reuse across `.md`, `.rs`, `.py`, `.ts`, `.js`, `.java`, `.rkt`, `.c`/`.cpp`, and `.typ`, and upgrades `/compact` with LLM summarization and structured fallback.
- **v0.9.0 Autonomous Scholar, Vendor Filters & Rounded Corners (`harness-providers`, `harness-core`, `cinder-gui`):**
  - Priority-sorted OpenRouter discovery, provider vendor filters (`Google`, `Anthropic`, `OpenAI`, etc.) across Composer / Model Hub / Quotas, autonomous academic workspace workflows, and native Windows 11 DWM rounded window corners.

- **Streamlined 3-Column Dual-Primary Workspace & Unified Settings (`cinder-gui`):**
  - Clean 3-column layout max: `[Chats | Files]` switcher on the left, Chat or Stage Focus (`Ctrl+Shift+W`) at center, and collapsible coding/knowledge Stage (`Editor | Artifacts | Diffs | Graph`) on the right.
  - Centered `Ctrl+K` Quick Switcher indexing settings, theme switchers, files, chats, projects, models, `>commands`, and `/skills`; unified searchable 6-card Bento Control Hub (`Ctrl+,`, keys `1–6` & `/`); `?` / `Ctrl+/` keyboard shortcut sheet; and a 3-step first-run onboarding wizard.
  - Full 4-theme support (`Slate`, `Obsidian`, `Nordic`, `Light`) with perceptual luminance-aware accent foreground contrast.
- **Agent Loop Control, Checkpoints & Resilience (`harness-core`, `harness-providers`):**
  - **Mid-Turn Steering:** Queue guidance messages while the agent is streaming and remove/inspect queued chips directly above the composer.
  - **Per-Hunk Checkpoints & Restore Preview:** Inspect unified diffs by hunk in `Stage → Diffs`, Accept or Revert individual hunks selectively, and review affected files in a confirmation modal before destructive rewind.
  - **Live Context Budget & Actionable Error Cards:** Composer `% ctx` meter with prompt/tool/file breakdown tooltip, visible `auto_compact` trace events, expanded local tool-call parser with schema-guided retries, and structured error cards with 1-click fixes.
- **Zero-Lock-In Obsidian Knowledge Vault, 3-Mode Markdown Editor & Barnes-Hut Graph View (`harness-tools/src/vault.rs`, `cinder-gui/src/graph.rs`):**
  - Incremental mtime+size vault indexing with debounced live watching, `[[wikilinks]]`, `#tags`, YAML frontmatter, aliases, outline, backlinks, **Unlinked Mentions** 1-click `Link` action, Tag Explorer, and Daily Notes (`Ctrl+Shift+D`) with `.cinder/daily-template.md` fallback and `{{year}}/{{month}}/{{weekday}}/{{yesterday}}/{{tomorrow}}` variables.
  - 3-mode `.md` Editor (`Source | Split | Reading`) with `[[` wikilink autocomplete, clickable `[[wikilinks]]`, `Pin to Chat`, and collapsible Backlinks & Outline inspector drawer.
  - Native `egui::Painter` Knowledge Graph View (`Ctrl+Shift+G`) scaled to **1,200 nodes** via a **Barnes-Hut quadtree** (`theta = 0.65`), supporting `Full Vault | 1-hop | 2-hop`, folder filter dropdown, `Hide orphans`, `#tag` chips, and hover neighborhood tooltips.
- **Memory Review Inbox, Cross-Session Citations, Skills & Opt-In Local RAG (`harness-core/src/{memory,recall,skills}.rs`, `harness-tools/src/rag.rs`):**
  - Bounded `USER.md` (~600 tokens) and workspace `MEMORY.md` (~1000 tokens) under `AppData/memory/` with **Memory Review Inbox enabled by default** (`memory_require_approval: true`): queue, diff, edit, approve, reject, or 1-click Undo memory writes, plus secret/prompt-injection scrubbing and `local_only_memory` cloud-omission toggle.
  - Offline BM25 cross-session recall (`search_past_sessions`) with clickable `from: <session>` jump chips in chat bubbles, and opt-in loopback local dense embeddings (`llama-server` / Ollama strictly via `NetworkGate`) with SHA-256 content-hash vector caching.
- **Visual Cron Automations & Local GGUF Forge (`harness-core/src/scheduler.rs`, `harness-models`):**
  - Visual Cron Builder (`Every N min | Hourly | Daily | Weekdays | Weekly | Custom`), live Next 5 Runs preview, 5 starter templates, exponential retry/backoff (`max_retries`), Global Pause All switch, expandable Automation Inbox run inspector, and optional Windows desktop toasts.
  - Accurate KV-cache VRAM scaling (`f16`, `q8_0`, `q4_0` across `8k–64k` contexts), per-model launch presets, live `tok/s` & TTFT telemetry, 1-click loopback benchmark, and DPAPI/sealed at-rest credential encryption under `NetworkGate` Strict Local / Hybrid isolation.

---

## Workspace Architecture

| Crate / Binary | Responsibility |
| :--- | :--- |
| [`bins/cinder-app`](bins/cinder-app) | Native desktop entry point (`cinder`) and Windows PE icon/resource embedding |
| [`crates/cinder-gui`](crates/cinder-gui) | Native GPU `eframe` / `egui` frontend (`chat`, `markdown`, `inspector`, `editor`, `graph`, `explorer`, `forge`, `settings`, `sidebar`, `modals`, `plugins`, `customizations`, `theme`) |
| [`crates/harness-core`](crates/harness-core) | Multi-step agent loop, Orchestrator routing, bounded `memory`, BM25 `recall`, `scheduler`, SHA-256 `skills`, checkpoints, sub-agents |
| [`crates/harness-tools`](crates/harness-tools) | Workspace-sandboxed file/dir tools, Obsidian `vault` scanner, graph-boosted `rag`, diff generator, `lopdf` PDF extractor, MCP client, `web_search` |
| [`crates/harness-providers`](crates/harness-providers) | Provider adapters (Google Gemini, Anthropic, OpenAI-compat, local Ollama/`llama-server`), `<think>` tag extraction, fallback auto-switching |
| [`crates/harness-models`](crates/harness-models) | Hardware/GPU probe, VRAM fit estimator, Hugging Face GGUF inspector, resumable downloads, `llama-server` process manager |
| [`crates/harness-store`](crates/harness-store) | Atomic persistent state (`AppSettings`, `Session`, `ToolCallRecord`, quota tracking, drive inspection) |
| [`crates/harness-net`](crates/harness-net) | `NetworkGate` policy enforcement (`StrictLocal` vs. `Hybrid`) and real-time redacted network audit log |

---

## Downloads & Platform Support

Prebuilt native releases are published automatically via GitHub Actions on the [Releases page](https://github.com/cruellophon/cinder_dev/releases):

| Platform | Architecture | Package | Notes |
| :--- | :--- | :--- | :--- |
| **macOS (Intel)** | `x86_64` | `cinder-macos-intel.zip` | Native `Cinder.app` bundle for Intel Macs (macOS 12+) |
| **macOS (Apple Silicon)** | `aarch64` (`M1`/`M2`/`M3`/`M4`) | `cinder-macos-apple-silicon.zip` | Native `Cinder.app` bundle (macOS 12+) |
| **Linux** | `x86_64` | `cinder-linux-x86_64.tar.gz` | Standalone `cinder` binary + `.desktop` + `install.sh` |
| **Windows** | `x86_64` | `cinder.exe` | Single self-contained executable |

> **macOS First Launch (Gatekeeper Notice):** Community builds are ad-hoc signed rather than Apple-notarized. After moving `Cinder.app` into `/Applications`, clear the quarantine attribute once before opening:
> ```bash
> xattr -cr /Applications/Cinder.app
> ```

---

## Quick Start & Build from Source

### Prerequisites
- [Rust & Cargo](https://rustup.rs/) (stable toolchain, 2021 edition)
- **Linux (`apt`) system dependencies:**
  ```bash
  sudo apt-get update && sudo apt-get install -y \
    pkg-config libssl-dev libxcb-render0-dev libxcb-shape0-dev \
    libxcb-xfixes0-dev libxkbcommon-dev libgtk-3-dev libxdo-dev
  ```
- **macOS:** Xcode Command Line Tools (`xcode-select --install`). To cross-compile for an Intel Mac on Apple Silicon: `rustup target add x86_64-apple-darwin`

### Build & Test

```bash
# Run the full workspace unit test suite
cargo test --workspace

# Build the standalone single-file release executable
cargo build --release --bin cinder
```

- **Windows:** Copy standalone executable (`target\release\cinder.exe`) to `release\cinder.exe`.
- **macOS (Prebuilt Releases & Bundle):** Download `cinder-macos-apple-silicon.dmg` (Apple Silicon) or `cinder-macos-intel.dmg` (Intel) — or matching `.zip` bundles — from GitHub Releases and drag `Cinder.app` to `/Applications`. Because release bundles are ad-hoc signed, if macOS Gatekeeper blocks first launch, run `xattr -dr com.apple.quarantine /Applications/Cinder.app` (or right-click → Open). To package from source: `bash scripts/bundle-macos-app.sh target/release/cinder dist native 0.11.0`
- **Linux archive:** `bash scripts/package-linux.sh target/release/cinder dist 0.11.0`

### Runtime Flags & Environment Variables
- `--open-stage` / `--open-graph` / `--open-file <rel_path>` / `--open-settings` / `--open-memory` / `--open-automations` / `--open-forge` / `--open-customizations` — open directly into a specific panel or workspace file
- `--demo-state <hub|chat|stage|empty|long_chat>` & `--theme <slate|obsidian|nordic|light>` — launch in an isolated temporary demo sandbox for deterministic screenshot / UI verification
- `CINDER_DATA_DIR=<PATH>` — override the runtime data directory where Cinder stores `state.json`, `sessions/`, plugins, skills, and portable toolchains

---

## Privacy & API Key Storage

Cinder never stores API keys or runtime chat state inside source repositories. All provider keys (`gemini_api_key`, `anthropic_api_key`, `openrouter_api_key`, `openai_compat_api_key`, `huggingface_token`, `brave_search_api_key`), preferences (`state.json`), and per-session histories (`sessions/<id>.json`) are stored strictly inside your local OS application data directory (`%LOCALAPPDATA%\Cinder\` on Windows, `~/Library/Application Support/Cinder/` on macOS, `~/.local/share/Cinder/` on Linux, or `$CINDER_DATA_DIR`).

See [`SECURITY.md`](SECURITY.md) for details on sandboxing, network gating, and vulnerability reporting, and [`CHANGELOG.md`](CHANGELOG.md) for full release notes.

---

## Keyboard Shortcuts

| Windows / Linux | macOS | Action |
| :--- | :--- | :--- |
| `Ctrl+B` | `Cmd+B` | Toggle Left Sidebar |
| `Ctrl+E` | `Cmd+E` | Toggle Workbench Stage |
| `Ctrl+Shift+W` | `Cmd+Shift+W` | Toggle Dual-Primary Focus (Chat ↔ Stage) |
| `Ctrl+Shift+E` | `Cmd+Shift+E` | Toggle Workspace Files Tab in Sidebar |
| `Ctrl+Shift+G` | `Cmd+Shift+G` | Open Knowledge Graph View |
| `Ctrl+Shift+D` | `Cmd+Shift+D` | Open Today's Daily Note |
| `Ctrl+Shift+F` | `Cmd+Shift+F` | Search Past Conversations (BM25) |
| `Ctrl+K` | `Cmd+K` | Command Palette (incl. settings & theme actions) |
| `Ctrl+,` | `Cmd+,` | Settings Control Hub (`1–6` cards, `/` search) |
| `?` / `Ctrl+/` | `?` / `Cmd+/` | Keyboard Shortcuts Cheat Sheet |
| `Ctrl+S` | `Cmd+S` | Save Active Editor File |
| `Ctrl+V` | `Cmd+V` | Paste Screenshot / Clipboard Image or Files into Chat |
| `` Ctrl+` `` | `` Cmd+` `` | Toggle Integrated Workspace Terminal |

---

## License

Licensed under the [MIT License](LICENSE).
