/**
 * Project / grid switching, settings, and destructive actions with confirm dialogs.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";
import type { Grid, Project } from "../lib/tauri";
import {
  createGrid,
  createProject,
  deleteGrid,
  deleteProject,
  listGrids,
  listProjects,
} from "../lib/tauri";

interface Props {
  projects: Project[];
  grids: Grid[];
  projectId: string;
  gridId: string;
  onProjectIdChange: (id: string) => void;
  onGridIdChange: (id: string) => void;
  onOpenSettings: () => void;
  onToggleContext: () => void;
  onShowCosts?: () => void;
  onExportJson?: () => void;
  onExportXlsx?: () => void;
  pipelineHint?: string | null;
}

export function WorkspaceToolbar({
  projects,
  grids,
  projectId,
  gridId,
  onProjectIdChange,
  onGridIdChange,
  onOpenSettings,
  onToggleContext,
  onShowCosts,
  onExportJson,
  onExportXlsx,
  pipelineHint,
}: Props) {
  const qc = useQueryClient();

  const delGrid = useMutation({
    mutationFn: (id: string) => deleteGrid(id),
    onSuccess: async (_data, deletedGridId) => {
      await qc.invalidateQueries({ queryKey: ["grids", projectId] });
      await qc.invalidateQueries({ queryKey: ["grid", deletedGridId] });
      await qc.invalidateQueries({ queryKey: ["cells", deletedGridId] });
      const fresh = await listGrids(projectId);
      if (fresh.length > 0) {
        onGridIdChange(fresh[0].id);
        return;
      }
      const name = window.prompt("New grid name?", "Main grid");
      if (!name) return;
      const g = await createGrid(projectId, name, [
        { name: "Topic", colType: "string" },
        { name: "Notes", colType: "string" },
      ]);
      onGridIdChange(g.id);
      await qc.invalidateQueries({ queryKey: ["grids", projectId] });
    },
  });

  const delProject = useMutation({
    mutationFn: (id: string) => deleteProject(id),
    onSuccess: async (_data, deletedId) => {
      await qc.invalidateQueries({ queryKey: ["projects"] });
      const all = await listProjects();
      const survivors = all.filter((p) => p.id !== deletedId);
      if (survivors.length > 0) {
        const np = survivors[0].id;
        onProjectIdChange(np);
        const gf = await listGrids(np);
        if (gf.length > 0) {
          onGridIdChange(gf[0].id);
        } else {
          const g = await createGrid(np, "Main grid", [
            { name: "Topic", colType: "string" },
            { name: "Notes", colType: "string" },
          ]);
          onGridIdChange(g.id);
        }
        await qc.invalidateQueries({ queryKey: ["grids", np] });
        return;
      }
      const p = await createProject({ name: "My workspace" });
      await qc.invalidateQueries({ queryKey: ["projects"] });
      onProjectIdChange(p.id);
      const g = await createGrid(p.id, "Main grid", [
        { name: "Topic", colType: "string" },
        { name: "Notes", colType: "string" },
      ]);
      onGridIdChange(g.id);
      await qc.invalidateQueries({ queryKey: ["grids", p.id] });
    },
  });

  async function onDeleteGrid() {
    const ok = await ask(`Delete grid "${grids.find((g) => g.id === gridId)?.name}"? This cannot be undone.`, {
      title: "Delete grid",
      kind: "warning",
    });
    if (!ok) return;
    await delGrid.mutateAsync(gridId);
  }

  async function onDeleteProject() {
    const ok = await ask(
      `Delete project "${projects.find((p) => p.id === projectId)?.name}" and all its grids?`,
      { title: "Delete project", kind: "warning" },
    );
    if (!ok) return;
    await delProject.mutateAsync(projectId);
  }

  async function onNewGrid() {
    const name = window.prompt("New grid name?", "Grid");
    if (!name?.trim()) return;
    const g = await createGrid(projectId, name.trim(), [
      { name: "Column A", colType: "string" },
      { name: "Column B", colType: "string" },
    ]);
    onGridIdChange(g.id);
    await qc.invalidateQueries({ queryKey: ["grids", projectId] });
  }

  return (
    <div className="toolbar">
      <label className="toolbar-field">
        <span className="muted">Project</span>
        <select
          value={projectId}
          onChange={(e) => onProjectIdChange(e.target.value)}
        >
          {projects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
      </label>
      <label className="toolbar-field">
        <span className="muted">Grid</span>
        <select value={gridId} onChange={(e) => onGridIdChange(e.target.value)}>
          {grids.map((g) => (
            <option key={g.id} value={g.id}>
              {g.name}
            </option>
          ))}
        </select>
      </label>
      <div className="toolbar-actions">
        <button type="button" className="btn-ghost" onClick={() => void onNewGrid()}>
          New grid
        </button>
        <button type="button" className="btn-ghost" onClick={onToggleContext}>
          Context
        </button>
        {onShowCosts ? (
          <button type="button" className="btn-ghost" onClick={onShowCosts}>
            Costs
          </button>
        ) : null}
        {onExportJson ? (
          <button type="button" className="btn-ghost" onClick={() => void onExportJson()}>
            Export JSON
          </button>
        ) : null}
        {onExportXlsx ? (
          <button type="button" className="btn-ghost" onClick={() => void onExportXlsx()}>
            Export Excel
          </button>
        ) : null}
        {pipelineHint ? (
          <span className="muted pipeline-hint" title={pipelineHint}>
            Pipeline: {pipelineHint}
          </span>
        ) : null}
        <button type="button" className="btn-ghost" onClick={onOpenSettings}>
          Settings
        </button>
        <button
          type="button"
          className="btn-ghost btn-danger"
          onClick={() => void onDeleteGrid()}
          disabled={delGrid.isPending}
        >
          Delete grid
        </button>
        <button
          type="button"
          className="btn-ghost btn-danger"
          onClick={() => void onDeleteProject()}
          disabled={delProject.isPending}
        >
          Delete project
        </button>
      </div>
    </div>
  );
}
