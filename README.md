# Hagrid

Desktop grid for LLM-assisted data enrichment (Tauri 2 + React 19 + libSQL).

## Develop

```bash
npm install
npm run tauri:dev
```

Set `OPENROUTER_API_KEY` (or `OR_API_KEY`) in your environment for **Generate with AI** on cells. Without it, the app runs but AI generation is disabled.

Data is stored under `~/.hagrid/data.db`.

## Build

```bash
npm run build
npm run tauri:build
```
