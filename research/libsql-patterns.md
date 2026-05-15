# libSQL Rust Client Patterns for Hagrid

## Overview

libSQL is an embeddable SQL database engine based on SQLite, with extensions for
vector search, encryption, and replication. The Rust crate is a batteries-included
wrapper around the SQLite C API (via libsql-sys / libsql-ffi).

**Latest version:** 0.9.30 (March 2026)
**Repository:** https://github.com/tursodatabase/libsql
**License:** MIT

---

## 1. Cargo.toml Dependency

### Minimal embedded (local-only) setup:

```toml
[dependencies]
libsql = { version = "0.9", default-features = false, features = ["core"] }
tokio = { version = "1", features = ["full"] }
```

### Full embedded with vector search, FTS5, and encryption:

```toml
[dependencies]
libsql = { version = "0.9", default-features = false, features = [
    "core",         # C engine (local database)
    "encryption",   # AES-256-CBC encryption (links libsql-sys/encryption)
    "replication",  # Embedded replica support
    "remote",       # HTTP client for remote databases (hrana protocol)
    "sync",         # Offline writes + background sync
    "tls",          # TLS support (hyper-rustls)
    "serde",        # Serde deserialization for Value
    "stream",       # Async stream support for Rows
]}
tokio = { version = "1", features = ["full"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

### Feature flags reference:

| Feature | Description |
|---------|-------------|
| `core` | Core C engine — local database (file or :memory:) |
| `encryption` | Encryption via SQLite3MultipleCiphers (AES-256-CBC) |
| `replication` | Embedded replica — sync from remote/local snapshots |
| `remote` | HTTP client (hrana protocol) — query remote Turso DB |
| `sync` | Offline writes with background sync — full two-way |
| `tls` | TLS with hyper-rustls (required for remote/sync over HTTPS) |
| `serde` | Serde deserialization for `Value` types |
| `stream` | `Rows::into_stream()` — async Stream of Row |
| `parser` | SQL parser (sqlite3-parser) |
| `hrana` | Hrana protocol client (included by `remote`) |

**Note:** Vector search (`F32_BLOB`, `vector_distance_cos()`, IVF indexes) and
FTS5 are compiled into the C library (libsql-ffi) unconditionally. No separate
Rust feature flag is needed — they're available via SQL statements.

---

## 2. Database Initialization

### 2.1 Local database (embedded, file-backed)

```rust
use libsql::Builder;

async fn init_local() -> anyhow::Result<()> {
    // File-backed database
    let db = Builder::new_local("/path/to/hagrid.db")
        .build()
        .await?;

    // In-memory database
    let db = Builder::new_local(":memory:")
        .build()
        .await?;

    let conn = db.connect()?;

    // Execute schema
    conn.execute(
        "CREATE TABLE IF NOT EXISTS projects (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, created_at TEXT DEFAULT (datetime('now')))",
        (),
    ).await?;

    Ok(())
}
```

### 2.2 Local with encryption

```rust
use libsql::{Builder, EncryptionConfig, Cipher};

let mut builder = Builder::new_local("/path/to/encrypted.db");
builder = builder.encryption_config(EncryptionConfig {
    cipher: Cipher::Aes256Cbc,
    encryption_key: "my-encryption-key".into(),
});
let db = builder.build().await?;
let conn = db.connect()?;
```

### 2.3 Remote database (Turso)

```rust
let db = Builder::new_remote(
    "libsql://my-db.turso.io".to_string(),
    "my-auth-token".to_string(),
)
.build()
.await?;

let conn = db.connect()?;
```

### 2.4 Embedded replica (local + remote sync)

```rust
use std::time::Duration;

let db = Builder::new_remote_replica(
    "/path/to/local-replica.db",
    "libsql://my-db.turso.io".to_string(),
    "my-auth-token".to_string(),
)
.sync_interval(Duration::from_secs(30))  // auto-sync every 30s
.build()
.await?;

