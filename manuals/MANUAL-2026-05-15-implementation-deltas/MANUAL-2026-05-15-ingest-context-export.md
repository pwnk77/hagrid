# MANUAL: Ingest, Context, and Export Parity

## Executive Summary
**Feature**: Complete the load -> prompt -> enrich -> export workflow around CSV import, richer context sources, and export options.
**Business Value**: Makes hagrid useful for the planned primary use case: users bring existing data, enrich it, and export it.
**Effort Estimate**: M/L
**Time Estimate**: 2-3 days
**LoC Estimate**: ~800-1200 lines
**Files Modified**: ~10-14 files
**Risk Level**: Medium
**Dependencies**: Existing grid schema, context commands, export commands, Tauri dialog/fs plugins.
**Part of Multi-Manual**: Yes

## Product Specifications
### Problem Statement
The product vision says users load existing data, enrich it, and export it. The current app creates empty MVP grids and can add paste/URL context, export JSON, and export XLSX. It does not import CSV into grid rows/columns, does not expose CSV export in the UI, and does not match the richer context/export controls from P3-1 and P4-1.

### Target Users
- Users starting from CSV or pasted tabular data.
- Users adding PDFs/text/URLs as context for RAG-backed generation.
- Users exporting enriched results to CSV, JSON, or XLSX.

### Functional Requirements
1. Add CSV import from a selected file into a new grid.
2. Add pasted table import as a no-file fallback.
3. Infer columns from headers and create initial rows/cells.
4. Add CSV export to the frontend.
5. Add one export dialog for CSV, JSON, and XLSX.
6. Support export options: include status, include metadata, selected columns, selected row range.
7. Upgrade context panel to support paste, URL, and local file text ingestion through one UI.
8. Add context search and preview.
9. Keep context storage local and avoid uploading files outside explicit LLM generation.

### User Stories
1. As a user, I can import a CSV and immediately see rows in the grid.
2. As a user, I can paste a small table and create a grid from it.
3. As a user, I can add a URL or file as context and preview the extracted text.
4. As a user, I can export enriched rows to CSV, JSON, or Excel.

### Non-Goals
- Streaming import for very large files beyond a reasonable MVP limit.
- Binary PDF parsing beyond existing text extraction capability unless already available.
- Cloud storage, collaboration, or sharing.
- Full export progress event system if a synchronous implementation remains fast enough for MVP grids.

## Architecture Analysis
### Database Architecture
Current tables can store imported data:
- `grids` for grid metadata and row count.
- `columns` for inferred headers.
- `cells` for imported values with `source = 'human'` and `status = 'human_edit'`.

Optional migration:
- Add `import_jobs` only if import progress/error history is required. For MVP, avoid migration and return a summary from the import command.

Context sources already store content in `context_sources`. If active/inactive toggling is required, add an `is_active INTEGER NOT NULL DEFAULT 1` migration.

### Backend Architecture
Add focused import commands in a new module:
- `src-tauri/src/commands/import.rs`

Recommended commands:
- `import_csv_grid(project_id, name, csv_text, has_headers) -> Grid`
- `preview_csv(csv_text, has_headers, max_rows) -> CsvPreview`

Export can evolve from existing commands:
- Keep `export_grid_csv`, `export_grid_json`, and `export_grid_xlsx`.
- Add options structs only when the export dialog uses them.

### Integration Architecture
Extend `src/lib/tauri.ts` with typed import/export options. Keep the API small:
- `previewCsv`
- `importCsvGrid`
- `exportGridCsv`
- `exportGridJson`
- `exportGridXlsx`

Frontend writes returned CSV/JSON strings using `@tauri-apps/plugin-fs`, matching current JSON export.

### Frontend Architecture
Add:
- `src/components/ImportDialog.tsx`
- `src/components/ExportDialog.tsx`
- richer `src/components/ContextPanel.tsx` sections or subcomponents.

Use React Query invalidation after import:
- `["grids", projectId]`
- `["grid", importedGrid.id]`
- `["cells", importedGrid.id]`

### UI/UX Considerations
Import and export are workflow commands, but they should not crowd the prompt bar. Put them in the workspace toolbar or an actions group. Context should remain a left-side panel, with tabs or segmented controls for Paste, URL, and File.

## Implementation Plan
### Task Breakdown (Idempotent Tasks)
#### Database Layer (DB-001)
- Decide whether `context_sources.is_active` is needed for this pass.
- If yes, add an idempotent migration to `src-tauri/schema.sql` and update list/search queries to filter active sources by default.
- Acceptance: existing databases migrate without data loss.

#### Backend Layer (BE-001)
- Add CSV parsing dependency if not already present.
- Implement `preview_csv` with row and column limits.
- Acceptance: malformed CSV returns validation errors, not panics.

