/**
 * Generation cost summary with budget usage and per-model breakdown (observability manual).
 */
import { useQuery } from "@tanstack/react-query";
import { getCostSummary } from "../lib/tauri";

interface Props {
  gridId: string;
  open: boolean;
  onClose: () => void;
}

export function CostDialog({ gridId, open, onClose }: Props) {
  const q = useQuery({
    queryKey: ["costSummary", gridId],
    queryFn: () => getCostSummary(gridId),
    enabled: open && !!gridId,
  });

  if (!open) return null;

  const budgetClass =
    q.data?.budgetState === "over"
      ? "err"
      : q.data?.budgetState === "critical" || q.data?.budgetState === "warning"
        ? "cost-warn"
        : "muted";

  return (
    <div className="modal-backdrop" role="presentation" onClick={onClose}>
      <div
        className="modal modal-wide"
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
          <>
            <ul className="cost-list">
              <li>
                <span className="muted">Operations</span>{" "}
                <strong>{q.data.operations}</strong>
              </li>
              <li>
                <span className="muted">Total cost (USD)</span>{" "}
                <strong>{q.data.totalCost.toFixed(4)}</strong>
              </li>
              <li>
                <span className="muted">Budget limit (USD)</span>{" "}
                <strong>{q.data.budgetLimitUsd.toFixed(2)}</strong>
              </li>
              <li>
                <span className="muted">Budget used</span>{" "}
                <strong className={budgetClass}>
                  {q.data.percentUsed.toFixed(1)}%
                </strong>
                <span className="muted"> ({q.data.budgetState})</span>
              </li>
            </ul>
            <div className="cost-meter-wrap">
              <div
                className={`cost-meter-fill cost-meter-${q.data.budgetState}`}
                style={{
                  width: `${Math.min(100, q.data.percentUsed)}%`,
                }}
              />
            </div>
            <p className="hint muted">
              Limit comes from <code>cost_limit_usd</code> in Settings. Warning at 75%,
              critical at 90%.
            </p>
            {q.data.modelBreakdown.length > 0 ? (
              <>
                <h3 className="muted">By model</h3>
                <table className="cost-breakdown">
                  <thead>
                    <tr>
                      <th>Model</th>
                      <th>Provider</th>
                      <th>Ops</th>
                      <th>Cost (USD)</th>
                    </tr>
                  </thead>
                  <tbody>
                    {q.data.modelBreakdown.map((m) => (
                      <tr key={`${m.model}-${m.provider}`}>
                        <td>{m.model}</td>
                        <td>{m.provider || "—"}</td>
                        <td>{m.operations}</td>
                        <td>{m.totalCost.toFixed(4)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </>
            ) : (
              <p className="muted">No generation log entries yet.</p>
            )}
          </>
        ) : null}
        <div className="modal-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