// Manual sync
db.sync().await?;

let conn = db.connect()?;
```

---

## 3. CRUD Query Patterns

### 3.1 Execute (INSERT, UPDATE, DELETE)

```rust
use libsql::params;

// Simple execute — no params
conn.execute(
    "CREATE TABLE IF NOT EXISTS users (id INTEGER PRIMARY KEY, name TEXT)",
    (),
).await?;

// Positional params with tuple
conn.execute(
    "INSERT INTO users (id, name) VALUES (?1, ?2)",
    (1, "Alice"),
).await?;

// Positional params with params! macro (for 16+ params)
conn.execute(
    "INSERT INTO users (id, name, email) VALUES (?1, ?2, ?3)",
    params![1, "Alice", "alice@example.com"],
).await?;

// Named params
conn.execute(
    "INSERT INTO users (id, name) VALUES (:id, :name)",
    named_params! {":id": 1, ":name": "Alice"},
).await?;

// Array params (all same type)
conn.execute(
    "INSERT INTO users (id, name) VALUES (?1, ?2)",
    [1, 2],  // only works for homogeneous types
).await?;

// The execute() method returns the number of rows changed
let rows_affected = conn.execute(
    "UPDATE users SET name = ?1 WHERE id = ?2",
    ("Bob", 1),
).await?;
println!("Updated {} rows", rows_affected);
```

### 3.2 Query (SELECT)

```rust
use libsql::{params, Row};

// Query with params, iterate rows
let mut rows = conn.query(
    "SELECT id, name, email FROM users WHERE id > ?1",
    params![0],
).await?;

while let Some(row) = rows.next().await? {
    let id: i64 = row.get(0)?;
    let name: String = row.get(1)?;
    let email: Option<String> = row.get(2)?;  // nullable column
    println!("{}: {} <{:?}>", id, name, email);
}
```

### 3.3 Prepared Statements

```rust
// Prepare once, execute many times
let mut stmt = conn
    .prepare("INSERT INTO users (name, email) VALUES (?1, ?2)")
    .await?;

// Execute with different params
stmt.execute(params!["Alice", "alice@example.com"]).await?;
stmt.execute(params!["Bob", "bob@example.com"]).await?;

// Query with prepared statement
let mut query_stmt = conn
    .prepare("SELECT * FROM users WHERE email = ?1")
    .await?;

let mut rows = query_stmt.query(["bob@example.com"]).await?;
while let Some(row) = rows.next().await? {
    // ...
}

// query_row — get first row or error
let row = query_stmt.query_row(["alice@example.com"]).await?;
let name: String = row.get(1)?;
```

### 3.4 Row Value Extraction

```rust
// Supported types via row.get::<T>(idx):
//   i32, u32, i64, u64, f64, String, Vec<u8>, bool, [u8; N]
//   Option<T> for nullable columns

let row: Row = /* ... */;
let val: libsql::Value = row.get_value(0)?;
let int_val: i64 = row.get(0)?;
let float_val: f64 = row.get(1)?;
let text_val: String = row.get(2)?;
let blob_val: Vec<u8> = row.get(3)?;
let opt_val: Option<String> = row.get(4)?;
let fixed_arr: [u8; 16] = row.get(5)?;  // exact-size blob

// Column metadata
let col_name = row.column_name(0);
let col_type = row.column_type(0);
let col_count = row.column_count();
```

### 3.5 Batch Execution

```rust
// execute_batch — run multiple semicolon-separated statements
conn.execute_batch(
    "CREATE TABLE IF NOT EXISTS a (x);
     CREATE TABLE IF NOT EXISTS b (y);
     INSERT INTO a VALUES (1);"
).await?;

// execute_transactional_batch — atomic batch
conn.execute_transactional_batch(
    "INSERT INTO a VALUES (2);
     INSERT INTO a VALUES (3);"
).await?;
```

---

## 4. Transaction Patterns

### 4.1 Basic Transaction

```rust
// Deferred transaction (default)
let tx = conn.transaction().await?;

