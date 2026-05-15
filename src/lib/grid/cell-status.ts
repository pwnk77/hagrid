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

/** Validation status for structured cell output. */
export type ValidationStatus = "valid" | "coerced" | "invalid" | "error" | null;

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
  /** Validation status for structured output. */
  validationStatus?: ValidationStatus;
  /** Confidence score from structured output (0.0 to 1.0). */
  confidence?: number | null;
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

export function validationStatusLabel(s: ValidationStatus): string {
  switch (s) {
    case "valid":
      return "Valid";
    case "coerced":
      return "Coerced";
    case "invalid":
      return "Invalid";
    case "error":
      return "Error";
    default:
      return "";
  }
}

export function validationStatusColor(s: ValidationStatus): string {
  switch (s) {
    case "valid":
      return "var(--primary)";
    case "coerced":
      return "var(--warning)";
    case "invalid":
      return "var(--destructive)";
    case "error":
      return "var(--destructive)";
    default:
      return "var(--muted)";
  }
}

export function isLowConfidence(confidence: number | null | undefined, threshold = 0.5): boolean {
  return confidence !== null && confidence !== undefined && confidence < threshold;
}
