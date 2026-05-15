# hagrid

**H**igh-performance **A**I-powered **GRID** — Data Enrichment through Structured Prompting

A single-user desktop hobby project for enriching data through a grid interface powered by LLMs.

## Project Structure

```
hagrid/
├── index.html                                 ← Navigation hub
├── product-vision.html                        ← Core premise & data enrichment focus
├── critical-thinking.html                     ← Risks, assumptions, failure modes
├── novel-approach.html                        ← What makes this different
├── architecture.html                          ← Three-layer system, data flow, IPC
├── techstack.html                             ← Tech choices + Cargo.toml
├── database-schema.html                       ← libSQL schema (8 tables)
├── ui-design.html                             ← Dark minimalist theme mockup
├── backend-agent-architecture.html            ← Rust engine, streaming, workers
├── model-selection.html                       ← OpenRouter, OpenAI-compat, Ollama
└── agent-architecture-deep-dive.html          ← @mentions → plan → sub-agents → RAG
```

## Key Decisions (May 14, 2026)

| Decision | Choice |
|----------|--------|
| Project name | **hagrid** (High-performance AI-powered GRID) |
| Grid library | **TanStack Table** (MIT, headless) |
| Desktop framework | **Tauri 2.0** (Rust) |
| Frontend | **React 19 + TypeScript + Zustand + React Query** |
| Database | **libSQL** (SQLite fork, async + vector search) |
| LLM providers | **OpenRouter + Ollama (local) + OpenAI-compatible** |
| Default model setup | Planner: OpenRouter Claude Sonnet 4 / Schema: OpenRouter GPT-4o mini / Batch: Ollama Gemma 3 12B (local) |
| Use case focus | **Data enrichment** (load → prompt → enrich → export) |
| Scope | Single-user hobby project, no pricing |
| Collaboration | None (single-user local) |

## Core Workflow

1. Load existing data (CSV, paste, or import)
2. Define columns or let the schema resolver infer them
3. Type prompts referencing columns with @mentions
4. Planner agent creates execution plan
5. Batch executor dispatches sub-agents for parallel LLM calls
6. Cells stream into the grid in real-time
7. Review, edit, re-generate individual cells
8. Export enriched data

## Origin

Formulated by **pwn** on May 14, 2026. Researched and documented by **rex**.