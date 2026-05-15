# P2-1: @mention Parser for Column References

> **Priority:** P2  |  **Component:** Prompt Bar + Backend Parser  |  **Stack:** TypeScript (React) + Rust  |  **Date:** May 2026

---

## Overview

The @mention system allows users to reference grid columns directly in the prompt bar. Typing `@` triggers an autocomplete dropdown of column names; selecting one inserts a mention pill. At generation time, `@ColumnName` is resolved to a template variable `{{ColumnName}}`, which the Batch Executor replaces with actual row values during prompt assembly.

This guide covers both the client-side UI component and the server-side Rust parser, with complete code examples following existing project patterns.

---

## 1. @mention Syntax Specification

### Format

```
@ColumnName
```

- `@` — trigger character
- `ColumnName` — camelCase or PascalCase column identifier (alphanumeric + underscore, no spaces)
- Mentions are **not** regex-delimited in raw text; they exist as semantic tokens in the MentionInput's internal model

### Internal Representation

The raw prompt text stored in the input is **always** the plain `@ColumnName` form. The UI layer renders mentions as styled pills, but the value sent to the backend is the raw string:

```
"Based on @Industry generate a @CompanyName and @EstimatedBudget for 50 B2B SaaS companies"
```

### Resolution at Generation Time

During prompt assembly in the Batch Executor, `@ColumnName` is mapped to `{{ColumnName}}`, which is then interpolated with the current row's value:

```
"@Industry" → "{{Industry}}" → "Healthcare"  (for row 0)
"@Industry" → "{{Industry}}" → "Fintech"     (for row 1)
```

### Escaping

To include a literal `@` without creating a mention, prefix with backslash:

```
"Email us at \@hagrid.app"  →  raw text: "Email us at @hagrid.app" (no mention)
```

---

## 2. Client-Side Autocomplete Component

### Trigger Detection

When the user types `@` in the prompt bar, the component:

1. Detects the `@` character at the current cursor position
2. Captures the partial text after `@` for filtering
3. Fetches column names from the current grid schema
4. Positions a dropdown below the `@` token

### Dropdown Behavior

- **Display:** Shows existing column names with type indicators (color-coded)
- **Filtering:** Filters as user types (e.g., `@ind` → matches "Industry", "IndustryCode")
- **Navigation:** Arrow Up/Down to cycle, Enter to select, Escape to dismiss
- **Click:** Click any item to insert the mention
- **New columns:** If user types a name that doesn't match any existing column, the last dropdown option says "Create new column: XxxXxx"

### Keyboard Navigation

| Key | Action |
|-----|--------|
| `ArrowDown` | Move selection down one item |
| `ArrowUp` | Move selection up one item |
| `Enter` | Confirm selected mention |
| `Escape` | Close dropdown, keep text |
| `Tab` | Accept first match (if dropdown open) |
| `Backspace` | If cursor is immediately after a mention pill, delete entire pill |

### Positioning

The dropdown is absolutely positioned relative to the input container. It appears below the line containing the `@` token, aligned to the token's left edge. Uses a portal to avoid overflow clipping.

---

## 3. TypeScript MentionInput Component

