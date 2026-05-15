//! libSQL Database Module for Hagrid
//!
//! This module provides the core database interface for the Hagrid application:
//! an embeddable libSQL database with vector search and FTS5 full-text search.
//!
//! # Architecture
//!
//! - `Database` wraps a libSQL connection with schema management
//! - Schema migrations via version-tracked SQL files
//! - CRUD operations for all hagrid entities (projects, grids, columns, cells, context_sources)
//! - Vector search via F32_BLOB + IVF indexes + vector_distance_cos()
//! - Full-text search via FTS5 virtual tables with content sync triggers
//! - Transaction-based batch operations for cell saves
//! - Generation log for LLM interaction auditing
//!
//! # Usage
//!
//! ```rust,no_run
//! use libsql_queries::Database;
//!
//! #[tokio::main]
//! async fn main() -> anyhow::Result<()> {
//!     let db = Database::open("/path/to/hagrid.db").await?;
//!     let conn = db.connect().await?;
//!     
//!     // Search cells
//!     let results = db.search_cells(&conn, "machine learning", 10).await?;
//!     for result in results {
//!         println!("{:?}", result);
//!     }
//!     
//!     Ok(())
//! }
//! ```

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

// ============================================================================
// Data Types
// ============================================================================

/// A project in hagrid — top-level container for grids
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: Option<i64>,
    pub name: String,
    pub description: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

/// A grid within a project
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Grid {
    pub id: Option<i64>,
    pub project_id: i64,
    pub name: String,
    pub columns_json: String,       // JSON array of column definitions
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

/// A column definition for a grid
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnDef {
    pub id: Option<i64>,
    pub grid_id: i64,
    pub field: String,              // field name (slug)
    pub header: String,             // display header name
    pub col_type: String,           // 'text', 'number', 'select', 'llm'
    pub config_json: Option<String>, // column-specific config (JSON)
    pub position: i32,              // display order
    pub created_at: Option<String>,
}

/// A single cell value in a grid
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cell {
    pub id: Option<i64>,
    pub grid_id: i64,
    pub row_idx: i64,
    pub col_idx: i32,
    pub value: String,
    pub raw_value: Option<String>,   // unformatted/raw value
    pub updated_at: Option<String>,
}

/// A context source attached to a project or grid
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextSource {
    pub id: Option<i64>,
    pub project_id: Option<i64>,
    pub grid_id: Option<i64>,
    pub source_type: String,        // 'file', 'url', 'text', 'database'
    pub name: String,
    pub content: String,
    pub metadata_json: Option<String>,
    pub created_at: Option<String>,
}

/// An embedding vector for a cell value
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CellEmbedding {
    pub id: Option<i64>,
    pub cell_id: i64,
    pub embedding: Vec<u8>,         // raw f32 bytes
    pub model: String,
    pub created_at: Option<String>,
}

/// A generation log entry (LLM interaction audit trail)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerationLog {
    pub id: Option<i64>,
    pub project_id: i64,
    pub grid_id: Option<i64>,
    pub cell_id: Option<i64>,
    pub prompt: String,
    pub response: String,
    pub model: String,
    pub tokens_in: Option<i32>,
    pub tokens_out: Option<i32>,
    pub duration_ms: Option<i64>,
    pub created_at: Option<String>,
}

/// Result from a vector similarity search
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorSearchResult {
    pub cell_id: i64,
    pub grid_id: i64,
    pub row_idx: i64,
    pub col_idx: i32,
    pub value: String,
    pub distance: f64,
}

/// Result from a full-text search
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FtsSearchResult {
    pub cell_id: i64,
    pub grid_id: i64,
    pub row_idx: i64,
    pub col_idx: i32,
    pub value: String,
    pub rank: f64,
}

// ============================================================================
// Database Manager
// ============================================================================

/// The main database manager for Hagrid.
///
/// Wraps a libSQL connection and provides typed CRUD operations,
/// schema migration, vector search, and FTS5 search.
#[derive(Clone)]
pub struct Database {
    conn: libsql::Connection,
}

impl Database {
    /// Open or create a local libSQL database at the given path.
    ///
    /// Automatically runs pending schema migrations.
    pub async fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let db_path = path.as_ref().to_string_lossy().to_string();
        let db = libsql::Builder::new_local(&db_path)
            .build()
            .await
            .context("Failed to build libSQL database")?;

        let conn = db.connect().context("Failed to connect to database")?;

        let mut instance = Self { conn };
        instance.run_migrations().await?;