tx.execute("INSERT INTO cells (grid_id, row_idx, col_idx, value) VALUES (?1, ?2, ?3, ?4)",
    params![1, 0, 0, "Hello"]).await?;
tx.execute("INSERT INTO cells (grid_id, row_idx, col_idx, value) VALUES (?1, ?2, ?3, ?4)",
    params![1, 0, 1, "World"]).await?;

tx.commit().await?;  // or tx.rollback().await?;
```

### 4.2 Transaction with explicit behavior

```rust
use libsql::TransactionBehavior;

// Immediate — acquire write lock at start, avoid deadlock
let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).await?;

// Exclusive — exclusive write lock
let tx = conn.transaction_with_behavior(TransactionBehavior::Exclusive).await?;

// ReadOnly — no write lock needed
let tx = conn.transaction_with_behavior(TransactionBehavior::ReadOnly).await?;
```

### 4.3 Batch cell save pattern (hagrid use case)

```rust
async fn batch_save_cells(
    conn: &libsql::Connection,
    cells: &[CellData],
) -> anyhow::Result<()> {
    let tx = conn.transaction_with_behavior(
        libsql::TransactionBehavior::Immediate,
    ).await?;

    let mut stmt = tx
        .prepare(
            "INSERT OR REPLACE INTO cells (grid_id, row_idx, col_idx, value, updated_at)
             VALUES (?1, ?2, ?3, ?4, datetime('now'))"
        )
        .await?;

    for cell in cells {
        stmt.execute(params![
            cell.grid_id,
            cell.row_idx,
            cell.col_idx,
            cell.value,
        ]).await?;
        stmt.reset();  // reset for next execution
    }

    tx.commit().await?;
    Ok(())
}
```

---

## 5. Vector Search Patterns

libSQL has native vector support compiled into the C engine. Vector operations
are done through SQL — no separate Rust API needed.

### 5.1 Creating tables with vector columns

```sql
-- F32_BLOB(n) is libSQL's column type for float32 vectors
-- It stores the vector as a BLOB of n * 4 bytes
-- The column is actually created as BLOB, F32_BLOB(n) is a type hint

CREATE TABLE IF NOT EXISTS cell_embeddings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    cell_id INTEGER NOT NULL,
    embedding F32_BLOB(1536),   -- OpenAI ada-002 embedding (1536 dims)
    model TEXT NOT NULL DEFAULT 'text-embedding-ada-002',
    created_at TEXT DEFAULT (datetime('now')),
    FOREIGN KEY (cell_id) REFERENCES cells(id) ON DELETE CASCADE
);
```

### 5.2 Storing embeddings as blobs

```rust
// Embedding vector as raw f32 bytes
fn embedding_to_blob(embedding: &[f32]) -> Vec<u8> {
    let bytes: Vec<u8> = embedding
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    assert_eq!(bytes.len(), embedding.len() * 4);
    bytes
}

// Insert embedding
let embedding = vec![0.1_f32; 1536];  // placeholder — real embedding from OpenAI
let blob = embedding_to_blob(&embedding);

conn.execute(
    "INSERT INTO cell_embeddings (cell_id, embedding) VALUES (?1, ?2)",
    params![cell_id, blob],
).await?;
```

### 5.3 Creating IVF indexes

```sql
-- Create an IVF (Inverted File Index) for approximate nearest neighbor search
-- The libsql_vector_idx() marker function tells libSQL which column stores vectors

CREATE INDEX idx_cell_embedding_ivf
    ON cell_embeddings(libsql_vector_idx(embedding));
```

The `libsql_vector_idx()` function is a no-op marker that tells the SQL engine
that this column contains vectors eligible for index-based search. The actual
indexing format is DiskANN-based (libSQL's vector index implementation).

### 5.4 Similarity search queries

```rust
// Search for the 10 most similar cells to a query embedding
let query_embedding = vec![0.2_f32; 1536];  // query vector
let query_blob = embedding_to_blob(&query_embedding);

