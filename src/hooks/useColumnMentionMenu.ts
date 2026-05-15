import { useState } from "react";

/** Shared @-column autocomplete for prompt textareas (GenerateDialog + GridPromptBar). */
export function useColumnMentionMenu(columnNames: string[]) {
  const [mentionOpen, setMentionOpen] = useState(false);
  const [mentionFilter, setMentionFilter] = useState("");
  const [mentionAnchor, setMentionAnchor] = useState(0);

  function onPromptChange(text: string, caret: number, setPrompt: (s: string) => void) {
    setPrompt(text);
    const before = text.slice(0, caret);
    const at = before.lastIndexOf("@");
    if (at === -1) {
      setMentionOpen(false);
      return;
    }
    const frag = before.slice(at + 1);
    if (frag.includes(" ") || frag.includes("\n")) {
      setMentionOpen(false);
      return;
    }
    if (at > 0 && before[at - 1] === "\\") {
      setMentionOpen(false);
      return;
    }
    setMentionAnchor(at);
    setMentionFilter(frag.toLowerCase());
    setMentionOpen(true);
  }

  function insertMention(prompt: string, setPrompt: (s: string) => void, name: string) {
    const at = mentionAnchor;
    const before = prompt.slice(0, at);
    const after = prompt.slice(at).replace(/^@[^\s]*/, "");
    setPrompt(`${before}@${name}${after}`);
    setMentionOpen(false);
  }

  const mentionChoices = columnNames.filter((n) =>
    n.toLowerCase().includes(mentionFilter),
  );

  return {
    mentionOpen,
    mentionChoices,
    onPromptChange,
    insertMention,
  };
}
