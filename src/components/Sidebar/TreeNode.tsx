/**
 * Reusable tree node component for sidebar navigation.
 * Supports expand/collapse, active states, and inline actions.
 */
import type { ReactNode } from "react";

interface Props {
  label: string;
  icon?: ReactNode;
  isExpanded?: boolean;
  isActive?: boolean;
  hasChildren?: boolean;
  indent?: boolean;
  onToggle?: () => void;
  onClick?: () => void;
  onAdd?: () => void;
  onDelete?: () => void;
  addTitle?: string;
  deleteTitle?: string;
  children?: ReactNode;
}

export function TreeNode({
  label,
  icon,
  isExpanded,
  isActive,
  hasChildren,
  indent,
  onToggle,
  onClick,
  onAdd,
  onDelete,
  addTitle,
  deleteTitle,
  children,
}: Props) {
  return (
    <div className="tree-node">
      <div
        className={`tree-item ${isActive ? "active" : ""}`}
        style={indent ? { paddingLeft: "1.25rem" } : undefined}
      >
        {hasChildren && onToggle ? (
          <button
            className="tree-item-chevron-btn"
            onClick={(e) => {
              e.stopPropagation();
              onToggle();
            }}
            aria-label={isExpanded ? "Collapse" : "Expand"}
          >
            <ChevronIcon className={`tree-item-chevron ${isExpanded ? "expanded" : ""}`} />
          </button>
        ) : hasChildren === false ? (
          <span className="tree-item-chevron-placeholder" />
        ) : null}

        <span className="tree-item-icon">{icon}</span>

        <button
          className="tree-item-label-btn"
          onClick={onClick}
        >
          <span className="tree-item-label">{label}</span>
        </button>

        <div className="tree-item-actions">
          {onAdd && (
            <button
              className="tree-item-action"
              onClick={(e) => {
                e.stopPropagation();
                onAdd();
              }}
              title={addTitle}
            >
              <PlusIcon />
            </button>
          )}
          {onDelete && (
            <button
              className="tree-item-action tree-item-action-danger"
              onClick={(e) => {
                e.stopPropagation();
                onDelete();
              }}
              title={deleteTitle}
            >
              <TrashIcon />
            </button>
          )}
        </div>
      </div>

      {isExpanded && children && (
        <div className="tree-children">{children}</div>
      )}
    </div>
  );
}

function ChevronIcon({ className }: { className?: string }) {
  return (
    <svg
      className={className}
      width="14"
      height="14"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M9 18l6-6-6-6" />
    </svg>
  );
}

function PlusIcon() {
  return (
    <svg
      width="12"
      height="12"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <line x1="12" y1="5" x2="12" y2="19" />
      <line x1="5" y1="12" x2="19" y2="12" />
    </svg>
  );
}

function TrashIcon() {
  return (
    <svg
      width="12"
      height="12"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <polyline points="3 6 5 6 21 6" />
      <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" />
    </svg>
  );
}
