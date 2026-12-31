use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct Database {
    pub settings: Settings,
    pub current_server: String,
    pub filter: Filters,
    pub server_index: HashMap<String, ServerIndex>,
    pub last_updated: LastUpdated,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "snake_case", tag = "kind", content = "data")]
pub enum Filters {
    AlternatingLine,
    #[default]
    None,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct Settings {
    pub pre_hook_timeout: Option<u64>,
    pub install_hook_timeout: Option<u64>,
    pub post_hook_timeout: Option<u64>,
    pub process_timeout: Option<u64>,
}

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
pub struct ServerMetadata {
    pub(crate) start_keyword: Option<String>,
    pub(crate) stop_keyword: Option<String>,
}

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
pub struct ServerIndex {
    pub(crate) location: String,
    pub(crate) provider: String,
    pub(crate) providertype: String,
    pub(crate) sandbox: bool,
    pub(crate) server_metadata: Option<ServerMetadata>,
}

impl ServerIndex {
    pub fn new(
        location: String,
        provider: String,
        providertype: String,
        sandbox: bool,
        server_metadata: Option<ServerMetadata>,
    ) -> ServerIndex {
        ServerIndex {
            location,
            provider,
            providertype,
            sandbox,
            server_metadata,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct LastUpdated {
    servers_last_updated: DateTime<Utc>
}