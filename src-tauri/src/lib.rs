//! Hagrid application entry.

mod commands;
mod db;
mod error;
mod events;
mod llm;
mod models;
mod orchestrator;
mod state;
mod status;

use log::info;
use std::sync::Arc;
use tauri::Emitter;
use tauri::Manager;

use crate::llm::LlmRouter;
use crate::orchestrator::Orchestrator;
use crate::state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let rt = tokio::runtime::Runtime::new().expect("Failed to create Tokio runtime");

    let (db, health, orchestrator) = rt.block_on(async {
        let (db, health) = db::init_and_verify().await.unwrap_or_else(|e| {
            panic!("Failed to initialize database: {}", e);
        });
        let conn = db.connect().expect("Failed to connect to database");

        let orchestrator = match LlmRouter::from_env() {
            Ok(llm) => {
                info!("OpenRouter client configured from environment.");
                Some(Arc::new(Orchestrator::new(Arc::new(llm))))
            }
            Err(e) => {
                log::warn!("LLM disabled: {}", e);
                None
            }
        };

        (conn, health, orchestrator)
    });

    info!("Database health: {} — {}", health.status, health.message);
    if health.status == "unhealthy" {
        log::warn!(
            "Database health check FAILED: {}. App may have limited functionality.",
            health.message
        );
    }

    let health_for_emit = health.clone();

    tauri::Builder::default()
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
        .manage(AppState {
            db: Arc::new(tokio::sync::Mutex::new(db)),
            orchestrator,
        })
        .setup(move |app| {
            info!("Hagrid setup complete.");
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.emit("hagrid:db-health", &health_for_emit);
                window.show().expect("Failed to show main window");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_projects,
            commands::create_project,
            commands::delete_project,
            commands::list_grids,
            commands::load_grid,
            commands::create_grid,
            commands::delete_grid,
            commands::save_cell,
            commands::load_cells,
            commands::get_settings,
            commands::update_setting,
            commands::generate_single_cell,
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                info!("Window '{}' closing", window.label());
            }
        })
        .run(tauri::generate_context!())
        .expect("Error while running hagrid Tauri application");
}
