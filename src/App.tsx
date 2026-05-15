/**
 * Main application — clean layout with collapsible sidebar.
 * Supabase + GreyNoise inspired design.
 */
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useState } from "react";
import { GenerateDialog } from "./components/CellEditor/GenerateDialog";
import { ContextPanel } from "./components/ContextPanel";
import { CostDialog } from "./components/CostDialog";
import { DataGrid } from "./components/Grid/DataGrid";
import { DependencyInspector } from "./components/DependencyInspector";
import { ExportDialog } from "./components/ExportDialog";
import { GridPromptBar } from "./components/PromptBar/GridPromptBar";
import { ImportDialog } from "./components/ImportDialog";
import { RunStatusStrip } from "./components/RunStatusStrip";
import { SettingsDialog } from "./components/SettingsDialog";
import { Sidebar } from "./components/Sidebar";
import { useCellUpdateEvents } from "./hooks/useCellUpdateEvents";
import { useGridCells, useGridMeta, useSaveCellMutation } from "./hooks/useGridData";
import {
  checkGridDependencyCycle,
  createGrid,
  createProject,
  deleteGrid,
  deleteProject,
  getEnrichmentPipelineState,
  getSettings,
  listGraphEdges,
  listGrids,
  listPlanRuns,
  listProjects,
  regenerateStaleCells,
  syncGraphEdges,
} from "./lib/tauri";
import { useGridUiStore } from "./stores/grid-ui-store";
import { useGenUiStore } from "./stores/gen-ui-store";
import { useUiStore } from "./stores/ui-store";

