//! Shared Tauri-managed application state.

use std::sync::Arc;
use tokio::sync::Mutex;

use crate::orchestrator::Orchestrator;

pub struct AppState {
    pub db: Arc<Mutex<libsql::Connection>>,
    pub orchestrator: Option<Arc<Orchestrator>>,
}