```tsx
// src/components/prompt-bar/MentionInput.tsx
import React, { useRef, useState, useCallback, useMemo, useEffect } from 'react';
import { useGridStore } from '@/stores/grid-store';
import type { Column } from '@/stores/grid-store';

// ──────────────────────────────────────────────
// Types
// ──────────────────────────────────────────────

export interface MentionToken {
  type: 'mention';
  id: string;        // Unique ID for the token (for React keys)
  name: string;      // Column name (e.g., "Industry")
  columnId?: string; // Resolved column ID if exists in schema
  isNew: boolean;    // True if column doesn't exist yet
}

export interface TextToken {
  type: 'text';
  id: string;
  content: string;
}

export type InputToken = MentionToken | TextToken;

interface MentionInputProps {
  value: string;
  onChange: (value: string) => void;
  onSubmit: (value: string) => void;
  placeholder?: string;
  disabled?: boolean;
}

interface DropdownPosition {
  top: number;
  left: number;
}

// ──────────────────────────────────────────────
// Constants
// ──────────────────────────────────────────────

const MENTION_REGEX = /@([A-Za-z_]\w*)/g;
const COLUMN_NAME_REGEX = /^[A-Za-z_]\w*$/;
const MAX_DROPDOWN_ITEMS = 8;

// ──────────────────────────────────────────────
// Helpers
// ──────────────────────────────────────────────

/** Parse raw string into token array for rendering. */
function tokenize(value: string): InputToken[] {
  const tokens: InputToken[] = [];
  let lastIndex = 0;
  let idCounter = 0;

  const regex = /@([A-Za-z_]\w*)/g;
  let match: RegExpExecArray | null;

  while ((match = regex.exec(value)) !== null) {
    // Text before mention
    if (match.index > lastIndex) {
      tokens.push({
        type: 'text',
        id: `text-${idCounter++}`,
        content: value.slice(lastIndex, match.index),
      });
    }

    tokens.push({
      type: 'mention',
      id: `mention-${idCounter++}`,
      name: match[1],
      isNew: false, // Resolved later against schema
    });

    lastIndex = regex.lastIndex;
  }

  // Remaining text
  if (lastIndex < value.length) {
    tokens.push({
      type: 'text',
      id: `text-${idCounter++}`,
      content: value.slice(lastIndex),
    });
  }

  return tokens;
}

/** Extract the partial mention being typed at cursor position. */
function getPartialMentionAtCursor(
  value: string,
  cursorPos: number,
): { name: string; startPos: number } | null {
  // Find the nearest @ before cursor that isn't escaped
  const textBeforeCursor = value.slice(0, cursorPos);

  // Walk backward from cursor to find @ or whitespace
  let atPos = -1;
  for (let i = cursorPos - 1; i >= 0; i--) {
    const char = textBeforeCursor[i];
    if (char === '\\') {
      // Escaped @, ignore
      return null;
    }
    if (char === '@') {
      atPos = i;
      break;
    }
    if (char === ' ' || char === '\n') {
      // No @ in current word
      return null;
    }
  }

  if (atPos === -1) return null;

  // Extract the partial name after @
  const partialName = textBeforeCursor.slice(atPos + 1);

  // Validate: must start with letter/underscore
  if (partialName.length > 0 && !/^[A-Za-z_]/.test(partialName)) {
    return null;
  }

  return { name: partialName, startPos: atPos };
}

// ──────────────────────────────────────────────
// Component
// ──────────────────────────────────────────────

export const MentionInput: React.FC<MentionInputProps> = ({
  value,
  onChange,
  onSubmit,
  placeholder = 'Type a prompt... use @ to reference columns',
  disabled = false,
}) => {
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const dropdownRef = useRef<HTMLDivElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);

  // Grid columns for autocomplete
  const columns = useGridStore((s) => s.columns);

  // Mention state
  const [showDropdown, setShowDropdown] = useState(false);
  const [dropdownPosition, setDropdownPosition] = useState<DropdownPosition>({ top: 0, left: 0 });
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [partialName, setPartialName] = useState('');

  // Filter columns based on partial mention
  const filteredColumns = useMemo(() => {
    if (!partialName) return columns;
    const lower = partialName.toLowerCase();
    return columns.filter((col) => col.name.toLowerCase().includes(lower));
  }, [columns, partialName]);

  // Check if should show dropdown
  const shouldShowDropdown = showDropdown && filteredColumns.length > 0;

  // ── Handlers ──

  const handleInput = useCallback(() => {
    const textarea = inputRef.current;
    if (!textarea) return;

    const cursorPos = textarea.selectionStart;
    const partial = getPartialMentionAtCursor(value, cursorPos);

    if (partial) {
      setPartialName(partial.name);
      setSelectedIndex(0);

      // Calculate dropdown position based on cursor coordinates
      const coords = getCaretCoordinates(textarea, cursorPos);
      setDropdownPosition({
        top: coords.top + coords.height + 4,
        left: coords.left,
      });

      setShowDropdown(true);
    } else {
      setShowDropdown(false);
      setPartialName('');
    }
  }, [value]);

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
      // Cmd/Ctrl + Enter → submit
      if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
        e.preventDefault();
        onSubmit(value);
        return;
      }

      // Handle dropdown navigation
      if (showDropdown) {
        switch (e.key) {
          case 'ArrowDown':
            e.preventDefault();
            setSelectedIndex((prev) =>
              Math.min(prev + 1, filteredColumns.length - 1),
            );
            return;

          case 'ArrowUp':
            e.preventDefault();
            setSelectedIndex((prev) => Math.max(prev - 1, 0));
            return;

          case 'Enter':
          case 'Tab':
            e.preventDefault();
            if (filteredColumns[selectedIndex]) {
              insertMention(filteredColumns[selectedIndex]);
            }
            return;

          case 'Escape':
            e.preventDefault();
            setShowDropdown(false);
            return;
        }
      }

      // Backspace: if cursor is right after a mention, delete the whole mention
      if (e.key === 'Backspace') {
        const textarea = inputRef.current;
        if (!textarea) return;

        const cursorPos = textarea.selectionStart;
        if (cursorPos !== textarea.selectionEnd) return; // Has selection, default behavior

        // Check if we're right after a mention token
        const beforeCursor = value.slice(0, cursorPos);
        const mentionMatch = beforeCursor.match(/@([A-Za-z_]\w*)$/);
        if (mentionMatch) {
          e.preventDefault();
          const mentionStart = cursorPos - mentionMatch[0].length;
          const newValue =
            value.slice(0, mentionStart) + value.slice(cursorPos);
          onChange(newValue);
          setShowDropdown(false);
          return;
        }
      }
    },
    [showDropdown, selectedIndex, filteredColumns, value, onSubmit],
  );

  /** Insert a selected mention into the text. */
  const insertMention = useCallback(
    (column: Column) => {
      const textarea = inputRef.current;
      if (!textarea) return;

      const cursorPos = textarea.selectionStart;
      const partial = getPartialMentionAtCursor(value, cursorPos);

      if (partial) {
        // Replace the partial mention with the full one
        const mentionText = `@${column.name}`;
        const newValue =
          value.slice(0, partial.startPos) +
          mentionText +
          value.slice(cursorPos);

        onChange(newValue);
        setShowDropdown(false);
        setPartialName('');

        // Restore cursor after the mention
        requestAnimationFrame(() => {
          const newPos = partial.startPos + mentionText.length;
          textarea.selectionStart = newPos;
          textarea.selectionEnd = newPos;
          textarea.focus();
        });
      }
    },
    [value, onChange],
  );

  /** Handle clicking a dropdown item. */
  const handleDropdownClick = useCallback(
    (column: Column) => {
      insertMention(column);
      inputRef.current?.focus();
    },
    [insertMention],
  );

  /** Close dropdown when clicking outside. */
  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (
        dropdownRef.current &&
        !dropdownRef.current.contains(e.target as Node) &&
        containerRef.current &&
        !containerRef.current.contains(e.target as Node)
      ) {
        setShowDropdown(false);
      }
    };

    document.addEventListener('mousedown', handleClickOutside);
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, []);

  // ── Render ──

  return (
    <div ref={containerRef} className="mention-input-container" style={{ position: 'relative' }}>
      <textarea
        ref={inputRef}
        className="mention-input-textarea"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={handleKeyDown}
        onInput={handleInput}
        onClick={handleInput}
        onKeyUp={handleInput}
        placeholder={placeholder}
        disabled={disabled}
        rows={1}
        style={{
          width: '100%',
          background: '#111',
          border: '1px solid #2a2a2a',
          borderRadius: '6px',
          padding: '10px 14px',
          color: '#e8e8e8',
          fontSize: '0.85rem',
          fontFamily: 'system-ui, -apple-system, sans-serif',
          outline: 'none',
          resize: 'none',
          lineHeight: '1.5',
          minHeight: '42px',
          maxHeight: '120px',
          overflowY: 'auto',
        }}
      />

      {/* Syntax-highlighted overlay (optional, for visual pills) */}
      <MentionOverlay value={value} columns={columns} />

      {/* Autocomplete dropdown */}
      {shouldShowDropdown && (
        <div
          ref={dropdownRef}
          className="mention-dropdown"
          style={{
            position: 'absolute',
            top: dropdownPosition.top,
            left: dropdownPosition.left,
            zIndex: 1000,
            background: '#1a1a1a',
            border: '1px solid #2a2a2a',
            borderRadius: '8px',
            padding: '4px',
            minWidth: '200px',
            maxHeight: `${MAX_DROPDOWN_ITEMS * 36 + 8}px`,
            overflowY: 'auto',
            boxShadow: '0 8px 24px rgba(0,0,0,0.4)',
          }}
        >
          {filteredColumns.slice(0, MAX_DROPDOWN_ITEMS).map((col, idx) => (
            <div
              key={col.id}
              className={`mention-dropdown-item${idx === selectedIndex ? ' selected' : ''}`}
              onClick={() => handleDropdownClick(col)}
              onMouseEnter={() => setSelectedIndex(idx)}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '8px',
                padding: '8px 10px',
                borderRadius: '4px',
                cursor: 'pointer',
                background: idx === selectedIndex ? 'rgba(245,158,11,0.12)' : 'transparent',
                transition: 'background 0.1s',
              }}
            >
              {/* Type indicator dot */}
              <span
                style={{
                  width: '8px',
                  height: '8px',
                  borderRadius: '50%',
                  background:
                    col.type === 'text'
                      ? '#60a5fa'
                      : col.type === 'number'
                      ? '#34d399'
                      : col.type === 'select'
                      ? '#f59e0b'
                      : '#a78bfa',
                  flexShrink: 0,
                }}
              />
              <span style={{ color: '#e8e8e8', fontSize: '0.85rem' }}>
                {col.name}
              </span>
              <span style={{ color: '#555', fontSize: '0.7rem', marginLeft: 'auto' }}>
                {col.type}
              </span>
            </div>
          ))}

          {filteredColumns.length === 0 && partialName && COLUMN_NAME_REGEX.test(partialName) && (
            <div
              className="mention-dropdown-item create-new"
              onClick={() => {
                // Insert as-is; SchemaResolver will create the column
                insertMention({
                  id: '',
                  name: partialName,
                  field: partialName,
                  type: 'text',
                } as Column);
              }}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: '8px',
                padding: '8px 10px',
                borderRadius: '4px',
                cursor: 'pointer',
                color: '#f59e0b',
                fontSize: '0.85rem',
              }}
            >
              <span>+</span> Create new column: {partialName}
            </div>
          )}
        </div>
      )}
    </div>
  );
};

// ──────────────────────────────────────────────
// MentionOverlay — Syntax Highlighting Layer
// ──────────────────────────────────────────────

/**
 * Overlay that renders mention pills on top of the textarea.
 * Uses absolute positioning to align text with the underlying textarea.
 * This provides visual highlighting without interfering with input.
 */
interface MentionOverlayProps {
  value: string;
  columns: Column[];
}

const MentionOverlay: React.FC<MentionOverlayProps> = ({ value, columns }) => {
  const columnNames = useMemo(
    () => new Set(columns.map((c) => c.name)),
    [columns],
  );

  const renderedTokens = useMemo(() => {
    const tokens: React.ReactNode[] = [];
    let lastIndex = 0;
    let key = 0;

    const regex = /@([A-Za-z_]\w*)/g;
    let match: RegExpExecArray | null;

    while ((match = regex.exec(value)) !== null) {
      // Text before mention
      if (match.index > lastIndex) {
        tokens.push(
          <span key={`t-${key++}`} style={{ color: '#a0a0a0' }}>
            {value.slice(lastIndex, match.index)}
          </span>,
        );
      }

      // Mention pill
      const isKnown = columnNames.has(match[1]);
      tokens.push(
        <span
          key={`m-${key++}`}
          style={{
            color: '#f59e0b',
            fontWeight: 500,
            background: 'rgba(245,158,11,0.12)',
            borderRadius: '3px',
            padding: '0 2px',
          }}
        >
          @{match[1]}
        </span>,
      );

      lastIndex = regex.lastIndex;
    }

    if (lastIndex < value.length) {
      tokens.push(
        <span key={`t-${key++}`} style={{ color: '#a0a0a0' }}>
          {value.slice(lastIndex)}
        </span>,
      );
    }

    return tokens;
  }, [value, columnNames]);

  return (
    <div
      aria-hidden="true"
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        right: 0,
        bottom: 0,
        padding: '10px 14px',
        fontSize: '0.85rem',
        fontFamily: 'system-ui, -apple-system, sans-serif',
        lineHeight: '1.5',
        pointerEvents: 'none',
        whiteSpace: 'pre-wrap',
        wordBreak: 'break-word',
        opacity: 0, // Hidden by default; set to 1 for debugging
      }}
    >
      {renderedTokens}
    </div>
  );
};

// ──────────────────────────────────────────────
// Caret Coordinates Utility
// ──────────────────────────────────────────────

/**
 * Get the pixel coordinates of the caret in a textarea.
 * Uses a hidden mirror div to measure position.
 * Adapted from textarea-caret-position technique.
 */
function getCaretCoordinates(
  element: HTMLTextAreaElement,
  position: number,
): { top: number; left: number; height: number } {
  // Create a mirror div with identical styles
  const mirror = document.createElement('div');
  const style = getComputedStyle(element);

  // Copy relevant styles
  const properties = [
    'fontFamily', 'fontSize', 'fontWeight', 'fontStyle',
    'letterSpacing', 'textTransform', 'wordSpacing',
    'textIndent', 'whiteSpace', 'wordBreak',
    'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft',
    'borderTopWidth', 'borderRightWidth', 'borderBottomWidth', 'borderLeftWidth',
    'lineHeight',
  ] as const;

  mirror.style.position = 'absolute';
  mirror.style.visibility = 'hidden';
  mirror.style.overflow = 'hidden';
  mirror.style.whiteSpace = 'pre-wrap';
  mirror.style.wordBreak = 'break-word';

  for (const prop of properties) {
    (mirror.style as any)[prop] = (style as any)[prop];
  }

  mirror.style.width = `${element.clientWidth}px`;

  // Set content: text before cursor + special marker
  const text = element.value.slice(0, position);
  const marker = document.createElement('span');
  marker.textContent = '|';
  mirror.textContent = text;
  mirror.appendChild(marker);

  document.body.appendChild(mirror);

  const result = {
    top: marker.offsetTop,
    left: marker.offsetLeft,
    height: parseInt(style.lineHeight, 10) || 20,
  };

  document.body.removeChild(mirror);
  return result;
}
```

