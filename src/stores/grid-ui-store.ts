import { create } from "zustand";

interface GridUiState {
  selectedRow: number | null;
  selectedColumnId: string | null;
  setCellSelection: (row: number | null, columnId: string | null) => void;
}

export const useGridUiStore = create<GridUiState>((set) => ({
  selectedRow: null,
  selectedColumnId: null,
  setCellSelection: (row, columnId) =>
    set({ selectedRow: row, selectedColumnId: columnId }),
}));
