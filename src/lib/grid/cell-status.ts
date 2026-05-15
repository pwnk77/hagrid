/**
 * Cell lifecycle states (P1-3). Mirrors Rust `CellStatus` and DB `cells.status`.
 */
export type CellStatus =
  | "empty"
  | "generating"
  | "ai_done"
  | "human_edit"
  | "stale"
  | "error";

export interface CellState {
  id: string;
  gridId: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
  status: CellStatus;
  source: string | null;
  promptUsed: string | null;
  modelUsed: string | null;
  tokenCount: number | null;
  costUsd: number | null;
  errorMessage: string | null;
  parentCellIds: string[];
  checksum: string | null;
  generatedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export function statusLabel(s: CellStatus): string {
  switch (s) {
    case "empty":
      return "Empty";
    case "generating":
      return "Generating…";
    case "ai_done":
      return "AI";
    case "human_edit":
      return "Edited";
    case "stale":
      return "Stale";
    case "error":
      return "Error";
  }
}

export function statusColor(s: CellStatus): string {
  switch (s) {
    case "empty":
      return "var(--muted)";
    case "generating":
      return "var(--accent)";
    case "ai_done":
      return "var(--primary)";
    case "human_edit":
      return "var(--cell-human)";
    case "stale":
      return "var(--cell-stale)";
    case "error":
      return "var(--destructive)";
  }
}