---

## 4. Rust MentionParser

### 4.1 Error Types

```rust
// src-tauri/src/mention/errors.rs
use thiserror::Error;
use serde::Serialize;

/// Errors that can occur during mention parsing and resolution.
#[derive(Debug, Error)]
pub enum MentionError {
    #[error("Invalid mention syntax at position {position}: {reason}")]
    InvalidSyntax { position: usize, reason: String },

    #[error("Unknown column: '{name}'")]
    UnknownColumn { name: String },

    #[error("Column '{name}' exists but is not accessible in grid '{grid_id}'")]
    ColumnNotInGrid { name: String, grid_id: String },

    #[error("Circular dependency detected: {cycle:?}")]
    CircularDependency { cycle: Vec<String> },

    #[error("Nested mentions are not supported: '{raw}'")]
    NestedMention { raw: String },

    #[error("Database error: {0}")]
    Database(#[from] libsql::Error),

    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

/// Serialize MentionError for Tauri IPC transport.
impl Serialize for MentionError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("kind", self.kind())?;
        map.serialize_entry("message", &self.to_string())?;
        map.end()
    }
}

impl MentionError {
    fn kind(&self) -> &'static str {
        match self {
            Self::InvalidSyntax { .. } => "InvalidSyntax",
            Self::UnknownColumn { .. } => "UnknownColumn",
            Self::ColumnNotInGrid { .. } => "ColumnNotInGrid",
            Self::CircularDependency { .. } => "CircularDependency",
            Self::NestedMention { .. } => "NestedMention",
            Self::Database(_) => "Database",
            Self::Serde(_) => "Serde",
        }
    }
}
```

