/**
 * Main sidebar with project/grid tree navigator.
 * Supabase + GreyNoise inspired design — collapsible tree structure.
 */
import { useState } from "react";
import type { Grid, Project } from "../../lib/tauri";
import { TreeNode } from "./TreeNode";

interface Props {
  projects: Project[];
  grids: Grid[];
  projectId: string;
  gridId: string;
  collapsed: boolean;
  onToggleCollapse: () => void;
  onProjectSelect: (id: string) => void;
  onGridSelect: (gridId: string) => void;
  onNewProject: () => void;
  onNewGrid: (projectId: string) => void;
  onDeleteProject: (id: string) => void;
  onDeleteGrid: (id: string) => void;
  onOpenSettings: () => void;
  onShowCosts: () => void;
}

export function Sidebar({
  projects,
  grids,
  projectId,
  gridId,
  collapsed,
  onToggleCollapse,
  onProjectSelect,
  onGridSelect,
  onNewProject,
  onNewGrid,
  onDeleteProject,
  onDeleteGrid,
  onOpenSettings,
  onShowCosts,
}: Props) {
  const [expandedProjects, setExpandedProjects] = useState<Set<string>>(
    () => new Set([projectId])
  );

  const toggleProject = (id: string) => {
    setExpandedProjects((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  };

  const handleProjectClick = (id: string) => {
    if (!expandedProjects.has(id)) {
      setExpandedProjects((prev) => new Set(prev).add(id));
    }
    onProjectSelect(id);
  };

  if (collapsed) {
    return (
      <aside className="app-sidebar collapsed">
        <div className="sidebar-header">
          <button
            className="sidebar-toggle"
            onClick={onToggleCollapse}
            title="Expand sidebar"
          >
            <ChevronRightIcon />
          </button>
        </div>
        <div className="sidebar-content">
          {/* Collapsed state — just icons */}
          <button
            className="sidebar-icon-btn"
            onClick={onOpenSettings}
            title="Settings"
          >
            <SettingsIcon />
          </button>
        </div>
      </aside>
    );
  }

  return (
    <aside className="app-sidebar">
      <div className="sidebar-header">
        <div className="sidebar-brand">
          <GridIcon />
          <h1>Hagrid</h1>
        </div>
        <button
          className="sidebar-toggle"
          onClick={onToggleCollapse}
          title="Collapse sidebar"
        >
          <ChevronLeftIcon />
        </button>
      </div>

      <div className="sidebar-content">
        <div className="sidebar-section">
          <div className="sidebar-section-header">
            <span>Workspaces</span>
            <div className="sidebar-section-actions">
              <button
                className="sidebar-icon-btn"
                onClick={onNewProject}
                title="New workspace"
              >
                <PlusIcon />
              </button>
            </div>
          </div>

          {projects.map((project) => {
            const projectGrids = grids.filter(
              (g) => g.project_id === project.id
            );
            const isExpanded = expandedProjects.has(project.id);
            const isActiveProject = project.id === projectId;

            return (
              <TreeNode
                key={project.id}
                label={project.name}
                icon={<FolderIcon />}
                isExpanded={isExpanded}
                isActive={isActiveProject && !gridId}
                hasChildren={projectGrids.length > 0}
                onToggle={() => toggleProject(project.id)}
                onClick={() => handleProjectClick(project.id)}
                onAdd={() => onNewGrid(project.id)}
                onDelete={() => onDeleteProject(project.id)}
                addTitle="New grid"
                deleteTitle="Delete workspace"
              >
                {projectGrids.map((grid) => (
                  <TreeNode
                    key={grid.id}
                    label={grid.name}
                    icon={<TableIcon />}
                    isActive={grid.id === gridId}
                    onClick={() => onGridSelect(grid.id)}
                    onDelete={() => onDeleteGrid(grid.id)}
                    deleteTitle="Delete grid"
                    indent
                  />
                ))}
              </TreeNode>
            );
          })}
        </div>
      </div>

      <div className="sidebar-footer">
        <button className="sidebar-footer-btn" onClick={onShowCosts}>
          <span className="icon"><CostIcon /></span>
          <span>Costs</span>
        </button>
        <button className="sidebar-footer-btn" onClick={onOpenSettings}>
          <span className="icon"><SettingsIcon /></span>
          <span>Settings</span>
        </button>
      </div>
    </aside>
  );
}

/* === Icons (inline SVG for simplicity) === */

function GridIcon() {
  return (
    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <rect x="3" y="3" width="7" height="7" />
      <rect x="14" y="3" width="7" height="7" />
      <rect x="14" y="14" width="7" height="7" />
      <rect x="3" y="14" width="7" height="7" />
    </svg>
  );
}

function ChevronLeftIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M15 18l-6-6 6-6" />
    </svg>
  );
}

function ChevronRightIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M9 18l6-6-6-6" />
    </svg>
  );
}

function PlusIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <line x1="12" y1="5" x2="12" y2="19" />
      <line x1="5" y1="12" x2="19" y2="12" />
    </svg>
  );
}

function FolderIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" />
    </svg>
  );
}

function TableIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M12 3v18" />
      <rect x="3" y="3" width="18" height="18" rx="2" />
      <path d="M3 9h18" />
      <path d="M3 15h18" />
    </svg>
  );
}

function SettingsIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z" />
    </svg>
  );
}

function CostIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <line x1="12" y1="1" x2="12" y2="23" />
      <path d="M17 5H9.5a3.5 3.5 0 0 0 0 7h5a3.5 3.5 0 0 1 0 7H6" />
    </svg>
  );
}

