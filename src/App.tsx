import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useState } from "react";
import { GenerateDialog } from "./components/CellEditor/GenerateDialog";
import { DataGrid } from "./components/Grid/DataGrid";
import { useCellUpdateEvents } from "./hooks/useCellUpdateEvents";
import { useGridCells, useGridMeta, useSaveCellMutation } from "./hooks/useGridData";
import {
  createGrid,
  createProject,
  listGrids,
  listProjects,
} from "./lib/tauri";

export default function App() {
  const [gridId, setGridId] = useState<string | null>(null);
  const [bootErr, setBootErr] = useState<string | null>(null);
  const [gen, setGen] = useState<{ row: number; columnId: string } | null>(
    null,
  );
  const qc = useQueryClient();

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
        setGridId(grids[0].id);
      } catch (e) {
        setBootErr(e instanceof Error ? e.message : String(e));
      }
    })();
  }, []);

  const gridQ = useGridMeta(gridId);
  const cellsQ = useGridCells(gridId);
  useCellUpdateEvents(gridId);
  const saveMut = useSaveCellMutation(gridId);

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

  if (bootErr) {
    return (
      <div className="center">
        <p>{bootErr}</p>
      </div>
    );
  }

  if (!gridId || gridQ.isLoading) {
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

  return (
    <div className="app">
      <header className="topbar">
        <strong>Hagrid</strong>
        <span className="muted"> · {grid.name}</span>
      </header>
      <main className="main">
        <DataGrid
          grid={grid}
          cells={cellsQ.data ?? []}
          onSave={onSave}
          onRequestGenerate={onRequestGenerate}
        />
      </main>
      {gen && col ? (
        <GenerateDialog
          open
          onClose={() => setGen(null)}
          gridId={gridId}
          rowIndex={gen.row}
          columnId={gen.columnId}
          columnName={col.name}
          onDone={() =>
            void qc.invalidateQueries({ queryKey: ["cells", gridId] })
          }
        />
      ) : null}
    </div>
  );
}