### 4.2 Core Types

```rust
// src-tauri/src/mention/types.rs
use serde::{Deserialize, Serialize};

/// A single @mention extracted from a prompt string.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct ColumnMention {
    /// The raw mention text (e.g., "@Industry")
    pub raw: String,

    /// The column name without the @ prefix (e.g., "Industry")
    pub name: String,

    /// Whether this column exists in the current grid schema
    pub is_source: bool,

    /// Whether this is a target column (being generated)
    pub is_target: bool,

    /// Whether this column will need to be created
    pub is_new: bool,

    /// Position in the original prompt string (character offset)
    pub position: usize,

    /// Resolved column ID from the database (if existing column)
    pub column_id: Option<String>,
}

/// Represents a dependency between columns discovered via mentions.
/// E.g., "@CompanyName depends on @Industry"
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnDependency {
    /// The source column that provides input context
    pub source: String,

    /// The target column that depends on the source
    pub target: String,
}

/// The complete result of parsing mentions from a prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MentionParseResult {
    /// All mentions found in the prompt
    pub mentions: Vec<ColumnMention>,

    /// Inferred dependencies between columns
    pub dependencies: Vec<ColumnDependency>,

    /// The prompt with mentions replaced by template variables
    /// "@Industry" → "{{Industry}}"
    pub template: String,
}
```

### 4.3 MentionParser Struct

```rust
// src-tauri/src/mention/parser.rs
use std::collections::{HashMap, HashSet};

use super::errors::MentionError;
use super::types::{ColumnDependency, ColumnMention, MentionParseResult};

/// Regex for matching @mentions in prompt text.
/// Matches: @ followed by letter/underscore, then alphanumeric/underscore chars.
/// Does NOT match escaped mentions (preceded by backslash).
const MENTION_PATTERN: &str = r"(?<!\\)@([A-Za-z_]\w*)";

/// The mention parser — extracts, validates, and resolves @mentions.
///
/// # Example
///
/// ```
/// let parser = MentionParser::new();
/// let result = parser.parse("Based on @Industry generate @CompanyName")?;
/// assert_eq!(result.mentions.len(), 2);
/// ```
pub struct MentionParser {
    /// Pre-compiled regex for mention extraction
    regex: regex::Regex,
}

impl MentionParser {
    /// Create a new MentionParser with default configuration.
    pub fn new() -> Self {
        Self {
            regex: regex::Regex::new(MENTION_PATTERN)
                .expect("mention regex should always compile"),
        }
    }

    // ──────────────────────────────────────────────
    // Public API
    // ──────────────────────────────────────────────

    /// Parse a prompt string and extract all @mentions.
    ///
    /// This performs the initial extraction without validating
    /// against the schema. Use `validate()` and `resolve()` for
    /// the full pipeline.
    ///
    /// # Arguments
    ///
    /// * `prompt` — The raw prompt text from the user
    /// * `known_columns` — Set of column names that exist in the grid
    ///
    /// # Returns
    ///
    /// A `MentionParseResult` with all mentions, dependencies, and template.
    ///
    /// # Example
    ///
    /// ```
    /// let parser = MentionParser::new();
    /// let known = HashSet::from(["Industry", "CompanySize"]);
    /// let result = parser.parse("Based on @Industry, create @CompanyName", &known)?;
    ///
    /// assert_eq!(result.mentions[0].name, "Industry");
    /// assert!(result.mentions[0].is_source);    // exists in schema
    /// assert!(result.mentions[1].is_new);        // doesn't exist
    /// assert_eq!(result.template, "Based on {{Industry}}, create {{CompanyName}}");
    /// ```
    pub fn parse(
        &self,
        prompt: &str,
        known_columns: &HashSet<&str>,
    ) -> Result<MentionParseResult, MentionError> {
        let mut mentions = Vec::new();
        let mut last_end = 0usize;
        let mut template = String::with_capacity(prompt.len() * 2);

        for cap in self.regex.captures_iter(prompt) {
            let full_match = cap.get(0).unwrap();
            let name_match = cap.get(1).unwrap();

            let name = name_match.as_str().to_string();
            let position = full_match.start();

            // Check for nested mentions (mention inside mention — not supported)
            if name.contains('@') {
                return Err(MentionError::NestedMention {
                    raw: full_match.as_str().to_string(),
                });
            }

            let is_source = known_columns.contains(name.as_str());

            mentions.push(ColumnMention {
                raw: full_match.as_str().to_string(),
                name: name.clone(),
                is_source,
                is_target: true, // Mentions in prompts are treated as targets by default
                is_new: !is_source,
                position,
                column_id: None, // Resolved later
            });

            // Build template: append text before mention + template variable
            template.push_str(&prompt[last_end..position]);
            template.push_str(&format!("{{{{{}}}}}", name));
            last_end = full_match.end();
        }

        // Append remaining text
        template.push_str(&prompt[last_end..]);

        // Infer dependencies: if a source mention appears before a target mention,
        // the target depends on the source
        let dependencies = Self::infer_dependencies(&mentions);

        Ok(MentionParseResult {
            mentions,
            dependencies,
            template,
        })
    }

    /// Validate that all mentions refer to columns that either exist or
    /// can be validly created.
    ///
    /// # Arguments
    ///
    /// * `result` — The parse result from `parse()`
    /// * `schema` — The current grid schema for validation
    ///
    /// # Validation Rules
    ///
    /// - Column names must be valid identifiers (alphanumeric + underscore)
    /// - Column names must not exceed 64 characters
    /// - Column names must not be SQL reserved words
    /// - If marked as `is_source`, the column must exist in schema
    pub fn validate(
        &self,
        result: &MentionParseResult,
        schema: &SchemaValidator,
    ) -> Result<(), MentionError> {
        for mention in &result.mentions {
            // Length check
            if mention.name.len() > 64 {
                return Err(MentionError::InvalidSyntax {
                    position: mention.position,
                    reason: format!(
                        "Column name '{}' exceeds 64 character limit",
                        mention.name
                    ),
                });
            }

            // Reserved word check
            if Self::is_reserved_word(&mention.name) {
                return Err(MentionError::InvalidSyntax {
                    position: mention.position,
                    reason: format!(
                        "'{}' is a reserved SQL keyword",
                        mention.name
                    ),
                });
            }

            // Source column must exist
            if mention.is_source && !schema.has_column(&mention.name) {
                return Err(MentionError::UnknownColumn {
                    name: mention.name.clone(),
                });
            }
        }

        Ok(())
    }

    /// Resolve mentions to column IDs from the database.
    ///
    /// For existing columns, looks up the column_id from the schema.
    /// For new columns, leaves column_id as None (will be created during generation).
    ///
    /// # Arguments
    ///
    /// * `result` — The validated parse result
    /// * `column_map` — Map of column name → column ID from the database
    pub fn resolve(
        &self,
        mut result: MentionParseResult,
        column_map: &HashMap<String, String>,
    ) -> MentionParseResult {
        for mention in &mut result.mentions {
            if let Some(id) = column_map.get(&mention.name) {
                mention.column_id = Some(id.clone());
                mention.is_new = false;
            }
        }

        result
    }

