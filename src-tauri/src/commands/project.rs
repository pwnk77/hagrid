//! Project CRUD commands.

use libsql::params;
use serde::Deserialize;
use tauri::State;
use uuid::Uuid;

use crate::state::AppState;
use crate::error::AppError;
use crate::models::Project;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectInput {
    pub name: String,
    pub description: Option<String>,
}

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

#[tauri::command(rename_all = "snake_case")]
pub async fn create_project(
    state: State<'_, AppState>,
    input: CreateProjectInput,
) -> Result<Project, AppError> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::Validation("Project name cannot be empty".into()));
    }
    if name.len() > 200 {
        return Err(AppError::Validation(
            "Project name must be under 200 characters".into(),
        ));
    }

    let id = Uuid::new_v4().to_string();
    let description = input.description.unwrap_or_default();

    let conn = state.db.lock().await;
    conn.execute(
        "INSERT INTO projects (id, name, description, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![id.clone(), name.clone(), description.clone()],
    )
    .await?;

    let now = chrono::Utc::now().to_rfc3339();
    Ok(Project {
        id,
        name,
        description,
        created_at: now.clone(),
        updated_at: now,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_project(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    let rows = conn
        .execute(
            "DELETE FROM projects WHERE id = ?1",
            params![project_id.clone()],
        )
        .await?;

    if rows == 0 {
        return Err(AppError::NotFound {
            entity: "project".into(),
            id: project_id,
        });
    }
    Ok(())
}