#### Backend Layer (BE-002)
- Implement `import_csv_grid`.
- Create grid, columns, and cells in a transaction-like sequence.
- Set `row_count` to imported data row count.
- Set cell statuses to `human_edit`.
- Acceptance: importing headers `Name,Industry` plus two data rows creates 2 columns and 2 rows.

#### Backend Layer (BE-003)
- Add export options structs if needed:
  - `format`
  - `include_status`
  - `include_metadata`
  - `row_start`
  - `row_end`
  - `column_ids`
- Upgrade CSV/JSON first, XLSX second.
- Acceptance: exported rows/columns match selected options.

#### Integration Layer (INT-001)
- Add typed wrappers in `src/lib/tauri.ts`.
- Acceptance: TypeScript callers do not use raw `invoke` outside `tauri.ts`.

#### Frontend Layer (FE-001)
- Add `ImportDialog`.
- Support file pick/read and paste modes.
- Show preview before import.
- Acceptance: imported grid becomes the active grid.

#### Frontend Layer (FE-002)
- Add `ExportDialog`.
- Replace separate JSON/XLSX toolbar callbacks with a single dialog.
- Include CSV format.
- Acceptance: all three formats are reachable from one UI.

#### Frontend Layer (FE-003)
- Upgrade `ContextPanel`.
- Add file ingestion using dialog/fs plugin or drag-drop if practical.
- Add search using existing `searchContext`.
- Add preview modal from existing preview data; add full-content command only if needed.
- Acceptance: paste, URL, and file text sources appear in the context list.

#### Testing Layer (TEST-001)
- Unit test CSV preview/import parsing.
- Run `npm run build`.
- Run relevant Rust tests.
- Manual verification:
  1. Import CSV.
  2. Edit imported cell.
  3. Run prompt generation using context.
  4. Export CSV, JSON, XLSX.

### Dependency Graph
```text
DB-001 -> BE-001 -> BE-002 -> INT-001 -> FE-001 -> TEST-001
DB-001 -> BE-003 -> INT-001 -> FE-002 -> TEST-001
INT-001 -> FE-003 -> TEST-001
```

### Critical Path
CSV import backend -> import dialog -> active grid switch -> export dialog.

## Cross-Manual Dependencies
- Should run after `MANUAL-2026-05-15-grid-prompt-pipeline.md` if both modify `App.tsx`.
- Feeds richer context and imported data into `MANUAL-2026-05-15-observability-dependency-ux.md`.

## Validation Checklist
- [x] CSV import creates real grids and cells.
- [x] Pasted table import works without a file.
- [x] Context supports paste, URL, and file text.
- [x] CSV export is available in the frontend.
- [x] Export options are honored.
- [x] Imported data can be enriched by the prompt bar.
- [x] `npm run build` passes.
- [x] Rust tests pass for import/export helpers.

## Execution Logs (Bob)

### Task: DB-001 — `context_sources.is_active`
**Completed**: 2026-05-15  
**Decision**: Skipped migration; not required for MVP search/list behavior.  
**Idempotency Verified**: yes

### Task: BE-001 — `preview_csv`
**Completed**: 2026-05-15  
**Files**: `src-tauri/Cargo.toml` (csv), `src-tauri/src/commands/import.rs`  
**Idempotency Verified**: yes

### Task: BE-002 — `import_csv_grid`
**Completed**: 2026-05-15  
**Files**: `src-tauri/src/commands/import.rs`, `src-tauri/src/commands/mod.rs`, `src-tauri/src/lib.rs`  
**Idempotency Verified**: yes

### Task: BE-003 — Export options + CSV/JSON/XLSX
**Completed**: 2026-05-15  
**Files**: `src-tauri/src/commands/export_helpers.rs`, `src-tauri/src/commands/extend.rs`  
**Idempotency Verified**: yes

### Task: INT-001 — `tauri.ts` wrappers
**Completed**: 2026-05-15  
**Files**: `src/lib/tauri.ts`  
**Idempotency Verified**: yes

### Task: FE-001 — `ImportDialog`
**Completed**: 2026-05-15  
**Files**: `src/components/ImportDialog.tsx`, `src/App.tsx`  
**Idempotency Verified**: yes

### Task: FE-002 — `ExportDialog` + toolbar
**Completed**: 2026-05-15  
**Files**: `src/components/ExportDialog.tsx`, `src/components/WorkspaceToolbar.tsx`, `src/App.tsx`  
**Idempotency Verified**: yes

### Task: FE-003 — `ContextPanel`
**Completed**: 2026-05-15  
**Files**: `src/components/ContextPanel.tsx`, `get_context_source_detail` in `extend.rs`  
**Idempotency Verified**: yes

### Task: TEST-001
**Completed**: 2026-05-15  
**Verification**: `npm run build`, `cargo test` (12 passed).  
**Idempotency Verified**: yes

### Layer Verification: PASS
**Verified**: 2026-05-15  
**Issues Found**: None