    /// Full pipeline: parse → validate → resolve.
    ///
    /// Convenience method that runs the complete mention processing pipeline.
    pub fn process(
        &self,
        prompt: &str,
        known_columns: &HashSet<&str>,
        schema: &SchemaValidator,
        column_map: &HashMap<String, String>,
    ) -> Result<MentionParseResult, MentionError> {
        let result = self.parse(prompt, known_columns)?;
        self.validate(&result, schema)?;
        Ok(self.resolve(result, column_map))
    }

    // ──────────────────────────────────────────────
    // Private Helpers
    // ──────────────────────────────────────────────

    /// Infer column dependencies from mention order and source/target status.
    ///
    /// Heuristic: source columns that appear earlier in the prompt are
    /// dependencies of later target columns.
    fn infer_dependencies(mentions: &[ColumnMention]) -> Vec<ColumnDependency> {
        let sources: Vec<&ColumnMention> =
            mentions.iter().filter(|m| m.is_source).collect();
        let targets: Vec<&ColumnMention> =
            mentions.iter().filter(|m| !m.is_source).collect();

        let mut deps = Vec::new();
        for target in &targets {
            for source in &sources {
                // Only add dependency if source appears before target
                if source.position < target.position {
                    deps.push(ColumnDependency {
                        source: source.name.clone(),
                        target: target.name.clone(),
                    });
                }
            }
        }

        deps
    }

    /// Check if a name is a SQL reserved word.
    fn is_reserved_word(name: &str) -> bool {
        const RESERVED: &[&str] = &[
            "SELECT", "FROM", "WHERE", "INSERT", "UPDATE", "DELETE",
            "CREATE", "DROP", "ALTER", "TABLE", "INDEX", "VIEW",
            "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "ON",
            "AND", "OR", "NOT", "NULL", "TRUE", "FALSE",
            "ORDER", "BY", "GROUP", "HAVING", "LIMIT", "OFFSET",
            "AS", "INTO", "VALUES", "SET", "PRIMARY", "KEY",
            "UNIQUE", "FOREIGN", "REFERENCES", "CHECK", "DEFAULT",
        ];

        RESERVED.contains(&name.to_uppercase().as_str())
    }
}

impl Default for MentionParser {
    fn default() -> Self {
        Self::new()
    }
}

// ──────────────────────────────────────────────
// Schema Validator
// ──────────────────────────────────────────────

/// Lightweight schema validator for mention validation.
/// Wraps the column metadata needed to validate references.
pub struct SchemaValidator {
    columns: HashMap<String, ColumnMeta>,
}

struct ColumnMeta {
    column_id: String,
    col_type: String,
    unique_values: usize,
}

impl SchemaValidator {
    pub fn from_columns(columns: Vec<(String, String, String, usize)>) -> Self {
        // (name, column_id, col_type, unique_values)
        let mut map = HashMap::new();
        for (name, column_id, col_type, unique_values) in columns {
            map.insert(name, ColumnMeta {
                column_id,
                col_type,
                unique_values,
            });
        }
        Self { columns: map }
    }

    pub fn has_column(&self, name: &str) -> bool {
        self.columns.contains_key(name)
    }

    pub fn get_column_id(&self, name: &str) -> Option<&str> {
        self.columns.get(name).map(|m| m.column_id.as_str())
    }
}
```

### 4.4 Tests

```rust
// src-tauri/src/mention/parser_tests.rs
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_single_mention() {
        let parser = MentionParser::new();
        let known = HashSet::from(["Industry"]);
        let result = parser.parse("@Industry", &known).unwrap();

        assert_eq!(result.mentions.len(), 1);
        assert_eq!(result.mentions[0].name, "Industry");
        assert!(result.mentions[0].is_source);
        assert_eq!(result.template, "{{Industry}}");
    }

    #[test]
    fn test_parse_multiple_mentions() {
        let parser = MentionParser::new();
        let known = HashSet::from(["Industry"]);
        let result = parser
            .parse("Based on @Industry generate @CompanyName and @Budget", &known)
            .unwrap();

        assert_eq!(result.mentions.len(), 3);

        // Industry is known → source
        assert_eq!(result.mentions[0].name, "Industry");
        assert!(result.mentions[0].is_source);

        // CompanyName and Budget are new → targets
        assert_eq!(result.mentions[1].name, "CompanyName");
        assert!(result.mentions[1].is_new);

        assert_eq!(
            result.template,
            "Based on {{Industry}} generate {{CompanyName}} and {{Budget}}"
        );
    }

    #[test]
    fn test_parse_no_mentions() {
        let parser = MentionParser::new();
        let known = HashSet::<&str>::new();
        let result = parser.parse("Generate 50 random companies", &known).unwrap();

        assert_eq!(result.mentions.len(), 0);
        assert_eq!(result.template, "Generate 50 random companies");
    }

    #[test]
    fn test_parse_escaped_at_sign() {
        let parser = MentionParser::new();
        let known = HashSet::<&str>::new();
        let result = parser.parse("Email us at \\@hagrid.app", &known).unwrap();

        // The escaped @ should not be parsed as a mention
        assert_eq!(result.mentions.len(), 0);
        // The backslash should remain in the template
        assert_eq!(result.template, "Email us at \\@hagrid.app");
    }

    #[test]
    fn test_dependencies_inferred() {
        let parser = MentionParser::new();
        let known = HashSet::from(["Industry", "CompanySize"]);
        let result = parser
            .parse("Based on @Industry and @CompanySize, generate @Revenue", &known)
            .unwrap();

        assert_eq!(result.dependencies.len(), 2);
        assert_eq!(result.dependencies[0].source, "Industry");
        assert_eq!(result.dependencies[0].target, "Revenue");
        assert_eq!(result.dependencies[1].source, "CompanySize");
        assert_eq!(result.dependencies[1].target, "Revenue");
    }

    #[test]
    fn test_validate_reserved_word() {
        let parser = MentionParser::new();
        let known = HashSet::<&str>::new();
        let schema = SchemaValidator::from_columns(vec![]);

        let result = parser.parse("Create a @SELECT column", &known).unwrap();
        assert!(parser.validate(&result, &schema).is_err());
    }

    #[test]
    fn test_validate_unknown_source() {
        let parser = MentionParser::new();
        let known = HashSet::<&str>::new();
        let schema = SchemaValidator::from_columns(vec![]);

        let result = parser.parse("Use @Industry as input", &known).unwrap();
        // Industry is not in known_columns, so is_source=false, is_new=true
        // validate() only fails if is_source=true but column doesn't exist
        assert!(parser.validate(&result, &schema).is_ok());
    }

    #[test]
    fn test_resolve_column_ids() {
        let parser = MentionParser::new();
        let known = HashSet::from(["Industry"]);
        let result = parser.parse("@Industry → @NewCol", &known).unwrap();

        let mut column_map = HashMap::new();
        column_map.insert("Industry".to_string(), "col_abc123".to_string());

        let resolved = parser.resolve(result, &column_map);

        assert_eq!(resolved.mentions[0].column_id, Some("col_abc123".to_string()));
        assert!(resolved.mentions[1].column_id.is_none());
    }
}
```

---

## 5. Prompt Template Assembly

### 5.1 Template Interpolation in Batch Executor

During batch generation, the assembled template from the mention parser is interpolated with actual row values:

```rust
// src-tauri/src/batch/template_assembler.rs
use std::collections::HashMap;
use regex::Regex;

