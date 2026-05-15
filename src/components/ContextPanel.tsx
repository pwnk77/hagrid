/**
 * P3-1 subset: list/add/remove context sources for the active project.
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import {
  addContextSource,
  listContextSources,
  removeContextSource,
  type AddContextSourceInput,
} from "../lib/tauri";

interface Props {
  projectId: string;
  open: boolean;
  onClose: () => void;
}

export function ContextPanel({ projectId, open, onClose }: Props) {
  const qc = useQueryClient();
  const q = useQuery({
    queryKey: ["contextSources", projectId],
    queryFn: () => listContextSources(projectId),
    enabled: open && !!projectId,
  });
  const [name, setName] = useState("Snippet");
  const [sourceType, setSourceType] = useState<"paste" | "url">("paste");
  const [content, setContent] = useState("");
  const mut = useMutation({
    mutationFn: (input: AddContextSourceInput) => addContextSource(input),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ["contextSources", projectId] });
      setContent("");
    },
  });

  if (!open) return null;

  return (
    <aside className="context-drawer">
      <div className="context-head">
        <strong>Context</strong>
        <button type="button" className="btn-ghost" onClick={onClose}>
          Close
        </button>
      </div>
      <form
        className="context-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!content.trim()) return;
          void mut.mutateAsync({
            projectId,
            name: name.trim() || (sourceType === "url" ? "URL" : "Snippet"),
            sourceType,
            content: content.trim(),
          });
        }}
      >
        <label>
          Source type
          <select
            value={sourceType}
            onChange={(e) => setSourceType(e.target.value as "paste" | "url")}
          >
            <option value="paste">Paste / file text</option>
            <option value="url">URL (fetch HTML/text)</option>
          </select>
        </label>
        <label>
          Name
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
        </label>
        <label>
          {sourceType === "url" ? "URL" : "Text"}
          <textarea
            rows={4}
            value={content}
            onChange={(e) => setContent(e.target.value)}
          />
        </label>
        <button type="submit" disabled={mut.isPending}>
          Add source
        </button>
      </form>
      <ul className="context-list">
        {q.isLoading ? (
          <li className="muted">Loading…</li>
        ) : (
          (q.data ?? []).map((s) => (
            <li key={s.id}>
              <div className="context-item-title">{s.name}</div>
              <div className="muted context-preview">{s.preview}</div>
              <button
                type="button"
                className="btn-ghost btn-danger"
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
  );
}
