//! libSQL database initialization, schema migration, and health check.

use libsql::Builder;
use log::{error, info, warn};
use std::path::PathBuf;

use crate::error::AppError;
use crate::models::DbHealth;

pub fn db_path() -> Result<PathBuf, AppError> {
    let home = dirs::home_dir().ok_or_else(|| {
        AppError::Internal("Could not determine home directory".to_string())
    })?;
    let db_dir = home.join(".hagrid");
    Ok(db_dir.join("data.db"))
}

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

pub async fn init_db() -> Result<libsql::Database, AppError> {
    let path = ensure_db_dir()?;
    let db_url = format!("file:{}", path.display());
    info!("Opening libSQL database at: {}", path.display());
    let db = Builder::new_local(db_url)
        .build()
        .await
        .map_err(|e| AppError::Database(format!("Failed to open database: {}", e)))?;
    info!("libSQL database opened successfully");
    Ok(db)
}

pub async fn run_migrations(db: &libsql::Database) -> Result<(), AppError> {
    let conn = db
        .connect()
        .map_err(|e| AppError::Database(format!("Failed to connect: {}", e)))?;
    info!("Running schema migrations...");
    let embedding_dim = 768;
    let schema = SCHEMA_TEMPLATE.replace("$EMBEDDING_DIM", &embedding_dim.to_string());
    conn.execute_batch(&schema)
        .await
        .map_err(|e| AppError::Database(format!("Migration failed: {}", e)))?;
    info!("Schema migrations completed successfully");
    Ok(())
}

const SCHEMA_TEMPLATE: &str = include_str!("../schema.sql");

pub async fn health_check(db: &libsql::Database) -> Result<DbHealth, AppError> {
    let conn = db
        .connect()
        .map_err(|e| AppError::Database(format!("Failed to connect for health check: {}", e)))?;

    let expected_tables = [
        "projects",
        "grids",
        "columns",
        "cells",
        "context_sources",
        "context_chunks",
        "embedding_jobs",
        "generation_log",
        "cell_history",
        "settings",
        "graph_edges",
        "prompt_history",
        "pipeline_state",
        "plan_runs",
        "plan_run_steps",
    ];

    let mut rows = conn
        .query(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            (),
        )
        .await?;

    let mut found_tables = Vec::new();
    while let Some(row) = rows.next().await? {
        let name: String = row.get(0)?;
        found_tables.push(name);
    }

    let missing: Vec<&str> = expected_tables
        .iter()
        .filter(|t| !found_tables.iter().any(|n| n == *t))
        .copied()
        .collect();

    let tables_found = found_tables.len();
    let expected_count = expected_tables.len();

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

pub async fn init_and_verify() -> Result<(libsql::Database, DbHealth), AppError> {
    let db = init_db().await?;
    run_migrations(&db).await?;
    let health = health_check(&db).await?;
    Ok((db, health))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_template_is_idempotent_style() {
        let lower = SCHEMA_TEMPLATE.to_ascii_lowercase();
        assert!(lower.contains("create table if not exists context_chunks"));
        assert!(lower.contains("create table if not exists embedding_jobs"));
        assert!(lower.contains("create table if not exists plan_runs"));
        assert!(lower.contains("create table if not exists plan_run_steps"));
    }
}