/// Assembles final cell prompts by replacing template variables with row values.
///
/// Template: "Based on {{Industry}}, generate a company name..."
/// Row 0:    { "Industry": "Healthcare" }
/// Result:   "Based on Healthcare, generate a company name..."
pub struct TemplateAssembler {
    template_var_regex: Regex,
}

impl TemplateAssembler {
    pub fn new() -> Self {
        Self {
            template_var_regex: Regex::new(r"\{\{(\w+)\}}")
                .expect("template regex should compile"),
        }
    }

    /// Replace all {{ColumnName}} variables with values from the row.
    ///
    /// Missing values are replaced with "N/A".
    pub fn assemble(
        &self,
        template: &str,
        row_values: &HashMap<String, String>,
    ) -> String {
        self.template_var_regex.replace_all(template, |caps: &regex::Captures| {
            let col_name = &caps[1];
            row_values
                .get(col_name)
                .map(|v| v.as_str())
                .unwrap_or("N/A")
        }).to_string()
    }

    /// Assemble a full cell prompt with system message, context, and task.
    pub fn assemble_cell_prompt(
        &self,
        system_prompt: &str,
        task_template: &str,
        row_index: usize,
        row_values: &HashMap<String, String>,
        context_chunks: &[String],
    ) -> String {
        let mut system = system_prompt.to_string();

        // Inject RAG context if available
        if !context_chunks.is_empty() {
            system.push_str("\n\nReference context:\n");
            for chunk in context_chunks {
                system.push_str(&format!("- {}\n", chunk));
            }
        }

        // Build task with row context
        let mut user = format!("Row {} context:\n", row_index);
        for (col_name, value) in row_values {
            user.push_str(&format!("  - {}: {}\n", col_name, value));
        }

        // Interpolate template variables
        let task = self.assemble(task_template, row_values);
        user.push_str(&format!("\nTask: {}", task));

        format!("System: {}\n\nUser: {}", system, user)
    }
}
```

### 5.2 Integration with Batch Executor

```rust
// src-tauri/src/batch/executor.rs (relevant excerpt)
use super::template_assembler::TemplateAssembler;
use crate::mention::parser::MentionParser;
use crate::mention::types::MentionParseResult;

pub struct BatchExecutor {
    parser: MentionParser,
    assembler: TemplateAssembler,
    // ... other fields
}

impl BatchExecutor {
    /// Process a single row through the generation pipeline.
    pub async fn execute_row(
        &self,
        row_index: usize,
        row_values: HashMap<String, String>,
        mention_result: &MentionParseResult,
    ) -> Result<CellResult> {
        // Assemble the prompt with this row's values
        let cell_prompt = self.assembler.assemble(
            &mention_result.template,
            &row_values,
        );

        // Call the LLM
        let response = self.llm_client.generate(&cell_prompt).await?;

        // Parse and return
        Ok(CellResult {
            row_index,
            value: response.content,
            token_usage: response.usage,
        })
    }
}
```

---

## 6. Integration: Frontend → IPC → Orchestrator → Batch Executor

### 6.1 Data Flow

```
┌──────────────────────────────────────────────────────────────┐
│  FRONTEND (React + TypeScript)                                │
│                                                               │
│  MentionInput component                                       │
│    ├─ User types "@Ind..." → dropdown shows "Industry"        │
│    ├─ User selects "Industry" → inserts @Industry pill        │
│    ├─ Full prompt: "Based on @Industry generate @CompanyName" │
│    └─ User presses Cmd+Enter → invoke Tauri command           │
│                                                               │
│  invoke('generate_cells', {                                   │
│    grid_id: "grid_abc",                                       │
│    prompt: "Based on @Industry generate @CompanyName",        │
│    target_rows: [0, 1, 2, ...],                               │
│  })                                                           │
└─────────────────────────┬────────────────────────────────────┘
                          │ Tauri IPC
                          ▼
┌──────────────────────────────────────────────────────────────┐
│  BACKEND (Rust — Tauri Command)                               │
│                                                               │
│  #[tauri::command]                                            │
│  pub async fn generate_cells(                                 │
│      state: State<'_, AppState>,                              │
│      app: AppHandle,                                          │
│      grid_id: String,                                         │
│      prompt: String,                                          │
│      target_rows: Vec<usize>,                                 │
│  ) -> Result<GenerationHandle, GridError>                     │
│                                                               │
│  1. Load grid columns from libSQL                             │
│  2. Build known_columns HashSet                               │
│  3. MentionParser::parse(prompt, &known_columns)              │
│  4. MentionParser::validate(result, &schema)                  │
│  5. MentionParser::resolve(result, &column_map)               │
│  6. Pass resolved mentions to Orchestrator                    │
└─────────────────────────┬────────────────────────────────────┘
                          │
                          ▼
┌──────────────────────────────────────────────────────────────┐
│  ORCHESTRATOR (Rust — Coordinator)                            │
│                                                               │
│  pub async fn orchestrate(                                    │
│      &self,                                                   │
│      grid_id: &str,                                           │
│      prompt: &str,                                            │
│      mention_result: MentionParseResult,                      │
│      target_rows: Vec<usize>,                                 │
│  ) -> Result<GenerationHandle>                                │
│                                                               │
│  1. Send prompt + mentions to Planner Agent                   │
│  2. Planner returns structured plan with column definitions   │
│  3. Schema Resolver validates & resolves types               │
│  4. Prompt Writer assembles per-cell templates               │
│  5. Batch Executor runs generation                           │
│  6. Results streamed back via Tauri events                   │
└─────────────────────────┬────────────────────────────────────┘
                          │
                          ▼
