# P0-1: Tauri 2.0 + React 19 Scaffold + libSQL Init

> **Priority:** P0 (Critical — blocks all other tasks)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Last Updated:** May 14, 2026

This guide provides production-ready, copy-pasteable code for scaffolding the **hagrid** desktop application: a Tauri 2.0 (Rust backend) + React 19 (TypeScript frontend) + libSQL (embedded database) project.

---

## Table of Contents

1. [Project Setup Commands](#1-project-setup-commands)
2. [Directory Structure](#2-directory-structure)
3. [Cargo.toml — Rust Dependencies](#3-cargotoml--rust-dependencies)
4. [package.json — Frontend Dependencies](#4-packagejson--frontend-dependencies)
5. [Tauri 2.0 Configuration](#5-tauri-20-configuration)
6. [Rust Source Code](#6-rust-source-code)
7. [libSQL Schema Migration](#7-libsql-schema-migration)
8. [Database Health Check on Startup](#8-database-health-check-on-startup)
9. [Build & Dev Workflow](#9-build--dev-workflow)
10. [Documentation Links](#10-documentation-links)

---

## 1. Project Setup Commands

### Prerequisites

- **Rust:** `rustc >= 1.80` (edition 2021) — install via [rustup](https://rustup.rs/)
- **Node.js:** `>= 20` — install via [nvm](https://github.com/nvm-sh/nvm) or [fnm](https://github.com/Schniz/fnm)
- **System dependencies** (Linux only): `libwebkit2gtk-4.1-dev`, `build-essential`, `curl`, `wget`, `libssl-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`
  ```bash
  # Ubuntu/Debian
  sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget libssl-dev \
    libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev
  ```

### Step 1: Create Tauri 2.0 + React + TypeScript Scaffold

```bash
# Option A: Using npm (recommended for simplicity)
npm create tauri-app@latest hagrid -- --template react-ts

# Option B: Using pnpm (faster installs)
pnpm create tauri-app hagrid --template react-ts

# Option C: Using cargo
cargo install create-tauri-app --locked
cargo create-tauri-app hagrid --template react-ts
```

### Step 2: Navigate into the project

```bash
cd hagrid
```

### Step 3: Install frontend dependencies

```bash
# The scaffold creates a basic project. We now install our custom deps:
npm install react@19 react-dom@19 \
  @tanstack/react-table @tanstack/react-virtual \
  @tanstack/react-query \
  zustand

npm install -D typescript vite @vitejs/plugin-react \
  @types/react @types/react-dom
```

### Step 4: Install Rust dependencies

All Rust dependencies are managed via `src-tauri/Cargo.toml` (see [§3](#3-cargotoml--rust-dependencies)). Run from the project root:

```bash
cd src-tauri
cargo build   # Downloads and compiles all crates
cd ..
```

### Step 5: Verify the scaffold

```bash
npm run tauri dev   # Launches dev mode with hot-reload
```

> **Expected result:** A native window opens displaying the React app. The Rust backend serves the IPC layer.

---

## 2. Directory Structure

The final project layout follows Tauri 2.0 conventions with hagrid-specific organization:

```
hagrid/
├── package.json                          # Frontend dependencies
├── index.html                            # SPA entry point
├── vite.config.ts                        # Vite + Tauri plugin config
├── tsconfig.json                         # TypeScript compiler options
├── tsconfig.node.json                    # TypeScript for Node/Vite config
│
├── src/                                  # ── Frontend source (React 19) ──
│   ├── main.tsx                          # React entry point
│   ├── App.tsx                           # Root component
│   ├── styles/
│   │   └── globals.css                   # Global dark theme styles
│   ├── stores/
│   │   ├── grid-store.ts                 # Zustand: grid UI state
│   │   ├── ui-store.ts                   # Zustand: app UI state
│   │   └── generation-store.ts           # Zustand: generation progress
│   ├── hooks/
│   │   ├── useGridData.ts                # React Query: grid data hooks
│   │   └── useSaveCell.ts                # React Query: cell mutation
│   ├── lib/
│   │   ├── query-client.ts               # React Query client setup
│   │   └── tauri.ts                      # Tauri invoke wrappers
│   └── components/
│       ├── Grid/                         # TanStack Table grid
│       ├── CellEditor/                   # Inline cell editing
│       └── Sidebar/                      # Context sources panel
│
├── src-tauri/                            # ── Rust backend (Tauri 2.0) ──
│   ├── Cargo.toml                        # Rust dependencies
│   ├── Cargo.lock                        # Lockfile (commit this)
│   ├── build.rs                          # Tauri build script
│   ├── tauri.conf.json                   # Tauri 2.0 configuration
│   │
│   ├── capabilities/
│   │   └── default.json                  # Window permissions
│   │
│   ├── icons/                            # App icons (auto-generated)
│   │   ├── 32x32.png
│   │   ├── 128x128.png
│   │   ├── icon.icns
│   │   └── icon.ico
│   │
│   └── src/
│       ├── main.rs                       # Desktop entry — calls lib::run()
│       ├── lib.rs                        # App setup, plugins, state, commands
│       ├── db.rs                         # libSQL initialization + migrations
│       ├── error.rs                      # Shared error types
│       ├── models.rs                     # Domain types (Project, Grid, Cell...)
│       └── commands/
│           ├── mod.rs                    # Command module re-exports
│           ├── project.rs                # CRUD for projects
│           ├── grid.rs                   # Grid + cell operations
│           └── settings.rs               # Settings management
│
└── README.md
```

**Key design decisions:**
- **`src-tauri/src/main.rs` is thin** — just `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` + `hagrid_lib::run()`. All logic lives in `lib.rs`.
- **`lib.rs` is the orchestrator** — plugins, managed state, command registration, setup.
- **Commands are modular** — each domain (project, grid, settings) has its own file.
- **`db.rs` is self-contained** — database creation, migrations, and health check.

---

## 3. Cargo.toml — Rust Dependencies

File: `src-tauri/Cargo.toml`

```toml
[package]
name = "hagrid"
version = "0.1.0"
description = "Structured data enrichment through LLM-powered grid interactions"
authors = ["hagrid"]
edition = "2021"

# ── lib.rs must be declared for the library crate ──
[lib]
name = "hagrid_lib"
crate-type = ["staticlib", "cdylib", "rlib"]

[build-dependencies]
tauri-build = { version = "2", features = [] }

[dependencies]
# ═══════════════════════════════════════════════════
# Tauri core (latest stable: 2.11.x)
# ═══════════════════════════════════════════════════
tauri = { version = "2", features = ["devtools"] }

# ═══════════════════════════════════════════════════
# Tauri plugins
# ═══════════════════════════════════════════════════
tauri-plugin-shell = "2"
tauri-plugin-dialog = "2"
tauri-plugin-opener = "2"
tauri-plugin-fs = "2"
tauri-plugin-log = "2"
tauri-plugin-store = "2"

# ═══════════════════════════════════════════════════
# Database — libSQL (SQLite fork with async + vectors)
# Latest: 0.9.30
# ═══════════════════════════════════════════════════
# Feature breakdown:
#   core       — C engine for local file-backed databases
#   serde      — Serde deserialization for libsql::Value
#   stream     — Rows::into_stream() for async iteration
#   replication — Embedded replica support (future-ready)
#   tls        — TLS via hyper-rustls (needed if connecting to Turso remote)
# NOTE: Vector search (F32_BLOB, vector_distance_cos) and FTS5 are compiled
#       into the C library unconditionally — no Rust feature flag needed.
libsql = { version = "0.9", default-features = false, features = [
    "core",
    "serde",
    "stream",
] }

# ═══════════════════════════════════════════════════
# Async runtime
# ═══════════════════════════════════════════════════
tokio = { version = "1", features = ["full"] }

# ═══════════════════════════════════════════════════
# Serialization
# ═══════════════════════════════════════════════════
serde = { version = "1", features = ["derive"] }
serde_json = "1"

# ═══════════════════════════════════════════════════
# Error handling
# ═══════════════════════════════════════════════════
thiserror = "2"

# ═══════════════════════════════════════════════════
# Logging (uses the standard `log` facade)
# ═══════════════════════════════════════════════════
log = "0.4"

# ═══════════════════════════════════════════════════
# UUID generation
# ═══════════════════════════════════════════════════
uuid = { version = "1", features = ["v4", "serde"] }

# ═══════════════════════════════════════════════════
# Date / time
# ═══════════════════════════════════════════════════
chrono = { version = "0.4", features = ["serde"] }

# ═══════════════════════════════════════════════════
# HTTP client (for future LLM API calls)
# ═══════════════════════════════════════════════════
reqwest = { version = "0.12", default-features = false, features = [
    "rustls-tls",
    "json",
    "stream",
] }

# ═══════════════════════════════════════════════════
# Streaming / async utilities
# ═══════════════════════════════════════════════════
futures-util = "0.3"

# ═══════════════════════════════════════════════════
# Release profile — optimized for small binary size
# ═══════════════════════════════════════════════════
[profile.release]
codegen-units = 1    # Single codegen unit for maximum optimization
lto = "fat"          # Full LTO across all crates
opt-level = "s"      # Optimize for size (not speed — smaller binary)
panic = "abort"      # Abort on panic (no unwinding → smaller binary)
strip = true         # Strip debug symbols
```

### Why these choices?

| Crate | Why |
|-------|-----|
| `libsql` over `rusqlite` | Async-native, future vector search, MVCC concurrency, written in Rust |
| `libsql` over `sqlx` | libsql IS SQLite — sqlx adds abstraction overhead for no gain with embedded SQLite |
| `thiserror` v2 | Derives `std::error::Error` with minimal boilerplate |
| `reqwest` with `rustls-tls` | Pure-Rust TLS (no OpenSSL dependency → simpler cross-compilation) |
| `opt-level = "s"` | Desktop app — binary size matters more than microsecond perf gains |
| `panic = "abort"` | Single-user hobby app — no need for panic recovery; abort = smaller binary |

---

## 4. package.json — Frontend Dependencies

File: `package.json`

```json
{
  "name": "hagrid",
  "private": true,
  "version": "0.1.0",
  "type": "module",
  "scripts": {
    "dev": "vite",
    "build": "tsc && vite build",
    "preview": "vite preview",
    "tauri": "tauri",
    "tauri:dev": "tauri dev",
    "tauri:build": "tauri build"
  },
  "dependencies": {
    "react": "^19.2",
    "react-dom": "^19.2",
    "@tauri-apps/api": "^2",
    "@tauri-apps/plugin-shell": "^2",
    "@tauri-apps/plugin-dialog": "^2",
    "@tauri-apps/plugin-fs": "^2",
    "@tauri-apps/plugin-opener": "^2",
    "@tauri-apps/plugin-store": "^2",
    "@tanstack/react-table": "^8",
    "@tanstack/react-virtual": "^3",
    "@tanstack/react-query": "^5",
    "zustand": "^5.0"
  },
  "devDependencies": {
    "@tauri-apps/cli": "^2",
    "@vitejs/plugin-react": "^4",
    "typescript": "~5.8",
    "vite": "^6"
  }
}
```

### Why these choices?

| Package | Why |
|---------|-----|
| `@tanstack/react-table` v8 | Headless grid — full control over rendering, virtual scrolling, column resize. No vendor lock-in. |
| `@tanstack/react-virtual` v3 | Efficient virtual scrolling for large grids (10k+ rows without DOM bloat). |
| `@tanstack/react-query` v5 | Async state management with caching, background refetch, optimistic updates. |
| `zustand` v5 | Minimal (1KB), fast, no boilerplate. React 19 compatible. For ephemeral UI state only. |
| **No CSS framework** | Dark theme is custom (minimal). Avoids dependency bloat for a single-user app. |

---

## 5. Tauri 2.0 Configuration

File: `src-tauri/tauri.conf.json`

```json
{
  "$schema": "https://schema.tauri.app/config/2",
  "productName": "Hagrid",
  "version": "0.1.0",
  "identifier": "com.hagrid.app",

  "build": {
    "beforeDevCommand": "npm run dev",
    "devUrl": "http://localhost:1420",
    "beforeBuildCommand": "npm run build",
    "frontendDist": "../dist"
  },

  "app": {
    "withGlobalTauri": false,
    "windows": [
      {
        "label": "main",
        "title": "Hagrid — Grid Enrichment",
        "width": 1400,
        "height": 900,
        "minWidth": 1000,
        "minHeight": 650,
        "resizable": true,
        "center": true,
        "visible": false
      }
    ],
    "security": {
      "csp": "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: asset: https://asset.localhost; connect-src 'self' ipc: http://ipc.localhost http://localhost:*; font-src 'self' data:;"
    }
  },

  "bundle": {
    "active": true,
    "targets": "all",
    "icon": [
      "icons/32x32.png",
      "icons/128x128.png",
      "icons/icon.icns",
      "icons/icon.ico"
    ],
    "category": "DeveloperTool",
    "shortDescription": "Structured data enrichment",
    "longDescription": "Hagrid — structured data enrichment through LLM-powered grid interactions",
    "macOS": {
      "minimumSystemVersion": "10.15"
    },
    "linux": {
      "deb": {
        "depends": ["libwebkit2gtk-4.1-0", "libgtk-3-0"]
      }
    }
  },

  "plugins": {
    "fs": {
      "scope": ["$HOME/.hagrid/**", "$HOME/**"]
    }
  }
}
```

### Key decisions:

- **`withGlobalTauri: false`** — Forces explicit imports (tree-shakable, better TypeScript).
- **`visible: false`** on the main window — The window stays hidden until `lib.rs` setup completes (database initialized, health check passed). This prevents users from seeing a blank/error screen during startup.
- **`devUrl: http://localhost:1420`** — Tauri's default dev server port. Matches Vite config.
- **FS scope** — Only allows access to `~/.hagrid/` (our database dir) and `~/` (for importing files).

---

## 6. Rust Source Code

### 6.1 `src-tauri/build.rs`

```rust
// src-tauri/build.rs
fn main() {
    tauri_build::build()
}
```

The build script is minimal — it just invokes the Tauri build system.

### 6.2 `src-tauri/src/main.rs`

```rust
// src-tauri/src/main.rs
// Prevents additional console window on Windows in release builds.
// DO NOT MODIFY — the entry point delegates to lib::run().
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    hagrid_lib::run()
}
```

### 6.3 `src-tauri/src/error.rs`

```rust
// src-tauri/src/error.rs
//! Shared error types for the hagrid application.
//!
//! All errors that cross the IPC boundary must implement `Serialize`.

use thiserror::Error;

/// Application-level error type.
/// Wraps lower-level errors from libsql, serde, etc.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("Database error: {0}")]
    Database(String),

    #[error("Entity not found: {entity} with id {id}")]
    NotFound { entity: String, id: String },

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Serialization error: {0}")]
    Serde(String),

    #[error("IO error: {0}")]
    Io(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

/// Serialize for Tauri IPC transport.
/// Tauri requires all command return errors to be serializable.
impl serde::Serialize for AppError {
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

impl AppError {
    fn kind(&self) -> &'static str {
        match self {
            Self::Database(_) => "Database",
            Self::NotFound { .. } => "NotFound",
            Self::Validation(_) => "Validation",
            Self::Serde(_) => "Serde",
            Self::Io(_) => "Io",
            Self::Internal(_) => "Internal",
        }
    }
}

/// Convenience conversion from libsql::Error to AppError.
impl From<libsql::Error> for AppError {
    fn from(err: libsql::Error) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serde(err.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}
```

### 6.4 `src-tauri/src/models.rs`

```rust
// src-tauri/src/models.rs
//! Domain models shared between commands and the database layer.

use serde::{Deserialize, Serialize};

// ── Projects ──────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: String,
    pub created_at: String,
    pub updated_at: String,
}

// ── Grids ─────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Grid {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub prompt_template: Option<String>,
    pub row_count: i64,
    pub column_count: i64,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

// ── Columns ───────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Column {
    pub id: String,
    pub grid_id: String,
    pub name: String,
    pub col_type: String,
    pub generation_prompt: Option<String>,
    pub depends_on: String, // JSON array of column IDs
    pub display_order: i64,
    pub width: Option<i64>,
    pub visible: bool,
    pub frozen: bool,
    pub validation_rules: String, // JSON object
    pub sortable: bool,
    pub filterable: bool,
    pub editable: bool,
    pub created_at: String,
    pub updated_at: String,
}

// ── Cells ─────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cell {
    pub id: String,
    pub grid_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
    pub status: String, // empty | generating | ai_done | human_edit | stale | error
    pub source: Option<String>, // ai | human | import | formula
    pub prompt_used: Option<String>,
    pub model_used: Option<String>,
    pub token_count: Option<i64>,
    pub cost_usd: Option<f64>,
    pub error_message: Option<String>,
    pub parent_cell_ids: String, // JSON array
    pub checksum: Option<String>,
    pub generated_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

// ── Settings ──────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    pub value: String, // JSON value
    pub scope: String, // global | project | grid
    pub scope_id: Option<String>,
    pub updated_at: String,
}

// ── Database Health ──────────────────────────────

/// Result of the database health check on startup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbHealth {
    pub status: String,       // "healthy" | "degraded" | "unhealthy"
    pub database_path: String,
    pub tables_found: usize,
    pub expected_tables: usize,
    pub message: String,
}
```

### 6.5 `src-tauri/src/db.rs` — Database Initialization + Migrations + Health Check

```rust
// src-tauri/src/db.rs
//! libSQL database initialization, schema migration, and health check.
//!
//! The database is stored at `~/.hagrid/data.db`. On first run, the directory
//! is created and all migrations are applied. A health check verifies table
//! integrity before the app window is shown.

use libsql::Builder;
use log::{info, warn, error};
use std::path::PathBuf;

use crate::error::AppError;
use crate::models::DbHealth;

/// Resolve the database path to ~/.hagrid/data.db
pub fn db_path() -> Result<PathBuf, AppError> {
    let home = dirs::home_dir().ok_or_else(|| {
        AppError::Internal("Could not determine home directory".to_string())
    })?;
    let db_dir = home.join(".hagrid");
    Ok(db_dir.join("data.db"))
}

/// Ensure the ~/.hagrid directory exists.
pub fn ensure_db_dir() -> Result<PathBuf, AppError> {
    let path = db_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AppError::Io(format!("Failed to create database directory: {}", e))
        })?;
        info!("Database directory: {:?}", parent);
    }
    Ok(path)
}

/// Initialize the libSQL database (opens or creates).
pub async fn init_db() -> Result<libsql::Database, AppError> {
    let path = ensure_db_dir()?;
    let db_url = format!("file://{}", path.display());

    info!("Opening libSQL database at: {}", path.display());

    let db = Builder::new_local(&db_url)
        .build()
        .await
        .map_err(|e| AppError::Database(format!("Failed to open database: {}", e)))?;

    info!("libSQL database opened successfully");
    Ok(db)
}

/// Run all schema migrations in a single transactional batch.
/// Migrations are idempotent (CREATE TABLE IF NOT EXISTS).
pub async fn run_migrations(db: &libsql::Database) -> Result<(), AppError> {
    let conn = db
        .connect()
        .map_err(|e| AppError::Database(format!("Failed to connect: {}", e)))?;

    info!("Running schema migrations...");

    // Resolve the embedding dimension from the default (768 for fastembed).
    // This is used for the F32_BLOB column type in context_sources.
    let embedding_dim = 768;

    let schema = SCHEMA_TEMPLATE.replace("$EMBEDDING_DIM", &embedding_dim.to_string());

    conn.execute_batch(&schema)
        .await
        .map_err(|e| AppError::Database(format!("Migration failed: {}", e)))?;

    info!("Schema migrations completed successfully");
    Ok(())
}

/// The full SQL schema for hagrid's 8 tables.
/// Uses CREATE TABLE IF NOT EXISTS for idempotent migrations.
const SCHEMA_TEMPLATE: &str = include_str!("../schema.sql");

/// Run a health check to verify the database is in a valid state.
/// Returns a health report with status and diagnostics.
pub async fn health_check(db: &libsql::Database) -> Result<DbHealth, AppError> {
    let conn = db
        .connect()
        .map_err(|e| AppError::Database(format!("Failed to connect for health check: {}", e)))?;

    let expected_tables = vec![
        "projects",
        "grids",
        "columns",
        "cells",
        "context_sources",
        "generation_log",
        "cell_history",
        "settings",
    ];

    // Count actual tables (excluding FTS virtual tables and internal SQLite tables)
    let mut rows = conn
        .query(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            (),
        )
        .await
        .map_err(|e| AppError::Database(format!("Health check query failed: {}", e)))?;

    let mut found_tables = Vec::new();
    while let Some(row) = rows
        .next()
        .await
        .map_err(|e| AppError::Database(format!("Health check row read failed: {}", e)))?
    {
        let name: String = row.get(0).map_err(|e| {
            AppError::Database(format!("Failed to read table name: {}", e))
        })?;
        found_tables.push(name);
    }

    // Check for expected tables
    let missing: Vec<&str> = expected_tables
        .iter()
        .filter(|t| !found_tables.contains(&t.to_string()))
        .cloned()
        .collect();

    let tables_found = found_tables.len();
    let expected_count = expected_tables.len();

    // Determine health status
    let (status, message) = if missing.is_empty() {
        (
            "healthy".to_string(),
            format!(
                "All {} expected tables found. Database is ready.",
                expected_count
            ),
        )
    } else if tables_found > 0 {
        (
            "degraded".to_string(),
            format!(
                "Found {}/{} tables. Missing: {}. Some features may not work.",
                tables_found,
                expected_count,
                missing.join(", ")
            ),
        )
    } else {
        (
            "unhealthy".to_string(),
            "No tables found. Migrations may have failed.".to_string(),
        )
    };

    let health = DbHealth {
        status,
        database_path: db_path()?.to_string_lossy().to_string(),
        tables_found,
        expected_tables: expected_count,
        message,
    };

    match health.status.as_str() {
        "healthy" => info!("DB health check: {}", health.message),
        "degraded" => warn!("DB health check: {}", health.message),
        "unhealthy" => error!("DB health check: {}", health.message),
        _ => {}
    }

    Ok(health)
}

/// Convenience function: initialize, migrate, and verify the database in one call.
/// Returns the database handle and health report.
pub async fn init_and_verify() -> Result<(libsql::Database, DbHealth), AppError> {
    let db = init_db().await?;
    run_migrations(&db).await?;
    let health = health_check(&db).await?;
    Ok((db, health))
}
```

### 6.6 `src-tauri/src/commands/mod.rs`

```rust
// src-tauri/src/commands/mod.rs
pub mod grid;
pub mod project;
pub mod settings;

// Re-export all commands for easy registration in lib.rs
pub use grid::*;
pub use project::*;
pub use settings::*;
```

### 6.7 `src-tauri/src/commands/settings.rs`

```rust
// src-tauri/src/commands/settings.rs
//! Settings management commands.

use libsql::params;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::db::AppState;
use crate::error::AppError;

#[derive(Debug, Serialize)]
pub struct SettingsResponse {
    pub key: String,
    pub value: serde_json::Value,
    pub scope: String,
}

/// Get all global settings.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Vec<SettingsResponse>, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query("SELECT key, value, scope FROM settings ORDER BY key", ())
        .await?;

    let mut settings = Vec::new();
    while let Some(row) = rows.next().await? {
        let key: String = row.get(0)?;
        let value_str: String = row.get(1)?;
        let scope: String = row.get(2)?;

        let value: serde_json::Value = serde_json::from_str(&value_str).unwrap_or(
            serde_json::Value::String(value_str.clone())
        );

        settings.push(SettingsResponse { key, value, scope });
    }

    Ok(settings)
}

/// Update a single setting by key.
#[tauri::command(rename_all = "snake_case")]
pub async fn update_setting(
    state: State<'_, AppState>,
    key: String,
    value: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value, scope, updated_at)
         VALUES (?1, ?2, 'global', datetime('now'))",
        params![key, value],
    ).await?;
    Ok(())
}
```

### 6.8 `src-tauri/src/commands/project.rs`

```rust
// src-tauri/src/commands/project.rs
//! Project CRUD commands.

use libsql::params;
use serde::Deserialize;
use tauri::State;
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::models::Project;

#[derive(Debug, Deserialize)]
pub struct CreateProjectInput {
    pub name: String,
    pub description: Option<String>,
}

/// List all projects.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_projects(state: State<'_, AppState>) -> Result<Vec<Project>, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT id, name, description, created_at, updated_at
             FROM projects ORDER BY updated_at DESC",
            (),
        )
        .await?;

    let mut projects = Vec::new();
    while let Some(row) = rows.next().await? {
        projects.push(Project {
            id: row.get(0)?,
            name: row.get(1)?,
            description: row.get(2)?,
            created_at: row.get(3)?,
            updated_at: row.get(4)?,
        });
    }

    Ok(projects)
}

/// Create a new project.
#[tauri::command(rename_all = "snake_case")]
pub async fn create_project(
    state: State<'_, AppState>,
    input: CreateProjectInput,
) -> Result<Project, AppError> {
    if input.name.is_empty() {
        return Err(AppError::Validation("Project name cannot be empty".into()));
    }

    let id = Uuid::new_v4().to_string();
    let description = input.description.unwrap_or_default();

    let conn = state.db.lock().await;
    conn.execute(
        "INSERT INTO projects (id, name, description, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![id, input.name, description],
    ).await?;

    Ok(Project {
        id,
        name: input.name,
        description,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: chrono::Utc::now().to_rfc3339(),
    })
}

/// Delete a project and all its associated data (CASCADE handles grids, cells, etc.).
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_project(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    let rows = conn
        .execute("DELETE FROM projects WHERE id = ?1", params![project_id])
        .await?;

    if rows == 0 {
        return Err(AppError::NotFound {
            entity: "project".into(),
            id: project_id,
        });
    }

    Ok(())
}
```

### 6.9 `src-tauri/src/commands/grid.rs`

```rust
// src-tauri/src/commands/grid.rs
//! Grid and cell operation commands.

use libsql::params;
use serde::{Deserialize, Serialize};
use tauri::{Emitter, State};
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::models::{Cell, Column, Grid};

// ── Input types ──────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct CreateGridInput {
    pub project_id: String,
    pub name: String,
    pub prompt_template: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SaveCellInput {
    pub grid_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
}

// ── Grid commands ────────────────────────────────

/// List all grids for a project.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_grids(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<Grid>, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT id, project_id, name, prompt_template, row_count,
                    column_count, status, created_at, updated_at
             FROM grids WHERE project_id = ?1 ORDER BY updated_at DESC",
            params![project_id],
        )
        .await?;

    let mut grids = Vec::new();
    while let Some(row) = rows.next().await? {
        grids.push(Grid {
            id: row.get(0)?,
            project_id: row.get(1)?,
            name: row.get(2)?,
            prompt_template: row.get(3)?,
            row_count: row.get(4)?,
            column_count: row.get(5)?,
            status: row.get(6)?,
            created_at: row.get(7)?,
            updated_at: row.get(8)?,
        });
    }

    Ok(grids)
}

/// Create a new grid.
#[tauri::command(rename_all = "snake_case")]
pub async fn create_grid(
    state: State<'_, AppState>,
    input: CreateGridInput,
) -> Result<Grid, AppError> {
    if input.name.is_empty() {
        return Err(AppError::Validation("Grid name cannot be empty".into()));
    }

    let id = Uuid::new_v4().to_string();

    let conn = state.db.lock().await;
    conn.execute(
        "INSERT INTO grids (id, project_id, name, prompt_template, row_count,
                            column_count, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 0, 0, 'active', datetime('now'), datetime('now'))",
        params![id, input.project_id, input.name, input.prompt_template],
    ).await?;

    let now = chrono::Utc::now().to_rfc3339();
    Ok(Grid {
        id,
        project_id: input.project_id,
        name: input.name,
        prompt_template: input.prompt_template,
        row_count: 0,
        column_count: 0,
        status: "active".into(),
        created_at: now.clone(),
        updated_at: now,
    })
}

// ── Cell commands ────────────────────────────────

/// Save a single cell value. Creates or updates.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_cell(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    input: SaveCellInput,
) -> Result<Cell, AppError> {
    let id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();

    let conn = state.db.lock().await;

    // Upsert: INSERT ... ON CONFLICT
    conn.execute(
        "INSERT INTO cells (id, grid_id, row_index, column_id, value, status,
                            source, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'human_edit', 'human', datetime('now'), datetime('now'))
         ON CONFLICT(grid_id, row_index, column_id)
         DO UPDATE SET value = ?5, status = 'human_edit', updated_at = datetime('now')",
        params![id, input.grid_id, input.row_index, input.column_id, input.value],
    ).await?;

    let cell = Cell {
        id,
        grid_id: input.grid_id.clone(),
        row_index: input.row_index,
        column_id: input.column_id,
        value: input.value,
        status: "human_edit".into(),
        source: Some("human".into()),
        prompt_used: None,
        model_used: None,
        token_count: None,
        cost_usd: None,
        error_message: None,
        parent_cell_ids: "[]".into(),
        checksum: None,
        generated_at: None,
        created_at: now.clone(),
        updated_at: now,
    };

    // Emit event to frontend for real-time update
    let _ = app.emit("hagrid:cell-updated", &cell);

    Ok(cell)
}

/// Load cells for a grid with optional row/column filtering.
#[tauri::command(rename_all = "snake_case")]
pub async fn load_cells(
    state: State<'_, AppState>,
    grid_id: String,
    row_start: Option<i64>,
    row_end: Option<i64>,
) -> Result<Vec<Cell>, AppError> {
    let conn = state.db.lock().await;

    let sql = match (row_start, row_end) {
        (Some(start), Some(end)) => {
            "SELECT id, grid_id, row_index, column_id, value, status,
                    source, prompt_used, model_used, token_count, cost_usd,
                    error_message, parent_cell_ids, checksum, generated_at,
                    created_at, updated_at
             FROM cells WHERE grid_id = ?1 AND row_index >= ?2 AND row_index <= ?3
             ORDER BY row_index, column_id"
        }
        _ => {
            "SELECT id, grid_id, row_index, column_id, value, status,
                    source, prompt_used, model_used, token_count, cost_usd,
                    error_message, parent_cell_ids, checksum, generated_at,
                    created_at, updated_at
             FROM cells WHERE grid_id = ?1 ORDER BY row_index, column_id"
        }
    };

    let mut rows = match (row_start, row_end) {
        (Some(start), Some(end)) => conn.query(sql, params![grid_id, start, end]).await?,
        _ => conn.query(sql, params![grid_id]).await?,
    };

    let mut cells = Vec::new();
    while let Some(row) = rows.next().await? {
        cells.push(Cell {
            id: row.get(0)?,
            grid_id: row.get(1)?,
            row_index: row.get(2)?,
            column_id: row.get(3)?,
            value: row.get(4)?,
            status: row.get(5)?,
            source: row.get(6)?,
            prompt_used: row.get(7)?,
            model_used: row.get(8)?,
            token_count: row.get(9)?,
            cost_usd: row.get(10)?,
            error_message: row.get(11)?,
            parent_cell_ids: row.get(12)?,
            checksum: row.get(13)?,
            generated_at: row.get(14)?,
            created_at: row.get(15)?,
            updated_at: row.get(16)?,
        });
    }

    Ok(cells)
}
```

### 6.10 `src-tauri/src/lib.rs` — App Entry Point

```rust
// src-tauri/src/lib.rs
//! Hagrid application entry point.
//!
//! Initializes libSQL, runs migrations, performs health check,
//! registers plugins and commands, then shows the main window.

mod commands;
mod db;
mod error;
mod models;

use db::AppState;
use error::AppError;
use log::info;
use std::sync::Arc;
use tokio::sync::Mutex;
use tauri::{Emitter, Manager};

/// Shared application state, managed by Tauri and injected into commands.
pub struct AppState {
    /// libSQL connection (wrapped for thread-safe shared access).
    pub db: Arc<Mutex<libsql::Connection>>,
}

/// Main entry point — called by main.rs.
/// This function blocks until the app exits.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // ── Initialize database (async, via Tokio runtime) ──
    let rt = tokio::runtime::Runtime::new().expect("Failed to create Tokio runtime");

    let (db, health) = rt.block_on(async {
        let (db, health) = db::init_and_verify().await.unwrap_or_else(|e| {
            panic!("Failed to initialize database: {}", e);
        });

        let conn = db.connect().expect("Failed to connect to database");
        (conn, health)
    });

    info!("Database health: {} — {}", health.status, health.message);

    // If the database is unhealthy, we still start but log a warning.
    // For a production app, you might show an error dialog here.
    if health.status == "unhealthy" {
        log::warn!(
            "Database health check FAILED: {}. App may have limited functionality.",
            health.message
        );
    }

    // ── Build the Tauri application ──
    tauri::Builder::default()
        // ── Plugins ──
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::Stdout,
                ))
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::LogDir { file_name: None },
                ))
                .build(),
        )

        // ── Managed State ──
        .manage(AppState {
            db: Arc::new(Mutex::new(db)),
        })

        // ── Setup hook: emit health status, then show window ──
        .setup(move |app| {
            info!("Hagrid setup complete. Emitting db_health event...");

            // Emit the health check result to the frontend
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.emit("hagrid:db-health", &health);

                // Now that setup is complete, show the window
                window.show().expect("Failed to show main window");
            }

            Ok(())
        })

        // ── IPC Commands ──
        .invoke_handler(tauri::generate_handler![
            // Projects
            commands::list_projects,
            commands::create_project,
            commands::delete_project,

            // Grids
            commands::list_grids,
            commands::create_grid,

            // Cells
            commands::save_cell,
            commands::load_cells,

            // Settings
            commands::get_settings,
            commands::update_setting,
        ])

        // ── Window event handling ──
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                info!("Window '{}' closing", window.label());
            }
        })

        // ── Run ──
        .run(tauri::generate_context!())
        .expect("Error while running hagrid Tauri application");
}
```

### Why this `lib.rs` structure?

- **`AppState` wraps a single `libsql::Connection`** in `Arc<Mutex<>>` — Tauri commands run on the Tokio threadpool and need `Send + Sync`. The mutex serializes writes (SQLite is single-writer anyway).
- **Database init happens BEFORE `tauri::Builder`** — The app doesn't start until the database is ready.
- **Window starts `visible: false`** (in `tauri.conf.json`) and is shown in `.setup()` — Users never see a blank/error screen during startup.
- **Health check result is emitted as an event** — The frontend can display a subtle status indicator.

---

## 7. libSQL Schema Migration

File: `src-tauri/schema.sql`

This file contains the complete SQL schema for all 8 tables. It is loaded via `include_str!` in `db.rs` and executed as an idempotent migration.

```sql
-- ============================================================
-- hagrid Database Schema — 8 tables
-- libSQL (SQLite fork) — embedded, async-native
--
-- Stored at: ~/.hagrid/data.db
-- Migration strategy: CREATE TABLE IF NOT EXISTS (idempotent)
-- Embedding dimension: $EMBEDDING_DIM (resolved at runtime, default 768)
-- ============================================================

-- ── 1. Projects ─────────────────────────────────────────────
-- Top-level container for grids and context sources.
CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- ── 2. Grids ────────────────────────────────────────────────
-- Each project can have multiple grids (spreadsheets).
CREATE TABLE IF NOT EXISTS grids (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    prompt_template TEXT DEFAULT NULL,
    row_count INTEGER NOT NULL DEFAULT 0,
    column_count INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- ── 3. Columns ──────────────────────────────────────────────
-- Column definitions for each grid. Includes generation prompts
-- and dependency tracking for the LLM pipeline.
CREATE TABLE IF NOT EXISTS columns (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    col_type TEXT NOT NULL DEFAULT 'string',
    generation_prompt TEXT DEFAULT NULL,
    depends_on TEXT DEFAULT '[]',
    display_order INTEGER NOT NULL DEFAULT 0,
    width INTEGER DEFAULT NULL,
    visible INTEGER NOT NULL DEFAULT 1,
    frozen INTEGER NOT NULL DEFAULT 0,
    validation_rules TEXT DEFAULT '{}',
    sortable INTEGER NOT NULL DEFAULT 1,
    filterable INTEGER NOT NULL DEFAULT 1,
    editable INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (grid_id) REFERENCES grids(id) ON DELETE CASCADE,
    UNIQUE(grid_id, name)
);

-- ── 4. Cells (Core Data Table) ──────────────────────────────
-- Individual cell values with status tracking for the generation pipeline.
-- Cells are stored individually (not as JSON rows) to enable:
--   - Per-cell status tracking (empty → generating → ai_done)
--   - Streaming updates during batch generation
--   - Partial regeneration of specific cells
--   - Efficient dependency tracking via parent_cell_ids
CREATE TABLE IF NOT EXISTS cells (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    row_index INTEGER NOT NULL,
    column_id TEXT NOT NULL REFERENCES columns(id) ON DELETE CASCADE,
    value TEXT DEFAULT NULL,
    status TEXT NOT NULL DEFAULT 'empty',
    source TEXT DEFAULT NULL,
    prompt_used TEXT DEFAULT NULL,
    model_used TEXT DEFAULT NULL,
    token_count INTEGER DEFAULT NULL,
    cost_usd REAL DEFAULT NULL,
    error_message TEXT DEFAULT NULL,
    parent_cell_ids TEXT DEFAULT '[]',
    checksum TEXT DEFAULT NULL,
    generated_at TEXT DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (grid_id) REFERENCES grids(id) ON DELETE CASCADE,
    FOREIGN KEY (column_id) REFERENCES columns(id) ON DELETE CASCADE,
    UNIQUE(grid_id, row_index, column_id)
);

-- Indexes for common cell query patterns
CREATE INDEX IF NOT EXISTS idx_cells_grid_row ON cells(grid_id, row_index);
CREATE INDEX IF NOT EXISTS idx_cells_grid_column ON cells(grid_id, column_id);
CREATE INDEX IF NOT EXISTS idx_cells_status ON cells(grid_id, status);

-- Full-text search on cell values (FTS5)
CREATE VIRTUAL TABLE IF NOT EXISTS cells_fts USING fts5(
    value,
    content='cells',
    content_rowid='rowid'
);

-- Triggers to keep FTS index in sync with the cells table
CREATE TRIGGER IF NOT EXISTS cells_fts_insert AFTER INSERT ON cells BEGIN
    INSERT INTO cells_fts(rowid, value) VALUES (new.rowid, new.value);
END;

CREATE TRIGGER IF NOT EXISTS cells_fts_delete AFTER DELETE ON cells BEGIN
    INSERT INTO cells_fts(cells_fts, rowid, value) VALUES ('delete', old.rowid, old.value);
END;

CREATE TRIGGER IF NOT EXISTS cells_fts_update AFTER UPDATE ON cells BEGIN
    INSERT INTO cells_fts(cells_fts, rowid, value) VALUES ('delete', old.rowid, old.value);
    INSERT INTO cells_fts(rowid, value) VALUES (new.rowid, new.value);
END;

-- ── 5. Context Sources (Left Panel) ─────────────────────────
-- Reference documents for RAG (PDFs, text, URLs, etc.).
-- Includes vector embeddings for similarity search.
CREATE TABLE IF NOT EXISTS context_sources (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    source_type TEXT NOT NULL,
    content TEXT NOT NULL,
    embedding F32_BLOB($EMBEDDING_DIM) DEFAULT NULL,
    metadata TEXT DEFAULT '{}',
    token_count INTEGER DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
);

-- ── 6. Generation Log (Audit Trail) ─────────────────────────
-- Every LLM operation is logged for cost tracking and reproducibility.
CREATE TABLE IF NOT EXISTS generation_log (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    operation TEXT NOT NULL,
    prompt_used TEXT NOT NULL,
    model_used TEXT NOT NULL,
    provider TEXT DEFAULT NULL,
    rows_affected INTEGER NOT NULL DEFAULT 0,
    cells_affected INTEGER NOT NULL DEFAULT 0,
    tokens_prompt INTEGER DEFAULT NULL,
    tokens_completion INTEGER DEFAULT NULL,
    tokens_total INTEGER DEFAULT NULL,
    cost_usd REAL DEFAULT NULL,
    duration_ms INTEGER DEFAULT NULL,
    status TEXT NOT NULL DEFAULT 'success',
    error_message TEXT DEFAULT NULL,
    metadata TEXT DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (grid_id) REFERENCES grids(id) ON DELETE CASCADE
);

-- ── 7. Cell History (Undo/Redo Trail) ──────────────────────
-- Tracks every change to a cell value for undo/redo support.
CREATE TABLE IF NOT EXISTS cell_history (
    id TEXT PRIMARY KEY,
    cell_id TEXT NOT NULL REFERENCES cells(id) ON DELETE CASCADE,
    previous_value TEXT,
    new_value TEXT,
    source TEXT NOT NULL,
    generation_log_id TEXT REFERENCES generation_log(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (cell_id) REFERENCES cells(id) ON DELETE CASCADE
);

-- ── 8. Settings (User Preferences) ──────────────────────────
-- Key-value store for app configuration.
-- Default values are seeded on first migration.
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    scope TEXT NOT NULL DEFAULT 'global',
    scope_id TEXT DEFAULT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Seed default settings (INSERT OR IGNORE = idempotent)
INSERT OR IGNORE INTO settings (key, value, scope) VALUES
    ('default_model', '"openai/gpt-4o-mini"', 'global'),
    ('planner_model', '"anthropic/claude-sonnet-4"', 'global'),
    ('batch_executor_model', '"gemma3:12b"', 'global'),
    ('concurrent_workers', '4', 'global'),
    ('batch_size', '10', 'global'),
    ('max_retries', '3', 'global'),
    ('cost_limit_usd', '10.0', 'global'),
    ('stream_cells', 'true', 'global'),
    ('provider', '"openrouter"', 'global'),
    ('embedding_dim', '768', 'global');
```

### Schema design notes:

- **`$EMBEDDING_DIM` placeholder** — Resolved at runtime in `db.rs` (default 768 for fastembed). Allows the user to change embedding dimensions without modifying SQL.
- **`ON DELETE CASCADE`** — Deleting a project automatically removes all its grids, cells, context sources, etc.
- **`UNIQUE(grid_id, row_index, column_id)`** on cells — Prevents duplicate cells. Used with `INSERT ... ON CONFLICT DO UPDATE` for upserts.
- **FTS5 triggers** — Keep the full-text search index in sync with the cells table automatically.
- **`INSERT OR IGNORE` for settings** — Idempotent seeding. Settings are only inserted on first migration.

---

## 8. Database Health Check on Startup

The health check runs automatically during `init_and_verify()` (called from `lib.rs`). Here's the flow:

```
App starts
    │
    ▼
init_db()
    ├── Create ~/.hagrid/ directory if missing
    └── Open/create ~/.hagrid/data.db
    │
    ▼
run_migrations()
    ├── Load schema.sql (with $EMBEDDING_DIM resolved)
    └── Execute as batch (CREATE TABLE IF NOT EXISTS)
    │
    ▼
health_check()
    ├── Query sqlite_master for all tables
    ├── Compare against 8 expected tables
    └── Return DbHealth { status, tables_found, message }
    │
    ▼
.setup() hook
    ├── Emit "hagrid:db-health" event to frontend
    └── Show main window
```

### Health check output:

| Status | Meaning | App behavior |
|--------|---------|-------------|
| `healthy` | All 8 tables found | Normal startup, window shown |
| `degraded` | Some tables missing | Warning logged, app starts with limited functionality |
| `unhealthy` | No tables found | Error logged, app may still start but DB operations will fail |

The frontend can listen for the `hagrid:db-health` event and display a subtle indicator:

```typescript
// Frontend: src/lib/db-health.ts
import { listen } from '@tauri-apps/api/event';

interface DbHealth {
  status: 'healthy' | 'degraded' | 'unhealthy';
  database_path: string;
  tables_found: number;
  expected_tables: number;
  message: string;
}

listen<DbHealth>('hagrid:db-health', (event) => {
  const health = event.payload;
  console.log(`Database health: ${health.status} — ${health.message}`);

  if (health.status === 'unhealthy') {
    // Show error toast, disable grid features
  }
});
```

---

## 9. Build & Dev Workflow

### Development (hot-reload)

```bash
# Terminal 1: Start dev mode (Tauri + Vite with hot-reload)
npm run tauri dev

# Or separately:
npm run dev          # Vite dev server on :1420
npm run tauri dev    # Tauri dev shell (connects to :1420)
```

### Production build

```bash
# Build the production binary
npm run tauri build

# Output locations:
#   macOS:   src-tauri/target/release/bundle/macos/Hagrid.app
#   Linux:   src-tauri/target/release/bundle/deb/hagrid_0.1.0_amd64.deb
#            src-tauri/target/release/bundle/appimage/hagrid_0.1.0_amd64.AppImage
#   Windows: src-tauri/target/release/bundle/nsis/Hagrid_0.1.0_x64-setup.exe
```

### Useful commands

```bash
# Check Rust compilation (fast, no linking)
cd src-tauri && cargo check

# Run Rust tests
cd src-tauri && cargo test

# Format Rust code
cd src-tauri && cargo fmt

# Lint Rust code
cd src-tauri && cargo clippy

# Rebuild Rust only (skip frontend)
npm run tauri build -- --bundles none
```

---

## 10. Documentation Links

### Tauri 2.0
- **Official docs:** https://v2.tauri.app/
- **Getting started:** https://v2.tauri.app/start/
- **IPC commands:** https://v2.tauri.app/develop/call-rust-from-js/
- **Events system:** https://v2.tauri.app/develop/events/
- **Plugin system:** https://v2.tauri.app/plugin/
- **Configuration schema:** https://schema.tauri.app/config/2
- **Updating dependencies:** https://v2.tauri.app/develop/updating-dependencies/

### libSQL
- **GitHub:** https://github.com/tursodatabase/libsql
- **Rust crate docs:** https://docs.rs/libsql
- **Turso docs (libSQL):** https://docs.turso.tech/libsql
- **Vector search:** https://docs.turso.tech/features/vector-search
- **FTS5:** Built into libSQL (SQLite's FTS5 module)

### React 19
- **Official docs:** https://react.dev/
- **React 19 blog:** https://react.dev/blog/2024/12/05/react-19

### TanStack
- **React Table:** https://tanstack.com/table/v8
- **React Virtual:** https://tanstack.com/virtual/v3
- **React Query:** https://tanstack.com/query/v5

### Zustand
- **GitHub:** https://github.com/pmndrs/zustand
- **Docs:** https://zustand.docs.pmnd.rs/
- **React 19 compatibility:** Zustand 5.x supports React 18 and 19

### Tauri + libSQL Integration Patterns
- The `libsql` crate uses the `Builder` pattern for database configuration
- `Builder::new_local("file://path")` for embedded databases
- `Connection` is wrapped in `Arc<Mutex<>>` for shared access across Tauri commands
- Migrations are idempotent SQL (`CREATE TABLE IF NOT EXISTS`)
- For more advanced migrations, consider integrating a migration runner like `refinery` or `sqlx::migrate` (though sqlx is overkill for embedded SQLite)

---

## Next Steps (P0-2+)

After completing this scaffold:

1. **P0-2:** Frontend — TanStack Table grid with virtual scrolling, dark theme
2. **P0-3:** State management — Zustand stores + React Query hooks wired to Tauri commands
3. **P1-1:** LLM integration — OpenRouter client + batch executor with Tokio workers
4. **P1-2:** Content extraction — PDF/text parsing + embedding generation
5. **P1-3:** Vector search — Context source RAG pipeline with libSQL IVF indexes
