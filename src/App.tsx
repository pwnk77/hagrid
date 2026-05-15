import { useQuery, useQueryClient } from "@tanstack/react-query";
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
import { WorkspaceToolbar } from "./components/WorkspaceToolbar";
import { useCellUpdateEvents } from "./hooks/useCellUpdateEvents";
import { usePlanRunEvents } from "./hooks/usePlanRunEvents";
import { useGridCells, useGridMeta, useSaveCellMutation } from "./hooks/useGridData";
import {
  checkGridDependencyCycle,
  createGrid,
  createProject,
  getEnrichmentPipelineState,
  getSettings,
  listPlanRuns,
  listGraphEdges,
  listGrids,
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
  const [gen, setGen] = useState<{ row: number; columnId: string } | null>(
    null,
  );
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [costOpen, setCostOpen] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [depInspector, setDepInspector] = useState<{
    id: string;
    name: string;
  } | null>(null);
  const qc = useQueryClient();
  const sidebarOpen = useUiStore((s) => s.sidebarOpen);
  const toggleSidebar = useUiStore((s) => s.toggleSidebar);
  const setSidebarOpen = useUiStore((s) => s.setSidebarOpen);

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

  const settingsQ = useQuery({
    queryKey: ["settings"],
    queryFn: () => getSettings(),
    staleTime: 60_000,
  });

  const pipelineQ = useQuery({
    queryKey: ["enrichmentPipeline", gridId],
    queryFn: () => getEnrichmentPipelineState(gridId!),
    enabled: !!gridId,
    refetchInterval: 10_000,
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

  const planRunsQ = useQuery({
    queryKey: ["planRuns", gridId],
    queryFn: () => listPlanRuns(gridId!, 20),
    enabled: !!gridId,
    refetchInterval: 10_000,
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
  usePlanRunEvents(gridId);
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
      const rowIndex =
        which === "cell" && sel.selectedRow != null ? sel.selectedRow : null;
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
        useGenUiStore
          .getState()
          .setLastRunError(e instanceof Error ? e.message : String(e));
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
        <p>Loading…</p>
      </div>
    );
  }

  if (gridQ.isLoading) {
    return (
      <div className="center">
        <p>Loading…</p>
      </div>
    );
  }

  if (gridQ.isError) {
    return (
      <div className="center">
        <p>{gridQ.error.message}</p>
      </div>
    );
  }

  const grid = gridQ.data;
  if (!grid) {
    return null;
  }

  if (cellsQ.isLoading) {
    return (
      <div className="center">
        <p>Loading cells…</p>
      </div>
    );
  }

  if (cellsQ.isError) {
    return (
      <div className="center">
        <p>{cellsQ.error.message}</p>
      </div>
    );
  }

  const col = grid.columns.find((c) => c.id === gen?.columnId);

  const pipelineHint =
    pipelineQ.data && pipelineQ.data.phase !== "idle"
      ? `${pipelineQ.data.phase}`
      : null;

  return (
    <div className="app">
      <header className="topbar">
        <div className="topbar-row">
          <strong>Hagrid</strong>
          <span className="muted"> · {grid.name}</span>
        </div>
        <WorkspaceToolbar
          projects={projectsQ.data}
          grids={gridsQ.data}
          projectId={projectId}
          gridId={gridId}
          onProjectIdChange={(id) => {
            setProjectId(id);
            setGridId(null);
            void qc.invalidateQueries({ queryKey: ["grids", id] });
          }}
          onGridIdChange={setGridId}
          onOpenSettings={() => setSettingsOpen(true)}
          onToggleContext={toggleSidebar}
          onShowCosts={() => setCostOpen(true)}
          onImport={() => setImportOpen(true)}
          onExport={() => setExportOpen(true)}
          pipelineHint={pipelineHint}
        />
        <GridPromptBar
          grid={grid}
          gridId={gridId}
          defaultModel={defaultModel}
          invalidateCells={invalidateCells}
          resetBatchProgress={resetBatchProgress}
          batchProgress={batchProgress}
        />
      </header>
      <RunStatusStrip
        gridId={gridId}
        batchProgress={batchProgress}
        pipelinePhase={pipelineQ.data?.phase ?? null}
        pipelineDetail={pipelineQ.data?.detail ?? null}
        cycle={cycleQ.data ?? null}
        latestPlanRun={planRunsQ.data?.[0] ?? null}
      />
      <div className="app-body">
        <main className="main">
          <DataGrid
            grid={grid}
            cells={cellsQ.data ?? []}
            onSave={onSave}
            onRequestGenerate={onRequestGenerate}
            onInspectDependencies={(id, name) => setDepInspector({ id, name })}
            onRegenerateStale={onRegenerateStale}
            cycleHint={
              cycleQ.data?.cyclic ? cycleQ.data.message : null
            }
          />
        </main>
        <ContextPanel
          projectId={grid.projectId}
          open={sidebarOpen}
          onClose={() => setSidebarOpen(false)}
        />
      </div>
      {gen && col ? (
        <GenerateDialog
          open
          onClose={() => setGen(null)}
          gridId={gridId}
          rowIndex={gen.row}
          columnId={gen.columnId}
          columnName={col.name}
          columnNames={grid.columns.map((c) => c.name)}
          defaultModel={defaultModel}
          onDone={() =>
            void qc.invalidateQueries({ queryKey: ["cells", gridId] })
          }
        />
      ) : null}
      <SettingsDialog
        open={settingsOpen}
        onClose={() => {
          setSettingsOpen(false);
          void qc.invalidateQueries({ queryKey: ["settings"] });
          void qc.invalidateQueries({ queryKey: ["costSummary", gridId] });
        }}
      />
      <CostDialog
        gridId={gridId}
        open={costOpen}
        onClose={() => setCostOpen(false)}
      />
      <ImportDialog
        open={importOpen}
        projectId={projectId}
        onClose={() => setImportOpen(false)}
        onImported={(id) => {
          setGridId(id);
          void qc.invalidateQueries({ queryKey: ["grids", projectId] });
          void qc.invalidateQueries({ queryKey: ["grid", id] });
          void qc.invalidateQueries({ queryKey: ["cells", id] });
        }}
      />
      <ExportDialog
        open={exportOpen}
        gridId={gridId}
        grid={grid}
        onClose={() => setExportOpen(false)}
      />
      {depInspector && graphEdgesQ.data ? (
        <DependencyInspector
          columnId={depInspector.id}
          columnName={depInspector.name}
          edges={graphEdgesQ.data}
          onClose={() => setDepInspector(null)}
        />
      ) : null}
    </div>
  );
}