┌──────────────────────────────────────────────────────────────┐
│  BATCH EXECUTOR (Rust — Parallel LLM calls)                   │
│                                                               │
│  For each row in target_rows:                                 │
│    1. Load existing row values from libSQL                    │
│       (especially source columns like @Industry)              │
│    2. TemplateAssembler::assemble(template, row_values)       │
│       "{{Industry}}" → "Healthcare"                           │
│    3. Call LLM with assembled prompt                          │
│    4. Parse response                                          │
│    5. Emit Tauri event: cell_update                           │
│    6. Persist to libSQL                                       │
│                                                               │
│  Concurrent worker pool (configurable concurrency)            │
└──────────────────────────────────────────────────────────────┘
```

### 6.2 Tauri Command with Mention Parsing

```rust
// src-tauri/src/commands/generation.rs
use std::collections::HashSet;

use tauri::{AppHandle, State};
use serde::{Deserialize, Serialize};

use crate::mention::parser::MentionParser;
use crate::mention::types::MentionParseResult;
use crate::state::AppState;
use crate::errors::GridError;

/// Request payload for cell generation.
#[derive(Debug, Deserialize)]
pub struct GenerateCellsRequest {
    pub grid_id: String,
    pub prompt: String,
    pub target_rows: Vec<usize>,
}

#[derive(Debug, Serialize)]
pub struct GenerationHandle {
    pub task_id: String,
    pub mention_count: usize,
    pub template_preview: String,
}

/// Start cell generation with @mention parsing.
#[tauri::command]
pub async fn generate_cells(
    state: State<'_, AppState>,
    app: AppHandle,
    request: GenerateCellsRequest,
) -> Result<GenerationHandle, GridError> {
    // 1. Load grid columns from database
    let columns = state.db.lock().await.load_columns(&request.grid_id).await
        .map_err(|e| GridError::Database(e.to_string()))?;

    // 2. Build known columns set and ID map
    let known_columns: HashSet<&str> = columns.iter()
        .map(|c| c.name.as_str())
        .collect();

    let column_map: std::collections::HashMap<String, String> = columns.iter()
        .map(|c| (c.name.clone(), c.id.clone()))
        .collect();

    // 3. Parse mentions
    let parser = MentionParser::new();
    let parse_result = parser.parse(&request.prompt, &known_columns)
        .map_err(|e| GridError::Validation(e.to_string()))?;

    // 4. Validate against schema
    let schema = crate::mention::parser::SchemaValidator::from_columns(
        columns.iter().map(|c| {
            (c.name.clone(), c.id.clone(), c.col_type.clone(), c.unique_values)
        }).collect()
    );

    parser.validate(&parse_result, &schema)
        .map_err(|e| GridError::Validation(e.to_string()))?;

    // 5. Resolve to column IDs
    let resolved = parser.resolve(parse_result, &column_map);

    // 6. Log the parsed mentions for debugging
    tracing::info!(
        grid_id = %request.grid_id,
        mentions = ?resolved.mentions.iter().map(|m| &m.name).collect::<Vec<_>>(),
        template = %resolved.template,
        "Parsed prompt mentions"
    );

    // 7. Hand off to Orchestrator
    let orchestrator = state.orchestrator.lock().await;
    let handle = orchestrator
        .start_generation(
            &request.grid_id,
            &request.prompt,
            resolved,
            &request.target_rows,
            &app,
        )
        .await
        .map_err(|e| GridError::LlmError(e.to_string()))?;

    Ok(GenerationHandle {
        task_id: handle.task_id,
        mention_count: resolved.mentions.len(),
        template_preview: resolved.template.chars().take(200).collect(),
    })
}
```

### 6.3 GenerationRequest with Mentions

```rust
// src-tauri/src/orchestrator/types.rs
use crate::mention::types::{ColumnMention, ColumnDependency, MentionParseResult};

/// Complete generation request flowing through the pipeline.
pub struct GenerationRequest {
    pub grid_id: String,
    pub raw_prompt: String,
    pub parsed_mentions: MentionParseResult,
    pub target_rows: Vec<usize>,
    pub target_columns: Vec<String>,   // Derived from mentions
}

impl GenerationRequest {
    /// Extract target column names from the parsed mentions.
    pub fn target_columns(&self) -> Vec<&str> {
        self.parsed_mentions.mentions
            .iter()
            .filter(|m| m.is_target)
            .map(|m| m.name.as_str())
            .collect()
    }

    /// Extract source column names (existing columns used as input).
    pub fn source_columns(&self) -> Vec<&str> {
        self.parsed_mentions.mentions
            .iter()
            .filter(|m| m.is_source)
            .map(|m| m.name.as_str())
            .collect()
    }
}
```

---

## 7. Edge Cases

### 7.1 Invalid Column Names

**Problem:** User types `@123invalid` or `@column-with-dashes`

**Handling:**
- Regex `[A-Za-z_]\w*` rejects names starting with numbers
- Names with hyphens are not matched
- The mention simply won't be detected — text remains as literal `@123invalid`
- Validation step catches names that match the regex but are reserved words

**Code:**
```rust
// The regex only matches valid identifiers
const MENTION_PATTERN: &str = r"(?<!\\)@([A-Za-z_]\w*)";

