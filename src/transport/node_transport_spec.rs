use std::{error::Error, sync::{Arc}};

use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{AppState, ServerMetadata, MetadataTypes, transport::node_transport::{ConnectionHandler, ConsoleInterface}};
use crate::Filters;
pub struct ServernameRequest {
    pub ip: String,
}
pub struct DeleteServerRequest {
    pub metadata: MetadataTypes,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct CreateServer {
    pub servername: String,
    pub provider: String,
    pub providertype: String,
    pub location: String,
    pub sandbox: bool,
    pub create: bool,
    pub node: String,
    pub server_metadata: ServerMetadata,
}

pub struct CreateServerRequest {
    // pub metadata: MetadataTypes,
    pub details: CreateServer,
    pub(crate) interface: ConsoleInterface
}


pub struct InitServerRequest {
    pub servername: String,
    pub(crate) interface: ConsoleInterface
}

pub struct StartServerRequest {
    pub(crate) interface: ConsoleInterface
}
pub struct ConnectServerRequest {
    pub(crate) interface: ConsoleInterface
}
pub struct StopServerRequest {
    // metadata: MetadataTypes
}

#[derive(Deserialize, Serialize)]
pub struct CapabilitiesRequest {
    pub capabilities: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub struct SrcAndDest {
    pub(crate) src: String,
    pub(crate) dest: String, 
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase")]
pub enum FileOperation {
    Mv {
        #[serde(flatten)]
        common: SrcAndDest
    },
    Cp {
        #[serde(flatten)]
        common: SrcAndDest
    },
    Zip {
        #[serde(flatten)]
        common: SrcAndDest
    },
    Unzip {
        #[serde(flatten)]
        common: SrcAndDest
    }
}

#[derive(Serialize, Deserialize)]
pub struct MigrateRequest {
    #[serde(flatten)]
    pub common: SrcAndDest,
}

#[derive(Serialize, Deserialize)]
pub struct OperationRequest {
    #[serde(flatten)]
    pub common: SrcAndDest,
}


#[derive(Serialize)]
pub struct SetServerRequest {
    pub servername: String
}

pub struct ServerDataRequest {
}

pub struct FilterRequest {
    //pub(crate) //metadata: MetadataTypes
    pub(crate) filter: Filters,
}

pub struct Ping {}

//InternalTransportable
pub struct IntegrationKeyRequest {
    pub key: Value,
}


#[derive(Deserialize, Serialize, Clone, Default)]
pub enum StateActionType {
    #[default]
    Immediate,
    OnUpdate
}

pub struct ServerStateRequest {
    pub timeout: bool
}

pub struct RemoteFile {
    pub location: String,
    pub stream: Option<flume::Receiver<Vec<u8>>>
}

pub struct FileUploadRequest {
    pub(crate) file: general_networked_filesystem::wrapper::FileRequest,
}


pub struct FileDownloadRequest {
    pub(crate) file: general_networked_filesystem::wrapper::FileRequest,
    pub(crate) task_end: Arc<CancellationToken>
}

pub trait NodeTransportable {
    type Output;
    async fn node_transport(&self, state: &AppState) -> Result<Self::Output, Box<dyn Error + Send + Sync>>;
}

pub trait NodeTransportableMut {
    type Output;
    async fn node_transport(&self, state: &mut AppState) -> Result<Self::Output, Box<dyn Error + Send + Sync>>;
}

pub trait CustomNodeTransportable {
    type Output;
    async fn custom_node_transport(&self, state: &AppState, connection_handler: &ConnectionHandler) -> Result<Self::Output, Box<dyn Error + Send + Sync>>;
}

pub trait StreamTransportable {
    type Output;
    async fn stream_transport(
        &mut self,
        state: Arc<ArcSwap<AppState>>,
    ) -> Result<Self::Output, Box<dyn Error + Send + Sync>>;
}
