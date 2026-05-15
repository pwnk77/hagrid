/**
 * Global settings editor (libSQL settings table). Values match schema.sql JSON encodings.
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { getSettings, updateSetting, type SettingEntry } from "../lib/tauri";

const JSON_STRING_KEYS = new Set([
  "default_model",
  "planner_model",
  "batch_executor_model",
  "provider",
]);

const RAW_NUMBER_KEYS = new Set([
  "concurrent_workers",
  "batch_size",
  "max_retries",
  "embedding_dim",
  "cost_limit_usd",
]);

function displayValue(entry: SettingEntry): string {
  const v = entry.value;
  if (typeof v === "string") return v;
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  try {
    return JSON.stringify(v);
  } catch {
    return String(v);
  }
}

function toStoredValue(key: string, display: string): string {
  const t = display.trim();
  if (RAW_NUMBER_KEYS.has(key)) {
    if (!/^-?\d+(\.\d+)?$/.test(t)) {
      throw new Error(`${key} must be a number`);
    }
    return t;
  }
  if (JSON_STRING_KEYS.has(key)) {
    return JSON.stringify(t);
  }
  if (key === "stream_cells") {
    return JSON.stringify(t === "true" || t === "1");
  }
  return JSON.stringify(t);
}

interface Props {
  open: boolean;
  onClose: () => void;
}

export function SettingsDialog({ open, onClose }: Props) {
  const qc = useQueryClient();
  const q = useQuery({
    queryKey: ["settings"],
    queryFn: () => getSettings(),
    enabled: open,
  });
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    if (!q.data) return;
    const next: Record<string, string> = {};
    for (const e of q.data) {
      next[e.key] = displayValue(e);
    }
    setDrafts(next);
  }, [q.data]);

  const mut = useMutation({
    mutationFn: async ({ key, value }: { key: string; value: string }) => {
      const stored = toStoredValue(key, value);
      await updateSetting(key, stored);
    },
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ["settings"] });
    },
  });

  if (!open) return null;

  async function saveAll() {
    setErr(null);
    try {
      const keys = Object.keys(drafts);
      for (const key of keys) {
        await mut.mutateAsync({ key, value: drafts[key] ?? "" });
      }
      onClose();
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    }
  }

  return (
    <div className="modal-backdrop" role="presentation" onClick={onClose}>
      <div
        className="modal modal-wide"
        role="dialog"
        aria-labelledby="settings-title"
        onClick={(ev) => ev.stopPropagation()}
      >
        <h2 id="settings-title">Settings</h2>
        <p className="hint muted" style={{ marginTop: 0 }}>
          <strong>provider</strong>: use <code>openrouter</code> (needs{" "}
          <code>OPENROUTER_API_KEY</code>) or <code>ollama</code> for local models.
          Set <strong>default_model</strong> to an Ollama tag (e.g.{" "}
          <code>llama3.2</code>) when using Ollama.
        </p>
        {q.isLoading ? (
          <p className="muted">Loading…</p>
        ) : q.isError ? (
          <p className="err">{q.error.message}</p>
        ) : (
          <div className="settings-table">
            {(q.data ?? []).map((row) => (
              <label key={row.key} className="settings-row">
                <span className="settings-key">{row.key}</span>
                <input
                  type="text"
                  value={drafts[row.key] ?? ""}
                  onChange={(e) =>
                    setDrafts((d) => ({ ...d, [row.key]: e.target.value }))
                  }
                />
              </label>
            ))}
          </div>
        )}
        {err ? <p className="err">{err}</p> : null}
        <div className="modal-actions">
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            onClick={() => void saveAll()}
            disabled={mut.isPending || q.isLoading}
          >
            Save
          </button>
        </div>
      </div>
    </div>
  );
}