// @123invalid → NOT matched (starts with digit)
// @column-with-dashes → matches "column" only (hyphen stops the match)
// @valid_name → matched as "valid_name"
```

### 7.2 Nested Mentions

**Problem:** User somehow types `@Column{{@Inner}}` or `@@DoubleAt`

**Handling:**
- The regex only captures a single `@` followed by word characters
- `@@DoubleAt` → first `@` is consumed, second `@` starts a new potential match for "DoubleAt"
- Nested `{{}}` inside a mention name is impossible since `\w` doesn't include `{`
- Explicit `NestedMention` error variant exists as a safety net

### 7.3 Escaped @ Symbols

**Problem:** User wants literal `@` in text, not a mention. E.g., "Email me at @company.com"

**Handling:**
- Regex uses negative lookbehind: `(?<!\\)@` — doesn't match `@` preceded by `\`
- Frontend: when user types `@` and doesn't select anything from the dropdown, and moves cursor away, the `@` remains as literal text
- User can type `\@` explicitly to escape

```rust
// Escaped: "Contact \@admin" → no mention detected
// Unescaped: "Contact @admin" → mention detected

#[test]
fn test_escaped_at_sign() {
    let parser = MentionParser::new();
    let known = HashSet::<&str>::new();
    let result = parser.parse("Email \\@company.com", &known).unwrap();
    assert!(result.mentions.is_empty());
}
```

### 7.4 Duplicate Mentions

**Problem:** User types `@Industry @Industry` — same column mentioned twice

**Handling:**
- Both mentions are extracted (they may serve different roles in the sentence)
- The parser does NOT deduplicate — downstream logic (Planner) handles deduplication
- Template will have `{{Industry}}` in both positions, both resolve to the same value

### 7.5 Empty Prompt After @

**Problem:** User types `@` and immediately presses Enter

**Handling:**
- Regex requires at least one word character after `@`: `@([A-Za-z_]\w*)`
- Bare `@` is not matched → no mention created
- The `@` character is sent as literal text to the backend
- Backend parser also won't match it → treated as regular text

### 7.6 Mention in Middle of Word

**Problem:** User types `hello@world` — should this be a mention?

**Handling:**
- Current regex does NOT use word boundary before `@`
- `hello@world` → matches `@world` as a mention
- If this is undesirable, add `\b` or `(?<=[\s(])` lookbehind:

```rust
// Stricter: @ must be preceded by whitespace, start of string, or opening paren
const STRICT_MENTION_PATTERN: &str = r"(?<!\\)(?:(?<=\s)|(?<=^)|(?<=[(]))@([A-Za-z_]\w*)";
```

### 7.7 Very Long Prompts

**Problem:** Prompt exceeds token limits when mentions are expanded

**Handling:**
- Template assembler doesn't limit row value length
- PromptWriter (Step 4 in pipeline) should truncate long row values:

```rust
const MAX_ROW_VALUE_LENGTH: usize = 500;

fn truncate_value(value: &str) -> &str {
    if value.len() > MAX_ROW_VALUE_LENGTH {
        &value[..MAX_ROW_VALUE_LENGTH]
    } else {
        value
    }
}
```

---

## 8. Complete File Structure

```
src-tauri/src/
├── mention/
│   ├── mod.rs              # Module declarations
│   ├── errors.rs           # MentionError enum
│   ├── types.rs            # ColumnMention, ColumnDependency, MentionParseResult
│   ├── parser.rs           # MentionParser struct + SchemaValidator
│   └── parser_tests.rs     # Unit tests
├── batch/
│   ├── mod.rs
│   ├── executor.rs         # BatchExecutor (uses TemplateAssembler)
│   └── template_assembler.rs  # Template variable interpolation
├── orchestrator/
│   ├── mod.rs
│   ├── types.rs            # GenerationRequest with mentions
│   └── orchestrator.rs     # Main coordinator
├── commands/
│   └── generation.rs       # Tauri command with mention parsing
└── ...

src/
├── components/
│   └── prompt-bar/
│       ├── MentionInput.tsx      # Main component
│       ├── MentionOverlay.tsx    # Syntax highlighting layer
│       └── mention-utils.ts      # Tokenize, getCaretCoordinates, etc.
├── stores/
│   └── grid-store.ts       # Existing Zustand store (columns list)
└── ...
```

---

## 9. IPC Event Payloads

### 9.1 Generation Start (Request)

```typescript
// Frontend → Backend
interface GenerateCellsPayload {
  grid_id: string;
  prompt: string;           // Raw string with @mentions
  target_rows: number[];
}
```

### 9.2 Generation Handle (Response)

```typescript
// Backend → Frontend
interface GenerationHandle {
  task_id: string;
  mention_count: number;
  template_preview: string;  // First 200 chars of the template
}
```

### 9.3 Cell Update (Streaming Event)

```typescript
// Backend → Frontend (via Tauri listen)
interface CellUpdatePayload {
  grid_id: string;
  row_index: number;
  column_id: string;
  value: string;
  status: 'ai_done' | 'error' | 'generating';
  token_cost?: number;
}
```

---

## 10. Testing Strategy

### 10.1 Rust Unit Tests

```bash
# Run mention parser tests
cargo test -p hagrid mention::
```

Test cases:
- Single mention extraction
- Multiple mentions with mixed known/unknown columns
- No mentions (plain text passthrough)
- Escaped @ sign (backslash prefix)
- Reserved word rejection
- Column name length validation (>64 chars)
- Dependency inference from mention order
- Template variable replacement
- Column ID resolution
- Empty prompt handling
- Unicode column names (if supported)

### 10.2 Frontend Component Tests

```bash
# Run React component tests
npm test -- MentionInput
```

Test cases:
- `@` triggers dropdown
- Typing filters dropdown items
- Arrow key navigation
- Enter selects highlighted item
- Escape closes dropdown
- Backspace deletes mention pill
- Click outside closes dropdown
- Creating new column from dropdown
- Mention pill rendering with correct styling
- Keyboard shortcut: Cmd+Enter submits

### 10.3 Integration Tests

```bash
# Full pipeline test
cargo test -p hagrid integration::mention_pipeline
```

Test the complete flow:
1. Frontend sends prompt with `@Industry @NewColumn`
2. Backend parses, validates, resolves
3. Orchestrator creates generation plan
4. Template assembler substitutes row values
5. Generated cell values are correct

---

## 11. Performance Considerations

### 11.1 Regex Compilation

The mention regex is compiled once in `MentionParser::new()` and reused. Never compile regexes per-call.

```rust
// GOOD: compiled once
pub struct MentionParser {
    regex: regex::Regex,  // compiled in new()
}

// BAD: compiled every call
pub fn parse(prompt: &str) {
    let re = Regex::new(r"@(\\w+)").unwrap(); // DON'T
}
```

### 11.2 Dropdown Rendering

- Limit dropdown to 8 items maximum (virtualized scroll for larger lists)
- Debounce filter updates: 50ms delay before re-filtering
- Use `useMemo` for filtered columns to avoid re-computation

### 11.3 Template Assembly

- Pre-allocate `String` with estimated capacity
- Use `replace_all` with a closure (single pass)
- Cache assembled prompts if the same row is processed multiple times

---

## 12. Migration Notes

### 12.1 Existing Code Compatibility

The mention parser integrates with the existing parsing engine described in `agent-architecture-deep-dive.html`. The `ParsedPrompt` struct already has a `mentions: Vec<ColumnMention>` field — the new `MentionParser` populates this field.

### 12.2 Planner Agent Impact

The Planner agent (Claude Sonnet 4) receives the parsed mentions in its input. The existing system prompt already documents that `@mentions refer to column names`. No changes needed to the Planner's system prompt.

### 12.3 Prompt Writer Impact

The Prompt Writer already uses template interpolation (`.replace("{Industry}", value)`). The new `TemplateAssembler` generalizes this with regex-based `{{ColumnName}}` replacement, making it compatible with the mention parser's output format.

---

## 13. Checklist

- [ ] Create `src-tauri/src/mention/` module with `errors.rs`, `types.rs`, `parser.rs`
- [ ] Add `regex` and `thiserror` dependencies to `Cargo.toml` (if not present)
- [ ] Write unit tests for MentionParser (≥15 test cases)
- [ ] Create `src/components/prompt-bar/MentionInput.tsx`
- [ ] Create `src/components/prompt-bar/MentionOverlay.tsx`
- [ ] Add mention parsing to `generate_cells` Tauri command
- [ ] Create `TemplateAssembler` in batch module
- [ ] Integrate with Orchestrator generation pipeline
- [ ] Add frontend tests for MentionInput component
- [ ] Add integration test for full pipeline
- [ ] Update agent-architecture-deep-dive.html if design changes