// Cosine distance (1 - cosine_similarity) — range [0, 2], lower = more similar
let mut rows = conn.query(
    "SELECT ce.cell_id, c.grid_id, c.row_idx, c.col_idx, c.value,
            vector_distance_cos(ce.embedding, ?1) AS distance
     FROM cell_embeddings ce
     JOIN cells c ON c.id = ce.cell_id
     ORDER BY distance
     LIMIT ?2",
    params![query_blob, 10],
).await?;

while let Some(row) = rows.next().await? {
    let cell_id: i64 = row.get(0)?;
    let grid_id: i64 = row.get(1)?;
    let distance: f64 = row.get(4)?;
    println!("Cell {} in grid {}: distance = {}", cell_id, grid_id, distance);
}
```

### 5.5 Vector functions reference

| SQL Function | Description |
|---|---|
| `vector(text)` | Parse vector from JSON text like `[1,2,3]` (also `vector32`) |
| `vector64(text)` | Parse float64 vector from JSON text |
| `vector_distance_cos(a, b)` | Cosine distance between two vectors |
| `vector_distance_l2(a, b)` | Euclidean (L2) distance between two vectors |
| `vector_extract(vec)` | Convert vector back to JSON text representation |
| `libsql_vector_idx(col)` | No-op marker for IVF index creation |

### 5.6 Cosine vs Euclidean distance

- **`vector_distance_cos()`** — Cosine distance: `1 - cos(θ)`. Range: [0, 2].
  - 0 = identical direction, 1 = orthogonal, 2 = opposite direction.
  - Preferred for text embeddings (OpenAI ada-002, etc.).
  - Normalizes for vector magnitude.

- **`vector_distance_l2()`** — Euclidean (L2) distance: `√Σ(aᵢ - bᵢ)²`.
  - Range: [0, ∞).
  - Sensitive to vector magnitude.
  - Used when absolute distances matter more than direction.

---

## 6. Full-Text Search with FTS5

FTS5 is compiled into libSQL (via `SQLITE_ENABLE_FTS5`). All FTS5 SQL syntax
is available.

### 6.1 Creating FTS5 virtual tables

```sql
-- External content FTS5 table — content stored in original table, FTS indexes it
CREATE VIRTUAL TABLE IF NOT EXISTS cells_fts USING fts5(
    value,
    grid_id UNINDEXED,
    content='cells',
    content_rowid='id',
    tokenize='porter unicode61'
);

-- Contentless-delete FTS5 table — FTS manages its own content
CREATE VIRTUAL TABLE IF NOT EXISTS cells_fts_content USING fts5(
    value,
    grid_id UNINDEXED,
    tokenize='porter unicode61'
);
```

**Tokenizer options:**
- `porter` — Stemming (e.g., "running" → "run")
- `unicode61` — Unicode-aware tokenizer (removes diacritics)
- `ascii` — ASCII-only tokenizer
- `trigram` — Character trigrams (for substring matching)
- Multiple tokenizers: `'porter unicode61'`

### 6.2 Content sync triggers

```sql
-- Triggers to keep FTS index in sync with the main table
-- (required when using content='cells' external content table)

CREATE TRIGGER IF NOT EXISTS cells_ai AFTER INSERT ON cells BEGIN
    INSERT INTO cells_fts(rowid, value, grid_id)
    VALUES (new.id, new.value, new.grid_id);
END;

CREATE TRIGGER IF NOT EXISTS cells_ad AFTER DELETE ON cells BEGIN
    INSERT INTO cells_fts(cells_fts, rowid, value, grid_id)
    VALUES ('delete', old.id, old.value, old.grid_id);
END;

