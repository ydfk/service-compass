use std::{collections::HashMap, sync::Arc, time::Instant};

use sqlx::SqlitePool;
use tokio::sync::RwLock;

use crate::{config::Config, crypto::SecretBox, passkey::PasskeyService};

#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    pub config: Arc<Config>,
    pub sessions: Arc<RwLock<HashMap<String, Instant>>>,
    pub secrets: Arc<SecretBox>,
    pub passkeys: Arc<PasskeyService>,
}

impl AppState {
    pub fn new(pool: SqlitePool, config: Arc<Config>) -> anyhow::Result<Self> {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let secrets = Arc::new(SecretBox::load(&config)?);
        let passkeys = Arc::new(PasskeyService::new(&config)?);
        Ok(Self {
            pool,
            config,
            sessions: Arc::new(RwLock::new(HashMap::new())),
            secrets,
            passkeys,
        })
    }
}