export default function App() {
  const [projectId, setProjectId] = useState<string | null>(null);
  const [gridId, setGridId] = useState<string | null>(null);
  const [bootErr, setBootErr] = useState<string | null>(null);
  const [gen, setGen] = useState<{ row: number; columnId: string } | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [costOpen, setCostOpen] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [depInspector, setDepInspector] = useState<{ id: string; name: string } | null>(null);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(true); // Start collapsed

  const qc = useQueryClient();
  const contextOpen = useUiStore((s) => s.sidebarOpen);
  const setContextOpen = useUiStore((s) => s.setSidebarOpen);

  useEffect(() => {
    void (async () => {
      try {
        let projects = await listProjects();
        if (projects.length === 0) {
          projects = [await createProject({ name: "My workspace" })];
        }
        const pid = projects[0].id;
        let grids = await listGrids(pid);
        if (grids.length === 0) {
          grids = [
            await createGrid(pid, "Main grid", [
              { name: "Topic", colType: "string" },
              { name: "Notes", colType: "string" },
            ]),
          ];
        }
        setProjectId(pid);
        setGridId(grids[0].id);
        void qc.invalidateQueries({ queryKey: ["projects"] });
        void qc.invalidateQueries({ queryKey: ["grids", pid] });
      } catch (e) {
        setBootErr(e instanceof Error ? e.message : String(e));
      }
    })();
  }, [qc]);

  const projectsQ = useQuery({
    queryKey: ["projects"],
    queryFn: () => listProjects(),
  });

  const gridsQ = useQuery({
    queryKey: ["grids", projectId],
    queryFn: () => listGrids(projectId!),
    enabled: !!projectId,
  });

  const allGridsQ = useQuery({
    queryKey: ["allGrids"],
    queryFn: async () => {
      const projects = await listProjects();
      const allGrids = await Promise.all(projects.map((p) => listGrids(p.id)));
      return allGrids.flat();
    },
  });

  const settingsQ = useQuery({
    queryKey: ["settings"],
    queryFn: () => getSettings(),
    staleTime: 60_000,
  });

  const cycleQ = useQuery({
    queryKey: ["gridCycle", gridId],
    queryFn: () => checkGridDependencyCycle(gridId!),
    enabled: !!gridId,
    refetchInterval: 45_000,
  });

  const graphEdgesQ = useQuery({
    queryKey: ["graphEdges", gridId],
    queryFn: () => listGraphEdges(gridId!),
    enabled: !!gridId && !!depInspector,
  });

  const pipelineQ = useQuery({
    queryKey: ["enrichmentPipeline", gridId],
    queryFn: () => getEnrichmentPipelineState(gridId!),
    enabled: !!gridId,
    refetchInterval: 3000,
  });

  const planRunsQ = useQuery({
    queryKey: ["planRuns", gridId],
    queryFn: () => listPlanRuns(gridId!, 1),
    enabled: !!gridId,
    refetchInterval: 2000,
  });

  useEffect(() => {
    if (!projectId || !gridsQ.data?.length) return;
    if (!gridId || !gridsQ.data.some((g) => g.id === gridId)) {
      setGridId(gridsQ.data[0].id);
    }
  }, [projectId, gridId, gridsQ.data]);

  const gridQ = useGridMeta(gridId);
  const cellsQ = useGridCells(gridId);
  const { batchProgress, resetBatchProgress } = useCellUpdateEvents(gridId);
  const saveMut = useSaveCellMutation(gridId);

  const defaultModel = useMemo(() => {
    const v = settingsQ.data?.find((s) => s.key === "default_model")?.value;
    return typeof v === "string" ? v : "openai/gpt-4o-mini";
  }, [settingsQ.data]);

  const invalidateCells = useCallback(() => {
    if (gridId) {
      void qc.invalidateQueries({ queryKey: ["cells", gridId] });
    }
  }, [qc, gridId]);

  const onSave = useCallback(
    (rowIndex: number, columnId: string, value: string | null) => {
      void saveMut.mutateAsync({ rowIndex, columnId, value });
    },
    [saveMut],
  );

  const onRequestGenerate = useCallback(
    (rowIndex: number, columnId: string) => {
      setGen({ row: rowIndex, columnId });
    },
    [],
  );

  const onRegenerateStale = useCallback(
    async (which: "cell" | "column") => {
      const sel = useGridUiStore.getState();
      if (!gridId || !sel.selectedColumnId) return;
      const rowIndex = which === "cell" && sel.selectedRow != null ? sel.selectedRow : null;
      try {
        await regenerateStaleCells({
          gridId,
          columnId: sel.selectedColumnId,
          rowIndex,
          model: defaultModel,
          temperature: 0.7,
          useContext: false,
        });
        void qc.invalidateQueries({ queryKey: ["cells", gridId] });
        void qc.invalidateQueries({ queryKey: ["costSummary", gridId] });
        void qc.invalidateQueries({ queryKey: ["gridCycle", gridId] });
      } catch (e) {
        useGenUiStore.getState().setLastRunError(e instanceof Error ? e.message : String(e));
      }
    },
    [gridId, defaultModel, qc],
  );

  useEffect(() => {
    if (!gridId) return;
    void (async () => {
      try {
        await syncGraphEdges(gridId);
        void qc.invalidateQueries({ queryKey: ["gridCycle", gridId] });
        void qc.invalidateQueries({ queryKey: ["graphEdges", gridId] });
      } catch {
        /* non-fatal */
      }
    })();
  }, [gridId, qc]);

  const handleNewProject = async () => {
    const name = window.prompt("New workspace name?", "Workspace");
    if (!name?.trim()) return;
    const p = await createProject({ name: name.trim() });
    await qc.invalidateQueries({ queryKey: ["projects"] });
    await qc.invalidateQueries({ queryKey: ["allGrids"] });
    setProjectId(p.id);
    const g = await createGrid(p.id, "Main grid", [
      { name: "Column A", colType: "string" },
      { name: "Column B", colType: "string" },
    ]);
    setGridId(g.id);
    await qc.invalidateQueries({ queryKey: ["grids", p.id] });
    await qc.invalidateQueries({ queryKey: ["allGrids"] });
  };

  const handleNewGrid = async (forProjectId: string) => {
    const name = window.prompt("New grid name?", "Grid");
    if (!name?.trim()) return;
    const g = await createGrid(forProjectId, name.trim(), [
      { name: "Column A", colType: "string" },
      { name: "Column B", colType: "string" },
    ]);
    setProjectId(forProjectId);
    setGridId(g.id);
    await qc.invalidateQueries({ queryKey: ["grids", forProjectId] });
    await qc.invalidateQueries({ queryKey: ["allGrids"] });
  };

  const handleDeleteProject = async (id: string) => {
    const proj = projectsQ.data?.find((p) => p.id === id);
    const ok = await ask(`Delete workspace "${proj?.name}" and all its grids?`, {
      title: "Delete workspace",
      kind: "warning",
    });
    if (!ok) return;

    await deleteProject(id);
    await qc.invalidateQueries({ queryKey: ["projects"] });
    await qc.invalidateQueries({ queryKey: ["allGrids"] });

    const remaining = (await listProjects()).filter((p) => p.id !== id);
    if (remaining.length > 0) {
      const np = remaining[0].id;
      setProjectId(np);
      const gf = await listGrids(np);
      setGridId(gf.length > 0 ? gf[0].id : null);
    } else {
      const p = await createProject({ name: "My workspace" });
      setProjectId(p.id);
      const g = await createGrid(p.id, "Main grid", [
        { name: "Topic", colType: "string" },
        { name: "Notes", colType: "string" },
      ]);
      setGridId(g.id);
      await qc.invalidateQueries({ queryKey: ["projects"] });
      await qc.invalidateQueries({ queryKey: ["allGrids"] });
    }
  };

  const handleDeleteGrid = async (id: string) => {
    const grid = allGridsQ.data?.find((g) => g.id === id);
    const ok = await ask(`Delete grid "${grid?.name}"? This cannot be undone.`, {
      title: "Delete grid",
      kind: "warning",
    });
    if (!ok) return;

    await deleteGrid(id);
    await qc.invalidateQueries({ queryKey: ["grids", projectId] });
    await qc.invalidateQueries({ queryKey: ["allGrids"] });

    if (id === gridId && projectId) {
      const fresh = await listGrids(projectId);
      if (fresh.length > 0) {
        setGridId(fresh[0].id);
      } else {
        const g = await createGrid(projectId, "Main grid", [
          { name: "Topic", colType: "string" },
          { name: "Notes", colType: "string" },
        ]);
        setGridId(g.id);
        await qc.invalidateQueries({ queryKey: ["grids", projectId] });
        await qc.invalidateQueries({ queryKey: ["allGrids"] });
      }
    }
  };

  const handleToggleContext = () => setContextOpen(!contextOpen);

  if (bootErr) {
    return (
      <div className="center">
        <p>{bootErr}</p>
      </div>
    );
  }

  if (!projectId || !gridId || !projectsQ.data || !gridsQ.data) {
    return (
      <div className="center">
        <LoadingSpinner />
        <span className="muted" style={{ marginLeft: "0.75rem" }}>Loading...</span>
      </div>
    );
  }

  if (gridQ.isLoading) {
    return (
      <div className="center">
        <LoadingSpinner />
        <span className="muted" style={{ marginLeft: "0.75rem" }}>Loading grid...</span>
      </div>
    );
  }

  if (gridQ.isError) {
    return (
      <div className="center">
        <p className="err">{gridQ.error.message}</p>
      </div>
    );
  }

  const grid = gridQ.data;
  if (!grid) return null;

  if (cellsQ.isLoading) {
    return (
      <div className="center">
        <LoadingSpinner />
        <span className="muted" style={{ marginLeft: "0.75rem" }}>Loading cells...</span>
      </div>
    );
  }

  if (cellsQ.isError) {
    return (
      <div className="center">
        <p className="err">{cellsQ.error.message}</p>
      </div>
    );
  }

  const col = grid.columns.find((c) => c.id === gen?.columnId);

  return (
    <div className="app">
      <Sidebar
        projects={projectsQ.data}
        grids={allGridsQ.data ?? gridsQ.data}
        projectId={projectId}
        gridId={gridId}
        collapsed={sidebarCollapsed}
        onToggleCollapse={() => setSidebarCollapsed(!sidebarCollapsed)}
        onProjectSelect={(id) => {
          setProjectId(id);
          void qc.invalidateQueries({ queryKey: ["grids", id] });
        }}
        onGridSelect={(id) => {
          const g = allGridsQ.data?.find((gr) => gr.id === id);
          if (g) {
            setProjectId(g.project_id);
            setGridId(id);
          }
        }}
        onNewProject={handleNewProject}
        onNewGrid={handleNewGrid}
        onDeleteProject={handleDeleteProject}
        onDeleteGrid={handleDeleteGrid}
        onOpenSettings={() => setSettingsOpen(true)}
        onShowCosts={() => setCostOpen(true)}
      />

      <div className="app-main">
        {/* Prompt Bar — no header, just the prompt */}
        <div className="main-header">
          <GridPromptBar
            grid={grid}
            gridId={gridId}
            defaultModel={defaultModel}
            invalidateCells={invalidateCells}
            resetBatchProgress={resetBatchProgress}
            batchProgress={batchProgress}
            onRefresh={() => {
              void qc.invalidateQueries({ queryKey: ["cells", gridId] });
              void qc.invalidateQueries({ queryKey: ["grid", gridId] });
            }}
            onToggleContext={handleToggleContext}
            onImport={() => setImportOpen(true)}
            onExport={() => setExportOpen(true)}
          />
          <RunStatusStrip
            gridId={gridId}
            batchProgress={batchProgress}
            pipelinePhase={pipelineQ.data?.phase ?? null}
            pipelineDetail={pipelineQ.data?.detail ?? null}
            cycle={cycleQ.data ?? null}
            latestPlanRun={planRunsQ.data?.[0] ?? null}
          />
        </div>

        {/* Grid Area */}
        <div className="app-body">
          <main className="main">
            <DataGrid
              grid={grid}
              cells={cellsQ.data ?? []}
              onSave={onSave}
              onRequestGenerate={onRequestGenerate}
              onInspectDependencies={(id, name) => setDepInspector({ id, name })}
              onRegenerateStale={onRegenerateStale}
              cycleHint={cycleQ.data?.cyclic ? cycleQ.data.message : null}
            />
          </main>
          <ContextPanel
            projectId={grid.projectId}
            open={contextOpen}
            onClose={() => setContextOpen(false)}
          />
        </div>
      </div>

      {gen && col && (
        <GenerateDialog
          open
          onClose={() => setGen(null)}
          gridId={gridId}
          rowIndex={gen.row}
          columnId={gen.columnId}
          columnName={col.name}
          columnNames={grid.columns.map((c) => c.name)}
          defaultModel={defaultModel}
          onDone={() => void qc.invalidateQueries({ queryKey: ["cells", gridId] })}
        />
      )}
      <SettingsDialog
        open={settingsOpen}
        onClose={() => {
          setSettingsOpen(false);
          void qc.invalidateQueries({ queryKey: ["settings"] });
          void qc.invalidateQueries({ queryKey: ["costSummary", gridId] });
        }}
      />
      <CostDialog gridId={gridId} open={costOpen} onClose={() => setCostOpen(false)} />
      <ImportDialog
        open={importOpen}
        projectId={projectId}
        onClose={() => setImportOpen(false)}
        onImported={(id) => {
          setGridId(id);
          void qc.invalidateQueries({ queryKey: ["grids", projectId] });
          void qc.invalidateQueries({ queryKey: ["allGrids"] });
          void qc.invalidateQueries({ queryKey: ["grid", id] });
          void qc.invalidateQueries({ queryKey: ["cells", id] });
        }}
      />
      <ExportDialog open={exportOpen} gridId={gridId} grid={grid} onClose={() => setExportOpen(false)} />
      {depInspector && graphEdgesQ.data && (
        <DependencyInspector
          columnId={depInspector.id}
          columnName={depInspector.name}
          edges={graphEdgesQ.data}
          onClose={() => setDepInspector(null)}
        />
      )}
    </div>
  );
}

function LoadingSpinner() {
  return (
    <svg
      width="20"
      height="20"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      className="animate-spin"
      style={{ color: "var(--primary)" }}
    >
      <path d="M21 12a9 9 0 11-6.219-8.56" />
    </svg>
  );
}
