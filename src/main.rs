// ALOT of imports, needed given the size of this project in what it covers
// first imports are std ones
use std::collections::HashMap;
use std::convert::Infallible;
use std::fmt::Debug;
use std::{net::SocketAddr, path::Path, sync::Arc};

// Axum is the routing framework, and the backbone to this project helping intergrate the backend with the frontend
// and the general api, redirections, it will take form data and queries and make it easily accessible
// I also use axum_login to take off alot of effort that would be required for authentication


use crate::docker::BuildImageRequest;
use crate::frontend_types::BasicFrontendUser;
use crate::frontend_types::FrontendButtonsListResponse;
use crate::frontend_types::FrontendConsoleInfoResponse;
use crate::frontend_types::FrontendNodeListResponse;
use crate::frontend_types::FrontendServerCreate;
use crate::frontend_types::FrontendServerListResponse;
use crate::frontend_types::FrontendSrcAndDest;
use crate::frontend_types::FrontendUserCreateRequest;
use crate::frontend_types::FrontendUserListResponse;
use crate::frontend_types::FrontendUserResponse;
use crate::frontend_types::FullFrontendUserResponse;
use crate::frontend_types::{FrontendChangeNodeRequest, FrontendNodeCreateRequest};
// use crate::filesystem::{execute_file_operation, FileOperations, TcpFileStream};
// use crate::filesystem::{FsType, send_multipart_over_broadcast};
use crate::http::HeaderMap;
use crate::kubernetes::{BuildDeploymentRequest, ListNodeInfoRequest};
use crate::middleware::from_fn;
use crate::orchestrator::kubernetes::{GetK8sTypeRequest, VerifyIsK8sGameserverRequest};
use crate::transport::node_transport_spec::{FileOperation, InitServerRequest};

use arc_swap::ArcSwap;
use bytes::Bytes;

use axum::http::header;
use axum::Form;
use axum::error_handling::HandleErrorLayer;
use axum::extract::{DefaultBodyLimit, Multipart};
use axum::middleware::{self, Next};
use axum::response::Redirect;
use axum::response::Response;
use axum::routing::any;
use axum::routing::delete;
use axum::{
    Router,
    body::Body,
    extract::{
        Request, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{self, Method, StatusCode},
    response::{
        Html, IntoResponse, Json,
        sse::{Event, Sse},
    },
    routing::{get, post, put},
};
use axum_login::AuthManagerLayer;
use axum_login::AuthUser;
use axum_login::tower_sessions::{MemoryStore, SessionManagerLayer};
use axum_login::{AuthManagerLayerBuilder, AuthnBackend};
use axum_oidc::OidcAuthLayer;
use axum_oidc::OidcClaims;
use axum_oidc::OidcClient;
use axum_oidc::OidcLoginLayer;
use axum_oidc::error::MiddlewareError;
use axum_oidc::{OidcSession, openidconnect::core::CoreGenderClaim};
use axum::extract::FromRequestParts;
use axum_oidc::handle_oidc_redirect;
use axum_oidc::openidconnect::ClientId;
use axum_oidc::openidconnect::ClientSecret;
use axum_oidc::openidconnect::IssuerUrl;
use axum_oidc::openidconnect::Scope;

use dashmap::DashMap;
use networked_filesystem::core::{LsRequest};
use networked_filesystem::wrapper::{Direction, FileSystemHandler};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::{RwLock, mpsc, watch};

use rcon::Connection;
use tokio_util::sync::CancellationToken;
use tower::layer::layer_fn;
use tower::{Layer, Service, ServiceBuilder};


// miscellancious imports, future traits are used because alot of the code is asyncronus and cant fully be contained in tokio
// mime_guess as when I am serving the files, I need to serve it with the correct mime type
// serde_json because I exchange alot of json data between the backend and frontend and to the gameserver
// tokio because when working with alot of networking stuff and things that will take a indeterminent amount of time, async/await is the way to go (for better efficency too)
// chrono for time, tower for cors (TODO:: use less permissive CORS due to potential security risks)
// jsonwebtokens is standard when working with authentication, and bcrypt so I can use password hashs, I explain the authentication methods later
use async_trait::async_trait;
use futures_util::{sink::SinkExt, stream::StreamExt};
use jsonwebtoken::{DecodingKey, TokenData, Validation, decode};
use mime_guess::from_path;
// use serde;
use futures_util::{stream, Stream};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Notify;
use tokio::time::interval;
use tokio::{
    fs as tokio_fs,
    net::{TcpListener, TcpStream},
    sync::{Mutex, broadcast},
    time::Duration,
};
use tower_http::cors::{Any as CorsAny, CorsLayer};

use std::error::Error;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use sysinfo::{System};

static CONNECTION_COUNTER: AtomicUsize = AtomicUsize::new(0);

mod database;

// JsonDatabase is only something that would be unique to Json and not any other database managed by sqlx
#[cfg(all(not(feature = "full-stack"), not(feature = "database")))]
use database::database::JsonBackend;

// Both database files and any more should have these structs
use database::database::{databasespec::{RetrieveElement, ModifyElementData, User, Node, DatabaseError, Element, UserPerm, NodeTimestamps, UserTimestamps,
    NodesDatabase, UserDatabase, SettingsDatabase, ServerDatabase, ButtonsDatabase,IntergrationsDatabase, Button, Server, NodeEnabled, NodeType, Intergration, K8sType, Settings, Filters, ServerMetadata, K8sNode, UserSettings, UserType,
    resolve_database_error_into_statuscode
}, Database};

mod frontend_types;
mod transport;

use crate::transport::node_transport::{ConnectionHandler, ConsoleInterface};
use crate::transport::node_transport::try_initial_connection;
use crate::transport::node_transport::{
    connect_to_server,
};
use crate::transport::node_transport_spec::{
    ConnectServerRequest, CreateServerRequest, CustomNodeTransportable, DeleteServerRequest, FileDownloadRequest, FileUploadRequest, FilterRequest, IntegrationKeyRequest, MigrateRequest, NodeTransportable, Ping, ServerDataRequest, ServerStateRequest, ServernameRequest, SetServerRequest, StartServerRequest, StateActionType, StopServerRequest, StreamTransportable
};


#[cfg(feature = "grpc_experimental")]
use networked_filesystem::wrapper::IntoStream;

// // Docker AND kubernetes would be enabled with a standard deployment
// // as you wouldnt need the docker module (or the k8s module) for barebones testing
mod orchestrator;
pub use docker::local::DockerLocalRequest;
pub use kubernetes::local::KubeLocalRequest;
pub use orchestrator::docker;
pub use orchestrator::kubernetes;

#[cfg(feature = "full-stack")]
use kube::Client;

#[cfg(feature = "full-stack")]
use crate::orchestrator::kubernetes::local::K8sLocalClient;

#[cfg(not(feature = "full-stack"))]
#[derive(Clone)]
pub struct K8sLocalClient {
    pub k8s_client: Client,
    pub docker_info: String,
}

use crate::orchestrator::transport::node_transport::{K8sRemoteClient, KubeRemoteRequest};

// This part would potentially be removed later
// I like these defaults for testing, and for the moment I doubt anyone would object
// but at some point this will be removed in favor of testing with ENV varibles
#[cfg(not(feature = "full-stack"))]
static STATIC_NODE_URL: &str = "127.0.0.1:8082";

#[cfg(not(feature = "full-stack"))]
static STATIC_LOCAL_URL: &str = "127.0.0.1:8083";

#[cfg(not(feature = "full-stack"))]
static K8S_WORKS: bool = false;

// TODO: consider having some feature thats aware if docker is avalible or not
#[cfg(not(feature = "docker"))]
static DOCKER_WORKS: bool = false;

static KUBE_ORCHESTRATOR_URL: &str = "gameserver-kube-orchestrator:8080";

#[cfg(feature = "full-stack")]
static STATIC_NODE_URL: &str = "gameserver-service:8080";

#[cfg(feature = "full-stack")]
static STATIC_LOCAL_URL: &str = "127.0.0.1:8080";

// K8S_WORKS needs to be true in the case where the full stack is running and not if that is not the case
// to avoid calling the dummy functions
#[cfg(feature = "full-stack")]
static K8S_WORKS: bool = true;

#[cfg(feature = "docker")]
static DOCKER_WORKS: bool = true;

// dummy client and function
#[cfg(not(feature = "full-stack"))]
#[derive(Clone, Debug)]
pub struct Client;

#[cfg(not(feature = "full-stack"))]
impl Client {
    async fn try_default() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Err("This should not be running".into())
    }
}

// The database connection would be avalible in the full-stack or explicit database testing
// which in this case means postgres
#[cfg(any(feature = "full-stack", feature = "database"))]
async fn first_connection() -> Result<sqlx::Pool<sqlx::Postgres>, sqlx::Error> {
    // TODO: use get_env_or_arg here?
    // The user should be able to customize alot about where the database is, how to authenticate with it,
    // whether it is being ran with the full stack or not, hence the env varibles with sensible defaults
    let db_user = std::env::var("POSTGRES_USER").unwrap_or("gameserver".to_string());
    let db_password = std::env::var("POSTGRES_PASSWORD").unwrap_or("gameserverpass".to_string());
    let db = std::env::var("POSTGRES_DB").unwrap_or("gameserver_db".to_string());
    let db_port = std::env::var("POSTGRES_PORT").unwrap_or("5432".to_string());
    let db_host = std::env::var("POSTGRES_HOST").unwrap_or("gameserver-postgres".to_string());

    // initial connection which is returned
    sqlx::postgres::PgPool::connect(&format!(
        "postgres://{}:{}@{}:{}/{}",
        db_user, db_password, db_host, db_port, db
    ))
    .await
}

// for the default testing environment, it should be json
// due to reduced complexity, and currently at the time of writing this
// dependency issues, so unless you are testing the postgres db itself with this project
// the json backend MIGHT be sufficent, but at the time of writing this I have not made the json backend work
#[cfg(all(not(feature = "full-stack"), not(feature = "database")))]
async fn first_connection() -> Result<JsonBackend, String> {
    Ok(JsonBackend::new(None))
}

// varibles which determines stuff about the tcp connection to the gameserver for data exchange
const CONNECTION_RETRY_DELAY: Duration = Duration::from_secs(2);
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(3);
const CHANNEL_BUFFER_SIZE: usize = 32;

// MessagePayload is how most data are exchanged between the gameserver, and the backend (sometimes the frontend)
// TODO: Consider merging CommandPayload, and IncomingMessage, and their corrosponding metadata varients
// (if i dont replace them with their metadata varients first), as originally I thought it would be good
// to know what data is passing through where but i think it might be creating more confusion
#[derive(Debug, Serialize, Deserialize)]
struct MessagePayload {
    r#type: String,
    message: String,
    authcode: String,
}
// MessagePayloadWithMetadata should replace MessagePayload at some point
// As the name implies, its the same aside from the metadata feild
// TODO: Replace MessagePayload with this
#[derive(Debug, Serialize, Deserialize)]
struct MessagePayloadWithMetadata {
    r#type: String,
    message: String,
    metadata: MetadataTypes,
    authcode: String,
}

