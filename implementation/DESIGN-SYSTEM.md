# hagrid — Frontend Design System · Supabase + GreyNoise Pass

**Inspiration:**
- Colors: [shadcn.io Supabase Theme](https://www.shadcn.io/theme/supabase) — developer-native, dark-first, emerald green accent
- Typography: [GreyNoise.io](https://www.greynoise.io) — hacker font for technical, rounded for headings, all-caps for titles

> This replaces the original P0-2 dark theme. Refs: `P0-2-tanstack-table-dark-theme.md` (original), `INDEX.md` (master index).

---

## Philosophy

**Dark mode is home.** Light mode exists but feels like visiting. The palette speaks to developers — dark backgrounds at oklch(0.13 0.02 160) with emerald green at oklch(0.70 0.18 155) that signals "terminal success." Inspired by Supabase, refined for hagrid's grid-first interaction model.

**Typography tells a story.** Inconsolata for data, code, and technical indicators. Lato for flowing body text and rounded headings. Paralucent-style geometric all-caps for section titles and branding. Inter for the UI skeleton.

---

## Color System

### Dark Mode (Default)

All values in OKLCH for perceptual uniformity. Hex fallbacks provided for non-OKLCH contexts.

```css
:root {
  /* shadcn semantic color system */
  --background: oklch(0.13 0.02 160);       /* #101714 — deep code-editor dark */
  --foreground: oklch(0.95 0.01 160);       /* #e8edea — warm off-white, not pure white */
  --card: oklch(0.16 0.02 160);             /* #1a211d — elevated surface */
  --card-foreground: oklch(0.95 0.01 160);
  --popover: oklch(0.16 0.02 160);
  --popover-foreground: oklch(0.95 0.01 160);

  /* Supabase emerald green as primary */
  --primary: oklch(0.70 0.18 155);          /* #3ecf8e — that distinctive Supabase green */
  --primary-foreground: oklch(0.13 0.02 160); /* dark text on green buttons */
  --primary-hover: oklch(0.65 0.18 155);    /* slightly muted for hover states */

  /* Secondary — subtle teal-gray */
  --secondary: oklch(0.25 0.02 160);        /* #2d3632 */
  --secondary-foreground: oklch(0.90 0.01 160);

  /* Muted — for subtle backgrounds */
  --muted: oklch(0.20 0.02 160);            /* #222a26 */
  --muted-foreground: oklch(0.55 0.02 160); /* #6b7a73 — reads as gray */

  /* Accent — warm amber for highlights */
  --accent: oklch(0.80 0.12 85);            /* #f5b042 — warm amber */
  --accent-foreground: oklch(0.13 0.02 160);

  /* Destructive — red for errors */
  --destructive: oklch(0.55 0.18 25);       /* #c93a3a — not too bright */
  --destructive-foreground: oklch(0.98 0 0);

  /* Borders & inputs */
  --border: oklch(0.22 0.02 160);           /* #28302c */
  --input: oklch(0.22 0.02 160);
  --ring: oklch(0.70 0.18 155);             /* primary green for focus rings */

  /* Border radius */
  --radius: 0.5rem;

  /* Charts — shadcn chart colors */
  --chart-1: oklch(0.70 0.18 155);          /* emerald green */
  --chart-2: oklch(0.60 0.15 200);          /* teal */
  --chart-3: oklch(0.80 0.12 85);           /* amber */
  --chart-4: oklch(0.55 0.18 300);          /* violet */
  --chart-5: oklch(0.55 0.15 25);           /* coral */
}
```

### Light Mode

```css
.light {
  --background: oklch(0.98 0.01 160);       /* #f5f7f6 — near-white with hint of green */
  --foreground: oklch(0.15 0.03 160);       /* #0f1a16 — deep text */
  --card: oklch(1.00 0 0);                  /* #ffffff */
  --card-foreground: oklch(0.15 0.03 160);
  --popover: oklch(1.00 0 0);
  --popover-foreground: oklch(0.15 0.03 160);

  --primary: oklch(0.55 0.18 155);          /* #1a8a5a — deeper green for light bg */
  --primary-foreground: oklch(0.98 0.01 160);
  --primary-hover: oklch(0.50 0.18 155);

  --secondary: oklch(0.92 0.02 160);        /* #e2e8e5 */
  --secondary-foreground: oklch(0.20 0.03 160);

  --muted: oklch(0.94 0.01 160);            /* #edf0ef */
  --muted-foreground: oklch(0.45 0.02 160);  /* #64736b */

  --accent: oklch(0.85 0.15 85);            /* #f7c870 — lighter amber */
  --accent-foreground: oklch(0.15 0.03 160);

  --destructive: oklch(0.50 0.20 25);       /* #c53030 */
  --destructive-foreground: oklch(0.98 0 0);

  --border: oklch(0.88 0.01 160);           /* #d8deda */
  --input: oklch(0.88 0.01 160);
  --ring: oklch(0.55 0.18 155);
}
```

### Cell Status Colors (semantic overrides)

These extend the base theme with hagrid-specific meanings. Dark mode values shown; light mode inverts lightness where needed.

```css
:root {
  /* Cell provenance — mapped to shadcn semantic tokens where possible */
  --cell-empty: var(--muted-foreground);     /* dim gray */
  --cell-empty-bg: transparent;

  --cell-generating: oklch(0.80 0.12 85);            /* amber — "working" */
  --cell-generating-bg: oklch(0.20 0.04 85 / 0.15);  /* amber tint */
  --cell-generating-icon: oklch(0.85 0.15 85);       /* brighter amber for spinner */

  --cell-ai-done: var(--primary);                     /* emerald green — "success" */
  --cell-ai-done-bg: oklch(0.20 0.06 155 / 0.12);    /* green tint */
  --cell-ai-done-indicator: oklch(0.75 0.20 155);     /* bright green dot */

  --cell-human-edit: oklch(0.65 0.12 240);            /* blue — "edited" */
  --cell-human-edit-bg: oklch(0.20 0.05 240 / 0.12);

  --cell-stale: oklch(0.60 0.10 50);                  /* orange — "outdated" */
  --cell-stale-bg: oklch(0.20 0.05 50 / 0.12);

  --cell-error: var(--destructive);                    /* red — "failed" */
  --cell-error-bg: oklch(0.20 0.06 25 / 0.12);

  /* Dependency graph edges */
  --dep-edge-direct: oklch(0.50 0.10 240 / 0.6);     /* blue line */
  --dep-edge-indirect: oklch(0.40 0.05 240 / 0.35);   /* lighter blue */
  --dep-cycle: oklch(0.55 0.18 25 / 0.8);             /* red for cycles */
}
```

### Tailwind v4 @theme Mapping

```css
@theme inline {
  --color-background: var(--background);
  --color-foreground: var(--foreground);
  --color-card: var(--card);
  --color-card-foreground: var(--card-foreground);
  --color-popover: var(--popover);
  --color-popover-foreground: var(--popover-foreground);
  --color-primary: var(--primary);
  --color-primary-foreground: var(--primary-foreground);
  --color-secondary: var(--secondary);
  --color-secondary-foreground: var(--secondary-foreground);
  --color-muted: var(--muted);
  --color-muted-foreground: var(--muted-foreground);
  --color-accent: var(--accent);
  --color-accent-foreground: var(--accent-foreground);
  --color-destructive: var(--destructive);
  --color-destructive-foreground: var(--destructive-foreground);
  --color-border: var(--border);
  --color-input: var(--input);
  --color-ring: var(--ring);
  --radius: var(--radius);

  /* hagrid-specific */
  --color-cell-generating: var(--cell-generating);
  --color-cell-ai-done: var(--cell-ai-done);
  --color-cell-human-edit: var(--cell-human-edit);
  --color-cell-stale: var(--cell-stale);
  --color-cell-error: var(--cell-error);

  /* Typography */
  --font-sans: 'Inter', ui-sans-serif, system-ui, -apple-system, sans-serif;
  --font-mono: 'Inconsolata', 'JetBrains Mono', 'Fira Code', ui-monospace, monospace;
  --font-heading: 'Lato', var(--font-sans);
  --font-title: 'Lato', var(--font-sans);     /* all-caps via CSS, not font variant */
  --font-display: 'Lato', var(--font-sans);   /* large numbers, stats */
}
```

---

## Typography System

### Font Stack (inspired by GreyNoise)

| Role | Font | Source | Weight | Use |
|---|---|---|---|---|
| **UI System** | Inter | Google Fonts | 300, 400, 500, 600, 700 | Body text, labels, inputs, buttons, navigation |
| **Headings** | Lato | Google Fonts | 400, 700, 900 | Section headers, card titles, modal titles |
| **Display/Titles** | Lato (all-caps) | Google Fonts | 900 | Hero text, phase banners, branding |
| **Technical/Code** | Inconsolata | Google Fonts | 400, 700 | Cell values (when raw), prompt bar, @mentions, status codes, SQL snippets, token counts |
| **Data Grid** | Inter | Google Fonts | 400, 500 | Grid cell content, column headers (small caps via CSS) |

### Font Loading (index.html)

```html
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Inconsolata:wght@400;700&family=Inter:wght@300;400;500;600;700&family=Lato:wght@400;700;900&display=swap" rel="stylesheet">
```

### Typography Scale

```css
:root {
  --text-xs:   0.75rem;    /* 12px — cell status badges, keyboard shortcuts */
  --text-sm:   0.8125rem;  /* 13px — grid cells, labels, metadata */
  --text-base: 0.9375rem;  /* 15px — body text (slightly larger than default for readability) */
  --text-lg:   1.125rem;   /* 18px — card titles, section headers */
  --text-xl:   1.375rem;   /* 22px — modal titles, panel headers */
  --text-2xl:  1.75rem;    /* 28px — page titles */
  --text-3xl:  2.25rem;    /* 36px — hero, branding */
  --text-4xl:  3rem;       /* 48px — splash screen */
}
```

### Typography CSS Classes

```css
/* === Body / UI (Inter) === */
body {
  font-family: var(--font-sans);
  font-size: var(--text-base);
  font-weight: 400;
  line-height: 1.6;
  -webkit-font-smoothing: antialiased;
  -moz-osx-font-smoothing: grayscale;
}

/* === Headings (Lato — rounded, friendly) === */
h1, h2, h3, h4, h5, h6 {
  font-family: var(--font-heading);
  font-weight: 700;
  line-height: 1.25;
  letter-spacing: -0.01em;
}

h1 { font-size: var(--text-3xl); font-weight: 900; }
h2 { font-size: var(--text-2xl); }
h3 { font-size: var(--text-xl); }
h4 { font-size: var(--text-lg); }

/* === Display / Titles (Lato all-caps — GreyNoise Paralucent equivalent) === */
.title-caps {
  font-family: var(--font-title);
  font-weight: 900;
  font-size: var(--text-2xl);
  text-transform: uppercase;
  letter-spacing: 0.06em;
  line-height: 1.1;
}

.title-caps--sm {
  font-size: var(--text-lg);
  letter-spacing: 0.08em;
}

.section-label {
  font-family: var(--font-title);
  font-weight: 700;
  font-size: var(--text-xs);
  text-transform: uppercase;
  letter-spacing: 0.1em;
  color: var(--muted-foreground);
}

/* === Technical / Code (Inconsolata — hacker aesthetic) === */
.font-mono, code, pre, .cell-value--raw, .prompt-bar textarea {
  font-family: var(--font-mono);
  font-weight: 400;
}

/* Technical emphasis — uppercase monospace like GreyNoise */
.tech-label {
  font-family: var(--font-mono);
  font-weight: 700;
  font-size: var(--text-xs);
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: var(--primary);
}

/* === Grid-specific === */
.column-header {
  font-family: var(--font-sans);
  font-weight: 600;
  font-size: var(--text-xs);
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--muted-foreground);
}

.cell-value {
  font-family: var(--font-sans);
  font-weight: 400;
  font-size: var(--text-sm);
  line-height: 1.4;
}

/* Raw/data mode cell — switch to monospace */
.cell-value[data-mode="raw"] {
  font-family: var(--font-mono);
  font-size: var(--text-xs);
}

/* === Prompt bar === */
.prompt-bar textarea {
  font-family: var(--font-mono);
  font-size: var(--text-sm);
  font-weight: 400;
  line-height: 1.5;
  color: var(--foreground);
  background: var(--card);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  padding: 0.75rem 1rem;
  resize: vertical;
  min-height: 2.5rem;
}

.prompt-bar textarea::placeholder {
  color: var(--muted-foreground);
  font-style: italic;
}

/* @mention styling inside prompt */
.mention {
  font-family: var(--font-mono);
  font-weight: 700;
  color: var(--primary);
  background: oklch(0.20 0.06 155 / 0.25);
  padding: 0.0625rem 0.25rem;
  border-radius: 3px;
}

/* === Token/cost counters (Inconsolata) === */
.token-counter, .cost-display {
  font-family: var(--font-mono);
  font-weight: 700;
  font-size: var(--text-xs);
  color: var(--muted-foreground);
}

.token-counter .value, .cost-display .value {
  color: var(--primary);
}

/* === Status badges === */
.status-badge {
  font-family: var(--font-mono);
  font-weight: 700;
  font-size: 0.625rem;       /* 10px */
  text-transform: uppercase;
  letter-spacing: 0.08em;
  padding: 0.125rem 0.375rem;
  border-radius: 3px;
}

.status-badge--generating { color: var(--cell-generating); }
.status-badge--ai-done    { color: var(--cell-ai-done); }
.status-badge--human-edit { color: var(--cell-human-edit); }
.status-badge--stale      { color: var(--cell-stale); }
.status-badge--error      { color: var(--cell-error); }

/* === Dependency graph labels === */
.dep-edge-label {
  font-family: var(--font-mono);
  font-weight: 400;
  font-size: 0.625rem;
  color: var(--muted-foreground);
  letter-spacing: 0.02em;
}
```

---

## Component Style Guide

### Button Variants

```
Primary:    bg-primary text-primary-foreground hover:bg-primary-hover
Secondary:  bg-secondary text-secondary-foreground hover:bg-muted
Destructive: bg-destructive text-destructive-foreground hover:opacity-90
Ghost:      hover:bg-muted text-foreground
Link:        text-primary underline-offset-4 hover:underline

Sizing:     sm (h-8 px-3 text-xs), default (h-10 px-4 text-sm), lg (h-12 px-6 text-base)
Radius:     rounded-md (var(--radius))
Font:       font-sans font-medium (Inter 500)
```

### Input / Textarea

```
Background:  bg-card
Border:      border-border
Focus ring:  focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2
Placeholder: placeholder:text-muted-foreground
Font:        font-sans text-sm
```

### Card

```
Background:  bg-card
Border:      border border-border
Shadow:      shadow-sm (subtle, no harsh shadows in dark mode)
Radius:      rounded-lg
Padding:     p-4 or p-6
```

### Dialog / Modal

```
Overlay:     bg-black/60 backdrop-blur-sm
Panel:       bg-card border border-border rounded-xl shadow-lg
Title:       font-heading text-xl font-bold (Lato 700)
Body:        font-sans text-sm text-muted-foreground
```

### Grid Cell States (visual rendering)

```
Empty:       text-muted-foreground bg-transparent border border-dashed border-border
Generating:  bg-cell-generating-bg border-l-2 border-cell-generating
             → amber shimmer animation (pulse, opacity 60% → 100%)
AI Done:     text-foreground bg-cell-ai-done-bg
             → 2px green left border accent (cell-ai-done-indicator)
Human Edit:  text-foreground bg-cell-human-edit-bg
             → 2px blue left border accent
Stale:       text-muted-foreground bg-cell-stale-bg
             → 2px orange left border accent, italic text
Error:       text-cell-error bg-cell-error-bg
             → 2px red left border accent, error icon (⚠) inline
```

### Progress Bar (generation)

```
Track:       bg-muted rounded-full h-2
Fill:        bg-primary rounded-full transition-[width] duration-150 ease-out
             → 150ms matches the streaming throttle (P2-5)
Label:       font-mono text-xs text-muted-foreground mt-1
             → "42/200 cells · 3.2s ETA"
```

### Cost Dashboard

```
Total card:  bg-card border border-border rounded-lg p-4
Value:       font-display text-3xl font-black text-primary (Lato 900)
Label:       section-label (Lato 700, uppercase, muted)
Model pills: font-mono text-xs font-bold uppercase tracking-wider
             bg-muted text-muted-foreground rounded-full px-2 py-0.5
```

### Dependency Graph Panel

```
Edge line:   stroke="var(--dep-edge-direct)" stroke-width="1.5"
Node label:  font-mono text-[10px] fill="var(--muted-foreground)"
Cycle alert: font-mono text-xs font-bold text-destructive
             bg-destructive/10 border border-destructive/30 rounded p-2
```

---

## Dark Mode Toggle

Using `next-themes` pattern (applicable to React without Next.js):

```tsx
// ThemeProvider.tsx
import { createContext, useContext, useEffect, useState } from 'react';

type Theme = 'dark' | 'light' | 'system';

interface ThemeProviderState {
  theme: Theme;
  setTheme: (theme: Theme) => void;
  resolvedTheme: 'dark' | 'light';
}

const ThemeContext = createContext<ThemeProviderState>({
  theme: 'dark',               // hagrid defaults to dark
  setTheme: () => null,
  resolvedTheme: 'dark',
});

export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const [theme, setThemeState] = useState<Theme>(() => {
    const stored = localStorage.getItem('hagrid-theme');
    return (stored as Theme) || 'dark';
  });

  const [resolvedTheme, setResolvedTheme] = useState<'dark' | 'light'>('dark');

  useEffect(() => {
    const root = document.documentElement;
    root.classList.remove('light', 'dark');

    let resolved: 'dark' | 'light';
    if (theme === 'system') {
      resolved = window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
    } else {
      resolved = theme;
    }

    root.classList.add(resolved);
    root.style.colorScheme = resolved;
    setResolvedTheme(resolved);
    localStorage.setItem('hagrid-theme', theme);
  }, [theme]);

  const setTheme = (t: Theme) => setThemeState(t);

  return (
    <ThemeContext.Provider value={{ theme, setTheme, resolvedTheme }}>
      {children}
    </ThemeContext.Provider>
  );
}

export const useTheme = () => useContext(ThemeContext);
```

```tsx
// ThemeToggle.tsx
export function ThemeToggle() {
  const { theme, setTheme, resolvedTheme } = useTheme();

  return (
    <button
      onClick={() => setTheme(resolvedTheme === 'dark' ? 'light' : 'dark')}
      className="inline-flex items-center justify-center rounded-md p-2
                 hover:bg-muted text-muted-foreground hover:text-foreground
                 transition-colors"
      aria-label={`Switch to ${resolvedTheme === 'dark' ? 'light' : 'dark'} mode`}
    >
      {resolvedTheme === 'dark' ? <SunIcon /> : <MoonIcon />}
    </button>
  );
}
```

---

## Globals.css (Complete)

```css
@import "tailwindcss";

/* === Theme Variables === */
:root {
  /* Dark mode is default */
  --background: oklch(0.13 0.02 160);
  --foreground: oklch(0.95 0.01 160);
  --card: oklch(0.16 0.02 160);
  --card-foreground: oklch(0.95 0.01 160);
  --popover: oklch(0.16 0.02 160);
  --popover-foreground: oklch(0.95 0.01 160);
  --primary: oklch(0.70 0.18 155);
  --primary-foreground: oklch(0.13 0.02 160);
  --primary-hover: oklch(0.65 0.18 155);
  --secondary: oklch(0.25 0.02 160);
  --secondary-foreground: oklch(0.90 0.01 160);
  --muted: oklch(0.20 0.02 160);
  --muted-foreground: oklch(0.55 0.02 160);
  --accent: oklch(0.80 0.12 85);
  --accent-foreground: oklch(0.13 0.02 160);
  --destructive: oklch(0.55 0.18 25);
  --destructive-foreground: oklch(0.98 0 0);
  --border: oklch(0.22 0.02 160);
  --input: oklch(0.22 0.02 160);
  --ring: oklch(0.70 0.18 155);
  --radius: 0.5rem;

  /* Cell status */
  --cell-generating: oklch(0.80 0.12 85);
  --cell-generating-bg: oklch(0.20 0.04 85 / 0.15);
  --cell-ai-done: oklch(0.70 0.18 155);
  --cell-ai-done-bg: oklch(0.20 0.06 155 / 0.12);
  --cell-human-edit: oklch(0.65 0.12 240);
  --cell-human-edit-bg: oklch(0.20 0.05 240 / 0.12);
  --cell-stale: oklch(0.60 0.10 50);
  --cell-stale-bg: oklch(0.20 0.05 50 / 0.12);
  --cell-error: oklch(0.55 0.18 25);
  --cell-error-bg: oklch(0.20 0.06 25 / 0.12);
  --dep-edge-direct: oklch(0.50 0.10 240 / 0.6);
  --dep-edge-indirect: oklch(0.40 0.05 240 / 0.35);

  /* Typography */
  --font-sans: 'Inter', ui-sans-serif, system-ui, -apple-system, sans-serif;
  --font-mono: 'Inconsolata', 'JetBrains Mono', 'Fira Code', ui-monospace, monospace;
  --font-heading: 'Lato', var(--font-sans);
  --font-title: 'Lato', var(--font-sans);
  --font-display: 'Lato', var(--font-sans);

  /* Scale */
  --text-xs: 0.75rem;
  --text-sm: 0.8125rem;
  --text-base: 0.9375rem;
  --text-lg: 1.125rem;
  --text-xl: 1.375rem;
  --text-2xl: 1.75rem;
  --text-3xl: 2.25rem;
  --text-4xl: 3rem;
}

/* Light mode overrides */
.light {
  --background: oklch(0.98 0.01 160);
  --foreground: oklch(0.15 0.03 160);
  --card: oklch(1.00 0 0);
  --card-foreground: oklch(0.15 0.03 160);
  --popover: oklch(1.00 0 0);
  --popover-foreground: oklch(0.15 0.03 160);
  --primary: oklch(0.55 0.18 155);
  --primary-foreground: oklch(0.98 0.01 160);
  --primary-hover: oklch(0.50 0.18 155);
  --secondary: oklch(0.92 0.02 160);
  --secondary-foreground: oklch(0.20 0.03 160);
  --muted: oklch(0.94 0.01 160);
  --muted-foreground: oklch(0.45 0.02 160);
  --accent: oklch(0.85 0.15 85);
  --accent-foreground: oklch(0.15 0.03 160);
  --destructive: oklch(0.50 0.20 25);
  --destructive-foreground: oklch(0.98 0 0);
  --border: oklch(0.88 0.01 160);
  --input: oklch(0.88 0.01 160);
  --ring: oklch(0.55 0.18 155);
}

/* === Base Styles === */
body {
  font-family: var(--font-sans);
  font-size: var(--text-base);
  font-weight: 400;
  line-height: 1.6;
  color: var(--foreground);
  background-color: var(--background);
  -webkit-font-smoothing: antialiased;
  -moz-osx-font-smoothing: grayscale;
  color-scheme: dark;      /* default to dark for native elements */
}

.light body {
  color-scheme: light;
}

h1, h2, h3, h4, h5, h6 {
  font-family: var(--font-heading);
  font-weight: 700;
  line-height: 1.25;
  letter-spacing: -0.01em;
  color: var(--foreground);
}

h1 { font-size: var(--text-3xl); font-weight: 900; }
h2 { font-size: var(--text-2xl); }
h3 { font-size: var(--text-xl); }
h4 { font-size: var(--text-lg); }

/* === Scrollbar (dark theme) === */
::-webkit-scrollbar { width: 8px; height: 8px; }
::-webkit-scrollbar-track { background: var(--background); }
::-webkit-scrollbar-thumb { background: var(--border); border-radius: 4px; }
::-webkit-scrollbar-thumb:hover { background: var(--muted-foreground); }

/* === Selection === */
::selection {
  background: oklch(0.35 0.10 155 / 0.4);
  color: var(--foreground);
}

/* === Focus visible === */
:focus-visible {
  outline: 2px solid var(--ring);
  outline-offset: 2px;
  border-radius: 2px;
}

/* === Animations === */
@keyframes shimmer {
  0%, 100% { opacity: 0.6; }
  50% { opacity: 1; }
}

@keyframes slide-up {
  from { opacity: 0; transform: translateY(4px); }
  to { opacity: 1; transform: translateY(0); }
}

@keyframes fade-in {
  from { opacity: 0; }
  to { opacity: 1; }
}

.animate-shimmer { animation: shimmer 2s ease-in-out infinite; }
.animate-slide-up { animation: slide-up 0.2s ease-out; }
.animate-fade-in { animation: fade-in 0.15s ease-out; }
```

---

## Tailwind v4 Config (tailwind.config.ts equivalent)

```css
/* app/globals.css — additional @theme block for Tailwind v4 */
@theme inline {
  --color-background: var(--background);
  --color-foreground: var(--foreground);
  --color-card: var(--card);
  --color-card-foreground: var(--card-foreground);
  --color-popover: var(--popover);
  --color-popover-foreground: var(--popover-foreground);
  --color-primary: var(--primary);
  --color-primary-foreground: var(--primary-foreground);
  --color-secondary: var(--secondary);
  --color-secondary-foreground: var(--secondary-foreground);
  --color-muted: var(--muted);
  --color-muted-foreground: var(--muted-foreground);
  --color-accent: var(--accent);
  --color-accent-foreground: var(--accent-foreground);
  --color-destructive: var(--destructive);
  --color-destructive-foreground: var(--destructive-foreground);
  --color-border: var(--border);
  --color-input: var(--input);
  --color-ring: var(--ring);

  --color-cell-generating: var(--cell-generating);
  --color-cell-ai-done: var(--cell-ai-done);
  --color-cell-human-edit: var(--cell-human-edit);
  --color-cell-stale: var(--cell-stale);
  --color-cell-error: var(--cell-error);

  --font-sans: var(--font-sans);
  --font-mono: var(--font-mono);
  --font-heading: var(--font-heading);
  --font-display: var(--font-display);

  --radius-sm: 0.375rem;
  --radius-md: 0.5rem;
  --radius-lg: 0.75rem;
  --radius-xl: 1rem;
}
```

---

## Migration from Original P0-2 Tokens

| Original (hex) | New (oklch) | Role |
|---|---|---|
| `--bg: #0a0a0a` | `--background: oklch(0.13 0.02 160)` | Page bg — deeper, greener undertone |
| `--card: #1a1a1a` | `--card: oklch(0.16 0.02 160)` | Elevated surface — warmer dark |
| `--border: #2a2a2a` | `--border: oklch(0.22 0.02 160)` | More visible, less harsh |
| `--amber: #f59e0b` | `--cell-generating: oklch(0.80 0.12 85)` | Smoother amber, less saturated |
| `--green: #34d399` | `--primary: oklch(0.70 0.18 155)` | Supabase emerald replaces flat green |
| `--blue: #60a5fa` | `--cell-human-edit: oklch(0.65 0.12 240)` | Richer blue with perceptual depth |
| `--red: #ef4444` | `--destructive: oklch(0.55 0.18 25)` | Darker red — easier on eyes in dark mode |
| `--orange: #fb923c` | `--cell-stale: oklch(0.60 0.10 50)` | Warmer orange, less neon |
| `--gray: #666666` | `--muted-foreground: oklch(0.55 0.02 160)` | Context-aware gray |

### Typography migration

| Original | New | Why |
|---|---|---|
| system-ui (browser default) | Inter + Lato + Inconsolata | Purpose-built font stack for different content types |
| Monospace: ui-monospace | Inconsolata (primary), JetBrains Mono, Fira Code (fallbacks) | Humanist monospace reads better at small sizes |
| No heading distinction | Lato for headings, Inter for body | Clear visual hierarchy between content and chrome |

---

## Reference URLs

- **Supabase Theme:** https://www.shadcn.io/theme/supabase — `npx shadcn@latest add https://www.shadcn.io/r/supabase.json`
- **GreyNoise font stack:** https://www.greynoise.io — Inter (UI), Lato (headings), Inconsolata (technical), Paralucent (titles via Typekit)
- **shadcn/ui Theming docs:** https://ui.shadcn.com/docs/theming
- **OKLCH color picker:** https://oklch.com — for experimenting with perceptual color values

---

## Files to Update

| File | Change |
|---|---|
| `src/index.css` / `src/globals.css` | Replace entire file with the globals.css above |
| `tailwind.config.ts` | Remove old hex values, use @theme block from above |
| `index.html` | Add Google Fonts preconnect + font loading links |
| `src/components/ThemeProvider.tsx` | New file — dark mode toggle logic |
| `src/components/ThemeToggle.tsx` | New file — sun/moon icon button |
| `src/components/grid/CellRenderer.tsx` | Update color references to new CSS variables |
| `src/components/grid/ColumnHeader.tsx` | Add `.column-header` class |
| `src/components/PromptBar.tsx` | Apply `.prompt-bar` + `.mention` classes |
| `src/components/status/StatusBadge.tsx` | Apply `.status-badge` classes |
| `src/stores/grid-store.ts` | No changes — Zustand reads colors from CSS, not stores them |
| All `.tsx` files referencing old hex colors | Replace `#f59e0b` → `var(--cell-generating)`, etc. |

---

<p align="center"><strong>hagrid Design System</strong> · Supabase colors + GreyNoise fonts · May 2026</p>