        Ok(instance)
    }

    /// Open an in-memory database (for testing).
    pub async fn open_in_memory() -> Result<Self> {
        let db = libsql::Builder::new_local(":memory:")
            .build()
            .await
            .context("Failed to build in-memory database")?;

        let conn = db.connect().context("Failed to connect")?;

        let mut instance = Self { conn };
        instance.run_migrations().await?;

        Ok(instance)
    }

    /// Return a reference to the underlying connection.
    pub fn connection(&self) -> &libsql::Connection {
        &self.conn
    }

    // ========================================================================
    // Schema Migrations
    // ========================================================================

    /// Run all pending schema migrations.
    async fn run_migrations(&mut self) -> Result<()> {
        // Create schema version table
        self.conn
            .execute(
                "CREATE TABLE IF NOT EXISTS _schema_version (
                    version INTEGER PRIMARY KEY,
                    name TEXT NOT NULL,
                    applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                )",
                (),
            )
            .await
            .context("Failed to create schema_version table")?;

        // Get current version
        let current_version: i64 = self
            .conn
            .query("SELECT COALESCE(MAX(version), 0) FROM _schema_version", ())
            .await?
            .next()
            .await?
            .map(|r| r.get::<i64>(0).unwrap_or(0))
            .unwrap_or(0);

        // Define migrations
        let migrations: Vec<(i64, &str, &str)> = vec![
            (
                1,
                "create_projects",
                "CREATE TABLE IF NOT EXISTS projects (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    description TEXT DEFAULT '',
                    created_at TEXT DEFAULT (datetime('now')),
                    updated_at TEXT DEFAULT (datetime('now'))
                );",
            ),
            (
                2,
                "create_grids",
                "CREATE TABLE IF NOT EXISTS grids (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                    name TEXT NOT NULL,
                    columns_json TEXT DEFAULT '[]',
                    created_at TEXT DEFAULT (datetime('now')),
                    updated_at TEXT DEFAULT (datetime('now'))
                );",
            ),
            (
                3,
                "create_columns",
                "CREATE TABLE IF NOT EXISTS columns_def (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    grid_id INTEGER NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
                    field TEXT NOT NULL,
                    header TEXT NOT NULL,
                    col_type TEXT NOT NULL DEFAULT 'text',
                    config_json TEXT,
                    position INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT DEFAULT (datetime('now'))
                );",
            ),
            (
                4,
                "create_cells",
                "CREATE TABLE IF NOT EXISTS cells (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    grid_id INTEGER NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
                    row_idx INTEGER NOT NULL,
                    col_idx INTEGER NOT NULL,
                    value TEXT NOT NULL DEFAULT '',
                    raw_value TEXT,
                    updated_at TEXT DEFAULT (datetime('now')),
                    UNIQUE(grid_id, row_idx, col_idx)
                );
                CREATE INDEX IF NOT EXISTS idx_cells_grid_row ON cells(grid_id, row_idx);
                CREATE INDEX IF NOT EXISTS idx_cells_grid_col ON cells(grid_id, col_idx);",
            ),
            (
                5,
                "create_context_sources",
                "CREATE TABLE IF NOT EXISTS context_sources (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    project_id INTEGER REFERENCES projects(id) ON DELETE CASCADE,
                    grid_id INTEGER REFERENCES grids(id) ON DELETE CASCADE,
                    source_type TEXT NOT NULL DEFAULT 'text',
                    name TEXT NOT NULL,
                    content TEXT NOT NULL DEFAULT '',
                    metadata_json TEXT,
                    created_at TEXT DEFAULT (datetime('now'))
                );
                CREATE INDEX IF NOT EXISTS idx_context_sources_project ON context_sources(project_id);
                CREATE INDEX IF NOT EXISTS idx_context_sources_grid ON context_sources(grid_id);",
            ),
            (
                6,
                "create_cell_embeddings",
                "CREATE TABLE IF NOT EXISTS cell_embeddings (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    cell_id INTEGER NOT NULL REFERENCES cells(id) ON DELETE CASCADE,
                    embedding BLOB NOT NULL,
                    model TEXT NOT NULL DEFAULT 'text-embedding-ada-002',
                    created_at TEXT DEFAULT (datetime('now')),
                    UNIQUE(cell_id, model)
                );
                CREATE INDEX IF NOT EXISTS idx_cell_embeddings_cell ON cell_embeddings(cell_id);",
            ),
            (
                7,
                "create_fts_index",
                "-- External content FTS5 table for cell values
                CREATE VIRTUAL TABLE IF NOT EXISTS cells_fts USING fts5(
                    value,
                    grid_id UNINDEXED,
                    content='cells',
                    content_rowid='id',
                    tokenize='porter unicode61'
                );

                -- Triggers to keep FTS index in sync
                CREATE TRIGGER IF NOT EXISTS cells_fts_ai AFTER INSERT ON cells BEGIN
                    INSERT INTO cells_fts(rowid, value, grid_id)
                    VALUES (new.id, new.value, new.grid_id);
                END;

                CREATE TRIGGER IF NOT EXISTS cells_fts_ad AFTER DELETE ON cells BEGIN
                    INSERT INTO cells_fts(cells_fts, rowid, value, grid_id)
                    VALUES ('delete', old.id, old.value, old.grid_id);
                END;

                CREATE TRIGGER IF NOT EXISTS cells_fts_au AFTER UPDATE ON cells BEGIN
                    INSERT INTO cells_fts(cells_fts, rowid, value, grid_id)
                    VALUES ('delete', old.id, old.value, old.grid_id);
                    INSERT INTO cells_fts(rowid, value, grid_id)
                    VALUES (new.id, new.value, new.grid_id);
                END;",
            ),
            (
                8,
                "create_vector_index",
                "-- IVF index for approximate nearest neighbor search on embeddings
                -- (index creation is idempotent via IF NOT EXISTS style)
                CREATE INDEX IF NOT EXISTS idx_cell_embeddings_ivf
                    ON cell_embeddings(libsql_vector_idx(embedding));",
            ),
            (
                9,
                "create_generation_log",
                "CREATE TABLE IF NOT EXISTS generation_logs (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                    grid_id INTEGER REFERENCES grids(id) ON DELETE SET NULL,
                    cell_id INTEGER REFERENCES cells(id) ON DELETE SET NULL,
                    prompt TEXT NOT NULL,
                    response TEXT NOT NULL,
                    model TEXT NOT NULL DEFAULT 'gpt-4o',
                    tokens_in INTEGER,
                    tokens_out INTEGER,
                    duration_ms INTEGER,
                    created_at TEXT DEFAULT (datetime('now'))
                );
                CREATE INDEX IF NOT EXISTS idx_gen_logs_project ON generation_logs(project_id);
                CREATE INDEX IF NOT EXISTS idx_gen_logs_created ON generation_logs(created_at);",
            ),
        ];

        // Apply pending migrations
        for (version, name, sql) in &migrations {
            if *version <= current_version {
                continue;
            }

            let tx = self
                .conn
                .transaction_with_behavior(libsql::TransactionBehavior::Immediate)
                .await
                .context("Failed to start migration transaction")?;

            // Split SQL into individual statements and execute each
            for statement in sql.split(';') {
                let trimmed = statement.trim();
                if !trimmed.is_empty() {
                    tx.execute(trimmed, ())
                        .await
                        .with_context(|| format!("Migration {} '{}' failed on: {}", version, name, trimmed))?;
                }
            }

            tx.execute(
                "INSERT INTO _schema_version (version, name) VALUES (?1, ?2)",
                libsql::params![version, name],
            )
            .await
            .context("Failed to record schema version")?;

            tx.commit()
                .await
                .context("Failed to commit migration")?;
        }

        Ok(())
    }

    // ========================================================================
    // Projects CRUD
    // ========================================================================

    /// Create a new project.
    pub async fn create_project(&self, name: &str, description: &str) -> Result<Project> {
        self.conn
            .execute(
                "INSERT INTO projects (name, description) VALUES (?1, ?2)",
                libsql::params![name, description],
            )
            .await
            .context("Failed to create project")?;

        let id = self.conn.last_insert_rowid();
        Ok(Project {
            id: Some(id),
            name: name.to_string(),
            description: description.to_string(),
            created_at: None,
            updated_at: None,
        })
    }

    /// Get a project by ID.
    pub async fn get_project(&self, id: i64) -> Result<Option<Project>> {
        let mut rows = self
            .conn
            .query(
                "SELECT id, name, description, created_at, updated_at FROM projects WHERE id = ?1",
                libsql::params![id],
            )
            .await?;

        if let Some(row) = rows.next().await? {
            Ok(Some(Project {
                id: Some(row.get(0)?),
                name: row.get(1)?,
                description: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            }))
        } else {
            Ok(None)
        }
    }

    /// List all projects.
    pub async fn list_projects(&self) -> Result<Vec<Project>> {
        let mut rows = self
            .conn
            .query(
                "SELECT id, name, description, created_at, updated_at FROM projects ORDER BY created_at DESC",
                (),
            )
            .await?;

        let mut projects = Vec::new();
        while let Some(row) = rows.next().await? {
            projects.push(Project {
                id: Some(row.get(0)?),
                name: row.get(1)?,
                description: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            });
        }
        Ok(projects)
    }

    /// Update a project.
    pub async fn update_project(&self, id: i64, name: &str, description: &str) -> Result<()> {
        self.conn
            .execute(
                "UPDATE projects SET name = ?1, description = ?2, updated_at = datetime('now') WHERE id = ?3",
                libsql::params![name, description, id],
            )
            .await?;
        Ok(())
    }

    /// Delete a project (cascades to grids, columns, cells, etc.).
    pub async fn delete_project(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM projects WHERE id = ?1", libsql::params![id])
            .await?;
        Ok(())
    }

    // ========================================================================
    // Grids CRUD
    // ========================================================================

    /// Create a new grid in a project.
    pub async fn create_grid(&self, project_id: i64, name: &str, columns_json: &str) -> Result<Grid> {
        self.conn
            .execute(
                "INSERT INTO grids (project_id, name, columns_json) VALUES (?1, ?2, ?3)",
                libsql::params![project_id, name, columns_json],
            )
            .await?;

        let id = self.conn.last_insert_rowid();
        Ok(Grid {
            id: Some(id),
            project_id,
            name: name.to_string(),
            columns_json: columns_json.to_string(),
            created_at: None,
            updated_at: None,
        })
    }

    /// Get grids for a project.
    pub async fn get_project_grids(&self, project_id: i64) -> Result<Vec<Grid>> {
        let mut rows = self
            .conn
            .query(
                "SELECT id, project_id, name, columns_json, created_at, updated_at
                 FROM grids WHERE project_id = ?1 ORDER BY created_at",
                libsql::params![project_id],
            )
            .await?;

        let mut grids = Vec::new();
        while let Some(row) = rows.next().await? {
            grids.push(Grid {
                id: Some(row.get(0)?),
                project_id: row.get(1)?,
                name: row.get(2)?,
                columns_json: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            });
        }
        Ok(grids)
    }

    /// Delete a grid.
    pub async fn delete_grid(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM grids WHERE id = ?1", libsql::params![id])
            .await?;
        Ok(())
    }

    // ========================================================================
    // Columns CRUD
    // ========================================================================

    /// Create a column definition.
    pub async fn create_column(
        &self,
        grid_id: i64,
        field: &str,
        header: &str,
        col_type: &str,
        config_json: Option<&str>,
        position: i32,
    ) -> Result<ColumnDef> {
        self.conn
            .execute(
                "INSERT INTO columns_def (grid_id, field, header, col_type, config_json, position)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                libsql::params![grid_id, field, header, col_type, config_json, position],
            )
            .await?;

        let id = self.conn.last_insert_rowid();
        Ok(ColumnDef {
            id: Some(id),
            grid_id,
            field: field.to_string(),
            header: header.to_string(),
            col_type: col_type.to_string(),
            config_json: config_json.map(|s| s.to_string()),
            position,
            created_at: None,
        })
    }

    /// Get columns for a grid.
    pub async fn get_grid_columns(&self, grid_id: i64) -> Result<Vec<ColumnDef>> {
        let mut rows = self
            .conn
            .query(
                "SELECT id, grid_id, field, header, col_type, config_json, position, created_at
                 FROM columns_def WHERE grid_id = ?1 ORDER BY position",
                libsql::params![grid_id],
            )
            .await?;

        let mut cols = Vec::new();
        while let Some(row) = rows.next().await? {
            cols.push(ColumnDef {
                id: Some(row.get(0)?),
                grid_id: row.get(1)?,
                field: row.get(2)?,
                header: row.get(3)?,
                col_type: row.get(4)?,
                config_json: row.get(5)?,
                position: row.get(6)?,
                created_at: row.get(7)?,
            });
        }
        Ok(cols)
    }

    // ========================================================================
    // Cells CRUD
    // ========================================================================

    /// Upsert a single cell value.
    pub async fn set_cell(
        &self,
        grid_id: i64,
        row_idx: i64,
        col_idx: i32,
        value: &str,
        raw_value: Option<&str>,
    ) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO cells (grid_id, row_idx, col_idx, value, raw_value, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))
                 ON CONFLICT(grid_id, row_idx, col_idx) DO UPDATE SET
                    value = excluded.value,
                    raw_value = excluded.raw_value,
                    updated_at = datetime('now')",
                libsql::params![grid_id, row_idx, col_idx, value, raw_value],
            )
            .await?;
        Ok(())
    }

    /// Get cells for a grid (all rows, all columns).
    pub async fn get_grid_cells(&self, grid_id: i64) -> Result<Vec<Cell>> {
        let mut rows = self
            .conn
            .query(
                "SELECT id, grid_id, row_idx, col_idx, value, raw_value, updated_at
                 FROM cells WHERE grid_id = ?1 ORDER BY row_idx, col_idx",
                libsql::params![grid_id],
            )
            .await?;

        let mut cells = Vec::new();
        while let Some(row) = rows.next().await? {
            cells.push(Cell {
                id: Some(row.get(0)?),
                grid_id: row.get(1)?,
                row_idx: row.get(2)?,
                col_idx: row.get(3)?,
                value: row.get(4)?,
                raw_value: row.get(5)?,
                updated_at: row.get(6)?,
            });
        }
        Ok(cells)
    }

    /// Get cells for a specific row in a grid.
    pub async fn get_grid_row(&self, grid_id: i64, row_idx: i64) -> Result<Vec<Cell>> {
        let mut rows = self
            .conn
            .query(
                "SELECT id, grid_id, row_idx, col_idx, value, raw_value, updated_at
                 FROM cells WHERE grid_id = ?1 AND row_idx = ?2 ORDER BY col_idx",
                libsql::params![grid_id, row_idx],
            )
            .await?;

        let mut cells = Vec::new();
        while let Some(row) = rows.next().await? {
            cells.push(Cell {
                id: Some(row.get(0)?),
                grid_id: row.get(1)?,
                row_idx: row.get(2)?,
                col_idx: row.get(3)?,
                value: row.get(4)?,
                raw_value: row.get(5)?,
                updated_at: row.get(6)?,
            });
        }
        Ok(cells)
    }

    /// Batch save cells in a single transaction.
    ///
    /// This is the primary write path for grid edits. Uses Immediate
    /// transaction behavior to avoid SQLITE_BUSY from concurrent reads.
    pub async fn batch_save_cells(&self, cells: &[Cell]) -> Result<()> {
        if cells.is_empty() {
            return Ok(());
        }

        let tx = self
            .conn
            .transaction_with_behavior(libsql::TransactionBehavior::Immediate)
            .await
            .context("Failed to begin batch save transaction")?;

        // Prepare the statement once
        let mut stmt = tx
            .prepare(
                "INSERT INTO cells (grid_id, row_idx, col_idx, value, raw_value, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))
                 ON CONFLICT(grid_id, row_idx, col_idx) DO UPDATE SET
                    value = excluded.value,
                    raw_value = excluded.raw_value,
                    updated_at = datetime('now')",
            )
            .await
            .context("Failed to prepare batch insert statement")?;

        for cell in cells {
            stmt.execute(libsql::params![
                cell.grid_id,
                cell.row_idx,
                cell.col_idx,
                cell.value,
                cell.raw_value.as_deref().unwrap_or(&cell.value),
            ])
            .await
            .context("Failed to execute batch cell insert")?;
        }

        tx.commit()
            .await
            .context("Failed to commit batch save transaction")?;

        Ok(())
    }

    // ========================================================================
    // Context Sources CRUD
    // ========================================================================

    /// Create a context source.
    pub async fn create_context_source(
        &self,
        project_id: Option<i64>,
        grid_id: Option<i64>,
        source_type: &str,
        name: &str,
        content: &str,
        metadata_json: Option<&str>,
    ) -> Result<ContextSource> {
        self.conn
            .execute(
                "INSERT INTO context_sources (project_id, grid_id, source_type, name, content, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                libsql::params![project_id, grid_id, source_type, name, content, metadata_json],
            )
            .await?;

        let id = self.conn.last_insert_rowid();
        Ok(ContextSource {
            id: Some(id),
            project_id,
            grid_id,
            source_type: source_type.to_string(),
            name: name.to_string(),
            content: content.to_string(),
            metadata_json: metadata_json.map(|s| s.to_string()),
            created_at: None,
        })
    }

    /// List context sources for a project.
    pub async fn get_project_context_sources(&self, project_id: i64) -> Result<Vec<ContextSource>> {
        let mut rows = self
            .conn
            .query(
                "SELECT id, project_id, grid_id, source_type, name, content, metadata_json, created_at
                 FROM context_sources WHERE project_id = ?1 ORDER BY created_at",
                libsql::params![project_id],
            )
            .await?;

        let mut sources = Vec::new();
        while let Some(row) = rows.next().await? {
            sources.push(ContextSource {
                id: Some(row.get(0)?),
                project_id: row.get(1)?,
                grid_id: row.get(2)?,
                source_type: row.get(3)?,
                name: row.get(4)?,
                content: row.get(5)?,
                metadata_json: row.get(6)?,
                created_at: row.get(7)?,
            });
        }
        Ok(sources)
    }

    // ========================================================================
    // Vector Search Operations
    // ========================================================================

    /// Store a cell embedding for vector search.
    ///
    /// `embedding` should be a slice of f32 values (e.g., 1536 for ada-002).
    /// It gets serialized as raw f32 little-endian bytes.
    pub async fn store_embedding(
        &self,
        cell_id: i64,
        embedding: &[f32],
        model: &str,
    ) -> Result<()> {
        let blob: Vec<u8> = embedding
            .iter()
            .flat_map(|f| f.to_le_bytes())
            .collect();

        self.conn
            .execute(
                "INSERT OR REPLACE INTO cell_embeddings (cell_id, embedding, model)
                 VALUES (?1, ?2, ?3)",
                libsql::params![cell_id, blob, model],
            )
            .await?;

        Ok(())
    }

    /// Search cells by vector similarity (cosine distance).
    ///
    /// Returns the top-k most similar cells ordered by cosine distance.
    /// Requires an IVF index on the embedding column for performance.
    pub async fn vector_search(
        &self,
        query_embedding: &[f32],
        limit: i64,
    ) -> Result<Vec<VectorSearchResult>> {
        let query_blob: Vec<u8> = query_embedding
            .iter()
            .flat_map(|f| f.to_le_bytes())
            .collect();

        let mut rows = self
            .conn
            .query(
                "SELECT ce.cell_id, c.grid_id, c.row_idx, c.col_idx, c.value,
                        vector_distance_cos(ce.embedding, ?1) AS distance
                 FROM cell_embeddings ce
                 JOIN cells c ON c.id = ce.cell_id
                 ORDER BY distance
                 LIMIT ?2",
                libsql::params![query_blob, limit],
            )
            .await
            .context("Vector search query failed")?;

        let mut results = Vec::new();
        while let Some(row) = rows.next().await? {
            results.push(VectorSearchResult {
                cell_id: row.get(0)?,
                grid_id: row.get(1)?,
                row_idx: row.get(2)?,
                col_idx: row.get(3)?,
                value: row.get(4)?,
                distance: row.get(5)?,
            });
        }
        Ok(results)
    }

    /// Search cells by vector similarity (Euclidean / L2 distance).
    pub async fn vector_search_l2(
        &self,
        query_embedding: &[f32],
        limit: i64,
    ) -> Result<Vec<VectorSearchResult>> {
        let query_blob: Vec<u8> = query_embedding
            .iter()
            .flat_map(|f| f.to_le_bytes())
            .collect();

        let mut rows = self
            .conn
            .query(
                "SELECT ce.cell_id, c.grid_id, c.row_idx, c.col_idx, c.value,
                        vector_distance_l2(ce.embedding, ?1) AS distance
                 FROM cell_embeddings ce
                 JOIN cells c ON c.id = ce.cell_id
                 ORDER BY distance
                 LIMIT ?2",
                libsql::params![query_blob, limit],
            )
            .await
            .context("Vector L2 search query failed")?;

        let mut results = Vec::new();
        while let Some(row) = rows.next().await? {
            results.push(VectorSearchResult {
                cell_id: row.get(0)?,
                grid_id: row.get(1)?,
                row_idx: row.get(2)?,
                col_idx: row.get(3)?,
                value: row.get(4)?,
                distance: row.get(5)?,
            });
        }
        Ok(results)
    }

    /// Deserialize an embedding blob back to f32 vec.
    pub fn blob_to_embedding(blob: &[u8]) -> Vec<f32> {
        blob.chunks_exact(4)
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect()
    }

    /// Serialize an f32 embedding to blob.
    pub fn embedding_to_blob(embedding: &[f32]) -> Vec<u8> {
        embedding
            .iter()
            .flat_map(|f| f.to_le_bytes())
            .collect()
    }

    // ========================================================================
    // Full-Text Search (FTS5)
    // ========================================================================

    /// Search cells by full-text match.
    ///
    /// Uses the FTS5 index with porter stemming and unicode61 tokenizer.
    /// Supports FTS5 query syntax:
    /// - `term` — basic match
    /// - `"phrase search"` — exact phrase
    /// - `term*` — prefix search
    /// - `term1 AND term2` — boolean AND
    /// - `term1 OR term2` — boolean OR
    /// - `term1 NOT term2` — boolean NOT
    /// - `term1 NEAR/10 term2` — proximity
    pub async fn search_cells(&self, query: &str, limit: i64) -> Result<Vec<FtsSearchResult>> {
        // Sanitize: FTS5 MATCH doesn't use bind parameters for the match expression
        // We use a raw query string; in production, validate or use parameterized
        // queries with the query column via LIKE for safety, but MATCH requires
        // the tokenized query syntax passed directly.
        //
        // For safety, we use the query as a bind parameter when possible,
        // but FTS5 MATCH requires the actual FTS5 query string. In practice,
        // the query is user-typed and safe for FTS5 syntax.
        let mut rows = self
            .conn
            .query(
                "SELECT c.id, c.grid_id, c.row_idx, c.col_idx, c.value, rank
                 FROM cells_fts
                 JOIN cells c ON c.id = cells_fts.rowid
                 WHERE cells_fts MATCH ?1
                 ORDER BY rank
                 LIMIT ?2",
                libsql::params![query, limit],
            )
            .await
            .context("FTS5 search query failed")?;

        let mut results = Vec::new();
        while let Some(row) = rows.next().await? {
            results.push(FtsSearchResult {
                cell_id: row.get(0)?,
                grid_id: row.get(1)?,
                row_idx: row.get(2)?,
                col_idx: row.get(3)?,
                value: row.get(4)?,
                rank: row.get(5)?,
            });
        }
        Ok(results)
    }

    /// Rebuild the FTS5 index (e.g., after bulk importing cells).
    pub async fn rebuild_fts_index(&self) -> Result<()> {
        // Delete and re-insert all cell values into the FTS index
        self.conn
            .execute(
                "INSERT INTO cells_fts(cells_fts, rowid, value, grid_id)
                 SELECT 'delete', id, value, grid_id FROM cells",
                (),
            )
            .await?;

        self.conn
            .execute(
                "INSERT INTO cells_fts(rowid, value, grid_id)
                 SELECT id, value, grid_id FROM cells",
                (),
            )
            .await?;

        Ok(())
    }

    /// Manually rebuild the FTS index (for bulk operations).
    pub async fn optimize_fts_index(&self) -> Result<()> {
        self.conn
            .execute("INSERT INTO cells_fts(cells_fts) VALUES('optimize')", ())
            .await?;
        Ok(())
    }

    // ========================================================================
    // Generation Log
    // ========================================================================

    /// Log an LLM generation.
    pub async fn log_generation(
        &self,
        project_id: i64,
        grid_id: Option<i64>,
        cell_id: Option<i64>,
        prompt: &str,
        response: &str,
        model: &str,
        tokens_in: Option<i32>,
        tokens_out: Option<i32>,
        duration_ms: Option<i64>,
    ) -> Result<GenerationLog> {
        self.conn
            .execute(
                "INSERT INTO generation_logs (project_id, grid_id, cell_id, prompt, response, model, tokens_in, tokens_out, duration_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                libsql::params![
                    project_id,
                    grid_id,
                    cell_id,
                    prompt,
                    response,
                    model,
                    tokens_in,
                    tokens_out,
                    duration_ms,
                ],
            )
            .await?;

        let id = self.conn.last_insert_rowid();
        Ok(GenerationLog {
            id: Some(id),
            project_id,
            grid_id,
            cell_id,
            prompt: prompt.to_string(),
            response: response.to_string(),
            model: model.to_string(),
            tokens_in,
            tokens_out,
            duration_ms,
            created_at: None,
        })
    }

    /// Get recent generation logs for a project.
    pub async fn get_generation_logs(
        &self,
        project_id: i64,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<GenerationLog>> {
        let mut rows = self
            .conn
            .query(
                "SELECT id, project_id, grid_id, cell_id, prompt, response, model,
                        tokens_in, tokens_out, duration_ms, created_at
                 FROM generation_logs
                 WHERE project_id = ?1
                 ORDER BY created_at DESC
                 LIMIT ?2 OFFSET ?3",
                libsql::params![project_id, limit, offset],
            )
            .await?;

        let mut logs = Vec::new();
        while let Some(row) = rows.next().await? {
            logs.push(GenerationLog {
                id: Some(row.get(0)?),
                project_id: row.get(1)?,
                grid_id: row.get(2)?,
                cell_id: row.get(3)?,
                prompt: row.get(4)?,
                response: row.get(5)?,
                model: row.get(6)?,
                tokens_in: row.get(7)?,
                tokens_out: row.get(8)?,
                duration_ms: row.get(9)?,
                created_at: row.get(10)?,
            });
        }
        Ok(logs)
    }

    /// Delete old generation logs (cleanup).
    pub async fn clean_old_generation_logs(&self, older_than_days: i64) -> Result<u64> {
        let rows = self
            .conn
            .execute(
                "DELETE FROM generation_logs WHERE created_at < datetime('now', ?1)",
                libsql::params![format!("-{} days", older_than_days)],
            )
            .await?;
        Ok(rows)
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_create_and_get_project() -> Result<()> {
        let db = Database::open_in_memory().await?;

        let project = db.create_project("Test Project", "A test project").await?;
        assert!(project.id.is_some());

        let fetched = db.get_project(project.id.unwrap()).await?;
        assert!(fetched.is_some());
        assert_eq!(fetched.unwrap().name, "Test Project");

        Ok(())
    }

    #[tokio::test]
    async fn test_batch_save_cells() -> Result<()> {
        let db = Database::open_in_memory().await?;

        // Create a project and grid
        let project = db.create_project("Test", "Test").await?;
        let grid = db
            .create_grid(project.id.unwrap(), "Test Grid", r#"[{"field":"col1"}]"#)
            .await?;
        let grid_id = grid.id.unwrap();

        // Batch save cells
        let cells = vec![
            Cell {
                id: None,
                grid_id,
                row_idx: 0,
                col_idx: 0,
                value: "Hello".to_string(),
                raw_value: None,
                updated_at: None,
            },
            Cell {
                id: None,
                grid_id,
                row_idx: 0,
                col_idx: 1,
                value: "World".to_string(),
                raw_value: None,
                updated_at: None,
            },
            Cell {
                id: None,
                grid_id,
                row_idx: 1,
                col_idx: 0,
                value: "Foo".to_string(),
                raw_value: Some("foo".to_string()),
                updated_at: None,
            },
        ];

        db.batch_save_cells(&cells).await?;

        // Verify
        let stored = db.get_grid_cells(grid_id).await?;
        assert_eq!(stored.len(), 3);

        Ok(())
    }

    #[tokio::test]
    async fn test_vector_search() -> Result<()> {
        let db = Database::open_in_memory().await?;
        let project = db.create_project("Vector Test", "Test").await?;
        let grid = db
            .create_grid(project.id.unwrap(), "Grid", "[]")
            .await?;
        let grid_id = grid.id.unwrap();

        // Create a cell and store an embedding
        db.set_cell(grid_id, 0, 0, "Machine learning is great", None)
            .await?;

        // Get the cell id
        let cells = db.get_grid_cells(grid_id).await?;
        let cell = &cells[0];
        let cell_id = cell.id.unwrap();

        // Store a simple embedding (3 dims for test)
        let embedding = vec![0.1_f32, 0.2_f32, 0.3_f32];

        // The cell_embeddings table must exist (migration 6)
        // For in-memory, migrations run on open
        // Write embedding using raw execute since the method expects &[f32]
        let blob: Vec<u8> = embedding.iter().flat_map(|f| f.to_le_bytes()).collect();
        db.conn
            .execute(
                "INSERT OR REPLACE INTO cell_embeddings (cell_id, embedding, model) VALUES (?1, ?2, ?3)",
                libsql::params![cell_id, blob, "test-model"],
            )
            .await?;

        // Search with same embedding
        let results = db.vector_search(&embedding, 10).await?;
        assert!(!results.is_empty());
        assert_eq!(results[0].cell_id, cell_id);

        Ok(())
    }

    #[tokio::test]
    async fn test_generation_log() -> Result<()> {
        let db = Database::open_in_memory().await?;
        let project = db.create_project("Log Test", "Test").await?;
        let project_id = project.id.unwrap();

        let log = db
            .log_generation(
                project_id,
                None,
                None,
                "What is AI?",
                "AI is...",
                "gpt-4o",
                Some(10),
                Some(50),
                Some(1234),
            )
            .await?;
        assert!(log.id.is_some());

        let logs = db.get_generation_logs(project_id, 10, 0).await?;
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].prompt, "What is AI?");

        Ok(())
    }
}