CREATE TRIGGER IF NOT EXISTS cells_au AFTER UPDATE ON cells BEGIN
    INSERT INTO cells_fts(cells_fts, rowid, value, grid_id)
    VALUES ('delete', old.id, old.value, old.grid_id);
    INSERT INTO cells_fts(rowid, value, grid_id)
    VALUES (new.id, new.value, new.grid_id);
END;
```

### 6.3 Search queries

```rust
// Basic FTS5 MATCH query
let search_term = "machine learning";

let mut rows = conn.query(
    "SELECT c.id, c.grid_id, c.row_idx, c.col_idx, c.value,
            rank
     FROM cells_fts
     JOIN cells c ON c.id = cells_fts.rowid
     WHERE cells_fts MATCH ?1
     ORDER BY rank
     LIMIT ?2",
    params![search_term, 50],
).await?;

while let Some(row) = rows.next().await? {
    let id: i64 = row.get(0)?;
    let value: String = row.get(4)?;
    let rank: f64 = row.get(5)?;
    println!("[rank={}] {}", rank, value);
}
```

### 6.4 Advanced FTS5 queries

```sql
-- Prefix search (asterisk)
SELECT * FROM cells_fts WHERE cells_fts MATCH 'machin*';

-- Phrase search
SELECT * FROM cells_fts WHERE cells_fts MATCH '"deep learning"';

-- Column-specific search (if multiple columns in FTS index)
SELECT * FROM cells_fts WHERE cells_fts MATCH 'value: neural';

-- Boolean operators
SELECT * FROM cells_fts WHERE cells_fts MATCH 'neural AND network';
SELECT * FROM cells_fts WHERE cells_fts MATCH 'machine OR deep';
SELECT * FROM cells_fts WHERE cells_fts MATCH 'neural NOT network';

-- NEAR operator (within 10 words)
SELECT * FROM cells_fts WHERE cells_fts MATCH 'deep NEAR/10 learning';

-- bm25 ranking (default)
SELECT rank FROM cells_fts WHERE cells_fts MATCH 'query';

-- bm25 with custom weights (k=1.2, b=0.75)
SELECT bm25(cells_fts, 1.2, 0.75) AS score
FROM cells_fts WHERE cells_fts MATCH 'query';
```

### 6.5 FTS5 highlighting snippet

```sql
-- snippet() returns a fragment with <b>markers</b> around matched terms
-- highlight() returns the full value with <b>markers</b>
SELECT snippet(cells_fts, 1, '<b>', '</b>', '...', 32)
FROM cells_fts WHERE cells_fts MATCH 'query';
```

---

## 7. Schema Migration Patterns

### 7.1 Version-tracked SQL files

```rust
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug)]
pub struct Migration {
    pub version: i64,
    pub name: String,
    pub sql: String,
}

