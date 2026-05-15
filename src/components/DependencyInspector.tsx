/**
 * Modal listing upstream/downstream columns for a selected header.
 */
import type { GraphEdgeRow } from "../lib/tauri";

interface Props {
  columnId: string;
  columnName: string;
  edges: GraphEdgeRow[];
  onClose: () => void;
}

export function DependencyInspector({
  columnId,
  columnName,
  edges,
  onClose,
}: Props) {
  const upstream = edges.filter((e) => e.fromColumnId === columnId);
  const downstream = edges.filter((e) => e.toColumnId === columnId);

  return (
    <div className="modal-backdrop" role="presentation" onClick={onClose}>
      <div
        className="modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="dep-title"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 id="dep-title">Dependencies · {columnName}</h2>
        <p className="muted">
          Upstream columns feed this one; downstream columns depend on it.
        </p>
        <section className="dep-section">
          <h3 className="muted">Upstream (inputs)</h3>
          {upstream.length === 0 ? (
            <p className="muted">None via graph edges.</p>
          ) : (
            <ul className="dep-list">
              {upstream.map((e) => (
                <li key={e.id}>
                  <strong>{e.toColumnName}</strong>
                </li>
              ))}
            </ul>
          )}
        </section>
        <section className="dep-section">
          <h3 className="muted">Downstream (dependents)</h3>
          {downstream.length === 0 ? (
            <p className="muted">None via graph edges.</p>
          ) : (
            <ul className="dep-list">
              {downstream.map((e) => (
                <li key={e.id}>
                  <strong>{e.fromColumnName}</strong>
                </li>
              ))}
            </ul>
          )}
        </section>
        <div className="modal-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
