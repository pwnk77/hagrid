import { create } from "zustand";

/** Shared UI for batch runs and surfaced generation errors (observability manual). */
interface GenUiState {
  batchBusy: boolean;
  lastRunError: string | null;
  setBatchBusy: (b: boolean) => void;
  setLastRunError: (e: string | null) => void;
}

export const useGenUiStore = create<GenUiState>((set) => ({
  batchBusy: false,
  lastRunError: null,
  setBatchBusy: (b) => set({ batchBusy: b }),
  setLastRunError: (e) => set({ lastRunError: e }),
}));