/// Load migrations from directory containing numbered SQL files:
///   001_create_projects.sql
///   002_create_cells.sql
///   003_create_fts_index.sql
///   004_add_vector_col.sql
pub fn load_migrations<P: AsRef<Path>>(dir: P) -> anyhow::Result<BTreeMap<i64, Migration>> {
    let mut migrations = BTreeMap::new();
    let dir = dir.as_ref();

    if !dir.exists() {
        return Ok(migrations);
    }

    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("sql") {
            continue;
        }

        let stem = path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");

        // Parse "001_description" -> version=1, name="description"
        if let Some((num_str, name)) = stem.split_once('_') {
            if let Ok(version) = num_str.parse::<i64>() {
                let sql = std::fs::read_to_string(&path)?;
                migrations.insert(version, Migration {
                    version,
                    name: name.to_string(),
                    sql,
                });
            }
        }
    }

    Ok(migrations)
}
```

### 7.2 Schema version table

```sql
CREATE TABLE IF NOT EXISTS _schema_version (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at TEXT NOT NULL DEFAULT (datetime('now'))
);
```

### 7.3 Migration runner

```rust
pub async fn run_migrations(
    conn: &libsql::Connection,
    migrations_dir: &str,
) -> anyhow::Result<()> {
    // Ensure schema version table exists
    conn.execute(
        "CREATE TABLE IF NOT EXISTS _schema_version (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        )",
        (),
    ).await?;

    // Get current version
    let current_version: i64 = conn
        .query("SELECT COALESCE(MAX(version), 0) FROM _schema_version", ())
        .await?
        .next().await?
        .map(|row| row.get::<i64>(0).unwrap_or(0))
        .unwrap_or(0);

    // Load migrations
    let migrations = load_migrations(migrations_dir)?;

    // Apply pending migrations in order
    for (version, migration) in migrations.iter() {
        if *version <= current_version {
            continue;
        }

        println!("Applying migration {}: {}...", version, migration.name);

        let tx = conn.transaction_with_behavior(
            libsql::TransactionBehavior::Immediate,
        ).await?;

        tx.execute_batch(&migration.sql).await?;

        tx.execute(
            "INSERT INTO _schema_version (version, name) VALUES (?1, ?2)",
            params![version, &migration.name],
        ).await?;

        tx.commit().await?;
    }

    Ok(())
}
```

### 7.4 Inline migration pattern (simpler)

```rust
pub async fn initialize_schema(conn: &libsql::Connection) -> anyhow::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS _schema_version (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at TEXT DEFAULT (datetime('now'))
        );

        INSERT OR IGNORE INTO _schema_version (version, name) VALUES (0, 'schema_init');
        "
    ).await?;

    // Get current version
    let current: i64 = conn
        .query("SELECT COALESCE(MAX(version), 0) FROM _schema_version", ())
        .await?
        .next().await?
        .and_then(|r| r.get::<i64>(0).ok())
        .unwrap_or(0);

    if current < 1 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS projects (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                description TEXT DEFAULT '',
                created_at TEXT DEFAULT (datetime('now')),
                updated_at TEXT DEFAULT (datetime('now'))
            );"
        ).await?;
        conn.execute("INSERT INTO _schema_version (version, name) VALUES (1, 'projects')", ()).await?;
    }

    if current < 2 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS grids (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                columns_json TEXT DEFAULT '[]',
                created_at TEXT DEFAULT (datetime('now')),
                updated_at TEXT DEFAULT (datetime('now'))
            );"
        ).await?;
        conn.execute("INSERT INTO _schema_version (version, name) VALUES (2, 'grids')", ()).await?;
    }

    // ... more migrations
    Ok(())
}
```

---

## 8. Connection Management with tauri::State

### 8.1 Managed database state

```rust
use std::sync::Arc;
use tokio::sync::RwLock;
use tauri::State;

pub struct DbState {
    pub conn: Arc<RwLock<Option<libsql::Connection>>>,
    pub db: Arc<RwLock<Option<libsql::Database>>>,
}

impl DbState {
    pub fn new() -> Self {
        Self {
            conn: Arc::new(RwLock::new(None)),
            db: Arc::new(RwLock::new(None)),
        }
    }
}
```

### 8.2 Tauri setup hook

```rust
#[tauri::command]
async fn initialize_database(
    state: State<'_, DbState>,
    db_path: String,
) -> Result<String, String> {
    let db = libsql::Builder::new_local(&db_path)
        .build()
        .await
        .map_err(|e| e.to_string())?;

    let conn = db.connect().map_err(|e| e.to_string())?;

    // Run migrations
    run_migrations(&conn, "./migrations")
        .await
        .map_err(|e| e.to_string())?;

    // Store in state
    {
        let mut db_guard = state.db.write().await;
        *db_guard = Some(db);
    }
    {
        let mut conn_guard = state.conn.write().await;
        *conn_guard = Some(conn);
    }

    Ok("Database initialized".to_string())
}
```

### 8.3 Tauri managed state pattern (with AppState)

```rust
pub struct AppState {
    pub db: tokio::sync::RwLock<libsql::Database>,
    pub conn: tokio::sync::RwLock<libsql::Connection>,
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let (db, conn) = rt.block_on(async {
                let db_path = app.path().app_data_dir()
                    .unwrap()
                    .join("hagrid.db")
                    .to_string_lossy()
                    .to_string();

                let db = libsql::Builder::new_local(&db_path)
                    .build()
                    .await
                    .unwrap();
                let conn = db.connect().unwrap();
                run_migrations(&conn, "./migrations").await.unwrap();
                (db, conn)
            });

