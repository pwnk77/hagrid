# Hagrid

Desktop grid for LLM-assisted data enrichment (Tauri 2 + React 19 + libSQL).

## Develop

```bash
npm install
npm run tauri:dev
```

Set `OPENROUTER_API_KEY` (or `OR_API_KEY`) in your environment for **Generate with AI** on cells. Without it, the app runs but AI generation is disabled.

Data is stored under `~/.hagrid/data.db`.

## Settings & workspace

Use the toolbar to switch **project** and **grid**, open **Settings** (stored in the `settings` table — e.g. `default_model` for generation when the dialog leaves model blank), or delete the current grid/project (with confirmation).

## Tests & CI

```bash
cd src-tauri && cargo test
```

GitHub Actions runs `npm run build`, `cargo test`, `cargo clippy`, and `cargo build` (in `src-tauri`) on pushes and PRs to `main` / `master`.

## Product phases (implemented in this repo)

- **P2:** `@` mentions (TS autocomplete + Rust interpolation + `parse_prompt_mentions`), planner draft + JSON resolver IPC, batch `generate_cells` with `cancel_generation`, throttled cell event refresh (~150ms).
- **P3:** Context drawer (`context_sources` CRUD + substring search). Prompt history (`prompt_history` table + `record_prompt` / `list_prompt_history`). Enrichment pipeline returns a stub **idle** state until a full P3-3 orchestrator is added. Vector RAG / embeddings (P3-2) are **not** wired yet.
- **P4:** CSV export via `export_grid_csv`, `get_generation_stats` aggregating `generation_log`, `list_ollama_models` against the local Ollama `/api/tags` endpoint (no alternate LLM router yet).
- **P5:** `graph_edges` synced from `columns.depends_on`, `sync_graph_edges_cmd`, dependent cells marked **stale** after human saves or successful AI generation, small **dependency count** hint in column headers.

## Build

```bash
npm run build
npm run tauri:build
```
