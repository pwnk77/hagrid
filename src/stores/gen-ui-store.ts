import { create } from "zustand";

/** Shared UI for batch runs and surfaced generation errors (observability manual). */
interface GenUiState {
  batchBusy: boolean;
  lastRunError: string | null;
  activePlanRun: {
    runId: string;
    status: string;
    currentStepIndex: number | null;
    completedCells: number;
    failedCells: number;
    canceledCells: number;
    totalCells: number;
  } | null;
  setBatchBusy: (b: boolean) => void;
  setLastRunError: (e: string | null) => void;
  setActivePlanRun: (run: GenUiState["activePlanRun"]) => void;
}

export const useGenUiStore = create<GenUiState>((set) => ({
  batchBusy: false,
  lastRunError: null,
  activePlanRun: null,
  setBatchBusy: (b) => set({ batchBusy: b }),
  setLastRunError: (e) => set({ lastRunError: e }),
  setActivePlanRun: (run) => set({ activePlanRun: run }),
}));