// For very simple messages like pings that need no added complexity
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct SimpleMessage {
    message: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct SimpleMesagePayload {
    message: String,
    authcode: String,
}

// more modern version of incoming message, i only keep incomingMessage for now as it will take a bit of effort to change it all to support the new types
// TODO: replace IncomingMessage with IncomingMessageWithMetadata
#[derive(Debug, Deserialize, Serialize, Clone)]
struct IncomingMessageWithMetadata {
    message: String,
    #[serde(rename = "type")]
    message_type: String,
    metadata: MetadataTypes,
    authcode: String,
}

// TODO: Is this truely nessesary for the RCON response?
// Could I use SimpleMessage instead?
#[derive(Debug, Serialize, Deserialize)]
struct UnauthenticatedMessagePayload {
    r#type: String,
    message: String,
}

#[derive(Debug)]
pub enum StreamResult {
    Init,
    Done,
    Active,
    Reconnect(String, String),
    Error(Box<dyn Error + Send + Sync>)
}

// #[derive(PartialEq)]
#[derive(Default)]
pub struct NodeWithConn {
    name: String,
    ip: String,
    status: NodeStatus,
    enabled: NodeEnabled,
    nodetype: NodeType,
    k8s_type: K8sType,
    servers: Vec<String>,
    timestamps: NodeTimestamps,
    connection: Option<Arc<ConnectionHandler>>
}
impl Clone for NodeWithConn {
    fn clone(&self) -> NodeWithConn {
        NodeWithConn {
            name: self.name.clone(),
            ip: self.ip.clone(),
            nodetype: self.nodetype.clone(),
            status: self.status.clone(),
            enabled: self.enabled.clone(),
            k8s_type: self.k8s_type.clone(),
            servers: self.servers.clone(),
            connection: self.connection.clone(),
            timestamps: NodeTimestamps::default(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(tag = "kind", content = "data")]
enum MetadataTypes {
    None,
    Server {
        servername: String,
        provider: String,
        providertype: String,
        location: String,
        sandbox: bool,
        create: bool,
        server_metadata: Option<ServerMetadata>,
    },
    Filter(Filters),
    DeleteServerFiles(bool),
    DeleteServer {
        delete_server_name: String,
        delete_server_files: bool,
    },
    // TODO: remove these types in favor of explicit handling
    String(String),
    Boolean(bool),
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(tag = "kind", content = "data")]
enum IntegrationCommands {
    MinecraftEnableRcon(serde_json::Value),
    MinecraftDisableRcon(serde_json::Value),
}

#[derive(Clone)]
enum OrchestratorClients {
    K8sLocal(K8sLocalClient),
    K8sRemote(K8sRemoteClient),
    Docker(String),
    None,
}

// console output is sometimes contained within the data feild of json, but this also might be redundant
#[derive(Debug, Deserialize, Serialize)]
pub struct InnerData {
    data: String,
    #[serde(rename = "type")]
    message_type: String,
}

#[derive(Debug, Serialize)]
pub struct SignInResponse {
    username: String,
}

#[derive(Debug, Deserialize, Serialize)]
struct Statistics {
    used_memory: u64,
    total_memory: u64,
    core_data: Vec<f32>,
    metadata: String,
}

// May be redundant, but this is a struct for incoming messages
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct IncomingMessage {
    message: String,
    #[serde(rename = "type")]
    message_type: String,
    authcode: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct AuthTcpMessage {
    password: String,
}

// useful and not outdated because in this case the message is a Value, as in its not a predefined data type
#[derive(Debug, Deserialize, Serialize, Clone)]
struct IncomingMessageWithValue {
    message: Value,
    #[serde(rename = "type")]
    message_type: String,
    authcode: String,
}

// #[derive(Debug, Deserialize, Serialize, Clone)]
// struct SrcAndDest {
//     src: ApiCalls,
//     dest: ApiCalls,
//     metadata: String,
// }

#[derive(Debug, Deserialize, Serialize, Clone)]
struct OidcAdditionalClaims {
    user_perms: Option<Vec<UserPerm>>,
    user_settings: Option<UserSettings>,
    persist: bool
}

impl axum_oidc::openidconnect::AdditionalClaims for OidcAdditionalClaims {}
impl axum_oidc::AdditionalClaims for OidcAdditionalClaims {}

struct OidcSessionWrapper(tower_sessions::Session);

impl<S: Send + Sync> FromRequestParts<S> for OidcSessionWrapper {
    type Rejection = <tower_sessions::Session as FromRequestParts<S>>::Rejection;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        tower_sessions::Session::from_request_parts(parts, state)
            .await
            .map(Self)
    }
}

impl<AC: axum_oidc::AdditionalClaims> axum_oidc::Session<AC> for OidcSessionWrapper {
    type Error = tower_sessions::session::Error;

    async fn get(&self) -> Result<OidcSession<AC, CoreGenderClaim>, Self::Error> {
        Ok(self.0.get("axum-oidc").await?.unwrap_or_default())
    }

    async fn set(&mut self, value: OidcSession<AC, CoreGenderClaim>) -> Result<(), Self::Error> {
        self.0.insert("axum-oidc", value).await
    }
}


#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub enum CommonStatus {
    Unknown,
    Up,
    Healthy,
    #[default]
    Down,
    Unhealthy,
}

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub enum NodeStatus {
    Unknown,
    Connected,
    Healthy,
    Disconnecting,
    #[default]
    Disconnected,
    Unhealthy,
}
impl Into<CommonStatus> for NodeStatus {
    fn into(self) -> CommonStatus {
        match self {
            NodeStatus::Unknown => CommonStatus::Unknown,
            NodeStatus::Connected => CommonStatus::Up,
            NodeStatus::Healthy => CommonStatus::Healthy,
            NodeStatus::Disconnecting => CommonStatus::Down,
            NodeStatus::Disconnected => CommonStatus::Down,
            NodeStatus::Unhealthy => CommonStatus::Unhealthy,
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub struct ServerStatusInfo {
    stage: Stage,
    status: ServerStatus
}

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub enum ServerStatus {
    Unknown,
    Up,
    Healthy,
    #[default]
    Down,
    // Stopping,
    Unhealthy,
}

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub enum Stage {
    #[default]
    None,
    PreHook,
    Install,
    PostHook,
    Created,
    Start
}

impl Into<CommonStatus> for ServerStatus {
    fn into(self) -> CommonStatus {
        match self {
            ServerStatus::Unknown => CommonStatus::Unknown,
            ServerStatus::Up => CommonStatus::Up,
            ServerStatus::Healthy => CommonStatus::Healthy,
            ServerStatus::Down => CommonStatus::Down,
            ServerStatus::Unhealthy => CommonStatus::Unhealthy,
        }
    }
}

#[derive(Clone, Debug)]
enum Intention {
    Stopping,
    Netrual,
    Starting, 
    Creating
}

#[derive(Clone, Debug)]
enum ConnectionStatus {
    Connected,
    None
}

#[derive(Clone)]
pub struct UserClient {
    current_observing_process: Option<String>,
    open_websockets: Arc<AtomicUsize>,
    server_change_event: Arc<Notify>,
    connection_status: watch::Sender<ConnectionStatus>
}
pub trait Logger {

}

enum LoggingStatus {
    None,
}

#[derive(Debug)]
pub enum StatusMethod {
    Poll,
    OnUpdate,
    None
}

#[derive(Clone)]
pub struct ServerProcesses {
    name: String,
    logging_status: watch::Sender<LoggingStatus>,
    logger: Option<Arc<Box<dyn Logger + Send + Sync>>>,
    observing_users: Arc<AtomicUsize>,
    change_console_event: Arc<Notify>,
    console_interface: ConsoleInterface,
    poll_server_event: Arc<Notify>,
    rcon_connection: Option<Arc<Mutex<Connection<TcpStream>>>>,
    status_method: watch::Sender<StatusMethod>,
    status: ServerStatus,
    stage: Stage,
    intention: watch::Sender<Intention>
}

#[derive(Clone, Debug)]
pub enum ServerCheckEvent {
    Add(String),
    Remove(String),

    Clear,
    None
} 

// AppState, this is a global struct which will be used to store data needed across the application like in routes and etc
// which includes the sender and reciver to the tcp connection for gameserver, the websocket sender (receiver only needs to be managed by its own handler)
// the base path like if all the routes are prefixed with something like /gameserver-rs which is the default for my testing deployment, and database as its needed frequently
// for user information and etc
#[derive(Clone)]
pub struct AppState {
    additonal_nodes: DashMap<String, NodeWithConn>,
    current_node: Option<NodeWithConn>,
    user_clients: Arc<DashMap<i128, Arc<RwLock<UserClient>>>>,
    server_processes: Arc<DashMap<String, Arc<ArcSwap<ServerProcesses>>>>,
    server_check_event: watch::Sender<ServerCheckEvent>,
    base_path: String,
    client: OrchestratorClients,
    database: database::database::Database,
    lock: Arc<AtomicBool>,
    filesystem: FileSystemHandler, 
}

// Looks for a env varible, if its not found, try the specified default, if none is found it will use the default of whatever that type is
fn get_env_var_or_arg<T>(env_var: &str, default: Option<T>) -> Option<T>
where
    T: std::str::FromStr + Clone,
{
    env::var(env_var)
        .ok()
        .and_then(|s| s.parse::<T>().ok())
        .or(default)
}

async fn ensure_admin_user(database: Database) -> Result<(), Box<dyn Error + Send + Sync>> {
    let enable_admin_user = std::env::var("ENABLE_ADMIN_USER").unwrap_or_default() == "true";
    let admin_user = std::env::var("ADMIN_USER").unwrap_or_default();
    let admin_password = std::env::var("ADMIN_PASSWORD").unwrap_or_default();

    let password_hash = bcrypt::hash(admin_password, bcrypt::DEFAULT_COST)
        .map_err(|_| "error creating password hash")?;

    let user = User {
        username: admin_user,
        password_hash: Some(password_hash),
        user_perms: vec![UserPerm {
            perm: "admin".to_string(),
            scope: "all".to_string(),
        }],
        user_type: UserType::Regular,
        settings: UserSettings::default(),
        timestamps: UserTimestamps::default()
    };

    if enable_admin_user {
        let _ = database
            .create_user_in_db(user)
            .await?;
    }
    Ok(())
}

// TODO: consider making this an entire struct with its own internal state management?
async fn spawn_server_background_tasks(
    arc_state: Arc<ArcSwap<AppState>>,
) {

    // TODO: consider interrupts instead of polling
    tokio::spawn(async move {
        let server_check_event = arc_state.load().server_check_event.clone();
        let mut server_check_event_rx = server_check_event.subscribe();
        let pending_process_status_events_lock: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        loop {
            let current_server_check_event = (*server_check_event.borrow()).clone();
            if let ServerCheckEvent::Add(new_server) = current_server_check_event {
                if let Ok(mut pending_process_status_events) = pending_process_status_events_lock.try_lock() {
                    pending_process_status_events.push(new_server.clone());
                }

                let _ = server_check_event.send(ServerCheckEvent::None);
                let inner_server_check_event = server_check_event.clone();
                let inner_server_check_event_rx = server_check_event.subscribe().clone();
                let inner_arc_state = arc_state.clone();
                let state = arc_state.load();

                let process_guard = state.server_processes.get(&new_server).unwrap();
                let mut console_interface = process_guard.load().console_interface.clone();
                drop(process_guard);
                tokio::spawn(async move {
                    let _ = console_interface.spawn(inner_arc_state).await;
                });

                let inner_pending_process_status_events = pending_process_status_events_lock.clone();
                let inner_arc_state = arc_state.clone();
                tokio::spawn(async move {
                    'server_status_task: loop {
                        let inner_arc_state = inner_arc_state.clone();
                        let state = inner_arc_state.load();
                        let process_guard = state.server_processes.get(&new_server).unwrap().clone();
                        let status_method = &process_guard.load().status_method.clone();
                        let mut status_method_rx = status_method.subscribe();
                        if matches!(*status_method.borrow(), StatusMethod::Poll) {
                            let mut interval = tokio::time::interval(Duration::from_secs(10));
                            loop {
                                let server_state_request = ServerStateRequest { 
                                    timeout: true
                                };
                                if let Ok(status_info) = server_state_request.node_transport(&state).await {
                                    if process_guard.load().status != status_info.status {
                                        let mut updated_process = (*process_guard.load_full()).clone();
                                        updated_process.status = status_info.status;
                                        process_guard.store(Arc::new(updated_process));
                                    }  
                                    if process_guard.load().stage != status_info.stage {
                                        let mut updated_process = (*process_guard.load_full()).clone();
                                        updated_process.stage = status_info.stage;
                                        process_guard.store(Arc::new(updated_process));
                                    }
                                }
                                if !matches!(*status_method.borrow(), StatusMethod::Poll){
                                    break;
                                }

                                let server_check_event = inner_server_check_event_rx.borrow().clone();
                                if let ServerCheckEvent::Remove(ref server) = server_check_event {
                                    if new_server == *server {
                                        break 'server_status_task;
                                    }
                                }
                                if let ServerCheckEvent::Add(server) = server_check_event {
                                    if new_server == *server {
                                        if let Ok(mut pending_servers) = inner_pending_process_status_events.try_lock() {
                                            if pending_servers.contains(&new_server){
                                                pending_servers.retain(|s| *s != new_server);
                                                let _ = inner_server_check_event.send_replace(ServerCheckEvent::None);
                                            } else {
                                                break 'server_status_task;
                                            }
                                        }
                                    }
                                }
                                let process = process_guard.load();
                                if matches!(*process.intention.borrow(), Intention::Stopping){
                                    if matches!(process.status, ServerStatus::Down){
                                        process.intention.send_replace(Intention::Netrual);
                                        drop(process);
                                        let _ = inner_server_check_event.send_replace(ServerCheckEvent::Remove(new_server));
                                        break 'server_status_task;
                                    } 
                                } else if matches!(*process.intention.borrow(), Intention::Creating){
                                    if matches!(process.stage, Stage::Created) || matches!(process.stage, Stage::Start) {
                                        process.intention.send_replace(Intention::Netrual);
                                        
                                        if let Ok(Some(server)) = state.database.get_from_servers_database(&process.name).await {
                                            let _ = state.database.edit_server_in_db(ModifyElementData {
                                                element: Element::Server(Server {
                                                    servername: server.servername,
                                                    provider: server.provider,
                                                    providertype: server.providertype,
                                                    location: server.location,
                                                    sandbox: server.sandbox,
                                                    created: true,
                                                    node: server.node,
                                                    server_metadata: server.server_metadata,
                                                }),
                                                jwt: "".into(),
                                                require_auth: false,
                                            }).await;
                                        }
                                    }
                                }
                                interval.tick().await;
                            }
                        } else if matches!(*status_method.borrow(), StatusMethod::OnUpdate){
                            let mut server_state_request = ServerStateRequest {
                                timeout: false
                            };
                            if let Ok(mut rx) = server_state_request.stream_transport(inner_arc_state.clone()).await {
                                loop {
                                    let status_info = rx.borrow().clone();
                                    if status_info.status != process_guard.load().status {
                                        let mut inner_process = (*process_guard.load_full()).clone();
                                        inner_process.status = status_info.status;
                                        process_guard.store(Arc::new(inner_process));
                                    }   
                                    let server_check_event = inner_server_check_event_rx.borrow().clone();
                                    if let ServerCheckEvent::Remove(ref server) = server_check_event {
                                        if new_server == *server {
                                            break 'server_status_task;
                                        }
                                    }
                                    if let ServerCheckEvent::Add(server) = server_check_event {
                                        if new_server == *server {
                                            let mut pending_servers = inner_pending_process_status_events.lock().await;
                                            if pending_servers.contains(&new_server){
                                                pending_servers.retain(|s| *s != new_server);
                                                let _ = inner_server_check_event.send_replace(ServerCheckEvent::None);
                                            } else {
                                                break 'server_status_task;
                                            }
                                        }
                                    }
                                    let process = process_guard.load();
                                    if matches!(*process.intention.borrow(), Intention::Stopping){
                                        if matches!(process.status, ServerStatus::Down){
                                            process.intention.send_replace(Intention::Netrual);
                                            let _ = inner_server_check_event.send_replace(ServerCheckEvent::Remove(new_server));
                                            break 'server_status_task;
                                        } 
                                    } else if matches!(*process.intention.borrow(), Intention::Creating){
                                        if matches!(process.stage, Stage::Created) || matches!(process.stage, Stage::Start) {
                                            process.intention.send_replace(Intention::Netrual);
                                            
                                            if let Ok(Some(server)) = state.database.get_from_servers_database(&process.name).await {
                                                let _ = state.database.edit_server_in_db(ModifyElementData {
                                                    element: Element::Server(Server {
                                                        servername: server.servername,
                                                        provider: server.provider,
                                                        providertype: server.providertype,
                                                        location: server.location,
                                                        sandbox: server.sandbox,
                                                        created: true,
                                                        node: server.node,
                                                        server_metadata: server.server_metadata,
                                                    }),
                                                    jwt: "".into(),
                                                    require_auth: false,
                                                }).await;
                                            }
                                        }
                                    }
                                    let _ = rx.changed().await;
                                } 
                            }
                        } else {
                            if matches!(*process_guard.load().intention.borrow(), Intention::Stopping){
                                if matches!(process_guard.load().status, ServerStatus::Down){
                                    process_guard.load().intention.send_replace(Intention::Netrual);
                                    let _ = inner_server_check_event.send_replace(ServerCheckEvent::Remove(new_server));
                                    break 'server_status_task;
                                } 
                            }
                            if let ServerCheckEvent::Remove(server) = &*inner_server_check_event_rx.borrow() {
                                if new_server == *server {
                                    break;
                                }
                            }
                            if let ServerCheckEvent::Clear = &*inner_server_check_event_rx.borrow() {
                                break;
                            }
                        }
                        let _ = status_method_rx.changed().await;
                    }
                });
            }
            let current_server_check_event = server_check_event.borrow().clone();
            if let ServerCheckEvent::Remove(ref server) = current_server_check_event {
                let state = arc_state.load();
                match state.server_processes.remove(server) {
                    Some((_, process)) => {
                        process.load().console_interface.close();
                    }
                    None => {
                        println!("remove: {server} not in map")
                    },
                }
            }
            if let ServerCheckEvent::Clear = current_server_check_event {
                let state = arc_state.load();
                let mut server_processes: Vec<_> = state.server_processes
                    .iter()
                    .map(|e| (e.key().clone(), e.value().clone()))
                    .collect(); 
                for (_, process) in &server_processes {
                    process.load().console_interface.close();
                };
                server_processes.clear();
            }
            let _ = server_check_event_rx.changed().await;
        }
    });
}

async fn establish_connection(
    name_option: Option<String>,
    arc_state: Arc<ArcSwap<AppState>>,
    url: String,
    end_if_timeout: bool,
// ) -> Result<watch::Receiver<StreamResult>, Box<dyn Error + Send + Sync>> {
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let handler = connect_to_server(arc_state.clone(), url.clone(), end_if_timeout).await?;

    let mut state: AppState = (*arc_state.load_full()).clone();

    let name = {
        if let Some(name) = name_option {
            name
        } else {
            let server_name_request = ServernameRequest { ip: url.clone() };
            server_name_request.custom_node_transport(&state, &handler).await.unwrap()
        }
    };

    let node_with_connection = NodeWithConn { 
        name: name.clone(), 
        ip: url.clone(),  
        connection: Some(Arc::new(handler)),
        ..Default::default()
    };


    if state.database.get_from_nodes_database(&name).await?.is_none(){
        let node = Node {
            nodename: name,
            ip: url,
            nodetype: NodeType::Inbuilt,
            ..Default::default()
        };
        state.database.create_nodes_in_db(ModifyElementData { element: Element::Node(node), jwt: "".to_string(), require_auth: false }).await?;
    }

    // let (client_option, database) = {
    //         let state = arc_state.load();
    //         (state.client.clone(), state.database.clone())
    //     };

    // let node_enabled = if let OrchestratorClients::K8sLocal(client) = client_option {
    //     // let client_clone = client.clone();
    //     let ip_clone = url.to_string();
    //     let request = VerifyIsK8sGameserverRequest { server: ip_clone };
    //     match tokio::time::timeout(
    //         std::time::Duration::from_millis(100),
    //         request.execute_locally(client.clone()),
    //     )
    //     .await
    //     {
    //         Ok(Err(e)) => return Err("Error verifying that the node is a k8s gameserver".into()),
    //         Ok(Ok(true)) => NodeEnabled::ImmutablyEnabled,
    //         _ => NodeEnabled::Enabled,
    //     }
    // } else {
    //     NodeEnabled::Enabled
    // };
    // let k8s_type = if let OrchestratorClients::K8sLocal(client) = &state.client {
    //         let request = VerifyIsK8sGameserverRequest {
    //             server: url.to_string(),
    //         };
    //         match request.execute_locally(client.clone()).await {
    //             Ok(is_gameserver) => {
    //                 let request = GetK8sTypeRequest {
    //                     server: url.to_string(),
    //                 };
    //                 match request.execute_locally(client.clone()).await {
    //                     Ok(k8s_type) => k8s_type,
    //                     Err(e) => return Err("issue getting the k8s type".into()),
    //                 }
    //             }
    //             Err(e) => return Err("issue verifying tje node is k8s".into())
    //         } 
    //     } else {
    //         K8sType::None
    //     };

    // let node_type = if let OrchestratorClients::K8sLocal(client) = &state.client {
    //     let request = VerifyIsK8sGameserverRequest {
    //         server: url.to_string(),
    //     };
    //     match request.execute_locally(client.clone()).await {
    //         Ok(is_gameserver) => {
    //             if is_gameserver {
    //                 NodeType::Inbuilt
    //             } else {
    //                 NodeType::Custom(None)
    //             }
    //         }
    //         Err(e) => return Err("issue verifying the node is a k8s one".into())
    //     } 
    // } else {
    //     NodeType::Custom(None)
    // };

    state.current_node = Some(node_with_connection);
    arc_state.store(Arc::new(state.clone()));

    Ok(())
}


// main function handles the initial connection
// initilizing the database struct, getting and setting the base path as well as alot of defaults in AppState
// trying the initial tcp connection to gameserver, and considering creating it if it doesnt exist, and will continually try to make a connection with it
// until successful, then it will serve the webserver (maybe the pinging for gameserver should not be a requirement for the webserver to run)
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    println!("Starting server...");
    // console_subscriber::init();

    let conn = first_connection().await?;
    let database = database::database::Database::new(Some(conn));

    let database_conn_result = database.ensure_database_conn().await;

    let _ = ensure_admin_user(database.clone()).await;

    if let Err(err) = database_conn_result {
        println!("{}", err);
    }

    let base_path = std::env::var("SITE_URL")
        .map(|s| {
            let mut s = s.trim().to_string();
            if !s.is_empty() {
                if !s.starts_with('/') {
                    s.insert(0, '/');
                }
                if s.ends_with('/') && s != "/" {
                    s.pop();
                }
            }
            s
        })
        .unwrap_or_default();

    let config_node_url = get_env_var_or_arg("NODEURL", Some(STATIC_NODE_URL.to_string())).unwrap();
    let config_local_url =
        get_env_var_or_arg("LOCALURL", Some(STATIC_LOCAL_URL.to_string())).unwrap();

    // Overrides for testing or specific cases where how it works a setup may be diffrent
    let enable_k8s_client: bool = get_env_var_or_arg("ENABLE_K8S_CLIENT", Some(true)).unwrap();
    let force_rebuild: bool = get_env_var_or_arg("FORCE_REBUILD", Some(false)).unwrap();
    let build_docker_image: bool = get_env_var_or_arg("BUILD_DOCKER_IMAGE", Some(true)).unwrap();
    let build_deployment: bool = get_env_var_or_arg("BUILD_DEPLOYMENT", Some(true)).unwrap();
    let dont_override_conn_with_k8s: bool =
        get_env_var_or_arg("DONT_OVERRIDE_CONN_WITH_K8S", Some(true)).unwrap();

    // TODO:
    // consider if I should not have enable_initial_connection and instead if initial_connection_attempts dont
    // try to connect to the server
    let enable_initial_connection: bool =
        get_env_var_or_arg("ENABLE_INITIAL_CONNECTION", Some(true)).unwrap();
    let initial_connection_attempts: u64 =
        get_env_var_or_arg("INITIAL_CONNECTION_ATTEMPTS", Some(5)).unwrap();
    let initial_connection_timeout: u64 =
        get_env_var_or_arg("INITIAL_CONNECTION_TIMEOUT", Some(2)).unwrap();

    // Sets the client to be None, unless there is an orchestrator configured or if the relevent feature flag is enabled
    // for the orchestrator to work inbuilt to the server
    let mut client: OrchestratorClients = OrchestratorClients::None;
    if enable_k8s_client {
        if let Ok(k8s_orchestrator_url) = env::var("K8S_ORCHESTRATOR_URL") {
            match K8sRemoteClient::connect(k8s_orchestrator_url).await {
                Ok(k8s_client) => client = OrchestratorClients::K8sRemote(k8s_client),
                Err(e) => {
                    println!("{:#?}", e);
                }
            }
        } else if K8S_WORKS {
            // let k8s_orchestrator_location = get_env_var_or_arg("K8S_ORCHESTRTOR_TYPE", Some("Local".into())).unwrap();
            // if k8s_orchestrator_location == "Local" {
            client = OrchestratorClients::K8sLocal(K8sLocalClient {
                k8s_client: Client::try_default().await?,
                docker_info: String::new(),
            });
            // } else {
            //     client = Clients::K8sRemote(K8sRemoteClient {
            //     });
            // }
        }
    }

    let mut node_url: String = config_node_url.to_string();
    if !dont_override_conn_with_k8s {
        let request = kubernetes::GetK8sGameserversRequest {
            // connection: inner_client.clone(),
        };
        if let OrchestratorClients::K8sLocal(ref inner_client) = client {
            if let Ok(Some(url_result)) = request.execute_locally(inner_client.clone()).await {
                node_url = url_result.clone();
            } else {
                println!(
                    "Could not get a successful url for a existing gameserver, will try the fallback url"
                )
            }
        }
        if let OrchestratorClients::K8sRemote(ref inner_client) = client {
            if let Ok(Some(url_result)) = request.execute_remote(inner_client.clone()).await {
                node_url = url_result.clone();
            } else {
                println!(
                    "Could not get a successful url for a existing gameserver, will try the fallback url"
                )
            }
        }
    }
    let mut nodes: DashMap<String, NodeWithConn> = DashMap::new();
    if let Ok(db_nodes) = database.fetch_all_nodes().await {
        nodes = db_nodes
            .into_iter()
            .map(|node| (node.nodename.clone(), NodeWithConn {
                name: node.nodename,
                nodetype: node.nodetype,
                ip: node.ip,
                ..Default::default()
            }))
            .collect()
    }


    let mut rcon_connection: Option<Arc<Mutex<Connection<TcpStream>>>> = None;
    if let Ok(retrived_db) = database.get_settings().await {
        if retrived_db.enabled_rcon {
            rcon_connection = match Connection::builder()
                .enable_minecraft_quirks(true)
                .connect(&retrived_db.rcon_url, &retrived_db.rcon_password)
                .await
            {
                Ok(conn) => Some(Arc::new(Mutex::new(conn))),
                Err(e) => {
                    eprintln!("Failed to connect to RCON: {}", e);
                    None
                }
            }
        }
    }

    let (fs_sender_tx, fs_sender_rx) = flume::unbounded();
    //let (fs_receiver_tx, fs_receiver_rx) = flume::unbounded();

    let filesystem =
        FileSystemHandler::new(fs_sender_tx, fs_sender_rx, Direction::Server);

    // let cached_status_type = watch::channel(String::new()).0;
    let (server_process_event_tx, _) = watch::channel(ServerCheckEvent::None); 

    // use everything so far to make the app state
    let state: AppState = AppState {
        // tx: tx,
        // rx: rx,
        user_clients: Arc::new(DashMap::new()),
        server_check_event: server_process_event_tx,
        // ws_tx: ws_tx.clone(),
        // ws_rx: ws_rx.resubscribe(),
        // server_console: None,
        server_processes: Arc::new(DashMap::new()),
        // server_start_event: Arc::new(Notify::new()),
        base_path: base_path.clone(),
        current_node: None,
        database: database.clone(),
        client,
        additonal_nodes: nodes,
        // cached_status_type,
        // poll_server_event: Arc::new(Notify::new()),
        // rcon_connection,
        // current_server,
        lock: Arc::new(AtomicBool::new(false)),
        filesystem,
    };


    let multifaceted_state: Arc<ArcSwap<AppState>> = Arc::new(ArcSwap::new(Arc::new(state)));
    // let _ = load_settings(None, multifaceted_state.clone()).await;

    // CORS are currently very permissive
    let cors = CorsLayer::new()
        .allow_origin(CorsAny)
        .allow_methods([Method::GET, Method::POST])
        .allow_headers(CorsAny);

    let session_store = MemoryStore::default();
    // TODO:
    // In the future, once cookies work, improve overrall https support
    // there was an issue where users could not log in because cookies have the Secure flag
    // but the site is http, which causes the cookie to be blocked
    // meaning every request to protected routes had no session and redirected back to login
    let session_layer = SessionManagerLayer::new(session_store.clone())
        .with_secure(false)
        .with_same_site(tower_sessions::cookie::SameSite::Lax)
        .with_http_only(false)
        .with_path("/")
        .with_name("gameserver_session");

    let backend = Backend::new(database);
    let auth_layer: AuthManagerLayer<Backend, MemoryStore> =
        AuthManagerLayerBuilder::new(backend, session_layer.clone()).build();

    let (fallback_router, maybe_oidc_layer) =
        routes_static(multifaceted_state.clone()).await;

    let upload_router = Router::new()
        .route("/api/upload", post(upload))
        .layer(DefaultBodyLimit::max(500 * 1024 * 1024));

    // the main route, this serves all the api stuff that wont be behind a login, but I handle the main routes in routes_static for better control
    // over the authentication flow, if the api could be publically accessible in the future, you would need a diffrent way to authenticate with a api
    let inner = Router::new()
        .route("/api/nodes", get(get_nodes))
        .route("/api/buttons", get(get_buttons))
        .route("/api/servers", get(get_servers))
        .route("/api/users", get(users))
        .route("/api/ws", get(ws_handler))
        .route("/api/download/{*wildcard}", get(stream_file_download))
        .route("/api/operations/{*wildcard}", post(file_operations))
        .route("/api/statistics", get(statistics))
        .route("/api/getsettings", get(get_settings))
        .route("/api/awaitstatus/{*wildcard}", get(ongoing_server_status))
        .route("/api/intergrations", get(get_integrations))
        .route("/api/getcurrentnode", get(fetch_current_node))
        .route("/api/ping", post(ping))
        .route("/api/createintergrations", post(create_intergration))
        .route("/api/modifyintergrations", post(modify_intergration))
        .route("/api/deleteintergrations", post(delete_intergration))
        .route("/api/rconcommand", post(rcon_command))
        .route("/api/setsettings", post(set_settings))
        .route("/api/changenode", put(change_node))
        .route("/api/migrate", post(migrate))
        .route("/api/getstatus", post(get_status))
        .route("/api/getfiles", post(get_files))
        .route("/api/getfilescontent", post(get_files_content))
        .route("/api/patchfilecontent", post(patch_files_content))
        .route("/api/buttonreset", post(button_reset))
        .route("/api/editbuttons", post(edit_buttons))
        .route("/api/addnode", post(add_node))
        .route("/api/deletenode", post(delete_node))
        .route("/api/addserver", post(add_server))
        .route("/api/deleteserver", post(delete_server))
        .route("/api/startserver", post(start_server))
        .route("/api/stopserver", post(stop_server))
        .route("/api/setserver", post(set_server))
        .route("/api/initserver", post(init_server))
        .route("/api/getserver", post(get_server))
        .route("/api/edituser", post(edit_user))
        .route("/api/getuser", post(get_user))
        .route("/api/signin", post(sign_in))
        .route("/api/signout", delete(sign_out))
        .route("/api/user/me", get(user_me))
        .route("/api/user/me/full", get(user_me_full))
        .route("/api/user/me/console", get(user_me_console))
        .route("/api/createuser", post(create_user))
        .route("/api/deleteuser", post(delete_user))
        .route("/api/setlock", post(set_lock))
        .merge(upload_router) 
        .merge(fallback_router)
        .with_state(multifaceted_state.clone());

    let normal_routes = Router::new().merge(inner);

    let app = if base_path.is_empty() || base_path == "/" {
        let routed = normal_routes
            .layer(middleware::from_fn(
                |req: Request<Body>, next: Next| async move { next.run(req).await },
            ))
            .layer(cors)
            .layer(auth_layer);

        let routed = if let Some(oidc_layer) = maybe_oidc_layer {
            routed.layer(
                // Needs a service builder to convert a MiddleWareError into an actual reponse which can be
                // combined with the rest of the routes, this is also in static_routes
                ServiceBuilder::new()
                    .layer(HandleErrorLayer::new(|e: MiddlewareError| async move {
                        eprintln!("OIDC auth layer error: {e:#?}");
                        Redirect::to("/").into_response()
                    }))
                    .layer(oidc_layer),
            )
        } else {
            routed
        };
        routed.layer(session_layer)
    } else {
        let routed = Router::new()
            .nest(&base_path, normal_routes)
            .layer(middleware::from_fn(
                |req: Request<Body>, next: Next| async move {
                    eprintln!("INCOMING: {} {}", req.method(), req.uri());
                    next.run(req).await
                },
            ))
            .layer(cors)
            .layer(auth_layer);

        let routed = if let Some(oidc_layer) = maybe_oidc_layer {
            routed.layer(
                // Same reason for ServiceBuilder as explained above
                ServiceBuilder::new()
                    .layer(HandleErrorLayer::new(|e: MiddlewareError| async move {
                        eprintln!("OIDC auth layer error: {e:#?}");
                        Redirect::to("/oidc").into_response()
                    }))
                    .layer(oidc_layer),
            )
        } else {
            routed
        };

        // adds a session to everything
        routed.layer(session_layer)
    };

    spawn_server_background_tasks(multifaceted_state.clone()).await;

    // if there is supposed to be a initial connection and if there is a client (as it wont be able to create the deployment without it, and it would be pointless to create a docker container
    // without the abbility to deploy it)
    let inner_state = Arc::clone(&multifaceted_state);
    if enable_initial_connection {
        println!("Trying initial connection...");
        let state_clone = inner_state.clone();
        let node_url_clone = node_url.to_string();

        // TODO: Since I never create a handler with initial connections, should i take it out of the thread?, or rather,
        // leave it to set a TcpStream for the appstate for when it sorts itself out
        tokio::spawn(async move {
            let initial_connection_result = try_initial_connection(
                initial_connection_attempts,
                initial_connection_timeout,
                false,
                &state_clone,
                node_url_clone,
            )
            .await;
            if initial_connection_result.is_err() {
                println!("All initial connections failed");
            }
            if initial_connection_result.is_err() || force_rebuild {
                if let OrchestratorClients::K8sLocal(client) = &inner_state.load().client {
                    eprintln!(
                        "Initial connection failed or force rebuild enabled, will possibly enable auto-build (configurable)"
                    );
                    let mut unbuilt_img_was_the_issue = false;
                    if build_docker_image {
                        unbuilt_img_was_the_issue = true;
                        let request = BuildImageRequest {};
                        if let Err(e) = request.execute_locally(client.clone()).await {
                            eprintln!("Failed to build docker image: {:#?}", e);
                        }
                    }
                    if build_deployment {
                        unbuilt_img_was_the_issue = true;
                        let deployment = if std::env::var("TESTING").is_ok() {
                            println!("Using dev deployment");
                            "gameserver/deployment-dev.yaml"
                        } else {
                            "gameserver/deployment.yaml"
                        };

                        let request = BuildDeploymentRequest {
                            // connection: client.clone(),
                            deployment: deployment.to_string(),
                        };
                        if let Err(e) = request.execute_locally(client.clone()).await {
                            eprintln!("Failed to create k8s deployment: {:#?}", e);
                        };
                        // if let Err(e) = kubernetes::create_k8s_deployment(&client).await {
                        //     eprintln!("Failed to create k8s deployment: {:#?}", e);
                        // }
                    }
                    if !unbuilt_img_was_the_issue {
                        // if let Some(initial_connection_result_string) = initial_connection_result.err().unwrap().to_string() {
                        if let Some(initial_connection_result_string) = initial_connection_result
                            .as_ref()
                            .err()
                            .unwrap()
                            .downcast_ref::<String>()
                        {
                            if !initial_connection_result_string.is_empty() {
                                println!("{:#?}", initial_connection_result_string);
                            }
                        } else {
                            println!("{:#?}", initial_connection_result.as_ref().err().unwrap());
                        }
                    }
                }
                if let OrchestratorClients::K8sRemote(client) = &inner_state.load().client {
                    eprintln!(
                        "Initial connection failed or force rebuild enabled, will possibly enable auto-build (configurable)"
                    );
                    let mut unbuilt_img_was_the_issue = false;
                    // TODO: consider how i can handle an orchestrator building the images when
                    // it does not have access to the gameserver files
                    // if build_docker_image {
                    //     unbuilt_img_was_the_issue = true;
                    //     let request = BuildImageRequest { };
                    //     if let Err(e) = request.execute_remote(client.clone()).await {
                    //         eprintln!("Failed to build docker image: {:#?}", e);
                    //     }
                    // }
                    if build_deployment {
                        unbuilt_img_was_the_issue = true;
                        let deployment = if std::env::var("TESTING").is_ok() {
                            println!("Using dev deployment");
                            "gameserver/deployment-dev.yaml"
                        } else {
                            "deployment.yaml"
                        };

                        let request = BuildDeploymentRequest {
                            // connection: client.clone(),
                            deployment: deployment.to_string(),
                        };
                        if let Err(e) = request.execute_remote(client.clone()).await {
                            eprintln!("Failed to create k8s deployment: {:#?}", e);
                        };
                    }
                    if !unbuilt_img_was_the_issue {
                        // if let Some(initial_connection_result_string) = initial_connection_result.err().unwrap().to_string() {
                        if let Some(initial_connection_result_string) = initial_connection_result
                            .as_ref()
                            .err()
                            .unwrap()
                            .downcast_ref::<String>()
                        {
                            if !initial_connection_result_string.is_empty() {
                                println!("{:#?}", initial_connection_result_string);
                            }
                        } else {
                            println!("{:#?}", initial_connection_result.as_ref().err().unwrap());
                        }
                    }
                } else {
                    if let Some(initial_connection_result_string) = initial_connection_result
                        .as_ref()
                        .err()
                        .unwrap()
                        .downcast_ref::<String>()
                    {
                        if !initial_connection_result_string.is_empty() {
                            println!("{:#?}", initial_connection_result_string);
                        }
                    } else {
                        println!("{:#?}", initial_connection_result.as_ref().err().unwrap());
                    }
                }
            }
            // If the initial connection result succeeded, it will define all the relevent channels in AppState so messages can be sent
            // and recived from it, internal_tx will also be used as an internal messaging service which can be used
            // internal for things like terminating a connection to a node locally, or forwarding said message to node
            if initial_connection_result.is_ok() {
                println!("Creating a new connection");

                let connect_to_server_result =
                    establish_connection(None, inner_state, node_url, true).await;
                
                if let Err(_) = connect_to_server_result {
                    eprintln!("got an error connecting to server");
                }
                
            }
        });
        // This will make sure that the results of the initial connections attempt to build a docker image, or create a k8s deployment succeeded
        // and it will log the result, will if its an error. An error not logging here does not mean the initial connection went fine
        // NOTE: we no longer await the handle here, the connection task runs in the background so axum::serve can start immediately
    }

    let addr: SocketAddr = config_local_url.parse().unwrap();
    println!("Listening on http://{}{}", addr, base_path);

    let listener = TcpListener::bind(addr).await?;
    axum::serve(listener, app.into_make_service()).await?;

    Ok(())
}

pub async fn set_lock(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<IncomingMessage>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec![]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED;
    }

    if let Ok(lock) = request.message.parse::<bool>() {
        state.lock.store(lock, Ordering::SeqCst);
        StatusCode::CREATED
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    }
}

pub async fn stop_server(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    session: tower_sessions::Session,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> impl IntoResponse {
    let inner_arc_state = arc_state.clone();
    let state = inner_arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if let Ok(Some(current_observing_process)) = get_current_observing_process(session, &state).await {
        let current_process_guard;
        if let Some(process) = state.server_processes.get(&current_observing_process){
            current_process_guard = process;
        } else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }

        current_process_guard.load().intention.send_replace(Intention::Stopping);
        drop(current_process_guard);
        
        let stop_server_request = StopServerRequest {};
        let _ = stop_server_request.node_transport(&state).await;
        
        // let _ = state.server_check_event.send(ServerCheckEvent::Add(server.servername));

        StatusCode::CREATED.into_response()
    } else {
        StatusCode::INTERNAL_SERVER_ERROR.into_response()
    }
}

pub async fn rcon_command(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    session: tower_sessions::Session,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<IncomingMessage>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
    }


    if let Err(e) = ensure_rcon(session.clone(), &state).await {
        eprintln!("Failed to ensure RCON: {}", e);
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }

    let current_process_lock;
    if let Ok(process) = get_current_process(session, &state).await {
        current_process_lock = process;
    } else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let current_process = current_process_lock.load();

    if let Some(arc_conn) = &current_process.rcon_connection {
        let mut conn = arc_conn.lock().await;

        match conn.cmd(&request.message).await {
            Ok(response) => Json(UnauthenticatedMessagePayload {
                r#type: "rcon_response".to_string(),
                message: response,
            })
            .into_response(),
            Err(e) => {
                eprintln!("RCON command error: {}", e);
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    } else {
        StatusCode::SERVICE_UNAVAILABLE.into_response()
    }
}

pub async fn ensure_rcon(session: tower_sessions::Session, state: &AppState) -> Result<(), String> {
    let current_process_lock;
    if let Ok(process) = get_current_process(session, &state).await {
        current_process_lock = process;
    } else {
        return Err("Could not get the current process, either the user did not have an id, they didnt have an observed process, or the observing process does not exist".into());
    }
    let mut current_process = (*current_process_lock.load_full()).clone();

    if current_process.rcon_connection.is_none() {
        if let Ok(retrived_db) = state.database.get_settings().await {
            if retrived_db.enabled_rcon {
                match Connection::builder()
                    .enable_minecraft_quirks(true)
                    .connect(&retrived_db.rcon_url, &retrived_db.rcon_password)
                    .await
                {
                    Ok(conn) => {
                        current_process.rcon_connection = Some(Arc::new(Mutex::new(conn)));
                        current_process_lock.store(Arc::new(current_process));
                        return Ok(());
                    }
                    Err(e) => {
                        eprintln!("Failed to connect to RCON: {}", e);
                        return Err(format!("RCON connection failed: {}", e));
                    }
                }
            }
        }
        return Err("RCON not enabled or settings not available".to_string());
    }

    Ok(())
}

async fn file_operations(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    axum::extract::Path(operation): axum::extract::Path<String>,
    Json(request): Json<FrontendSrcAndDest>,
) -> StatusCode {

    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED;
    }

    let operation_request = match operation.as_str() {
        "mv" => FileOperation::Mv { common: request.common },
        "cp" => FileOperation::Cp { common: request.common },
        "zip" => FileOperation::Zip { common: request.common },
        "unzip" => FileOperation::Unzip { common: request.common },
        _ => return StatusCode::UNPROCESSABLE_ENTITY,
    };

    if let Err(_) = operation_request.node_transport(&state).await {
        return StatusCode::INTERNAL_SERVER_ERROR;
    }

    StatusCode::CREATED
}



#[axum::debug_handler]
async fn upload(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> StatusCode {
    let state = arc_state.load();
    let authorized = authorize(
        &state,
        auth_session,
        headers.clone(),
        vec!["manager".to_string()],
    )
    .await;
    if !authorized {
        return StatusCode::UNAUTHORIZED;
    }
    drop(state);

    let mut state: AppState = (*arc_state.load_full()).clone();
    state.filesystem.create_state(0, "/".to_string()).await;
    state.filesystem.set_sandboxed_location("server/".to_string());
    arc_state.store(Arc::new(state));

    let state = arc_state.load();

    let total_bytes = headers
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1024 * 1024); 

    const TARGET_CHUNKS: usize = 100;
    let chunk_size = (total_bytes / TARGET_CHUNKS)
        .max(1024)
        .min(4 * 1024 * 1024); 

    let delay_ms = ((chunk_size / 1024) as u64) 
        .max(5)   
        .min(200); 
    let send_delay = Duration::from_millis(delay_ms);

    let (tx, rx): (flume::Sender<Vec<u8>>, flume::Receiver<Vec<u8>>) = flume::unbounded();
    let (chunked_tx, chunked_rx): (flume::Sender<Vec<u8>>, flume::Receiver<Vec<u8>>) =
        flume::unbounded();
    let mut inner_filesystem = state.filesystem.clone();

    tokio::spawn(async move {
        let mut buffer: Vec<u8> = Vec::with_capacity(chunk_size * 2);

        while let Ok(bytes) = rx.recv_async().await {
            buffer.extend_from_slice(&bytes);

            while buffer.len() >= chunk_size {
                let to_send: Vec<u8> = buffer.drain(..chunk_size).collect();

                if send_delay > Duration::ZERO {
                    tokio::time::sleep(send_delay).await;
                }

                if chunked_tx.send_async(to_send).await.is_err() {
                    return;
                }
            }
        }

        if !buffer.is_empty() {
            let _ = chunked_tx.send_async(buffer).await;
        }
    });

    let arc_location = Arc::new(Mutex::new(String::new()));
    let inner_location = Arc::clone(&arc_location);
    // let inner_filesystem =
    tokio::spawn(async move {
        // let mut state = arc_state.write().await;
        // state.filesystem.create_state(0, "/".to_string()).await;
        // let mut filesystem = state.filesystem.clone();
        // drop(state);
        inner_filesystem.add_flume_file(0, None, inner_location.lock().await.to_string(), Some(chunked_rx.clone())).await;
        let _ = inner_filesystem.execute_operation(0).await;
    });

    let filesystem = state.filesystem.clone();

    'multipart: while let Ok(field) = multipart.next_field().await {
        let Some(mut field) = field else { break };
        if let Some(name) = field.file_name(){
            let file_path = name.to_string();
            if *arc_location.lock().await != file_path {
                *arc_location.lock().await = file_path.clone();
                let inner_arc_state = Arc::clone(&arc_state);
                let inner_filesystem = filesystem.clone();
                tokio::spawn(async move {
                    let request_result = inner_filesystem.try_create_request_in_directory(file_path, None, None)
                        .await
                        .map(|v| FileUploadRequest::new(v));
                    if let Ok(mut request) = request_result {
                        let task = request.stream_transport(inner_arc_state).await.unwrap();
                        tokio::spawn(async move {
                            inner_filesystem.check_for_eof(task).await;
                        });
                    }
                });
            }
        }
        loop {
            match field.chunk().await {
                Ok(Some(chunk)) => {
                    if tx.send_async(chunk.to_vec()).await.is_err() {
                        eprintln!("chunked_tx receiver dropped");
                        break 'multipart;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    eprintln!("multipart chunk error: {:?}", e);
                    break 'multipart;
                }
            }
        }
    }

    StatusCode::OK
}

pub async fn stream_file_download(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    mut headers: HeaderMap,
    axum::extract::Path(file_path): axum::extract::Path<String>,
) -> Result<Response<Body>, StatusCode> {
    let state = arc_state.load();

    let authorized = authorize(
        &state,
        auth_session,
        headers.clone(),
        vec!["manager".to_string()],
    )
    .await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let mut state: AppState = (*arc_state.load_full()).clone();
    state.filesystem.create_state(0, "/".to_string()).await;
    state.filesystem.set_sandboxed_location("server/".to_string());
    arc_state.store(Arc::new(state));
    let state = arc_state.load();

    let mut fs = state.filesystem.clone();
    let file = fs.try_create_request_in_directory(file_path.clone(), None, None).await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let inner_arc_state = Arc::clone(&arc_state);
    let task_end = Arc::new(CancellationToken::new());
    // let file = RemoteFile {
    //     location: file_path,
    //     stream: Some(fs_rx),
    // };
    let mut request = FileDownloadRequest::new(file, task_end.clone());

    let raw_stream = request.stream_transport(inner_arc_state).await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    
    let stream = FileSystemHandler::create_basic_file_stream(raw_stream, Direction::Server,  task_end)
        .await
        .into_stream()
        .map(|chunk: Vec<u8>| {
            Ok::<_, std::io::Error>(Bytes::from(chunk))
        });

    let filesystem = state.filesystem.clone();
    let inner_file_path = file_path.clone();
    tokio::spawn(async move {
        let _ = filesystem.download(inner_file_path).await;
        println!("done with download");
    });

    headers.insert(
        header::CONTENT_TYPE, 
        "application/octet-stream".parse().unwrap(),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{}\"", file_path)
            .parse()
            .unwrap(),
    );

    // if let Some(size) = file_size {
    //     headers.insert(header::CONTENT_LENGTH, size.to_string().parse().unwrap());
    // } else {
    //     headers.insert(header::TRANSFER_ENCODING, "chunked".parse().unwrap());
    // }

    let body = Body::from_stream(stream);
    let mut response = Response::new(body);
    *response.headers_mut() = headers;

    Ok(response)
}

// SrcAndDest
async fn migrate(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<FrontendSrcAndDest>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
        //return "unauthorized";
    }

    let migrate_request = MigrateRequest { common: request.common };
    let _ = migrate_request.node_transport(&state).await;

    StatusCode::OK.into_response()
}

async fn fetch_current_node(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> Result<Json<Node>, StatusCode> {
    let state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let Some(ref current_node) = state.current_node else {
        return Err(StatusCode::NOT_FOUND);
    };

    Ok(Json(Node {
        nodename: current_node.name.clone(),
        ip: current_node.ip.clone(),
        node_enabled: NodeEnabled::Unknown,
        nodetype: current_node.nodetype.clone(),
        k8s_type: current_node.k8s_type.clone(),
        timestamps: NodeTimestamps::default(),
        servers: Vec::new(),
    }))

    // let option_node = state
    //     .database
    //     .retrieve_nodes(state.current_node.name.clone())
    //     .await;
    // if let Some(node) = option_node {
    //     Ok(Json(node))
    // } else {
    //     Err(StatusCode::INTERNAL_SERVER_ERROR)
    // }
}

// TODO: maybe split this function and route into several routes with statuses for diffrent states/nodes/settings?
async fn get_status(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<IncomingMessage>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let mut returning_req = IncomingMessage {
        message: String::new(),
        message_type: "status".to_string(),
        authcode: "0".to_string(),
    };

    if request.message_type == "buttons" {
        match state.database.toggle_button_state().await {
            Ok(status) => {
                returning_req.message = status.to_string();
            }
            Err(_) => {
                returning_req.message = "error".to_string();
            }
        }
        Ok(Json(returning_req))
    } else if request.message_type == "node" {
        Ok(Json(returning_req))
    } else {
        Ok(Json(returning_req))
    }
}
async fn get_settings(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> impl IntoResponse {
    let state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    match state.database.get_settings().await {
        Ok(settings) => Ok(Json(settings).into_response()),
        Err(_err) => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}
async fn get_buttons(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let mut button_list = vec![];
    match state.database.fetch_all_buttons().await {
        Ok(buttons) => {
            button_list.extend(buttons);
        }
        Err(err) => eprintln!("Error fetching DB buttons: {}", err),
    }
    Ok(Json(FrontendButtonsListResponse {
        list: button_list,
    }))
}

async fn edit_buttons(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<ModifyElementData>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let result = state
        .database
        .edit_button_in_db(request)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    result
}
async fn button_reset(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<IncomingMessage>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED;
    }

    if request.message == "toggle" {
        let result = state.database.toggle_default_buttons().await;
        if result.is_ok() {
            StatusCode::CREATED
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    } else if request.message == "restore" {
        let result = state.database.reset_buttons().await;
        if result.is_ok() {
            StatusCode::CREATED
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ConsoleData {
    authcode: String,
    data: String,
    server: String,
    channel: String,
    message: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct LogLine {
    pub data: String,
}

async fn ensure_current_user(session: tower_sessions::Session, state: &AppState) -> Result<Arc<RwLock<UserClient>>, String>{
    let user_id;
    if let Some(id) = session.id(){
        user_id = id.0;
    } else {
        return Err("no user id found".into())
    }
    if let Ok(Some(_)) = session.get::<String>("user-loaded").await {
        let current_user = state
            .user_clients
            .get(&user_id)
            .unwrap().clone();
        Ok(current_user)
    } else {
        // let current_user = state
        //     .user_clients
        //     .ensure_user(user_id)
        //     .await;

        if let Some(user) = state.user_clients.get(&user_id){
           return Ok(user.clone())
        } 
        let (connection_status_tx, _) = watch::channel(ConnectionStatus::None);
        let user: UserClient = UserClient {
            current_observing_process: None,
            // cached_status_type: watch::channel(String::new()),
            open_websockets: Arc::new(AtomicUsize::new(0)),
            server_change_event: Arc::new(Notify::new()),
            connection_status: connection_status_tx,
        };
        // let user_clients = self.inner.clone();
        state.user_clients.insert(user_id, Arc::new(RwLock::new(user)));
        let _ = session.insert("user-loaded", String::new()).await;
        Ok(state.user_clients.get(&user_id).unwrap().clone())
    }
}
async fn get_current_observing_process(session: tower_sessions::Session, state: &AppState) -> Result<Option<String>, String>{
    let current_user;

    if let Ok(user) = ensure_current_user(session.clone(), state).await {
        current_user = user;
    } else {
        return Err("no user id was found".into());
    }
    if let Ok(user_guard) = current_user
        .try_read()
        {
        let current_observing_process_option = &user_guard.current_observing_process;
        if let Some(current_observing_process) = current_observing_process_option {
            let _ = session.insert("current-process", current_observing_process).await;
        }
        Ok(current_observing_process_option.clone())
    } else {
        let current_observing_process_option = session.get("current-process").await.map_err(|e| e.to_string())?;
        Ok(current_observing_process_option)
    }


}

async fn get_current_process(session: tower_sessions::Session, state: &AppState) -> Result<Arc<ArcSwap<ServerProcesses>>, String>{
    let current_observing_process;
    if let Ok(Some(process)) = get_current_observing_process(session.clone(), state).await {
        current_observing_process = process
    } else {
        return Err("Could not get the user id or the current observing process does not exist".into())
    }
    
    let current_process_guard;
    if let Some(process) = state.server_processes.get(&current_observing_process){
        // if matches!(process.load().intention.borrow().clone(), Intention::Stopping){
        //     println!("got a process which is stopping");
        //     return Err("Stopping".into())
        // } 
        current_process_guard = process;
    } else {
        return Err("Could not find the current observed process in processes".into())
    }
    Ok(current_process_guard.clone())
}
fn user_process_increment(process: &Arc<ArcSwap<ServerProcesses>>){
   let observing_users = &process.load().observing_users;
   observing_users.fetch_add(1, Ordering::SeqCst);
//    if observing_users.load(Ordering::SeqCst) == 1 {
//     if !matches!(process.load().intention, Intention::Stopping){
//         process.load().status_method.send_replace(StatusMethod::Poll);
//     }
//    }
}
fn user_process_decrement(user: &UserClient, process: &Arc<ArcSwap<ServerProcesses>>){
    let observing_users = &process.load().observing_users;
    if user.open_websockets.load(Ordering::SeqCst) > 0 {
        observing_users.fetch_sub(1, Ordering::SeqCst);
        if observing_users.load(Ordering::SeqCst) == 0 && matches!(*process.load().intention.borrow(), Intention::Netrual) {
            process.load().status_method.send_replace(StatusMethod::None);
        }
    }
}
async fn set_process_for_user(session: tower_sessions::Session, servername: String, state: &AppState) -> Result<(), String> {
    let current_user_lock;
    if let Ok(user) =  ensure_current_user(session.clone(), &state).await {
        current_user_lock = user;
    } else {
        println!("user did not have an id to work with");
        return Err("User did not have a valid id".into());
    }
    let mut current_user = current_user_lock.write().await;    
    let _ = current_user.connection_status.send(ConnectionStatus::None);
    let _ = current_user.server_change_event.notify_waiters();
    current_user.current_observing_process = Some(servername.clone());

    
    if let Some(old_process) = current_user.current_observing_process.clone() {
        if let Some(server_process) = state.server_processes.get(&old_process) {
            user_process_decrement(&current_user, &server_process);

        }
    }
    drop(current_user);
    
    if let Some(server_process) = state.server_processes.get(&servername) {
        user_process_increment(&server_process);
        // current_user.server_connection = server_process.write().await.console_in.clone();
        // let observing_users = &server_process.load().observing_users;
        // observing_users.fetch_add(1, Ordering::SeqCst);
        // if observing_users.load(Ordering::SeqCst) == 1 {
        //     server_process.
        // }
    } else {
        return Err("The current observing process does not exist".into());
    }

    Ok(())
}

async fn ensure_server_process_from_servername(state: &AppState, servername: String) -> Arc<ArcSwap<ServerProcesses>> {
    if let Some(server_process) = state.server_processes.get(&servername){
        server_process.clone()
    } else {
        // let (user_polling_tx, _) = watch::channel(UserPollingEvent::None);
        let (logging_status_tx, _) = watch::channel(LoggingStatus::None);
        let (server_intention_tx, _) = watch::channel(Intention::Netrual);
        let status_method = watch::channel(StatusMethod::Poll).0;
        let server_process = Arc::new(ArcSwap::new(Arc::new(ServerProcesses {
            name: servername.clone(),
            logging_status: logging_status_tx,
            logger: None,
            observing_users: Arc::new(AtomicUsize::new(0)),
            change_console_event: Arc::new(Notify::new()),
            console_interface: ConsoleInterface::default(),
            poll_server_event: Arc::new(Notify::new()),
            rcon_connection: None,
            status_method,
            status: ServerStatus::Unknown,
            intention: server_intention_tx,
            stage: Stage::default(),
            // user_polling_event: user_polling_tx,
        })));
        state.server_processes.insert(servername.clone(), server_process.clone());
        let _ = state.server_check_event.send(ServerCheckEvent::Add(servername));
        server_process
    }
}

async fn handle_socket(socket: WebSocket, session: tower_sessions::Session, arc_state: Arc<ArcSwap<AppState>>) {
    // Acquire lock just to get needed data
    let conn_id = { CONNECTION_COUNTER.fetch_add(1, Ordering::SeqCst) };

    println!("[Conn {}] NEW WEBSOCKET CONNECTION", conn_id);

    let (mut sender, mut receiver) = socket.split();

    let global_ws_task = Arc::new(CancellationToken::new());
    let mut tasks = tokio::task::JoinSet::new();
    
    let state = arc_state.load();
    let current_user;
    if let Ok(user) = ensure_current_user(session, &state).await {
        current_user = user;
    } else {
        return;
    }
    let inner_current_user = current_user.clone();
    
    let lock = state.lock.clone();

    let (server_out_tx, mut server_out_rx) = mpsc::channel::<ConsoleData>(32);

    drop(state);
    let start_reader_task = watch::channel(true);

    let console_change_event_lock = Arc::new(RwLock::new(None));
    let inner_console_change_event_lock = console_change_event_lock.clone();
    
    let cloned_arc_state = arc_state.clone();
    let server_change_event = inner_current_user
        .clone()
        .read()
        .await
        .server_change_event
        .clone();

    let inner_server_change_event = server_change_event.clone();

    let mut inner_start_reader_task = start_reader_task.clone();

    tasks.spawn(async move {
        'ws_receiver: loop {
            let _ = inner_start_reader_task.1.changed().await;
            if !*inner_start_reader_task.1.borrow() {
                continue;
            }

            let console_change_event_guard = inner_console_change_event_lock.read().await;
            let console_change_event: &Arc<Notify> = console_change_event_guard.as_ref().unwrap();

            loop {
                tokio::select! {
                    _ = console_change_event.notified() => {
                        break;
                    }
                    _ = inner_server_change_event.notified() => {
                        break;
                    },
                    res = server_out_rx.recv() => {
                        match res {
                            Some(msg) => {
                                if let Err(e) = sender.send(Message::Text(serde_json::to_string(&msg).unwrap().into())).await {
                                    println!("Error with sending to websocket: {:#?}", e);
                                    break 'ws_receiver;
                                }
                            },
                            None => break
                        }
                    }
                }
            }
        }
    });

    let inner_start_reader_task = start_reader_task.clone();

    let console_in = Arc::new(RwLock::new(None));
    let inner_console_in = console_in.clone();

    let console_out = Arc::new(RwLock::new(None));
    let inner_console_out = console_out.clone();

    let current_server_name_lock = Arc::new(RwLock::new(None));
    let inner_server_name = current_server_name_lock.clone();

    let inner_console_change_event_lock = console_change_event_lock.clone();
    let inner_server_change_event = server_change_event.clone();

    tasks.spawn(async move {
        loop {
            let current_observing_process;
            let current_observing_process_option = &inner_current_user
                .read()
                .await
                .current_observing_process
                .clone();
            if let Some(process) = current_observing_process_option {
                current_observing_process = process
            } else {
                let _ = inner_server_change_event
                    .notified()
                    .await;
                continue;
            }

            let state = cloned_arc_state.load();

            if let Some(process) = state.server_processes.clone().get(current_observing_process){
                let inner_process = process.clone();
                let mut inner_start_reader_task = inner_start_reader_task.clone();
                let inner_console_in = inner_console_in.clone();
                let inner_console_out = inner_console_out.clone();
                let inner_server_name = current_server_name_lock.clone();
                
                let change_console_event = process.load().change_console_event.clone();

                *inner_console_change_event_lock.write().await = Some(change_console_event.clone());
                drop(process);

                let mut inner_process_guard = (*inner_process.load_full()).clone();
                *inner_server_name.write().await = Some(inner_process_guard.name.clone());
                if let (Some(console_out), Some(console_in)) = (inner_process_guard.console_interface.stdout().await, inner_process_guard.console_interface.stdin().await){
                    *inner_console_out.write().await = Some(console_out);
                    *inner_console_in.write().await = Some(console_in.clone());
                    inner_start_reader_task.0.send_replace(true);
                    inner_start_reader_task.1.mark_changed();
                    inner_process.store(Arc::new(inner_process_guard));
                } else {
                    inner_process_guard.console_interface.activate().await;
                    inner_process.store(Arc::new(inner_process_guard));

                    tokio::time::sleep(Duration::from_millis(100)).await;
                    
                    let mut inner_process_guard = (*inner_process.load_full()).clone();
                    
                    if let (Some(console_out), Some(console_in)) = (inner_process_guard.console_interface.stdout().await, inner_process_guard.console_interface.stdin().await){
                        *inner_console_out.write().await = Some(console_out);
                        *inner_console_in.write().await = Some(console_in.clone());
                        inner_start_reader_task.0.send_replace(true);
                        inner_start_reader_task.1.mark_changed();
                        inner_process.store(Arc::new(inner_process_guard));
                    }
                }
                drop(state);
                
                let inner_process_guard = inner_process.load();
                tokio::select! {
                    _ = change_console_event.notified() => {},
                    _ = inner_server_change_event.notified() => {},
                    _ = inner_process_guard.console_interface.closed() => {
                    }
                }
                inner_start_reader_task.0.send_replace(false);
            } else {
                drop(state);
                let _ = inner_server_change_event.notified().await;
            }
        }

    });

    let mut inner_start_reader_task = start_reader_task.clone();
    let inner_server_out_tx = server_out_tx.clone();
    let inner_server_change_event = server_change_event.clone();
    let inner_console_change_event_lock = console_change_event_lock.clone();

    tasks.spawn(async move {
        loop {
            let _ = inner_start_reader_task.1.changed().await;
            if !*inner_start_reader_task.1.borrow() {
                continue;
            }

            let console_change_event_guard = inner_console_change_event_lock.read().await;
            let console_change_event = console_change_event_guard.as_ref().unwrap();

            let mut console_out_binding = console_out.write().await;
            let console_out = console_out_binding.as_mut().unwrap();

            loop {
                tokio::select! {
                    _ = console_change_event.notified() => {
                        break;
                    }
                    _ = inner_server_change_event.notified() => {
                        break;
                    },
                    res = console_out.recv() => {
                        if let Some(data) = res {
                            let _ = inner_server_out_tx.send(data).await;
                        } else {
                            break;
                        }
                    }
                }
            }
        }
    });

    let inner_server_change_event = server_change_event.clone();
    let inner_console_change_event_lock = console_change_event_lock.clone();

    // Main receive loop
    tasks.spawn(async move {
        'ws_receiver: loop {
            let mut inner_start_reader_task = start_reader_task.clone();
            let inner_console_in = console_in.clone();
            
            let _ = inner_start_reader_task.1.changed().await;
            if !*inner_start_reader_task.1.borrow() {
                continue;
            }
            
            let servername = inner_server_name.read().await.clone().unwrap();

            let console_change_event_guard = inner_console_change_event_lock.read().await;
            let console_change_event = console_change_event_guard.as_ref().unwrap();

            if let Some(sender) = &*inner_console_in.read().await {
                loop {
                    tokio::select! {
                        _ = console_change_event.notified() => {
                            break;
                        }
                        _ = inner_server_change_event.notified() => {
                            break;
                        },
                        res = receiver.next() => {
                            if let Some(Ok(message)) = res {
                                if lock.load(Ordering::SeqCst) == false {
                                    if let Message::Text(utf8_bytes) = message {  
                                        let msg = ConsoleData {
                                            authcode: "0".to_string(),
                                            data: utf8_bytes.as_str().to_string(),
                                            server: servername.clone(),
                                            channel: "stdin".to_string(),
                                            message: "console".to_string(),
                                        };
                                        let _ = sender.send(msg);
                                    }
                                }
                            } else {
                                println!("[Conn {}] DISCONNECTED", conn_id);
                                break 'ws_receiver;
                                // break 'reader_task
                            }
                        }
                    }
                }
            } else {
                println!("no console in");
            }
        }
    });
    tasks.join_next().await;
    global_ws_task.cancel();
}

async fn authorize(
    state: &AppState,
    auth_session: AuthSession,
    headers: HeaderMap,
    perms: Vec<String>,
) -> bool {
    if let Some(user) = auth_session.user {
        if user.user_perms.iter().any(|user_perm| {
            user_perm.perm == "admin"
                || perms
                    .iter()
                    .any(|authorized_perm| *authorized_perm == user_perm.perm)
        }) {
            return true;
        }
    }
    if let Some(token) = get_auth_bearer(headers) {
        if resolve_token_perms(state, token).iter().any(|user_perm| {
            user_perm.perm == "admin"
                || perms
                    .iter()
                    .any(|authorized_perm| *authorized_perm == user_perm.perm)
        }) {
            return true;
        }
    }
    false
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    session: tower_sessions::Session,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> impl IntoResponse {
    let state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;

    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    drop(state);

    ws.max_frame_size(1024 * 1024)
        .max_message_size(1024 * 1024)
        .on_failed_upgrade(|e| {
            println!("WEBSOCKET UPGRADE FAILED: {:?}", e);
        })
        .on_upgrade(move |socket| {
            println!("WEBSOCKET UPGRADE SUCCESSFUL");
            handle_socket(socket, session, arc_state)
        })
}

// routes_static provides middlewares for authentication as well as serving all the user-orintated content
// and also, this works for SPA and non-SPA content, e.g non-spa for either entire new UI's or
// plugin files which might not be included with the rest of the files
// if its an SPA, there is practically 0 benifit from the server side login middleware
// although for Non-SPA files that served as soley a user convenience feature rather than an actual security
// measure
// also I pass auth layer because sometimes it says that there is no auth layer present instead of serving the webpage
// the fix mainly worked in the router in main, I am just covering future cases
async fn routes_static(
    state: Arc<ArcSwap<AppState>>,
) -> (
    Router<Arc<ArcSwap<AppState>>>,
    Option<OidcAuthLayer<OidcAdditionalClaims, OidcSessionWrapper>>,
) {
    let base_path = std::env::var("SITE_URL")
        .map(|mut s| {
            s = s.trim().to_string();
            if !s.is_empty() {
                if !s.starts_with('/') {
                    s.insert(0, '/');
                }
                if s.ends_with('/') && s != "/" {
                    s.pop();
                }
            }
            s
        })
        .unwrap_or_default();

    // login_required_middleware will for all files served, will redirect the user back to the main login page
    // if they are not authenticated, for an SPA this does not change anything

    // TODO: remove /oidc? from the end of this
    // need to check to make sure that doesnt break anything
    // during OIDC implimentation i tried several things and have not fully determined the bare configuration
    // needed for OIDC
    let login_url_base = Arc::new(format!("{}", base_path));
    let login_required_middleware = from_fn(
        move |auth_session: AuthSession, req: Request<Body>, next: Next| {
            let login_url = login_url_base.clone();
            async move {
                let path = req.uri().path().to_string();
                if path.starts_with("/oidc") {
                    return next.run(req).await;
                }
                if auth_session.user.is_some() {
                    next.run(req).await
                } else {
                    Redirect::temporary(&login_url).into_response()
                }
            }
        },
    );

    // OIDC layers and routes will not be constructed if there is an issue with creating the layer
    // and routes, and will just merge and empty router
    let mut maybe_oidc_layer: Option<OidcAuthLayer<OidcAdditionalClaims, OidcSessionWrapper>> = None;
    let mut oidc_routes: Router<Arc<ArcSwap<AppState>>> = Router::new();

    if let Ok((raw_oidc_layer, _)) = get_oidc_layer().await {
        // adds the callback and the oidc route to actually start the login initiation (includes fallback for /oidc/ if the user adds a path, maybe not nessesary?)
        let callback_router: Router<Arc<ArcSwap<AppState>>> = Router::new().route(
            "/oidc/callback",
            any(handle_oidc_redirect::<OidcAdditionalClaims, OidcSessionWrapper>),
        );

        let login_router: Router<Arc<ArcSwap<AppState>>> = Router::new()
            .route("/oidc", any(oidc_login_initiate))
            .route("/oidc/", any(oidc_login_initiate))
            .layer(
                // Needs a service builder to convert a MiddleWareError into an actual reponse which can be
                // combined with the rest of the routes, this is also in main
                ServiceBuilder::new()
                    .layer(HandleErrorLayer::new(|e: MiddlewareError| async move {
                        eprintln!("OIDC login layer error: {e:#?}");
                        e.into_response()
                    }))
                    .layer(OidcLoginLayer::<OidcAdditionalClaims, OidcSessionWrapper>::new()),
            );

        oidc_routes = Router::new().merge(callback_router).merge(login_router);

        maybe_oidc_layer = Some(raw_oidc_layer);
    }

    let public = Router::new()
        .route("/", get(handle_static_request))
        .route("/index.html", get(handle_static_request))
        .route("/assets/{*wildcard}", get(handle_static_request));

    let protected = Router::new()
        .route("/{*wildcard}", get(handle_static_request))
        .layer(login_required_middleware);

    let router: Router<Arc<ArcSwap<AppState>>> = Router::new()
        .merge(public)
        .merge(oidc_routes)
        .merge(protected)
        .with_state(state);

    (router, maybe_oidc_layer)
}

// This function will construct a layer with the OIDC client, which includes stuff like the local
// callback URL and importanly the OIDC redirect
// client ids and secrets
async fn get_oidc_layer() -> Result<
    (
        OidcAuthLayer<OidcAdditionalClaims, OidcSessionWrapper>,
        OidcClient<OidcAdditionalClaims>,
    ),
    Box<dyn Error + Send + Sync>,
> {
    // get_env_var_or_arg("NODEURL", Some(StaticNODEURL.to_string())).unwrap();

    // TODO: maybe make a function which trims the last / in a url
    let local_url = get_env_var_or_arg("LOCALURL", Some(STATIC_LOCAL_URL.to_string())).unwrap();
    let oidc_callback = if local_url.starts_with("http") {
        format!("{}/oidc/callback", local_url)
    } else {
        format!("http://{}/oidc/callback", local_url)
    };

    let oidc_url: String =
        get_env_var_or_arg("OIDC_URL", Some("http://localhost:5556/dex".into())).unwrap();

    let oidc_secret: String =
        get_env_var_or_arg("OIDC_SECRET", Some("axum-app-secret".into())).unwrap();
    let oidc_id: String = get_env_var_or_arg("OIDC_ID", Some("axum-app".into())).unwrap();

    let client = OidcClient::<OidcAdditionalClaims>::builder()
        .with_default_http_client()
        .with_redirect_url(oidc_callback.parse()?)
        .with_client_id(ClientId::new(oidc_id))
        .with_client_secret(ClientSecret::new(oidc_secret))
        .add_scope(Scope::new("openid".into()))
        .add_scope(Scope::new("profile".into()))
        .discover(IssuerUrl::new(oidc_url.into())?)
        .await
        .map_err(|err| std::io::Error::other(err.to_string()))?
        .build();

    let layer = OidcAuthLayer::new(client.clone());
    Ok((layer, client))
}

#[axum::debug_handler]
async fn oidc_login_initiate(
    mut auth_session: AuthSession,
    claims: Option<OidcClaims<OidcAdditionalClaims>>,
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
) -> impl IntoResponse {
    if auth_session.user.is_some() {
        return Redirect::to("/").into_response();
    }
    if let Some(claims) = claims {
        let state = arc_state.load();

        let mut decoded_user = String::new();
        let mut user_perms = Vec::new();
        let mut settings = UserSettings::default();

        if let Some(claim_name) = claims.name() {
            if let Some(local_claim_name) = claim_name.get(None) {
                decoded_user = local_claim_name.to_string();
            } else {
                //return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        } else if let Some(claim_name) = claims.email() {
            decoded_user = claim_name.to_string();
        } else {
            return StatusCode::UNAUTHORIZED.into_response();
        }

        let Ok(user_option) = state.database.get_user_from_database("").await else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response()
        };
        
        if let Some(user_perms_claim) = &claims.additional_claims().user_perms {
            user_perms = user_perms_claim.to_vec();
        } else if let Some(ref user) = user_option {
            user_perms = user.user_perms.clone();
        }
        if let Some(user_settings_claim) = &claims.additional_claims().user_settings {
            settings = user_settings_claim.clone();
        } else if let Some(user) = user_option {
            settings = user.settings;
        }

        let user = User {
            username: decoded_user,
            password_hash: None,
            user_perms, 
            user_type: UserType::Odic, 
            settings,
            timestamps: UserTimestamps::default()
        };

        if claims.additional_claims().persist {
            if let Err(_) = state.database.create_user_in_db(user.clone()).await {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }

        match auth_session.login(&user).await {
            Ok(_) => eprintln!("login succeeded"),
            Err(e) => {
                eprintln!("login FAILED: {:#?}", e);
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        }
        return Redirect::to("/").into_response();
    } else {
        //println!("Invalid claims");
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
}

// async fn load_settings(
//     session_option: Option<tower_sessions::Session>,
//     arc_state: Arc<ArcSwap<AppState>>,
// ) -> Result<(), Box<dyn Error + Send + Sync>> {
//     let state = arc_state.load();

//     let settings = match state.database.get_settings().await {
//         Ok(s) => s,
//         Err(_) => {
//             return Err(Box::<dyn Error + Send + Sync>::from(
//                 "Failed to load settings from database",
//             ));
//         }
//     };

//     if let Some(session) = session_option {
//         let current_user_lock;
//         if let Ok(user) = ensure_current_user(session, &state).await {
//             current_user_lock = user;
//         } else {
//             return Ok(())
//         }
//         // let current_user = current_user_lock.read().await;
//         // let _ = current_user.cached_status_type.0.send(settings.status_type);
//     }
    
//     Ok(())
// }

// Because with user perms I am thinking of restricting what settings that can be changed based on user perms
// Instead of submitting a entire new settings feild, you send a list of values you want to change
// it will go through and see if the user can edit those settings
async fn set_settings(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    session: tower_sessions::Session,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<IncomingMessageWithValue>,
) -> impl IntoResponse {
    let inner_value = request.message;
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec![]).await;

    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let settings = match state.database.get_settings().await {
        Ok(s) => s,
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };

    let mut settings_value = match serde_json::to_value(settings.clone()) {
        Ok(v) => v,
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };

    if let (Value::Object(current), Value::Object(new)) = (&mut settings_value, inner_value) {
        for (k, v) in new {
            current.insert(k, v);
        }
    } else {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }

    let updated_settings: Settings = match serde_json::from_value(settings_value) {
        Ok(s) => s,
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut has_created = false;
    match state.database.set_settings(updated_settings).await {
        Ok(_) => has_created = true,
        _ => {}
    };
    drop(state);
    // let _ = load_settings(Some(session), arc_state.clone()).await;
    if has_created {
        let _ = notify_node_of_settings(arc_state, Some(settings)).await;
        Ok(StatusCode::CREATED.into_response())
    } else {
        Err(StatusCode::INTERNAL_SERVER_ERROR)
    }
}
async fn notify_node_of_settings(
    arc_state: Arc<ArcSwap<AppState>>,
    old_settings_option: Option<Settings>,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let state = arc_state.load();
    let database = &state.database;
    let settings = database.get_settings().await?;
    if let Some(old_settings) = old_settings_option {
        if !(old_settings.filter == settings.filter) {
            let filter_request = FilterRequest {
                filter: settings.filter,
            };
            let _ = filter_request.node_transport(&state).await;
        }
        Ok(())
    } else {
        Ok(())
    }
}

async fn statistics(
    State(_): State<Arc<ArcSwap<AppState>>>,
) -> Sse<impl Stream<Item = Result<Event, Box<dyn Error + Send + Sync>>>> {
    let interval = interval(Duration::from_secs(3));

    // let mut authorized = false;
    // if let Some(user) = auth_session.user {
    //     if user.user_perms.iter().any(|user_perm| user_perm.perm == "admin"){
    //         authorized = true;
    //     }
    // }
    // if let Some(token) = get_auth_bearer(headers) {
    //     if !resolve_token_perms(state_clone.clone(), token).iter().any(|user_perm| user_perm.perm == "admin"){
    //         authorized = true;
    //     }
    // }
    // if !authorized {
    //     return Err(StatusCode::UNAUTHORIZED)
    // }

    let system = System::new_all();

    let updates = stream::unfold(
        (interval, system),
        move |(mut interval, mut system)| async move {
            interval.tick().await;
            system.refresh_all();

            let core_data = system.cpus().iter().map(|core| core.cpu_usage()).collect();
            let statistics = Statistics {
                total_memory: system.total_memory(),
                used_memory: system.used_memory(),
                core_data,
                metadata: "".to_string(),
            };
            let event = match serde_json::to_string(&statistics) {
                Ok(json) => Ok(Event::default().data(json)),
                Err(_) => Err("Error".into()),
            };
            Some((event, (interval, system)))
        },
    );
    Sse::new(updates).keep_alive(axum::response::sse::KeepAlive::default())
}

async fn ongoing_server_status(
    session: tower_sessions::Session,
    axum::extract::Path(status_type): axum::extract::Path<String>,
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let interval = interval(Duration::from_secs(3));

    let updates = stream::unfold(
        (interval, arc_state),
        move |(mut interval, arc_state)| {
        let inner_session = session.clone();
        let inner_status_type = status_type.clone();

        async move {
            interval.tick().await;
            let status = 'status: {
                if inner_status_type.is_empty() || inner_status_type == "server-keyword" {
                    let state = arc_state.load();
                    // state.current_node.enabled.clone()
                    ServerStatus::Unknown
                } else if inner_status_type == "server-process" {
                    let state = arc_state.load();
                    let Ok(process) = get_current_process(inner_session.clone(), &state).await else {
                        if let Ok(Some(_)) = get_current_observing_process(inner_session, &state).await {
                             break 'status ServerStatus::Down;
                        } 
                        break 'status ServerStatus::Unknown;
                    };
                    process.load().poll_server_event.notify_waiters();
                    process.load().status.clone()
                } else if inner_status_type == "node" {
                    let state = arc_state.load();
                    // state.conn_status.clone()
                    ServerStatus::Unknown
                } else if inner_status_type == "manual-click" {
                    ServerStatus::Unknown
                } else {
                    ServerStatus::Unknown
                }
            };

            let status_str = match status {
                ServerStatus::Up => "up",
                ServerStatus::Healthy => "healthy",
                ServerStatus::Down => "down",
                ServerStatus::Unhealthy => "unhealthy",
                ServerStatus::Unknown => "unknown",
                _ => &String::new(),
            };

            Some((Ok(Event::default().data(status_str)), (interval, arc_state)))
        }
        },
    );

    Ok(Sse::new(updates).keep_alive(axum::response::sse::KeepAlive::default()))
}

// TODO: clean up sometime, delete_node should only expect one node type, just verify nothing is using it weirdly
async fn delete_node(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<ModifyElementData>,
) -> impl IntoResponse {
    let state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let node_request_name_option = 'node: {
        if let Element::Node(node) = request.element {
            break 'node Some(node.nodename);
        }
        if let Ok(value) = serde_json::to_value(request.element) {
            if let Some(Value::String(nodename)) = value.get("nodename") {
                break 'node Some(nodename.to_string());
            } else {
                break 'node None;
            }
        } else {
            break 'node None;
        }
    };
    if let Some(node_request_name) = node_request_name_option {
        let node_option = state.database.retrieve_nodes(node_request_name).await;
        if let Some(node) = node_option {
            if matches!(node.k8s_type, K8sType::None) || matches!(node.k8s_type, K8sType::Unknown) {
                let delete_node_result = state.database.remove_node_in_db(node.nodename).await;
                if let Ok(operation_status) = delete_node_result {
                    return Ok(operation_status.into_response());
                } else {
                    return Err(StatusCode::INTERNAL_SERVER_ERROR);
                }
            } else {
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
        } else {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    } else {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
}

// TODO: make it so custom requires an ip?
async fn add_node(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<FrontendNodeCreateRequest>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let node_create_request = ModifyElementData {
        element: Element::Node(
            Node {
                nodename: request.nodename,
                ip: request.ip,
                ..Default::default()
            }
        ),
        jwt: '0'.into(),
        require_auth: false,
    };

    let result = state
        .database
        .create_nodes_in_db(node_create_request)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    result
}
async fn delete_server(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<IncomingMessageWithMetadata>,
) -> impl IntoResponse {
    let mut state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    if let MetadataTypes::DeleteServer {
        delete_server_name,
        delete_server_files: _,
    } = request.metadata.clone()
    {
        let Ok(Some(server)) = state.database.get_from_nodes_database(&delete_server_name).await else {
            return Err(StatusCode::INTERNAL_SERVER_ERROR)
        };

        match state.database.get_from_nodes_database(&server.nodename).await {
            Ok(Some(node)) => {
                let mut updated_servers = node.servers.clone();
                updated_servers.retain(|db_server| *db_server != delete_server_name);

                if let Err(e) = state.database.edit_node_in_db(ModifyElementData { 
                        element: Element::Node(Node {
                            nodename: node.nodename.clone(),
                            ip: node.ip.clone(),
                            node_enabled: node.node_enabled.clone(),
                            nodetype: node.nodetype.clone(),
                            servers: updated_servers,
                            timestamps: node.timestamps.clone(),
                            k8s_type: node.k8s_type.clone(),
                        }), 
                        jwt: "".to_string(), 
                        require_auth: false
                    }
                ).await {
                    println!("{:#?}", e);
                    return Err(StatusCode::INTERNAL_SERVER_ERROR);
                }
            },
            Ok(None) => {},
            Err(e) => {
                println!("{:#?}", e);
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        };
        
        let res = state
            .database
            .remove_server_in_db(delete_server_name)
            .await;
        if res.is_err() {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }

    let delete_server_request = DeleteServerRequest {
        metadata: request.metadata,
    };
    let _ = delete_server_request.node_transport(&mut state).await;

    Ok(StatusCode::CREATED.into_response())
}

// TODO: consider an admin override for the requirement a server already be created
pub async fn start_server(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    session: tower_sessions::Session,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let current_process_lock = match get_current_process(session.clone(), &state).await {
        Ok(process) => {
            process
        }
        Err(_) => {
            let Ok(Some(servername)) = get_current_observing_process(session.clone(), &state).await else {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response()
            };

            let process = ensure_server_process_from_servername(&state, servername.clone()).await;
            if set_process_for_user(session.clone(), servername, &state).await.is_err() {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response()
            };
            process
        }
    };

    // if let Ok(Some(db_server)) = state.database.get_from_servers_database(&current_process_lock.load().name).await {
    //     if !db_server.created {
    //         return StatusCode::INTERNAL_SERVER_ERROR.into_response()
    //     }
    // } else {
    //     return StatusCode::INTERNAL_SERVER_ERROR.into_response()
    // };
    

    let mut current_process: ServerProcesses = (*current_process_lock.load_full()).clone();

    if current_process.console_interface.is_blocked(){
        println!("console interface is blocked, remaking");
        current_process.console_interface.close();
        current_process.console_interface = ConsoleInterface::default();
        current_process_lock.store(current_process.clone().into());
        current_process.change_console_event.notify_waiters();
        // let _ = state.server_check_event.send(ServerCheckEvent::Remove(current_process.name.clone()));
    }

    let mut start_server_request = StartServerRequest {
        interface: current_process.console_interface
    };

    let _ = current_process.intention.send_replace(Intention::Starting);
    
    let Ok(_) = start_server_request
        .stream_transport(arc_state.clone())
        .await
        else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response()
        };
    
    let _ = state.server_check_event.send(ServerCheckEvent::Add(current_process.name));

    let arc_current_user; 
    if let Ok(user) = ensure_current_user(session.clone(), &state).await {
        arc_current_user = user;
    } else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let connection_status = arc_current_user.write().await.connection_status.clone();
    let _ = connection_status.send(ConnectionStatus::Connected);

    StatusCode::CREATED.into_response()
}

// TODO: consider an admin override for the requirement a server has not already been initialized
async fn init_server(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    session: tower_sessions::Session,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> StatusCode {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED;
    }
    let current_process_lock = match get_current_process(session.clone(), &state).await {
        Ok(process) => {
            process
        }
        Err(_) => {
            let Ok(Some(servername)) = get_current_observing_process(session.clone(), &state).await else {
                return StatusCode::INTERNAL_SERVER_ERROR
            };

            let process = ensure_server_process_from_servername(&state, servername.clone()).await;
            if set_process_for_user(session.clone(), servername, &state).await.is_err() {
                return StatusCode::INTERNAL_SERVER_ERROR
            };
            process
        }
    };

    if let Ok(Some(db_server)) = state.database.get_from_servers_database(&current_process_lock.load().name).await {
        if db_server.created {
            return StatusCode::INTERNAL_SERVER_ERROR
        }
    } else {
        return StatusCode::INTERNAL_SERVER_ERROR
    };

    let current_process = current_process_lock.load();

    state.server_check_event.send_replace(ServerCheckEvent::Add(current_process.name.clone()));
    current_process.intention.send_replace(Intention::Creating);

    let mut init_server_request = InitServerRequest {
        servername: current_process.name.clone(),
        interface: current_process.console_interface.clone(),
    };

    if let Err(err) = init_server_request
        .stream_transport(arc_state.clone())
        .await
    {
        eprintln!("{:#?}", err);
        return StatusCode::INTERNAL_SERVER_ERROR;
    };
    
    
    StatusCode::OK
}

async fn add_server(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    session: tower_sessions::Session,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<FrontendServerCreate>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    if let Ok(settings) = state.database.get_settings().await {
        if settings.disable_custom_servers && request.common.provider == "custom" {
            return Err(StatusCode::UNAUTHORIZED);
        }
    } else {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }

    let exists = match state
        .database
        .get_from_servers_database(&request.common.servername)
        .await
    {
        Ok(result) => result.is_some(),
        Err(e) => {
            println!("{:#?}", e);
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    if exists {
        return Err(StatusCode::CONFLICT);
    }

    if let Some(node) = &state.current_node {
        let db_node = match state.database.get_from_nodes_database(&node.name).await {
            Ok(Some(node)) => node,
            Ok(None) => {
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
            Err(e) => {
                println!("{:#?}", e);
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        };
        
        let mut updated_servers = db_node.servers.clone();
        updated_servers.push(request.common.servername.clone());

        if let Err(e) = state.database.edit_node_in_db(ModifyElementData { 
                element: Element::Node(Node {
                    nodename: node.name.clone(),
                    ip: db_node.ip.clone(),
                    node_enabled: db_node.node_enabled.clone(),
                    nodetype: db_node.nodetype.clone(),
                    servers: updated_servers,
                    timestamps: db_node.timestamps.clone(),
                    k8s_type: db_node.k8s_type.clone(),
                }), 
                jwt: "".to_string(), 
                require_auth: false
            }
        ).await {
            println!("{:#?}", e);
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }

    if let Err(e) = state.database.create_server_in_db(Server {
        servername: request.common.servername.clone(),
        provider: request.common.provider.clone(),
        providertype: request.common.providertype.clone(),
        location: request.common.location.clone(),
        sandbox: request.common.sandbox.clone(),
        created: false,
        node: request.common.node.clone(),
        server_metadata: request.common.server_metadata.clone(),
    }).await {
        println!("{:#?}", e);
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }

    // let settings = state
    //     .database
    //     .get_settings()
    //     .await
    //     .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let server_process_lock = ensure_server_process_from_servername(&state, request.common.servername.clone())
        .await;
    let server_process = (*server_process_lock.load_full()).clone();

    let _ = set_process_for_user(session, request.common.servername.clone(), &state).await;

    let mut create_server_request = CreateServerRequest {
        interface: server_process.console_interface.clone(),
        details: request.common.clone(),
    };
    server_process_lock.store(Arc::new(server_process.clone()));
    if let Err(err) = create_server_request
        .stream_transport(arc_state.clone())
        .await
    {
        eprintln!("{:#?}", err);
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    };
    
    let set_server_request = SetServerRequest {
        servername: request.common.servername.clone()
    };
    let _ = set_server_request.node_transport(&state).await;

    if request.common.create {
        state.server_check_event.send_replace(ServerCheckEvent::Add(request.common.servername));
        server_process.intention.send_replace(Intention::Creating);
    }

    let server_data_request = ServerDataRequest {};
    let _ = server_data_request.node_transport(&state).await;

    Ok(StatusCode::OK)
}

async fn get_integrations(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let result = state
        .database
        .fetch_all_intergrations()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);

    match result {
        Ok(intergrations) => {
            Ok(
                StatusCode::OK.into_response(),
                // (
                //     StatusCode::OK,
                //     Json(List {
                //         list: ApiCalls::IntergrationsDataList(intergrations),
                //         }),
                // )
                // .into_response()
            )
        },

        Err(status) => Ok(status.into_response()),
    }
}

// Pings the current or specified node
// the status code itself does not determine if a ping was successful rather if the ping
// went through
async fn ping(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<MessagePayload>,
) -> StatusCode {
    let mut state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED;
    }

    if request.message.is_empty() {
        let ping = Ping {};
        let res = ping.node_transport(&mut state).await;
        if res.is_ok() {
            return StatusCode::OK;
        } else {
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
    } else {
        return StatusCode::NOT_IMPLEMENTED;
    }
}

//modify_intergration
async fn modify_intergration(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<ModifyElementData>,
) -> impl IntoResponse {
    let mut state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    if let Element::Intergration(ref intergration_element) = request.element {
        let fetched_intergration_result = state
            .database
            .get_from_intergrations_database(&intergration_element.r#type.to_string())
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
        if let Ok(Some(final_intergration)) = fetched_intergration_result {
            if let Some(settings) = final_intergration.settings.as_object() {
                let enabled_keys: Vec<&String> = settings
                    .iter()
                    .filter(|(key, _)| key.starts_with("enable"))
                    .filter_map(|(key, value)| {
                        if let Value::Bool(b) = value {
                            if *b == false { Some(key) } else { None }
                        } else {
                            None
                        }
                    })
                    .collect();

                for enabled_key in enabled_keys {
                    let hook = settings
                        .iter()
                        .find(|(key, _)| key.starts_with(&format!("_{}_hook", enabled_key)));
                    if let Some(unwrapped_hook) = hook {
                        if let Some(Value::Bool(new_enabled_key)) =
                            intergration_element.settings.get(enabled_key)
                        {
                            if *new_enabled_key == true {
                                let integration_key_request = IntegrationKeyRequest {
                                    key: unwrapped_hook.1.clone(),
                                };
                                let _ = integration_key_request.node_transport(&mut state).await;
                            }
                        }
                    }
                }
            }
        }
    } else {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }

    match state.database.edit_intergrations_in_db(request).await {
        Ok(status_code) => Ok((
            status_code,
            Json(serde_json::json!({
                "success": true,
                "message": "Integration modified successfully"
            })),
        )
            .into_response()),
        Err(e) => {
            let status_code = if let Some(db_err) = e.downcast_ref::<DatabaseError>() {
                resolve_database_error_into_statuscode(db_err.clone())
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };

            let error_message = match status_code {
                StatusCode::NOT_FOUND => "Integration not found",
                StatusCode::BAD_REQUEST => "Invalid request data",
                _ => "Internal server error",
            };

            Ok((
                status_code,
                Json(serde_json::json!({
                    "success": false,
                    "error": error_message
                })),
            )
                .into_response())
        }
    }
}

async fn delete_intergration(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<ModifyElementData>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let Element::Intergration(integration) = request.element else {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    };

    let result = state
        .database
        .remove_intergrations_in_db(integration.r#type)
        .await
        .map_err(|e| {
            println!("{:#?}", e);
            StatusCode::INTERNAL_SERVER_ERROR
        });
    result
}
async fn create_intergration(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<ModifyElementData>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    match state.database.create_intergrations_in_db(request).await {
        Ok(status_code) => Ok((
            status_code,
            Json(serde_json::json!({
                "success": true,
                "message": "Integration created successfully"
            })),
        )
            .into_response()),
        Err(e) => {
            let status_code = if let Some(db_err) = e.downcast_ref::<DatabaseError>() {
                resolve_database_error_into_statuscode(db_err.clone())
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };

            let error_message = match status_code {
                StatusCode::CONFLICT => "Integration already exists",
                StatusCode::BAD_REQUEST => "Invalid request data",
                _ => "Internal server error",
            };

            Ok((
                status_code,
                Json(serde_json::json!({
                    "success": false,
                    "error": error_message
                })),
            )
                .into_response())
        }
    }
}

// delegate user creation to the DB and return with relevent status code
async fn create_user(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<FrontendUserCreateRequest>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec![]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    if request.password.is_empty() {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    if let Ok(user_option) = state.database.get_user_from_database(&request.user).await {
        if user_option.is_some() {
            return Err(StatusCode::INTERNAL_SERVER_ERROR); 
        }
    } else {
        return Err(StatusCode::INTERNAL_SERVER_ERROR); 
    }

    let password_hash = bcrypt::hash(request.password.clone(), bcrypt::DEFAULT_COST)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let user = User {
        username: request.user,
        password_hash: Some(password_hash),
        user_perms: request.user_perms,
        user_type: UserType::Regular,
        settings: UserSettings::default(),
        timestamps: UserTimestamps::default()
    };

    let result = state
        .database
        .create_user_in_db(user)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    Ok(result?)
}

// edits the user data in the db
async fn edit_user(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<ModifyElementData>,
) -> impl IntoResponse {
    let state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec![]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED.into_response());
    }

    let Element::User { password, user, user_perms, settings } = request.element else {
        return Err(StatusCode::UNPROCESSABLE_ENTITY.into_response()); 
    };

    let old_user: User = match state
        .database
        .get_user_from_database(&user)
        .await {
            Ok(Some(user)) => user,
            Ok(_) => return Err(StatusCode::NOT_FOUND.into_response()),
            Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        };

    let settings_last_modified = {
        if old_user.settings != settings {
            Some(chrono::offset::Utc::now())
        } else {
            old_user.timestamps.settings_last_modified
        }
    };

    let password_hash = {
        if password.is_empty(){
            old_user.password_hash
        } else {
            Some(bcrypt::hash(password, bcrypt::DEFAULT_COST)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?)
        }
    };

    let new_user = User {
        username: user,
        password_hash,
        user_perms,
        user_type: UserType::Unknown,
        timestamps: UserTimestamps { settings_last_modified },
        settings,
    };

    let result = state
        .database
        .edit_user_in_db(new_user)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    Ok(result)
}

// This sets the current server
async fn set_server(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    session: tower_sessions::Session,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<ModifyElementData>,
) -> StatusCode {
    let state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED;
    }

    if let Element::String(servername) = request.element {
        let Ok(retrieved_server_option) = state
            .database
            .get_from_servers_database(&servername)
            .await else {
                return StatusCode::INTERNAL_SERVER_ERROR
            };
        let Some(retrieved_server) = retrieved_server_option else {
            return StatusCode::NOT_FOUND
        };

        let _ = ensure_server_process_from_servername(&state, retrieved_server.servername.clone()).await;
        if set_process_for_user(session.clone(), retrieved_server.servername.clone(), &state).await.is_err() {
            return StatusCode::INTERNAL_SERVER_ERROR
        };
        
        let mut state = arc_state.load();
        let set_server_request = SetServerRequest {
            servername: retrieved_server.servername.clone()
        };
        let _ = set_server_request.node_transport(&mut state).await;

        let Ok(current_process_lock) = get_current_process(session.clone(), &state).await else {
            return StatusCode::INTERNAL_SERVER_ERROR;
        };
        let current_process = current_process_lock.load();

        state.server_check_event.send_replace(ServerCheckEvent::Add(retrieved_server.servername));
  

        let server_state_request = ServerStateRequest {
            timeout: true
        };
        let Ok(status_info) = server_state_request.node_transport(&state).await else {
            return StatusCode::INTERNAL_SERVER_ERROR
        };
        if !matches!(status_info.status, ServerStatus::Up){
            return StatusCode::OK;
        } 

        let mut connect_server_request = ConnectServerRequest { 
            interface: current_process.console_interface.clone() 
        };
        let _ = connect_server_request.stream_transport(arc_state).await;

        StatusCode::OK
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    }
}

// gets the server from the database, if the incoming request is empty, it will give the current server
async fn get_server(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    session: tower_sessions::Session,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<RetrieveElement>,
) -> Result<Json<Server>, StatusCode> {
    let state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let mut server_to_get = request.element.clone();

    if server_to_get.is_empty(){
        if let Ok(Some(process)) = get_current_observing_process(session.clone(), &state).await {
            server_to_get = process
        } else {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }

    let result = state
        .database
        .get_from_servers_database(&server_to_get)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
        .transpose()
        .ok_or(StatusCode::NOT_FOUND)??;
    Ok(Json(result))
}


#[axum::debug_handler]
async fn user_me(auth_session: AuthSession) -> impl IntoResponse {
    match auth_session.user {
        Some(user) => Json(FrontendUserResponse {
            username: user.username,
        })
        .into_response(),
        None => StatusCode::UNAUTHORIZED.into_response(),
    }
}

#[axum::debug_handler]
async fn user_me_full(auth_session: AuthSession, State(arc_state): State<Arc<ArcSwap<AppState>>>) -> impl IntoResponse {
    let state = arc_state.load();
    match auth_session.user {
        Some(session_user) => {
            match state.database.get_user_from_database(&session_user.username).await {
                Ok(user_option) => {
                    match user_option {
                        Some(user) => {
                            Json(
                                FullFrontendUserResponse { 
                                    username: user.username, 
                                    user_perms: user.user_perms, 
                                    settings: user.settings,
                                    timestamps: user.timestamps
                                }
                            ).into_response()
                        },
                        None => return StatusCode::NOT_FOUND.into_response()                     
                    }
                }
                Err(_) => {
                    StatusCode::INTERNAL_SERVER_ERROR.into_response()
                },
            }
        },
        None => StatusCode::UNAUTHORIZED.into_response(),
    }
}

#[axum::debug_handler]
async fn user_me_console(session: tower_sessions::Session, State(arc_state): State<Arc<ArcSwap<AppState>>>) -> impl IntoResponse {
    let state = arc_state.load();

    let current_process_lock;
    if let Ok(process) = get_current_process(session, &state).await {
        current_process_lock = process;
    } else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let current_process = current_process_lock.load();
    
    let server_state_request = ServerStateRequest { timeout: true };
    let Ok(status_info) = server_state_request.node_transport(&state).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };

    Json(FrontendConsoleInfoResponse { 
        console_active: current_process.console_interface.active(), 
        server_status: status_info.status
    }).into_response()
}

// get the user from the db
async fn get_user(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<RetrieveElement>,
) -> impl IntoResponse {
    let state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED.into_response());
    }

    let user_option = state
        .database
        .get_user_from_database(&request.element)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
        .unwrap();
    let Some(user) = user_option else {
        return Err(StatusCode::NOT_FOUND.into_response());
    };

    Ok(Json(
        FullFrontendUserResponse {
            username: user.username,
            user_perms: user.user_perms,
            settings: user.settings,
            timestamps: user.timestamps
        }
    ))
}

// delegate user delection to the DB and returns with relevent status code
async fn delete_user(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<ModifyElementData>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec![]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED.into_response());
    }

    let Element::User { user, .. } = request.element else {
        return Err(StatusCode::UNPROCESSABLE_ENTITY.into_response());
    };

    let result = state
        .database
        .remove_user_in_db(user)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
    Ok(result)
}



// a list of users is returned, like alot of other routes, I need to add permissions, and check against those permissions to see if a user
// can see all the other users, it will delegate the retrival to the database and pass it in as a ApiCalls
async fn users(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let users = state
        .database
        .fetch_all()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(FrontendUserListResponse {
        list: users.iter().map(|u| BasicFrontendUser {
            user: u.username.clone(),
            user_perms: u.user_perms.clone(),
            user_type: u.user_type.clone(),
        }).collect()
    }).into_response())
}

// Capabilities (in this function) notifies the frontend if th backend has certain things enabled, like a
// samba server and etc
async fn capabilities(State(arc_state): State<Arc<ArcSwap<AppState>>>) -> impl IntoResponse {
    let state = arc_state.load();
    let mut capabilities: Vec<String> = vec![];
    capabilities.push("all".to_string());
    Json(capabilities).into_response()
}

#[axum::debug_handler]
async fn change_node(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<FrontendChangeNodeRequest>,
) -> StatusCode {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return StatusCode::UNAUTHORIZED;
    }

    let Some(node) = state.database.retrieve_nodes(request.node_id.clone()).await else {
        return StatusCode::NOT_FOUND;
    };

    let _ = state.server_check_event.send(ServerCheckEvent::Clear);
    

    if let Some(current_node) = &state.current_node {    
        if let Some(connection) = &current_node.connection {
            connection.end_connection();
        }
    }

    if let Err(e) = establish_connection(Some(node.nodename), arc_state, node.ip, true).await{
        return StatusCode::INTERNAL_SERVER_ERROR;
    }

    StatusCode::OK
}

// A list of nodes in a k8s cluster is returned, nothing is returned if there is not a client (k8s support is off)
async fn get_nodes(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    headers: HeaderMap,
    auth_session: AuthSession,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED.into_response());
    }

    let mut node_list: Vec<NodeWithConn> = vec![];

    if let OrchestratorClients::K8sLocal(client) = state.client.clone() {
        let request = ListNodeInfoRequest { 
            // connection: client 
        };
        match request.execute_locally(client).await {
            Ok(nodes) => {
                node_list.extend(nodes);
            }
            Err(err) => {
                eprintln!("Error listing nodes: {}", err);
            }
        }
    } else if let OrchestratorClients::K8sRemote(client) = state.client.clone() {
        let request = ListNodeInfoRequest { 
            // connection: client 
        };
        match request.execute_remote(client).await {
            Ok(nodes) => {
                node_list.extend(nodes);
            }
            Err(err) => {
                eprintln!("Error listing nodes: {}", err);
            }
        }
    }

    match state.database.fetch_all_nodes().await {
        Ok(nodes) => {
            let new_nodes = nodes.iter().map(|node| {
                NodeWithConn {
                    name: node.nodename.clone(),
                    ip: node.ip.clone(),
                    nodetype: node.nodetype.clone(),
                    ..Default::default()
                }
            }).collect::<Vec<NodeWithConn>>();
            node_list.extend(new_nodes);

        }
        Err(err) => eprintln!("Error fetching DB nodes: {}", err),
    }

    let final_nodes = node_list.iter()
        .filter(|n| !state.additonal_nodes.contains_key(&n.name))
        .map(|n| n.clone())
        .collect::<Vec<NodeWithConn>>();
 
    let state: AppState = (*arc_state.load_full()).clone();
    for node in final_nodes {
        state.additonal_nodes.insert(node.name.clone(), node.clone());
    };
    arc_state.store(Arc::new(state));

    let regular_node_list: Vec<Node> = node_list
        .into_iter()
        .map(|node_and_tcp| Node {
            nodename: node_and_tcp.name,
            ip: node_and_tcp.ip,
            node_enabled: NodeEnabled::Unknown,
            nodetype: node_and_tcp.nodetype,
            k8s_type: node_and_tcp.k8s_type,
            timestamps: node_and_tcp.timestamps,
            servers: node_and_tcp.servers,
        })
        .collect();

    Ok(Json(FrontendNodeListResponse {
        list: regular_node_list,
    }))
}

async fn get_servers(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
) -> Result<Json<FrontendServerListResponse>, StatusCode> {
    let state = arc_state.load();
    let authorized = authorize(&state, auth_session, headers, vec!["manager".to_string()]).await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let result = match state.database.fetch_all_servers().await {
        Ok(servers) => Ok(Json(FrontendServerListResponse {
            list: servers,
        })),
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };
    result
}

// Creates a new type for authsession with our custom backend
pub type AuthSession = axum_login::AuthSession<Backend>;

// Claims are important for JWT, particularially for expirery
#[derive(Deserialize, Serialize, Clone)]
pub struct Claims {
    pub exp: usize,
    pub iat: usize,
    pub user: String,
    pub user_perms: Vec<UserPerm>,
    pub settings: UserSettings,
    pub user_type: UserType,
    pub timestamps: UserTimestamps
}

// Our custom backend, which only hash a list of users
#[derive(Clone)]
pub struct Backend {
    pub users: HashMap<String, User>,
    pub database: Database,
}

impl Backend {
    fn new(database: Database) -> Backend {
        Backend {
            users: HashMap::new(),
            database,
        }
    }
    // fn get_user() -> {
    // }
}

// Impliment the AuthBackend trait provided by axum_login for Backend, so it knows how to use it to authenticate and get users
#[async_trait]
impl AuthnBackend for Backend {
    type User = User;
    type Credentials = String;
    type Error = Infallible;

    async fn authenticate(
        &self,
        token: Self::Credentials,
    ) -> Result<Option<Self::User>, Self::Error> {
        let user = resolve_jwt(&token).ok().map(|data| 
            User { 
                username: data.claims.user, 
                password_hash: None,
                user_perms: data.claims.user_perms, 
                user_type: data.claims.user_type, 
                settings: data.claims.settings,
                timestamps: data.claims.timestamps
            });
        Ok(user)
    }

    async fn get_user(&self, user_id: &String) -> Result<Option<Self::User>, Self::Error> {
        Ok(self.database.retrieve_user(user_id.to_string()).await)
    }
}

// TODO: consider if i need state at all to resolve token perms
fn resolve_token_perms(state: &AppState, token: String) -> Vec<UserPerm> {
    let mut tokens = Vec::new();
    if let Some(env_token) = get_env_var_or_arg::<String>("HEADER_TOKEN", Some(String::new())) {
        tokens.push(env_token.to_string());
    }
    if tokens
        .iter()
        .any(|authorized_token| token == *authorized_token)
    {
        vec![UserPerm {
            perm: "admin".to_string(),
            scope: "all".to_string(),
        }]
    } else {
        vec![]
    }
}

// Using the secret which MUST be set, it will attempt to decode the claim, which means that it if fails to decode it, its not authorized and did not come from the secret
// and thus is unauthorized
fn resolve_jwt(token: &str) -> Result<TokenData<Claims>, StatusCode> {
    let secret = std::env::var("SECRET").unwrap_or_else(|_| {
        panic!("Need to specify a secret");
    });
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
    .map_err(|_| StatusCode::UNAUTHORIZED)
}

// LoginData arrives as just a user and password
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct LoginData {
    pub user: String,
    pub password: String,
}

// Impliment AuthUser for User for axum login so it knows how to identify the user and get the hash
impl AuthUser for User {
    type Id = String;

    fn id(&self) -> Self::Id {
        self.username.clone()
    }

    fn session_auth_hash(&self) -> &[u8] {
        self.username.as_bytes()
    }
}

// The sign in function which is the main part of authentication
// rely on the database to try and find the user entry, if it fails, its immediately unauthorized, or it will try and match the password next
// if it fails, its unauthorized
#[axum::debug_handler]
async fn sign_out(mut auth_session: AuthSession) -> Result<Response, StatusCode> {
    if let Err(e) = auth_session.logout().await {
        eprintln!("Failed to log in user {e:?}");
        return Ok((StatusCode::INTERNAL_SERVER_ERROR, "Failed to log in").into_response());
    }

    Ok(StatusCode::NO_CONTENT.into_response())
}

#[axum::debug_handler]
async fn sign_in(
    mut auth_session: AuthSession,
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    Form(request): Form<LoginData>,
) -> Result<Response, StatusCode> {
    let state = arc_state.load();

    let user = state
        .database
        .retrieve_user(request.user.clone())
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let password_valid = verify_password(request.password, user.password_hash.unwrap())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    if !password_valid {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let user = User {
        username: user.username,
        password_hash: None,
        user_perms: user.user_perms,
        user_type: user.user_type,
        settings: user.settings,
        timestamps: user.timestamps
    };

    if let Err(e) = auth_session.login(&user).await {
        eprintln!("Failed to log in user {e:?}");
        return Ok((StatusCode::INTERNAL_SERVER_ERROR, "Failed to log in").into_response());
    }

    Ok((
        StatusCode::OK,
        Json(SignInResponse {
            username: user.username,
        }),
    )
        .into_response())
}

// Simple way to check if the passwords correct with bycrypt, considering the hash and normal password
pub fn verify_password(password: String, hash: String) -> Result<bool, bcrypt::BcryptError> {
    bcrypt::verify(password, &hash)
}

// We replace [[SITE_URL]], which is crucial for support with a custom prefix for routes, like so /gameserver-rs/index.html instead of just index.html,
// this is because within my HTML, I made it so by replacing the contents of a metatag with that string, the scripts read from the metatag, and some of the HREFS, and adds it as a prefix
// it also serves it with the correct mime type (content_type)
async fn serve_html_with_replacement(
    file: &str,
    state: &AppState,
) -> Result<Response<Body>, StatusCode> {
    let path = Path::new("src/frontend/build").join(file);

    let path = if path.exists() {
        path
    } else {
        Path::new("src/frontend/build/index.html").to_path_buf()
    };

    if path.extension().and_then(|e| e.to_str()) == Some("html") {
        let html = tokio_fs::read_to_string(&path)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let replaced = html.replace("[[SITE_URL]]", &state.base_path);
        return Ok(Html(replaced).into_response());
    }

    let bytes = tokio_fs::read(&path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let content_type = from_path(&path).first_or_octet_stream().to_string();
    Ok(Response::builder()
        .header("Content-Type", content_type)
        .body(Body::from(bytes))
        .unwrap())
}

// Handles the requests to the backend, like for static assets and so on
// this ensures that by default things are redirected to index.html, otherwised passed on normally
// and served, if its html, it will serve it with its replacement
async fn handle_static_request(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    req: Request<Body>,
) -> Result<Response<Body>, StatusCode> {
    let state = arc_state.load();
    let path = req.uri().path();

    let file = if path == "/" || path.is_empty() {
        "index.html"
    } else {
        &path[1..]
    };

    match serve_html_with_replacement(file, &state).await {
        Ok(res) => Ok(res),
        Err(status) => Ok(Response::builder()
            .status(status)
            .header("content-type", "text/plain")
            .body(format!("Error serving `{}`", file).into())
            .unwrap()),
    }
}
#[derive(Deserialize, Serialize)]
struct FileChunk {
    file_name: String,
    file_chunk_offset: Option<u64>,
    file_chunk_size: Option<u64>,
}

#[allow(unused)]
async fn patch_files_content(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<FileChunk>,
) -> impl IntoResponse {
    
    StatusCode::SERVICE_UNAVAILABLE.into_response()
}


// This will get the content of a file from gameserver, it will use the custom Tcp filesystem I created
// it will ensure it is not a path escape
#[allow(unused)]
async fn get_files_content(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    auth_session: AuthSession,
    headers: HeaderMap,
    Json(request): Json<FileChunk>,
) -> impl IntoResponse {
    let state = arc_state.load();

    let authorized = authorize(
        &state,
        auth_session,
        headers.clone(),
        vec!["manager".to_string()],
    )
    .await;
    if !authorized {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let file_path = request.file_name;

    let mut state: AppState = (*arc_state.load_full()).clone();
    state.filesystem.create_state(0, "/".to_string()).await;
    state.filesystem.set_sandboxed_location("server/".to_string());
    arc_state.store(Arc::new(state));
    let state = arc_state.load();

    let mut fs = state.filesystem.clone();
    let file = fs.try_create_request_in_directory(file_path.clone(), request.file_chunk_offset, request.file_chunk_size).await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let inner_arc_state = Arc::clone(&arc_state);
    let task_end = Arc::new(CancellationToken::new());

    let starting_cursor_position = request.file_chunk_offset;
    let ending_cursor_position = request.file_chunk_size;

    let mut request = FileDownloadRequest::new(file, task_end.clone());

    let raw_stream = request.stream_transport(inner_arc_state).await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    
    let file_bytes = Arc::new(Mutex::new(Vec::new()));

    let inner_file_bytes = file_bytes.clone();
    let inner_task_end = task_end.clone();
    tokio::spawn(async move {
        inner_file_bytes.lock().await.extend(FileSystemHandler::load_file_content(raw_stream, Direction::Server,  inner_task_end)
            .await
        );
    });

    let mut filesystem = state.filesystem.clone();
    let inner_file_path = file_path.clone();


    tokio::spawn(async move {
        let _ = filesystem.set_cursor(0, starting_cursor_position, ending_cursor_position);
        let _ = filesystem.download(inner_file_path).await;
        println!("done with download");
    });

    task_end.cancelled().await;

    if let Ok(file_content) = String::from_utf8(file_bytes.lock().await.to_vec()) {
        Ok(Json(file_content).into_response())
    } else {
        Err(StatusCode::INTERNAL_SERVER_ERROR)
    }
}


// Gets a list of files and return to to things like the filebrowser
#[allow(unused)]
#[axum::debug_handler]
pub async fn get_files(
    State(arc_state): State<Arc<ArcSwap<AppState>>>,
    headers: HeaderMap,
    auth_session: AuthSession,
    Json(request): Json<IncomingMessage>,
) -> impl IntoResponse {
    let mut state = arc_state.load();

    let mut location = request.message.clone();
    if !(location.starts_with("server") || location.starts_with("/server")){
        location = format!("server/{}", location);
    }

    let request = LsRequest {
        id: 0,
        location,
    };
    match request.node_transport(&mut state).await {
        Ok(response) => {
            Json(response).into_response()
        }
        Err(e) => {
            println!("Got an error in get_files {}", e);
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        },
    }
}

fn get_auth_bearer(headers: HeaderMap) -> Option<String> {
    headers
        .get("Authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|token| token.to_string())
}


// Unit tests
#[cfg(test)]
mod tests {
    //use std::any::Any;

    use serial_test::serial;

    use super::*;

    #[allow(unused)]
    async fn create_app_state_for_tests()
    -> Result<AppState, Box<dyn std::error::Error + Send + Sync>> {
        let conn = first_connection().await?;
        let database = Database::new(Some(conn));

        let database_conn_result = database.ensure_database_conn().await;

        ensure_admin_user(database.clone()).await;

        if let Err(err) = database_conn_result {
            println!("{}", err);
        }

        let base_path = std::env::var("SITE_URL")
            .map(|s| {
                let mut s = s.trim().to_string();
                if !s.is_empty() {
                    if !s.starts_with('/') {
                        s.insert(0, '/');
                    }
                    if s.ends_with('/') && s != "/" {
                        s.pop();
                    }
                }
                s
            })
            .unwrap_or_default();

        // Overrides for testing or specific cases where how it works a setup may be diffrent
        let enable_k8s_client: bool = get_env_var_or_arg("ENABLE_K8S_CLIENT", Some(true)).unwrap();

        // creates a websocket broadcase and tcp channels
        let (ws_tx, _) = broadcast::channel::<String>(CHANNEL_BUFFER_SIZE);

        // sets the client to be none by default unless this is ran the stanard way which will be ran with the appropriate feature-flag
        // which will set the k8s client
        let mut client: OrchestratorClients = OrchestratorClients::None;
        if enable_k8s_client && K8S_WORKS {
            client = OrchestratorClients::K8sLocal(K8sLocalClient {
                k8s_client: Client::try_default().await?,
                docker_info: String::new(),
            });
        }

        let mut nodes: DashMap<String, NodeWithConn> = DashMap::new();
        if let Ok(db_nodes) = database.fetch_all_nodes().await {
            nodes = db_nodes
                .into_iter()
                .map(|node| (node.nodename.clone(), NodeWithConn {
                    name: node.nodename,
                    nodetype: node.nodetype,
                    ip: node.ip,
                    ..Default::default()
                }))
                .collect()
        }

        let mut rcon_connection: Option<Arc<Mutex<Connection<TcpStream>>>> = None;
        if let Ok(retrived_db) = database.get_settings().await {
            if retrived_db.enabled_rcon {
                rcon_connection = match Connection::builder()
                    .enable_minecraft_quirks(true)
                    .connect(&retrived_db.rcon_url, &retrived_db.rcon_password)
                    .await
                {
                    Ok(conn) => Some(Arc::new(Mutex::new(conn))),
                    Err(e) => {
                        eprintln!("Failed to connect to RCON: {}", e);
                        None
                    }
                }
            }
        }


        let (fs_sender_tx, fs_sender_rx) = flume::unbounded();
        let filesystem =
            FileSystemHandler::new(fs_sender_tx, fs_sender_rx, Direction::Server);

        let server_check_event = watch::channel(ServerCheckEvent::None).0;

  
        let state: AppState = AppState {
            base_path: base_path.clone(),
            current_node: None,
            database: database.clone(),
            client,
            additonal_nodes: nodes,
            lock: Arc::new(AtomicBool::new(false)),
            filesystem,
            user_clients: Arc::new(DashMap::new()),
            server_processes: Arc::new(DashMap::new()),
            server_check_event,
        };
        Ok(state)
    }

    /*
    shared tests (which should work on both bare-metal and k8s)
    */
    mod shared {
        use super::*;
        use crate::database::{database::Database, databasespec::Element};

        async fn create_db_for_tests() -> Result<Database, Box<dyn std::error::Error + Send + Sync>>
        {
            let conn = first_connection().await?;
            let database: Database = Database::fix_connection(Some(conn)).await;
            database
                .ensure_database_conn()
                .await
                .expect("Failed to ensure db structure");
            Ok(database)
        }

        mod users {
            use serial_test::serial;

            use super::*;

            #[tokio::test]
            #[serial]
            async fn remove_user() {
                let database: Database = create_db_for_tests().await.unwrap();
                database.clear_db().await.expect("Failed to clear DB");

                let password_hash = bcrypt::hash("ddd".to_string(), bcrypt::DEFAULT_COST).expect("Error creating password hash");
                let user = User { 
                    username: "kk".to_string(), 
                    password_hash: Some(password_hash), 
                    user_perms: vec![],
                    user_type: UserType::Regular, 
                    settings: UserSettings::default(),
                    timestamps: UserTimestamps::default()
                };

                let _ = database.create_user_in_db(user).await.expect("Failed");

                let remove_user_result = database
                    .remove_user_in_db("kk".to_string())
                    .await;

                assert!(remove_user_result.is_ok());
            }

            #[tokio::test]
            #[serial]
            async fn create_user_perms() {
                let database: Database = create_db_for_tests().await.unwrap();
                database.clear_db().await.expect("Failed to clear DB");

                let password_hash = bcrypt::hash("ddd".to_string(), bcrypt::DEFAULT_COST).expect("Error creating password hash");
                let user = User { 
                    username: "kk".to_string(), 
                    password_hash: Some(password_hash), 
                    user_perms: vec![UserPerm {
                            perm: "test".to_string(),
                            scope: "all".to_string(),
                        }],
                    user_type: UserType::Regular, 
                    settings: UserSettings::default(),
                    timestamps: UserTimestamps::default()
                };

                let _ = database.create_user_in_db(user).await;

                let retrieved_user_option = database.retrieve_user("kk".to_string()).await;

                if let Some(retrieved_user) = retrieved_user_option {
                    assert_eq!(
                        retrieved_user.user_perms,
                        vec![UserPerm {
                            perm: "test".to_string(),
                            scope: "all".to_string()
                        }]
                    );
                } else {
                    panic!();
                }
            }

            #[tokio::test]
            #[serial]
            async fn create_user() {
                let database: Database = create_db_for_tests().await.unwrap();
                database.clear_db().await.expect("Failed to clear DB");

                let password_hash = bcrypt::hash("ddd".to_string(), bcrypt::DEFAULT_COST).expect("Error creating password hash");
                let user = User { username: "kk".to_string(), password_hash: Some(password_hash), user_perms: vec![], user_type: UserType::Regular, settings: UserSettings::default(), timestamps: UserTimestamps::default() };

                let create_user_result = database.create_user_in_db(user).await;
                assert!(create_user_result.is_ok());
            }

            #[tokio::test]
            #[serial]
            async fn duplicate_user() {
                let database: Database = create_db_for_tests().await.unwrap();
                database.clear_db().await.expect("Failed to clear DB");

                let password_hash = bcrypt::hash("test".to_string(), bcrypt::DEFAULT_COST).expect("Error creating password hash");

                let user_a = User { username: "A".to_string(), password_hash: Some(password_hash.clone()), user_perms: vec![], user_type: UserType::Regular, settings: UserSettings::default(), timestamps: UserTimestamps::default() };
                let user_b = User { username: "A".to_string(), password_hash: Some(password_hash), user_perms: vec![], user_type: UserType::Regular, settings: UserSettings::default(), timestamps: UserTimestamps::default() };

                let _ = database.create_user_in_db(user_a).await;
                let result_b = database.create_user_in_db(user_b).await;

                assert!(result_b.is_err());
            }
        }

        mod nodes {
            use serial_test::serial;

            use super::*;

            #[tokio::test]
            #[serial]
            async fn create_node() {
                let database: Database = create_db_for_tests().await.unwrap();
                database.clear_db().await.expect("Failed to clear DB");

                let node = ModifyElementData {
                    element: Element::Node(Node {
                        nodename: "main".to_string(),
                        ip: STATIC_LOCAL_URL.to_string(),
                        node_enabled: NodeEnabled::Unknown,
                        nodetype: NodeType::Custom(None),
                        k8s_type: K8sType::Unknown,
                        servers: Vec::new(),
                        timestamps: NodeTimestamps::default()
                    }),
                    jwt: "".to_string(),
                    require_auth: true,
                };

                let result = database.create_nodes_in_db(node).await;
                assert!(result.is_ok());
            }
        }
    }

    /*
    bare-metal specific tests
    */
    #[cfg(not(any(feature = "full-stack", feature = "docker", feature = "database")))]
    mod internal {}

    /*
    k8s and sqlx tasks
    */
    #[cfg(any(feature = "full-stack"))]
    mod k8s {
        use super::*;
        use crate::database::database::Database;

        async fn create_db_for_tests() -> Result<Database, Box<dyn std::error::Error + Send + Sync>>
        {
            let conn = first_connection().await?;
            let database: Database = Database::fix_connection(Some(conn)).await;
            database
                .ensure_database_conn()
                .await
                .expect("Failed to ensure db structure");
            Ok(database)
        }


        mod server {
            use serial_test::serial;

            use super::*;

            #[tokio::test]
            #[serial]
            async fn create_server() {
                let database: Database = create_db_for_tests().await.unwrap();
                database.clear_db().await.expect("Failed to clear DB");

                let server = Server {
                        servername: "test".to_string(),
                        provider: "".to_string(),
                        providertype: "".to_string(),
                        location: "test".to_string(),
                        sandbox: false,
                        created: false,
                        node: "test".to_string(),
                        server_metadata: ServerMetadata::default(),
                    };
                    
                let result: Result<StatusCode, Box<dyn Error + Send + Sync>> = database.create_server_in_db(server).await;
                //assert!(result.is_ok());
                if result.is_err() {
                    assert!(false);
                    //panic!("{:#?}", result);
                } else {
                    assert!(true);
                }
            }

            #[tokio::test]
            #[serial]
            async fn create_server_without_name() {
                let database: Database = create_db_for_tests().await.unwrap();
                database.clear_db().await.expect("Failed to clear DB");

                let server = Server {
                        servername: "".to_string(),
                        provider: "".to_string(),
                        providertype: "".to_string(),
                        location: "test".to_string(),
                        sandbox: false,
                        created: false,
                        node: "test".to_owned(),
                        server_metadata: ServerMetadata::default(),
                    };

                let result = database.create_server_in_db(server).await;
                assert!(result.is_err());
            }
        }

        mod node_connection {
            use serial_test::serial;

            use super::*;

            #[tokio::test]
            #[serial]
            async fn try_initial_connection_test() {
                let (ws_tx, _) = broadcast::channel::<String>(CHANNEL_BUFFER_SIZE);
                let (tx, _) = broadcast::channel::<Vec<u8>>(CHANNEL_BUFFER_SIZE);

                let node_url =
                    get_env_var_or_arg("NODEURL", Some(STATIC_NODE_URL.to_string())).unwrap();

                let initial_connection_attempts: u64 =
                    get_env_var_or_arg("INITIAL_CONNECTION_ATTEMPTS", Some(5)).unwrap();

                let initial_connection_timeout: u64 =
                    get_env_var_or_arg("INITIAL_CONNECTION_TIMEOUT", Some(2)).unwrap();

                let state = Arc::new(ArcSwap::new(Arc::new(create_app_state_for_tests().await.unwrap())));

                let result = try_initial_connection(
                    initial_connection_attempts,
                    initial_connection_timeout,
                    false,
                    &state,
                    node_url,
                )
                .await;

                assert!(result.is_ok());
            }
        }
    }

}
