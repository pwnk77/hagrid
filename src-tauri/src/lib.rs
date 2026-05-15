//! Hagrid application entry.

mod agent;
mod cell_status;
mod commands;
mod context;
mod db;
mod embeddings;
mod error;
mod events;
mod graph_sync;
mod llm;
mod mentions;
mod models;
mod orchestrator;
mod pipeline;
mod plan;
mod planner;
mod schema_resolver;
mod state;
mod status;
mod structured_output;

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

        let orchestrator = match LlmRouter::new() {
            Ok(llm) => {
                info!("LlmRouter ready (OpenRouter and/or Ollama).");
                Some(Arc::new(Orchestrator::new(Arc::new(llm))))
            }
            Err(e) => {
                log::warn!("LlmRouter init failed: {}", e);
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
            cancel_generation: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            canceled_plan_runs: Arc::new(tokio::sync::Mutex::new(std::collections::HashSet::new())),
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
            commands::parse_prompt_mentions,
            commands::generate_cells,
            commands::cancel_generation,
            commands::add_context_source,
            commands::list_context_sources,
            commands::remove_context_source,
            commands::search_context,
            commands::export_grid_csv,
            commands::get_context_source_detail,
            commands::run_planner_draft,
            commands::resolve_planner_json,
            commands::record_prompt,
            commands::list_prompt_history,
            commands::sync_graph_edges_cmd,
            commands::get_generation_stats,
            commands::get_enrichment_pipeline_state,
            commands::start_enrichment_pipeline,
            commands::pause_enrichment_pipeline,
            commands::resume_enrichment_pipeline,
            commands::stop_enrichment_pipeline,
            commands::export_grid_json,
            commands::export_grid_xlsx,
            commands::search_prompt_history,
            commands::resolve_schema_plan,
            commands::list_ollama_models,
            commands::preview_csv,
            commands::import_csv_grid,
            commands::list_graph_edges,
            commands::get_cost_summary,
            commands::check_grid_dependency_cycle,
            commands::regenerate_stale_cells,
            commands::preview_grid_prompt_plan,
            commands::confirm_plan_column,
            commands::execute_grid_prompt_plan,
            commands::get_plan_run,
            commands::list_plan_runs,
            commands::cancel_plan_run,
            commands::index_context_source,
            commands::get_context_index_status,
            commands::search_context_chunks,
            commands::preview_retrieved_context,
            commands::preview_hagrid_run,
            commands::execute_hagrid_run,
            commands::get_hagrid_run,
            commands::cancel_hagrid_run,
            // Agent settings and testing commands
            commands::get_hagrid_settings,
            commands::update_hagrid_setting,
            commands::test_model_connection,
            commands::test_structured_output,
            commands::list_available_models,
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                info!("Window '{}' closing", window.label());
            }
        })
        .run(tauri::generate_context!())
        .expect("Error while running hagrid Tauri application");
}
