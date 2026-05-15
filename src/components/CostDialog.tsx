/**
 * Generation cost summary for the active grid (P4-2).
 */
import { useQuery } from "@tanstack/react-query";
import { getGenerationStats } from "../lib/tauri";

interface Props {
  gridId: string;
  open: boolean;
  onClose: () => void;
}

export function CostDialog({ gridId, open, onClose }: Props) {
  const q = useQuery({
    queryKey: ["generationStats", gridId],
    queryFn: () => getGenerationStats(gridId),
    enabled: open && !!gridId,
  });

  if (!open) return null;

  return (
    <div className="modal-backdrop" role="presentation" onClick={onClose}>
      <div
        className="modal"
        role="dialog"
        aria-labelledby="cost-title"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 id="cost-title">Generation cost</h2>
        {q.isLoading ? (
          <p className="muted">Loading…</p>
        ) : q.isError ? (
          <p className="err">{q.error.message}</p>
        ) : q.data ? (
          <ul className="cost-list">
            <li>
              <span className="muted">Operations</span>{" "}
              <strong>{q.data.operations}</strong>
            </li>
            <li>
              <span className="muted">Total cost (USD)</span>{" "}
              <strong>{q.data.totalCost.toFixed(4)}</strong>
            </li>
          </ul>
        ) : null}
        <p className="hint muted">
          Budget is enforced per grid via <code>cost_limit_usd</code> in Settings.
        </p>
        <div className="modal-actions">
          <button type="button" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
