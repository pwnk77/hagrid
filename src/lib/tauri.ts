import { invoke } from "@tauri-apps/api/core";

export interface Project {
  id: string;
  name: string;
  description: string;
  created_at: string;
  updated_at: string;
}

export interface CreateProjectInput {
  name: string;
  description?: string;
}

export interface Grid {
  id: string;
  project_id: string;
  name: string;
  prompt_template: string | null;
  row_count: number;
  column_count: number;
  status: string;
  created_at: string;
  updated_at: string;
}

/** IPC `load_grid` payload — serde camelCase from Rust. */
export interface ColumnState {
  id: string;
  gridId: string;
  name: string;
  colType: string;
  generationPrompt: string | null;
  dependsOn: string[];
  displayOrder: number;
  width: number | null;
  visible: boolean;
  frozen: boolean;
  validationRules: unknown;
  sortable: boolean;
  filterable: boolean;
  editable: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface GridState {
  id: string;
  projectId: string;
  name: string;
  promptTemplate: string | null;
  rowCount: number;
  columnCount: number;
  status: string;
  columns: ColumnState[];
  createdAt: string;
  updatedAt: string;
}

export type { CellState, CellStatus } from "./grid/cell-status";
import type { CellState } from "./grid/cell-status";

/** Matches Rust `ColumnInput` (camelCase JSON). */
export interface ColumnInput {
  name: string;
  colType: string;
  generationPrompt?: string;
  dependsOn?: string[];
  displayOrder?: number;
  validationRules?: unknown;
}

export interface SingleCellGenerationRequest {
  gridId: string;
  rowIndex: number;
  columnId: string;
  prompt: string;
  model?: string;
  temperature?: number;
  useContext?: boolean;
}

export async function listProjects(): Promise<Project[]> {
  return invoke("list_projects");
}

export async function createProject(
  input: CreateProjectInput,
): Promise<Project> {
  return invoke("create_project", { input });
}

export async function listGrids(project_id: string): Promise<Grid[]> {
  return invoke("list_grids", { project_id });
}

export async function loadGrid(id: string): Promise<GridState> {
  return invoke("load_grid", { id });
}

export async function createGrid(
  project_id: string,
  name: string,
  columns: ColumnInput[],
): Promise<Grid> {
  return invoke("create_grid", { project_id, name, columns });
}

export async function loadCells(
  grid_id: string,
  row_start?: number | null,
  row_end?: number | null,
  column_ids?: string[] | null,
): Promise<CellState[]> {
  return invoke("load_cells", {
    grid_id,
    row_start,
    row_end,
    column_ids,
  });
}

export async function saveCell(
  grid_id: string,
  row_index: number,
  column_id: string,
  value: string | null,
): Promise<CellState> {
  return invoke("save_cell", {
    grid_id,
    row_index,
    column_id,
    value,
  });
}

export async function generateSingleCell(
  request: SingleCellGenerationRequest,
): Promise<CellState> {
  return invoke("generate_single_cell", { request });
}
