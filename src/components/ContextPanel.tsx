/**
 * Context panel — clean, minimal design matching the prompt bar.
 * Supports paste, URL, or file sources with search and preview.
 */
import { open as openPathDialog } from "@tauri-apps/plugin-dialog";
import { readTextFile } from "@tauri-apps/plugin-fs";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import {
  addContextSource,
  getContextIndexStatus,
  getContextSourceDetail,
  indexContextSource,
  listContextSources,
  removeContextSource,
  searchContextChunks,
  type AddContextSourceInput,
  type ContextIndexStatusRow,
  type ContextSourceDetail,
  type ContextSourceRow,
} from "../lib/tauri";

type Tab = "paste" | "url" | "file";

interface Props {
  projectId: string;
  open: boolean;
  onClose: () => void;
}

const MAX_FILE_CHARS = 512_000;

export function ContextPanel({ projectId, open, onClose }: Props) {
  const qc = useQueryClient();
  const q = useQuery({
    queryKey: ["contextSources", projectId],
    queryFn: () => listContextSources(projectId),
    enabled: open && !!projectId,
  });
  const [tab, setTab] = useState<Tab>("paste");
  const [name, setName] = useState("Snippet");
  const [content, setContent] = useState("");
  const [searchQ, setSearchQ] = useState("");
  const [searchHits, setSearchHits] = useState<ContextSourceRow[] | null>(null);
  const [preview, setPreview] = useState<ContextSourceDetail | null>(null);
  const [previewErr, setPreviewErr] = useState<string | null>(null);
  
  const statusQ = useQuery({
    queryKey: ["contextIndexStatus", projectId],
    queryFn: () => getContextIndexStatus(projectId),
    enabled: open && !!projectId,
    refetchInterval: 5000,
  });

  const mut = useMutation({
    mutationFn: (input: AddContextSourceInput) => addContextSource(input),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ["contextSources", projectId] });
      setContent("");
    },
  });

  useEffect(() => {
    if (!open) return;
    setSearchHits(null);
    setSearchQ("");
    setPreview(null);
  }, [open, projectId]);

  useEffect(() => {
    if (!open || !searchQ.trim()) {
      setSearchHits(null);
      return;
    }
    const t = setTimeout(() => {
      void (async () => {
        try {
          const chunks = await searchContextChunks(projectId, searchQ.trim(), 20);
          const rows: ContextSourceRow[] = chunks.map((c) => ({
            id: c.sourceId,
            projectId,
            name: c.sourceName,
            sourceType: c.retrievalMode,
            preview: c.text.slice(0, 120),
            createdAt: "",
          }));
          setSearchHits(rows);
        } catch {
          setSearchHits([]);
        }
      })();
    }, 250);
    return () => clearTimeout(t);
  }, [open, projectId, searchQ]);

  if (!open) return null;

  async function pickTextFile() {
    const path = await openPathDialog({
      multiple: false,
      filters: [{ name: "Text", extensions: ["txt", "md", "csv", "json", "html"] }],
    });
    if (path === null || Array.isArray(path)) return;
    try {
      const text = await readTextFile(path);
      setContent(text.slice(0, MAX_FILE_CHARS));
      const base = path.split(/[/\\]/).pop() ?? "File";
      setName(base.replace(/\.[^.]+$/, ""));
    } catch (e) {
      setContent("");
      alert(e instanceof Error ? e.message : String(e));
    }
  }

  async function openPreview(id: string) {
    setPreviewErr(null);
    setPreview(null);
    try {
      const d = await getContextSourceDetail(id);
      setPreview(d);
    } catch (e) {
      setPreviewErr(e instanceof Error ? e.message : String(e));
    }
  }

  function sourceTypeForTab(): string {
    if (tab === "url") return "url";
    if (tab === "file") return "file";
    return "paste";
  }

  const listData = searchHits ?? q.data ?? [];
  const statusBySource = new Map<string, ContextIndexStatusRow>(
    (statusQ.data ?? []).map((s) => [s.sourceId, s]),
  );

  return (
    <>
      <aside className="context-panel">
        <div className="context-header">
          <h3>Context</h3>
          <button type="button" className="context-close" onClick={onClose}>
            <CloseIcon />
          </button>
        </div>

        {/* Tab Bar */}
        <div className="context-tabs">
          <button
            type="button"
            className={tab === "paste" ? "active" : ""}
            onClick={() => setTab("paste")}
          >
            Paste
          </button>
          <button
            type="button"
            className={tab === "url" ? "active" : ""}
            onClick={() => setTab("url")}
          >
            URL
          </button>
          <button
            type="button"
            className={tab === "file" ? "active" : ""}
            onClick={() => setTab("file")}
          >
            File
          </button>
        </div>

        {/* Add Form */}
        <form
          className="context-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (!content.trim()) return;
            void mut.mutateAsync({
              projectId,
              name: name.trim() || (tab === "url" ? "URL" : tab === "file" ? "File" : "Snippet"),
              sourceType: sourceTypeForTab(),
              content: content.trim(),
            });
          }}
        >
          <div className="context-field">
            <label>Name</label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Source name"
            />
          </div>
          <div className="context-field">
            <label>{tab === "url" ? "URL" : "Text"}</label>
            {tab === "file" && (
              <button
                type="button"
                className="context-file-btn"
                onClick={() => void pickTextFile()}
              >
                <FileIcon />
                <span>Choose file...</span>
              </button>
            )}
            <textarea
              rows={4}
              value={content}
              onChange={(e) => setContent(e.target.value)}
              placeholder={
                tab === "url"
                  ? "https://example.com/doc"
                  : "Paste notes or documentation..."
              }
            />
          </div>
          <button type="submit" className="context-submit" disabled={mut.isPending || !content.trim()}>
            <PlusIcon />
            <span>Add source</span>
          </button>
        </form>

        {/* Search */}
        <div className="context-search">
          <SearchIcon />
          <input
            type="search"
            value={searchQ}
            onChange={(e) => setSearchQ(e.target.value)}
            placeholder="Search context..."
          />
        </div>

        {/* Sources List */}
        <div className="context-list">
          {q.isLoading ? (
            <div className="context-empty">Loading...</div>
          ) : listData.length === 0 ? (
            <div className="context-empty">No sources yet.</div>
          ) : (
            listData.map((s) => {
              const status = statusBySource.get(s.id);
              return (
                <div key={s.id} className="context-item">
                  <button
                    type="button"
                    className="context-item-main"
                    onClick={() => void openPreview(s.id)}
                  >
                    <div className="context-item-name">{s.name}</div>
                    <div className="context-item-preview">{s.preview}</div>
                    {status && (
                      <div className="context-item-meta">
                        <span className={`context-status context-status-${status.status}`}>
                          {status.status}
                        </span>
                        <span>{status.chunkCount} chunks</span>
                      </div>
                    )}
                  </button>
                  <div className="context-item-actions">
                    <button
                      type="button"
                      onClick={() =>
                        void (async () => {
                          await indexContextSource(s.id);
                          void qc.invalidateQueries({
                            queryKey: ["contextIndexStatus", projectId],
                          });
                        })()
                      }
                      title="Re-index"
                    >
                      <RefreshIcon />
                    </button>
                    <button
                      type="button"
                      className="context-delete"
                      onClick={() =>
                        void (async () => {
                          await removeContextSource(s.id);
                          void qc.invalidateQueries({
                            queryKey: ["contextSources", projectId],
                          });
                        })()
                      }
                      title="Remove"
                    >
                      <TrashIcon />
                    </button>
                  </div>
                </div>
              );
            })
          )}
        </div>
      </aside>

      {/* Preview Modal */}
      {preview && (
        <div className="modal-backdrop" role="presentation" onClick={() => setPreview(null)}>
          <div
            className="modal modal-wide"
            role="dialog"
            aria-modal="true"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="context-preview-header">
              <h3>{preview.name}</h3>
              <span className="muted">{preview.sourceType}</span>
            </div>
            <pre className="context-preview-body">{preview.content}</pre>
            <div className="modal-actions">
              <button type="button" className="btn btn-ghost" onClick={() => setPreview(null)}>
                Close
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Error Modal */}
      {previewErr && (
        <div className="modal-backdrop" role="presentation" onClick={() => setPreviewErr(null)}>
          <div className="modal" role="alertdialog" onClick={(e) => e.stopPropagation()}>
            <p className="err">{previewErr}</p>
            <button type="button" className="btn btn-ghost" onClick={() => setPreviewErr(null)}>
              OK
            </button>
          </div>
        </div>
      )}
    </>
  );
}

/* === Icons === */
function CloseIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <line x1="18" y1="6" x2="6" y2="18" />
      <line x1="6" y1="6" x2="18" y2="18" />
    </svg>
  );
}

function PlusIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <line x1="12" y1="5" x2="12" y2="19" />
      <line x1="5" y1="12" x2="19" y2="12" />
    </svg>
  );
}

function SearchIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="11" cy="11" r="8" />
      <line x1="21" y1="21" x2="16.65" y2="16.65" />
    </svg>
  );
}

function FileIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M14 2H6a2 2 0 00-2 2v16a2 2 0 002 2h12a2 2 0 002-2V8z" />
      <path d="M14 2v6h6M16 13H8M16 17H8M10 9H8" />
    </svg>
  );
}

function RefreshIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M23 4v6h-6M1 20v-6h6" />
      <path d="M3.51 9a9 9 0 0114.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0020.49 15" />
    </svg>
  );
}

function TrashIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polyline points="3 6 5 6 21 6" />
      <path d="M19 6v14a2 2 0 01-2 2H7a2 2 0 01-2-2V6m3 0V4a2 2 0 012-2h4a2 2 0 012 2v2" />
    </svg>
  );
}
