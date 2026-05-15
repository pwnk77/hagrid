import {
  useQuery,
  useQueryClient,
  useMutation,
  type UseQueryResult,
} from "@tanstack/react-query";
import {
  loadGrid,
  loadCells,
  saveCell,
  type GridState,
  type CellState,
} from "../lib/tauri";

export function useGridMeta(
  gridId: string | null,
): UseQueryResult<GridState, Error> {
  return useQuery({
    queryKey: ["grid", gridId],
    queryFn: () => loadGrid(gridId!),
    enabled: !!gridId,
  });
}

export function useGridCells(
  gridId: string | null,
): UseQueryResult<CellState[], Error> {
  return useQuery({
    queryKey: ["cells", gridId],
    queryFn: () => loadCells(gridId!, null, null, null),
    enabled: !!gridId,
  });
}

export function useSaveCellMutation(gridId: string | null) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: async (vars: {
      rowIndex: number;
      columnId: string;
      value: string | null;
    }) => {
      if (!gridId) throw new Error("No grid");
      return saveCell(gridId, vars.rowIndex, vars.columnId, vars.value);
    },
    onSuccess: () => {
      if (gridId) {
        void qc.invalidateQueries({ queryKey: ["cells", gridId] });
      }
    },
  });
}