            app.manage(AppState {
                db: tokio::sync::RwLock::new(db),
                conn: tokio::sync::RwLock::new(conn),
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // commands...
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

---

## 9. libSQL Value System

### 9.1 Value variants

```rust
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}
```

### 9.2 Type conversions (Into<Value>)

| Rust type | Converts to |
|-----------|-------------|
| `i8`, `i16`, `i32`, `i64` | `Value::Integer` |
| `u8`, `u16`, `u32`, `u64*` | `Value::Integer` (u64 may fail if > i64::MAX) |
| `f32`, `f64` | `Value::Real` |
| `&str`, `String` | `Value::Text` |
| `&[u8]`, `Vec<u8>` | `Value::Blob` |
| `bool` | `Value::Integer` (0 or 1) |
| `Option<T>` | `Value::Null` for None, else T's conversion |

### 9.3 FromValue (row.get())

| Requested type | Source Value |
|----------------|--------------|
| `i32`, `u32`, `i64`, `u64` | Integer |
| `f64` | Real |
| `String` | Text |
| `Vec<u8>`, `[u8; N]` | Blob |
| `bool` | Integer (0=false, 1=true) |
| `Option<T>` | Any (Null → None) |

---

## 10. Error Handling

```rust
use libsql::Error;

// Common errors:
// - Error::ToSqlConversionFailure — value type not supported
// - Error::InvalidColumnType — type mismatch in row.get()
// - Error::NullValue — tried to get non-option type from NULL column
// - Error::QueryReturnedNoRows — query_row() returned no results
// - Error::InvalidBlobSize(N) — [u8; N] size mismatch

// Error is: pub type Result<T> = std::result::Result<T, errors::Error>;
```

---

## 11. Reference Implementations

### tablite (tmg0/tablite)
- GitHub: https://github.com/tmg0/tablite
- A Tauri 2.0 + SQLx (multi-dialect) database GUI
- Uses `tauri-plugin-sql-extra` wrapped around SQLx, not libSQL directly
- Pattern: managed `DbInstances` via `tauri::State<RwLock<HashMap<String, DbPool>>>`
- Cleanup on `RunEvent::Exit`

### libSQL examples (official)
- https://github.com/tursodatabase/libsql/tree/main/libsql/examples
- `example.rs` — Local and remote, basic CRUD, prepared statements
- `transaction.rs` — Transaction behaviors, commit/rollback, embedded replicas
- `encryption_local.rs` — Encrypted local databases, ATTACH DATABASE

---

## 12. Key Takeaways for Hagrid

1. **Use `libsql` crate with `core` feature** for embedded local database
2. **`Builder::new_local("hagrid.db").build().await`** for initialization
3. **`conn.execute()` and `conn.query()`** for all CRUD — FTS5 and vector operations are plain SQL
4. **`conn.transaction_with_behavior(Immediate)`** for batch saves (avoids SQLITE_BUSY)
5. **F32_BLOB(1536)** column type for embeddings (stored as raw f32 bytes)
6. **`vector_distance_cos()`** for cosine similarity search with IVF indexes
7. **FTS5 virtual tables** for full-text search with content sync triggers
8. **Versioned SQL file migrations** with `_schema_version` tracking table
9. **Store `libsql::Connection` in `tauri::State<RwLock<>>`** for Tauri integration
10. **No separate Rust API for FTS5 or vector search** — everything is done through SQL
