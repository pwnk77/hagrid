/**
 * Context sources: paste, URL, or local text file; search + full preview.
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
      <aside className="context-drawer">
        <div className="context-head">
          <strong>Context</strong>
          <button type="button" className="btn-ghost" onClick={onClose}>
            Close
          </button>
        </div>
        <div className="segmented context-tabs">
          <button
            type="button"
            className={tab === "paste" ? "seg-active" : ""}
            onClick={() => setTab("paste")}
          >
            Paste
          </button>
          <button
            type="button"
            className={tab === "url" ? "seg-active" : ""}
            onClick={() => setTab("url")}
          >
            URL
          </button>
          <button
            type="button"
            className={tab === "file" ? "seg-active" : ""}
            onClick={() => setTab("file")}
          >
            File
          </button>
        </div>
        {tab === "file" ? (
          <p className="context-file-hint muted">
            <button type="button" className="btn-ghost" onClick={() => void pickTextFile()}>
              Read text file…
            </button>{" "}
            (text only, local; first {MAX_FILE_CHARS.toLocaleString()} chars)
          </p>
        ) : null}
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
          <label>
            Name
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
          </label>
          <label>
            {tab === "url" ? "URL" : tab === "file" ? "File text" : "Text"}
            <textarea
              rows={5}
              value={content}
              onChange={(e) => setContent(e.target.value)}
              placeholder={
                tab === "url"
                  ? "https://example.com/doc"
                  : "Paste notes or documentation…"
              }
            />
          </label>
          <button type="submit" disabled={mut.isPending}>
            Add source
          </button>
        </form>
        <label className="context-search">
          <span className="muted">Search in context</span>
          <input
            type="search"
            value={searchQ}
            onChange={(e) => setSearchQ(e.target.value)}
            placeholder="Filter…"
          />
        </label>
        <ul className="context-list">
          {q.isLoading ? (
            <li className="muted">Loading…</li>
          ) : listData.length === 0 ? (
            <li className="muted">No sources yet.</li>
          ) : (
            listData.map((s) => (
              <li key={s.id}>
                <button
                  type="button"
                  className="context-item-btn"
                  onClick={() => void openPreview(s.id)}
                >
                  <div className="context-item-title">{s.name}</div>
                  <div className="muted context-preview">{s.preview}</div>
                  <div className="muted context-type">{s.sourceType}</div>
                  {statusBySource.get(s.id) ? (
                    <div className="muted context-type">
                      {statusBySource.get(s.id)!.status} ·{" "}
                      {statusBySource.get(s.id)!.chunkCount} chunks ·{" "}
                      {statusBySource.get(s.id)!.retrievalMode}
                    </div>
                  ) : null}
                </button>
                <button
                  type="button"
                  className="btn-ghost btn-tiny"
                  onClick={() =>
                    void (async () => {
                      await indexContextSource(s.id);
                      void qc.invalidateQueries({
                        queryKey: ["contextIndexStatus", projectId],
                      });
                    })()
                  }
                >
                  Retry index
                </button>
                <button
                  type="button"
                  className="btn-ghost btn-danger context-remove"
                  onClick={() =>
                    void (async () => {
                      await removeContextSource(s.id);
                      void qc.invalidateQueries({
                        queryKey: ["contextSources", projectId],
                      });
                    })()
                  }
                >
                  Remove
                </button>
              </li>
            ))
          )}
        </ul>
      </aside>
      {preview ? (
        <div
          className="modal-backdrop"
          role="presentation"
          onClick={() => setPreview(null)}
        >
          <div
            className="modal modal-wide"
            role="dialog"
            aria-modal="true"
            onClick={(e) => e.stopPropagation()}
          >
            <h3>{preview.name}</h3>
            <p className="muted">
              {preview.sourceType} · {preview.createdAt}
            </p>
            <pre className="context-preview-body">{preview.content}</pre>
            <div className="modal-actions">
              <button type="button" onClick={() => setPreview(null)}>
                Close
              </button>
            </div>
          </div>
        </div>
      ) : null}
      {previewErr ? (
        <div className="modal-backdrop" role="presentation" onClick={() => setPreviewErr(null)}>
          <div className="modal" role="alertdialog" onClick={(e) => e.stopPropagation()}>
            <p className="err">{previewErr}</p>
            <button type="button" onClick={() => setPreviewErr(null)}>
              OK
            </button>
          </div>
        </div>
      ) : null}
    </>
  );
}
