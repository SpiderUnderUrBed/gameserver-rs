use chrono::DateTime;
use chrono::Local;
use dashmap::DashMap;
#[cfg(not(feature = "grpc_experimental"))]
use dyn_structural::Structural;
use futures::stream::unfold;
use futures::Stream;

use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use tokio::process::Child;
use tokio::sync::RwLock;
use tokio::sync::mpsc;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use std::convert::TryFrom;
use std::path::Path;
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::fs;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::{ChildStdin, Command as TokioCommand};
use tokio::sync::{Mutex};
use tokio::time::sleep;
use tokio::time::Duration;

use crate::databasespec::Filters;
use crate::databasespec::ServerMetadata;
use crate::providers::{Custom, Platforms, Provider, ProviderConfig, ProviderDbList, ProviderGame};
use crate::transport::node_transport::spawn_conn_background_tasks;
use crate::transport::node_transport::ClientManager;
use crate::transport::node_transport::ConnectionHandler;
use crate::transport::node_transport::ConnectionManager;
use crate::transport::node_transport_spec::ConnectServerRequest;
use crate::transport::node_transport_spec::ConsoleRequest;
use crate::transport::node_transport_spec::CreateServerRequest;
use crate::transport::node_transport_spec::DeleteServerRequest;
use crate::transport::node_transport_spec::InitServerRequest;
use crate::transport::node_transport_spec::Ping;
use crate::transport::node_transport_spec::PingResponse;
use crate::transport::node_transport_spec::ServerDataRequest;
use crate::transport::node_transport_spec::ServerDataResponse;
use crate::transport::node_transport_spec::ServerNameRequest;
use crate::transport::node_transport_spec::ServerNameResponse;
use crate::transport::node_transport_spec::ServerStateRequest;
use crate::transport::node_transport_spec::ServerStateResponse;
use crate::transport::node_transport_spec::ServerStateUpdatesRequest;
use crate::transport::node_transport_spec::SetFilterRequest;
use crate::transport::node_transport_spec::SetServerRequest;
use crate::transport::node_transport_spec::StartServerRequest;
use crate::transport::node_transport_spec::StopServerRequest;

use std::net::SocketAddr;
use tokio::sync::broadcast;

#[cfg(not(feature = "grpc_experimental"))]
use general_networked_filesystem::core::Direction;

#[cfg(not(feature = "grpc_experimental"))]
use general_networked_filesystem::core::FileOperations;

#[cfg(not(feature = "grpc_experimental"))]
use general_networked_filesystem::wrapper::FileSystemHandler;

#[cfg(not(feature = "grpc_experimental"))]
use crate::transport::node_transport::RequestByteExecutable;

#[cfg(not(feature = "grpc_experimental"))]
use crate::transport::node_transport::RequestStreamExecutable;

#[cfg(not(feature = "grpc_experimental"))]
use futures::StreamExt;

// I use the same code as in the main server
// with a few diffrences in stuff like filesystem
mod database;
mod intergrations;
mod providers;
mod transport;

use database::databasespec::ServerIndex;
use database::database::{load_db, save_db, DbConn};
use database::databasespec;

// Server directory as in the one at the root of this project (../server)
// all server files are sandboxed in there including nested server directories
// by default its set to well, server, and changing this means that it will look for a diffrent directory at the root
// for server files
const SERVER_DIR: &str = "server";

// Old, at some point move to IncomingMessageWithMetadata
// a struct for basic message sending between a node and the main server
// IncomingMessageWithMetadata and IncomingMessage should be renamed to something that makes sense
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
pub struct IncomingMessage {
    message: String,
    #[serde(rename = "type")]
    message_type: String,
    authcode: String,
}

// TODO: consider this
// IncomingMessageWithMetadata has been omitted here but rather imported as
// some connection types require it to the the same as some internal defintion of
// Incoming

// newer version of IncomingMessage, mainly because this includes the metadata feild which i sometimes use
// IncomingMessageWithMetadata and IncomingMessage should be renamed to something that makes sense
// Note, this also handles the things like MessagePayloadWithMetadata and converts it here, as
// from the gameservers perpective, the command payload is incoming, so it made sense not to recreate such a struct
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
pub struct IncomingMessageWithMetadata {
    message: String,
    #[serde(rename = "type")]
    message_type: String,
    metadata: MetadataTypes,
    authcode: String,
}

// For very simple messages like pings that need no added complexity
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone, Default)]
pub struct SimpleMessage {
    message: String,
}

// Used for transmitting stderr and stdout
// back to the main server and then to the client
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
pub struct ConsoleData {
    authcode: String,
    data: String,
    server: String,
    channel: String,
    message: String,
}

// Metadata types, currently i primarially use it to transmit server data
// but it can be not set or set as a string too, there will probably be more metadata types in the future
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
#[serde(tag = "kind", content = "data")]
enum MetadataTypes {
    None,
    Server {
        servername: String,
        provider: String,
        providertype: String,
        location: String,
        sandbox: bool,
        server_metadata: Option<ServerMetadata>,
    },
    Filter(Filters),
    DeleteServer {
        delete_server_name: String,
        delete_server_files: bool,
    },
    //DeleteServerFiles(bool),
    // TODO: replace this with EXPLICIT metadata types per action
    Boolean(bool),
    String(String),
}

// This is used in convert_provider,
// an abstraction for now, that manages conversions between
// paths, names, objects, sandbox, etc
// you specify an order of operations, and an expected return type
// if it can find what was asked from some operation (starting from left to right because its a vector/array)
// it will return it, otherwise it will continue onto the next bit of information until it can return the request peice of data
// ProviderTypes is whats inputted and outputted,
// ProviderReturnTypes is what you expect to be returned (does not need an argument)
#[derive(Debug)]
enum ProviderTypes {
    Path(String),
    Object((String, Platforms)),
    Name(String),
    Sandbox(bool),
    Provider(String),
}

#[derive(Debug)]
enum ProviderReturnTypes {
    Path,
    Object,
    Sandbox,
    Provider,
}

// a struct primarially used for node migration, as in, moving the server files
// but will probably used to all sorts of transfers in the future
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
struct SrcAndDest {
    src: ApiCalls,
    dest: ApiCalls,
    metadata: String,
}

// NodeStatus
// as in, if servers can be manually or automatically sceduled to it
// which depends if its avalible, or several other factors which will affect how the node can scedule
// servers, immutable varients represent kubernetes nodes, which cant just be removed as of now,
// because it doesnt seem to make much sense to hide it in a cluster
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone, PartialEq)]
#[serde(tag = "kind", content = "data")]
pub enum NodeStatus {
    Enabled,
    Disabled,
    ImmutablyEnabled,
    ImmutablyDisabled,
}

// NodeTypes, this might be unnessesary, but for now its useful to represent nodes like the one the
// server will try connecting to initially, and key nodes which the user doesnt define but is picked up
// for better usability, custom is what the user creates manually and at some point, it might be added where the
// user can disable their custom ones or detected ones
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone, PartialEq)]
#[serde(tag = "kind", content = "data")]
pub enum NodeType {
    Custom,
    Main,
}

// A simple node, the only reason this is in this node is mainly for server migrations, nodename and ip is the feilds currently
// used but i keep the other ones for consistency
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Node {
    pub nodename: String,
    pub ip: String,
    pub nodetype: NodeType,
    pub nodestatus: NodeStatus,
}

// A list will contain stuff like a list of files, resources, capabilities, or things of that nature
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct List {
    list: Vec<String>,
}

// This is even older than IncomingMessage, and should be phased out soon
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
struct MessagePayload {
    r#type: String,
    message: String,
    authcode: String,
}

// ApiCalls represent some common types so I can keep track of them, its not used them much
// and might be worth phasing out in the future, its definitately used in the main server for mixed data types and sending
// them over a common interface
// TODO: phase out, this works on the outdated model where i send everything in one route which is automatically proxied
// to the node, but this should not always be the case, atleast this was the primary use
#[derive(Debug, serde::Deserialize, serde::Serialize, Clone)]
#[serde(tag = "kind", content = "data")]
enum ApiCalls {
    None,
    Capabilities(Vec<String>),
    NodeList(Vec<String>),
    IncomingMessage(MessagePayload),
    Node(Node),
    // FileOperations(FileOperations),
}

// I tried to convert from a Value, as in undefined data type, to a List, as its a data type created only
// here and its used sometimes, maybe it would be better to just do the conversion when its needed
impl TryFrom<Value> for List {
    type Error = &'static str;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        if let Some(full_struct) = value.get("list") {
            if let Some(Value::Array(list)) = full_struct.get("data") {
                return Ok(List {
                    list: list
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect(),
                });
            }
        }

        Err("Value does not represent a NodeList variant")
    }
}

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub enum Status {
    Unknown,
    Up,
    Healthy,
    #[default]
    Down,
    // Stopping,
    Unhealthy,
}
impl Into<String> for Status {
    fn into(self) -> String {
        match self {
            Status::Unknown => "unknown".to_string(),
            Status::Up => "up".to_string(),
            Status::Healthy => "healthy".to_string(),
            Status::Down => "down".to_string(),
            Status::Unhealthy => "unhealthy".to_string(),
        }
    }
}
impl TryFrom<&str> for Status {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "unknown" => Ok(Status::Unknown),
            "up" => Ok(Status::Up),
            "healthy" => Ok(Status::Healthy),
            "down" => Ok(Status::Down),
            "unhealthy" => Ok(Status::Unhealthy),
            _ => Err(())
        }
    }
}

// #[derive(Default)]
// struct NoneResponse {}
// impl IntoResponse for NoneResponse {}

// These ip:port defaults are diffrence based on feature as i typically do not run full-stack
// when im testing on bare metal, where the ip:port have to be diffrent to not conflict
#[cfg(feature = "full-stack")]
static STATIC_LOCAL_URL: &str = "0.0.0.0:8080";

#[cfg(not(feature = "full-stack"))]
static STATIC_LOCAL_URL: &str = "0.0.0.0:8082";

// the server state, currently only holds keywords for what messages to look for when declaring the server as started or stopped
// might be phased out in favor of determining whether or not the process is running or not
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct GetState {
    name: String,
    start_keyword: String,
    stop_keyword: String,
}

// At the moment of writing this, some form of filter is required, because if too many logs
// are sent, then the data pipeline halts
// secondly, remove the need for a filter entirely by keeping a message queue with throttling
fn filter(filter: Filters, line: String) -> bool {
    // let mut db = state.db.lock().await;
    // db.filter = filter.clone();
    // save_db(&db);
    match filter {
        Filters::AlternatingLine => {
            if line.contains('%') {
                if let Some(pct_str) = line
                    .split('%')
                    .next()
                    .and_then(|s| s.split_whitespace().last())
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    pct_str % 5 != 0
                } else {
                    true
                }
            } else {
                false
            }
        }
        Filters::None => false,
    }
}

// For any time a server related process will run, this process hook needs to run before that
// if the user enabled the sandbox for a server, or they were forced too by lack of permissions
// (e.g a admin set sandbox to always enable), then this will use bwrap to wrap the command
// and only expose needed binaries, note for this reason, if an admin did not give a user
// permission to disable the sandbox, they should also have no control over the paths and commands to be
// in the sandbox too.
// Bwrap adds a system dep, but is more tested and simpler to use
fn process_hook(
    _state: &AppState,
    provider: ProviderConfig,
    sandbox: bool,
    location_option: Option<String>,
    cmd: &mut TokioCommand,
) {
    let uid = unsafe { libc::getuid() };
    let sandbox_override: bool = get_env_var_or_arg("DISABLE_SANDBOX", Some(false)).unwrap();
    if sandbox && uid == 0 && !sandbox_override {
        #[cfg(target_os = "linux")]
        {
            let cwd = std::env::current_dir().unwrap_or_default();
            let location = location_option.unwrap_or_default();
            let location_stripped = location.trim_start_matches("server/");
            let resolved = cwd.join("server").join(location_stripped);
            let resolved_str = resolved.to_string_lossy().trim_end_matches('/').to_string();

            let _ = std::fs::create_dir_all(&resolved_str);

            let bwrap_path = Command::new("which")
                .arg("bwrap")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|| "bwrap".to_string());

            let mut bwrap_args: Vec<String> = vec![
                "--bind".into(),
                resolved_str.clone(),
                "/server".into(),
                "--ro-bind-try".into(),
                "/nix".into(),
                "/nix".into(),
                "--ro-bind-try".into(),
                "/run".into(),
                "/run".into(),
                "--ro-bind-try".into(),
                "/lib".into(),
                "/lib".into(),
                "--ro-bind-try".into(),
                "/lib64".into(),
                "/lib64".into(),
                "--ro-bind-try".into(),
                "/usr/lib".into(),
                "/usr/lib".into(),
                "--ro-bind-try".into(),
                "/usr/lib64".into(),
                "/usr/lib64".into(),
                "--ro-bind-try".into(),
                "/etc".into(),
                "/etc".into(),
                "--proc".into(),
                "/proc".into(),
                "--dev".into(),
                "/dev".into(),
                "--tmpfs".into(),
                "/tmp".into(),
                "--chdir".into(),
                "/server".into(),
                "--share-net".into(),
                "--unshare-ipc".into(),
                "--unshare-pid".into(),
                "--unshare-uts".into(),
                "--setenv".into(),
                "PATH".into(),
                "/run/current-system/sw/bin:/usr/local/bin:/usr/bin:/bin".into(),
            ];

            let mut all_needed_commands = provider.needed_commands;
            all_needed_commands.push("sh".to_string());
            for command in all_needed_commands {
                let command_path = Command::new("which")
                    .arg(&command)
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .unwrap_or_else(|| format!("/run/current-system/sw/bin/{}", command));

                let command_real = std::fs::canonicalize(&command_path)
                    .unwrap_or_else(|_| std::path::PathBuf::from(&command_path));
                let command_real_str = command_real.to_string_lossy().to_string();
                bwrap_args.push("--ro-bind-try".into());
                bwrap_args.push(command_real_str.clone());
                bwrap_args.push(command_real_str);
            }
            for path in provider.needed_paths {
                bwrap_args.push("--ro-bind-try".into());
                bwrap_args.push(path.clone());
                bwrap_args.push(path);
            }

            let current_program = cmd.as_std().get_program().to_string_lossy().to_string();
            let current_args: Vec<String> = cmd
                .as_std()
                .get_args()
                .map(|a| a.to_string_lossy().to_string())
                .map(|a| {
                    if a.starts_with("cd ") {
                        if let Some(rest) = a.split_once(" && ").map(|x| x.1) {
                            return rest.to_string();
                        }
                    }
                    a
                })
                .collect();

            println!(
                "sandbox: wrapping command: {} {:?}",
                current_program, current_args
            );

            *cmd = TokioCommand::new(&bwrap_path);
            for arg in &bwrap_args {
                cmd.arg(arg);
            }
            cmd.arg(current_program);
            for arg in current_args {
                cmd.arg(arg);
            }
            cmd.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            println!("sandbox: bwrap command set up");
        }
        #[cfg(not(target_os = "linux"))]
        {
            println!("Skipping process jailing on non-linux");
        }
    }
}
enum ProcessErrors {
    IOError(std::io::Error),
    Timeout,
}
pub struct ProcessHandle {
    pub child: Child,
    pub stdout_handle: Option<JoinHandle<()>>,
    pub stderr_handle: Option<JoinHandle<()>>,
}

// runs a command and forwards the output of the command to the given channel, which in this case would be back to
// the main server
async fn spawn_command_live_output(
    state: &AppState,
    cmd: Command,
    sandbox: bool,
    location: String,
    provider: ProviderConfig,
    name: String,
    label: String,
    arc_senders: Arc<DashMap<String, mpsc::UnboundedSender<String>>>,
    status: Option<Arc<AtomicBool>>,
) -> Result<ProcessHandle, ProcessErrors> {
    let db = state.db.lock().await;
    let current_filter = db.filter.clone();
    save_db(&db);
    drop(db);

    let mut tokio_cmd = TokioCommand::from(cmd);
    let cwd = std::env::current_dir().unwrap_or_default();
    let location_stripped = location.trim_start_matches("server/");
    let resolved = cwd.join("server").join(location_stripped);
    let resolved_str = resolved.to_string_lossy().trim_end_matches('/').to_string();

    tokio_cmd
        .current_dir(&resolved_str)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::piped());
    process_hook(state, provider, sandbox, Some(location), &mut tokio_cmd);
    let mut child = tokio_cmd.spawn().map_err(ProcessErrors::IOError)?;

    let stderr = child.stderr.take();
    let stdout = child.stdout.take();

    let current_filter_clone = current_filter.clone();
    let stdout_last_updated_clone = state.last_updated.clone();
    let stdout_handle = if let Some(stdout) = stdout {
        // let senders = senders.clone();
        let lbl = label.clone();
        let inner_name = name.clone();
        let arc_inner_senders = arc_senders.clone();
        Some(tokio::spawn(async move {
            let mut reader = BufReader::new(stdout).lines();
            let stdout_last_updated_loop_clone = stdout_last_updated_clone.clone();
            while let Ok(Some(line)) = reader.next_line().await {
                let mut stdout_last_updated_clone_guard =
                    stdout_last_updated_loop_clone.lock().await;
                *stdout_last_updated_clone_guard = Some(Local::now());
                if filter(current_filter_clone.clone(), line.clone()) {
                    continue;
                }
                let senders: Vec<_> = arc_inner_senders
                    .iter()
                    .map(|e| (e.key().clone(), e.value().clone()))
                    .collect(); 

                let msg = serde_json::to_string(&ConsoleData {
                    authcode: "0".to_string(),
                    data: format!("[{}] {}", lbl, line),
                    message: "console".to_string(),
                    server: inner_name.clone(),
                    channel: "stdout".to_string(),
                })
                .unwrap();

                for (key, tx) in senders {
                    let res = tx.send(msg.clone());
                    if res.is_err() {
                        arc_inner_senders.remove(&key);
                    }
                }
            }
        }))
    } else {
        None
    };

    let stderr_last_updated_clone = state.last_updated.clone();
    let stderr_handle = if let Some(stderr) = stderr {
        let arc_inner_senders = arc_senders.clone();
        let lbl = label.clone();
        // let inner_name = name.clone();
        Some(tokio::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            let stderr_last_updated_loop_clone = stderr_last_updated_clone.clone();
            while let Ok(Some(line)) = reader.next_line().await {
                let mut stderr_last_updated_clone = stderr_last_updated_loop_clone.lock().await;
                *stderr_last_updated_clone = Some(Local::now());
                if filter(current_filter.clone(), line.clone()) {
                    continue;
                }

                let senders: Vec<_> = arc_inner_senders
                    .iter()
                    .map(|e| (e.key().clone(), e.value().clone()))
                    .collect(); 

                let msg = serde_json::to_string(&ConsoleData {
                    authcode: "0".to_string(),
                    data: format!("[{}] {}", lbl, line),
                    message: "console".to_string(),
                    server: name.clone(),
                    channel: "stderr".to_string(),
                })
                .unwrap();

                for (key, tx) in senders {
                    let res = tx.send(msg.clone());
                    if res.is_err() {
                        arc_inner_senders.remove(&key);
                    }
                }
            }
        }))
    } else {
        None
    };

    if let Some(ref status) = status {
        status.store(true, Ordering::SeqCst);
    }

    Ok(ProcessHandle {
        stdout_handle,
        stderr_handle,
        child
    })
}
async fn wait_for_command_live_output_end(
    timeout: Option<u64>,
    status: Option<Arc<AtomicBool>>,
    mut handle: ProcessHandle
) -> Result<(), ProcessErrors>{
    let sleep_fut = async {
        match timeout {
            Some(t) => sleep(Duration::new(t, 0)).await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(sleep_fut);

    loop {
        tokio::select! {
            _ = handle.child.wait() => {
                break;
            }
            _ = sleep_fut => {
                handle.child.kill().await.map_err(ProcessErrors::IOError)?;
                if let Some(ref status) = status {
                    status.store(false, Ordering::SeqCst);
                }
                println!("Timed out, flushing whats left..");
                if let Some(h) = handle.stdout_handle {
                    let _ = h.await;
                }
                if let Some(h) = handle.stderr_handle {
                    let _ = h.await;
                }
                println!("timeout flush has completed");
                return Err(ProcessErrors::Timeout);
            }
        };
    }

    if let Some(ref status) = status {
        status.store(false, Ordering::SeqCst);
    }

    println!("Post-hook process exited");
    // TODO: have it tell the main server that it exited
    if let Some(h) = handle.stdout_handle {
        let _ = h.await;
    }
    if let Some(h) = handle.stderr_handle {
        let _ = h.await;
    }
    println!("Post-hook output fully flushed");
    Ok(())
}

async fn run_command_live_output(
    state: &AppState,
    cmd: Command,
    sandbox: bool,
    location: String,
    provider: ProviderConfig,
    name: String,
    label: String,
    arc_senders: Arc<DashMap<String, mpsc::UnboundedSender<String>>>,
    // child_arc: Option<Arc<Mutex<Option<Child>>>>,
    timeout: Option<u64>,
    status: Option<Arc<AtomicBool>>,
) -> Result<(), ProcessErrors>{
    match spawn_command_live_output(state, cmd, sandbox, location, provider, name, label, arc_senders, status.clone()).await {
        Ok(handle) => {
            let _ = wait_for_command_live_output_end(
                timeout,
                status,
                handle
            ).await;
            Ok(())
        },
        Err(e) => return Err(e),
    }
}

// Custom metadata for file, not its actual metadata, as it might not be relevent for my file tree
// sandboxing, and determining all of a folders children was listed
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct FsMetadata {
    pub is_file: bool,
    pub is_dir: bool,
    pub optional_folder_children: Option<u64>,
    pub canonical_path: String,
}

#[derive(Default, Serialize, Clone, Debug, Deserialize)]
pub enum Stage {
    #[default]
    None,
    PreHook,
    Install,
    PostHook,
    Created,
    Start
}

pub struct ServerProcesses {
    proxy_tx: Arc<DashMap<String, mpsc::UnboundedSender<String>>>,
    stdin_ref: Arc<Mutex<Option<ChildStdin>>>,
    stage: Arc<RwLock<Stage>>,
    active: Arc<AtomicBool>,
}

// AppState for the Node, stores the name of the current server, the state of the process
// whether or not its running, the channel for the output messages, and the process, makes it easier to pass and modify
// between functions
pub struct AppState {
    // current_server has to be an arc mutex because you cant assign data to an arc
    current_server: Arc<Mutex<Option<String>>>,
    //server_index: HashMap<String, ServerIndex>,
    // TODO: consider if I want to add jailed user support
    #[allow(unused)]
    jailed_user: String,
    authenticated_origins: Arc<Mutex<Vec<String>>>,
    server_processes: DashMap<String, Arc<ServerProcesses>>,
    clients: ClientManager,
    last_updated: Arc<Mutex<Option<DateTime<Local>>>>,
    // TODO:
    // Consider if i want to store the db at all, previously I was wondering whether or not to have an arc mutex, (arc not needed; the app state has a arc, so I just need to add a mutex
    // so now any changes will still be in sync so you never have a case of a longer operation based on older data writting to the db overwriting the newer one).
    // now I am considering if I need db at all, ill keep it here for now to consider parity with the main gameserver node based on design choices.
    db: Arc<Mutex<databasespec::Database>>,
    #[allow(unused)]
    db_conn: Arc<Mutex<Option<DbConn>>>,
}

#[derive(Deserialize, Serialize)]
pub struct NoneResponse {}

#[derive(Deserialize, Serialize)]
pub struct ErrorResponse {
    error: String,
}

pub struct StreamResponse<Item> {
    inner: Mutex<Option<Pin<Box<dyn Stream<Item = Item> + Send + Sync>>>>,
}

impl<Item: Send + Sync + 'static> StreamResponse<Item> {
    pub fn new(stream: impl Stream<Item = Item> + Send + Sync + 'static) -> Self {
        StreamResponse {
            inner: Mutex::new(Some(Box::pin(stream))),
        }
    }
}

// This is for returning a connection from either a specifed ip feild, which might look like
// <IP>:<PORT> or IP and PORT seprately from two diffrent arguments, I need to probably enforce setting the ip or port, atleast change to the default port
// but for now it suffices
// TODO: do above
// TODO: remove the option for ip (as its required anyways)
pub async fn unsure_ip_or_port_tcp_conn(
    ip: Option<String>,
    port: Option<String>,
) -> Result<TcpStream, Box<dyn std::error::Error + Send + Sync>> {
    let ip = ip.ok_or("IP is required")?;
    let (host, extracted_port) = if let Some(idx) = ip.rfind(':') {
        let (host_part, port_part) = ip.split_at(idx);
        let port_part = &port_part[1..];
        (host_part.to_string(), Some(port_part.to_string()))
    } else {
        (ip.clone(), None)
    };

    let final_port = match (port, extracted_port) {
        (Some(p), _) => p,
        (None, Some(p)) => p,
        (None, None) => "80".to_string(),
    };

    let addr = format!("{}:{}", host, final_port);
    let socket_addr: SocketAddr = addr.parse()?;
    let stream = TcpStream::connect(socket_addr).await?;
    Ok(stream)
}

// Looks for a env varible, if its not found, try the specified default, if none is found it will use the default of whatever that type is
fn get_env_var_or_arg<T: std::str::FromStr>(env_var: &str, default: Option<T>) -> Option<T> {
    env::var(env_var)
        .ok()
        .and_then(|s| s.parse().ok())
        .or(default)
}

pub async fn ensure_server_process(state: &Arc<AppState>, servername_option: Option<String>) -> Result<Arc<ServerProcesses>, ()> {
    let servername = {
        if let Some(servername) = servername_option {
            servername
        } else if let Some(servername) = state.current_server.lock().await.clone() {
            servername
        } else {
            return Err(())
        }
    };

    if let Some(process) = state.server_processes.get(&servername) {
        return Ok(process.clone());
    }

    // let (cmd_tx, cmd_rx) = mpsc::channel::<String>(10_000);
    let new_process = Arc::new(ServerProcesses {
        // cmd_tx: Mutex::new(Some(Arc::new(cmd_tx))),
        // cmd_rx: Mutex::new(Some(cmd_rx)),
        stdin_ref: Arc::new(Mutex::new(None)),
        active: Arc::new(AtomicBool::new(false)),
        proxy_tx: Arc::new(DashMap::new()),
        stage: Arc::new(RwLock::new(Stage::default()))
    });

    state
        .server_processes
        .insert(servername.clone(), new_process.clone());


    Ok(new_process)
}

pub async fn create_server_handler(
    state: &Arc<AppState>,
    create_server_request: CreateServerRequest,
    addr: String
) -> Result<StreamResponse<String>, ErrorResponse> {
    if state.server_processes.contains_key(&create_server_request.servername){
        return Err(ErrorResponse { 
            error: "Server already exists; init to complete partially created server".into() 
        })
    }

    let process = Arc::new(ServerProcesses {
        stdin_ref: Arc::new(Mutex::new(None)),
        active: Arc::new(AtomicBool::new(false)),
        proxy_tx: Arc::new(DashMap::new()),
        stage: Arc::new(RwLock::new(Stage::default()))
    });

    state
        .server_processes
        .insert(create_server_request.servername.clone(), process.clone());

    let (tx, rx) = mpsc::unbounded_channel();
    process.proxy_tx.insert(addr, tx);


    let status = process.active.clone();
    let stage = process.stage.clone();

    let filtered_location = if create_server_request.location.starts_with("server/") {
        create_server_request.location.clone()
    } else {
        format!("server/{}", create_server_request.location)
    };
    println!("[create_server] filtered_location={filtered_location:?}");

    {
        let mut db = state.db.lock().await;
        db.server_index.insert(
            create_server_request.servername.to_string(),
            ServerIndex {
                location: filtered_location.to_string(),
                provider: create_server_request.provider,
                providertype: create_server_request.providertype,
                sandbox: create_server_request.sandbox,
                server_metadata: create_server_request.server_metadata,
            },
        );
        save_db(&db);
        println!("[create_server] db updated and saved");
    }

    if !create_server_request.create {
        return Err(ErrorResponse {
            error: "Not creating the server as 'create' is false".into(),
        });
    }

    let provider = {
        if let Some(ProviderTypes::Provider(provider)) = convert_provider(
            state.clone(),
            vec![ProviderTypes::Name(create_server_request.servername.clone())],
            ProviderReturnTypes::Provider,
        )
        .await
        {
            println!("[create_server] resolved provider={provider:?}");
            Some(provider)
        } else {
            println!("[create_server] convert_provider(Provider) returned None");
            None
        }
    };

    let path = {
        if let Some(ProviderTypes::Path(path)) = convert_provider(
            state.clone(),
            vec![ProviderTypes::Name(create_server_request.servername.clone())],
            ProviderReturnTypes::Path,
        )
        .await
        {
            println!("[create_server] resolved path={path:?}");
            Some(path)
        } else {
            println!("[create_server] convert_provider(Path) returned None");
            None
        }
    };

    let provider_object = {
        if let Some(ProviderTypes::Object(obj)) = convert_provider(
            state.clone(),
            vec![
                ProviderTypes::Path(path.clone().unwrap_or(String::new())),
                ProviderTypes::Provider(provider.clone().unwrap_or(String::new())),
            ],
            ProviderReturnTypes::Object,
        )
        .await
        {
            println!("[create_server] resolved provider_object name={:?}", obj.0);
            Some(obj)
        } else {
            println!("[create_server] convert_provider(Object) returned None");
            None
        }
    };

    if let Some((name, provider_platforms)) = provider_object {
        println!("[create_server] provider_object name={name:?}");

        let provider_config = pick_platform(provider_platforms);
        println!(
            "[create_server] pick_platform result: {:?}",
            provider_config.is_some()
        );

        let mut prov: ProviderGame = match provider_config.clone() {
            Some(prov) => prov,
            None => {
                println!("[create_server] no platform available, returning error");
                return Err(ErrorResponse { error: "no platform".to_string() });
            }
        }
        .into();

        let set_loc_result = prov.set_location(filtered_location.clone());
        println!(
            "[create_server] set_location({filtered_location:?}) -> {set_loc_result:?}"
        );
        // let inner_cmd_tx = Arc::new(cmd_tx.clone());
        // tokio::spawn(async move {
        if let Some(cmd) = prov.pre_hook() {
            println!("[create_server] running pre_hook: {cmd:?}");
            let sandbox = resolve_sandbox(&state).await;
            let path = resolve_path(&state, &create_server_request.servername).await;

            *stage.write().await = Stage::PreHook;

            run_command_live_output(
                &state,
                cmd,
                sandbox,
                path.unwrap_or(String::new()),
                provider_config.clone().unwrap(),
                create_server_request.servername.clone(),
                "Pre-hook".into(),
                process.proxy_tx.clone(),
                Some(60000),
                Some(status.clone())
            )
            .await
            .ok();

            println!("[create_server] pre_hook done");
        } else {
            println!("[create_server] no pre_hook");
        }
        if let Some(cmd) = prov.install() {
            println!("[create_server] running install: {cmd:?}");
            let sandbox = resolve_sandbox(&state).await;
            let path = resolve_path(&state, &create_server_request.servername).await;

            *stage.write().await = Stage::Install;

            run_command_live_output(
                &state,
                cmd,
                sandbox,
                path.unwrap_or(String::new()),
                provider_config.clone().unwrap(),
                create_server_request.servername.clone(),
                "Install".into(),
                process.proxy_tx.clone(),
                Some(60000),
                Some(status.clone())
            )
            .await
            .ok();
            println!("[create_server] install done");
        } else {
            println!("[create_server] no install cmd");
        }

        if let Some(cmd) = prov.post_hook() {
            println!("[create_server] running post_hook: {cmd:?}");
            let sandbox = resolve_sandbox(&state).await;
            let path = resolve_path(&state, &create_server_request.servername).await;

            *stage.write().await = Stage::PostHook;

            run_command_live_output(
                &state,
                cmd,
                sandbox,
                path.unwrap_or(String::new()),
                provider_config.clone().unwrap(),
                create_server_request.servername.clone(),
                "Post-hook".into(),
                process.proxy_tx.clone(),
                Some(60000),
                Some(status),
            )
            .await
            .ok();

            *stage.write().await = Stage::Created;

            println!("[create_server] post_hook done");
        } else {
            println!("[create_server] no post_hook");
        }
        //});
    } else {
        println!("[create_server] no provider_object, skipping hooks");
    }

    println!("[create_server] returning Ok");

    let stream = unfold(rx, |mut rx| async {
        rx.recv().await.map(|value| (value, rx))
    });

    Ok(StreamResponse::new(stream))
}

pub async fn start_server_handler(
    state: &Arc<AppState>,
    _req: StartServerRequest,
    addr: String,
) -> Result<StreamResponse<String>, ErrorResponse> {
    let process = ensure_server_process(&state.clone(), None).await
        .map_err(|_| ErrorResponse {
            error: "There is no server to start".into(),
        })?;
    let stdin_ref = process.stdin_ref.clone();
    // let cmd_tx = process.cmd_tx.lock().await.clone();
    let proxy_tx = process.proxy_tx.clone();

    let (tx, rx) = mpsc::unbounded_channel();
    process.proxy_tx.insert(addr, tx);

    if process.active.load(Ordering::SeqCst){
            return Err(ErrorResponse {
                error: "Server is already running. Use 'stop_server' first.".into()
            });
    }
    if let Some(current_server) = state.current_server.lock().await.clone() {
        // let provider =
        //     get_provider_from_servername(&state, Some(current_server.clone())).await;
        let location = {
            if let Some(ProviderTypes::Path(path)) = convert_provider(
                state.clone(),
                vec![ProviderTypes::Name(current_server.clone())],
                ProviderReturnTypes::Path,
            )
            .await
            {
                Some(path)
            } else {
                None
            }
        };

        let provider = {
            if let Some(ProviderTypes::Provider(provider)) = convert_provider(
                state.clone(),
                vec![ProviderTypes::Name(current_server.clone())],
                ProviderReturnTypes::Provider,
            )
            .await
            {
                Some(provider)
            } else {
                None
            }
        };

        let provider_object = {
            if let Some(ProviderTypes::Object(object)) = convert_provider(
                state.clone(),
                vec![
                    ProviderTypes::Path(location.clone().unwrap_or(String::new())),
                    ProviderTypes::Provider(provider.unwrap_or(String::new())),
                ],
                ProviderReturnTypes::Object,
            )
            .await
            {
                Some(object)
            } else {
                None
            }
        };

        if let Some((_, provider_platform)) = provider_object {
            let provider_game_option = pick_platform(provider_platform).map(|config| {
                let provider_game: ProviderGame = config.into();
                provider_game
            });
            if let Some(mut provider_game_commands) = provider_game_option {
                if let Some(ref loc) = location {
                    let _ = provider_game_commands.set_location(loc.to_owned());
                }
                if let Some(cmd) = provider_game_commands.start() {
                    // let tx = cmd_tx.clone();
                    let stdin_clone = stdin_ref.clone();

                    let sandbox = {
                        if let Some(ProviderTypes::Sandbox(sandbox)) = convert_provider(
                            state.clone(),
                            vec![ProviderTypes::Name(current_server.clone())],
                            ProviderReturnTypes::Sandbox,
                        )
                        .await
                        {
                            sandbox
                        } else {
                            false
                        }
                    };
                    let location = {
                        if let Some(ProviderTypes::Path(path)) = convert_provider(
                            state.clone(),
                            vec![ProviderTypes::Name(current_server.clone())],
                            ProviderReturnTypes::Path,
                        )
                        .await
                        {
                            Some(path)
                        } else {
                            None
                        }
                    };
                    let provider = {
                        if let Some(ProviderTypes::Provider(provider)) = convert_provider(
                            state.clone(),
                            vec![ProviderTypes::Name(current_server.clone())],
                            ProviderReturnTypes::Provider,
                        )
                        .await
                        {
                            Some(provider)
                        } else {
                            None
                        }
                    };
                    let provider_object = {
                        if let Some(ProviderTypes::Object(object)) = convert_provider(
                            state.clone(),
                            vec![
                                ProviderTypes::Path(location.clone().unwrap_or(String::new())),
                                ProviderTypes::Provider(provider.unwrap_or(String::new())),
                            ],
                            ProviderReturnTypes::Object,
                        )
                        .await
                        {
                            Some(object)
                        } else {
                            None
                        }
                    };

                    let platform = provider_object
                        .unwrap_or(("".to_string(), Platforms::default()))
                        .1;
                    let provider = pick_platform(platform).unwrap_or_default();
                    let arc_state_for_stdin = state.clone();
                    let status = process.active.clone();
                    let inner_process = process.clone();
                    *inner_process.stage.write().await = Stage::Start;
                    tokio::spawn(async move {
                        if let Ok(mut handle) = spawn_command_live_output(
                            &arc_state_for_stdin,
                            cmd,
                            sandbox,
                            location.unwrap_or(String::new()),
                            provider,
                            current_server.clone(),
                            "Server".into(),
                            proxy_tx,
                            // Some(stdin_clone.clone()),
                            Some(status.clone()),
                        )
                        .await {
                            *stdin_ref.lock().await = handle.child.stdin.take();
                            let result = wait_for_command_live_output_end(None, Some(status), handle).await;
                            {
                                let mut stdin_guard = stdin_clone.lock().await;
                                *stdin_guard = None;
                            }
                            match result {
                                Ok(_) => {
                                    inner_process.active.store(false, Ordering::SeqCst);
                                },
                                Err(_) => {},
                            }
                        }
                    });
                } else {
                    return Err(ErrorResponse {
                        error: "No start command available for this provider".into()
                    });
                }
            } else {
                return Err(ErrorResponse {
                    error: "Server is already running. Use 'stop_server' first.".into()
                });
            }
        } 
    } 
    let stream = unfold(rx, |mut rx| async {
        let value = rx.recv().await;
        value.map(|value| (value, rx))
    });
    Ok(StreamResponse::new(stream))
}
pub async fn stop_server_handler(
    state: &Arc<AppState>,
    _req: StopServerRequest,
    _addr: String
) -> Result<NoneResponse, ErrorResponse> {
    if let Some(servername) = &*state.current_server.lock().await {
        if let Some(process) = state.server_processes.get(servername) {
            let stdin_ref = process.stdin_ref.clone();
                let option_path = {
                    if let Some(ProviderTypes::Path(path)) = convert_provider(
                        state.clone(),
                        vec![ProviderTypes::Name(servername.clone())],
                        ProviderReturnTypes::Path,
                    )
                    .await
                    {
                        Some(path)
                    } else {
                        None
                    }
                };
                let provider = {
                    if let Some(ProviderTypes::Provider(provider)) = convert_provider(
                        state.clone(),
                        vec![ProviderTypes::Name(servername.clone())],
                        ProviderReturnTypes::Provider,
                    )
                    .await
                    {
                        Some(provider)
                    } else {
                        None
                    }
                };
                let provider_object = {
                    if let Some(ProviderTypes::Object(object)) = convert_provider(
                        state.clone(),
                        vec![
                            ProviderTypes::Path(option_path.unwrap_or(String::new())),
                            ProviderTypes::Provider(provider.unwrap_or(String::new())),
                        ],
                        ProviderReturnTypes::Object,
                    )
                    .await
                    {
                        Some(object)
                    } else {
                        None
                    }
                };

                if provider_object.is_some() {
                    let input = "stop";
                    let mut guard = stdin_ref.lock().await;
                    if let Some(stdin) = guard.as_mut() {
                        let _ = stdin.write_all(format!("{}\n", input).as_bytes()).await;
                        let _ = stdin.flush().await;
                        // let _ = cmd_tx.send(format!("Sent to server: {}", input)).await;
                    }
                }

                Ok(NoneResponse {})
        } else {
            Err(ErrorResponse {
                error: "No current server to stop".to_string(),
            })
        }
    } else {
        Err(ErrorResponse {
            error: "No current server to stop".to_string(),
        })
    }
}

pub async fn connect_server_handler(
    state: &Arc<AppState>,
    _req: ConnectServerRequest,
    _addr: String,
) -> Result<StreamResponse<String>, ErrorResponse> {
    let process = ensure_server_process(&state.clone(), None).await
        .map_err(|_| ErrorResponse {
            error: "There is no server to connect to".into(),
        })?;

    let (tx, rx) = mpsc::unbounded_channel();
    process.proxy_tx.insert(_addr, tx);

    let stream = unfold(rx, |mut rx| async {
        rx.recv().await.map(|value| (value, rx))
    });
    Ok(StreamResponse::new(stream))

}

pub async fn delete_server_handler(
    state: &Arc<AppState>,
    req: DeleteServerRequest,
) -> NoneResponse {
    if let MetadataTypes::DeleteServer {
        delete_server_name,
        delete_server_files,
    } = req.common.metadata
    {
        let option_path = {
            if let Some(ProviderTypes::Path(path)) = convert_provider(
                state.clone(),
                vec![ProviderTypes::Name(delete_server_name.clone())],
                ProviderReturnTypes::Path,
            )
            .await
            {
                Some(path)
            } else {
                None
            }
        };
        if delete_server_files {
            if let Some(mut path) = option_path {
                if !path.trim().starts_with("server") && !path.trim().starts_with("server/") {
                    path = format!("server/{}", path);
                }
                if let Err(errro) = fs::remove_dir_all(&path).await {
                    eprintln!("Failed to delete directory {}: {}", path, errro);
                }
            }
        }
        if let Some(current_server) = state.clone().current_server.lock().await.clone() {
            //let inner_cloned_db_mutex = cloned_db_mutex.clone();
            let mut db = state.db.lock().await;
            if *delete_server_name == current_server {
                *(state.current_server.clone()).lock().await = None;
                db.current_server = String::new();
            }
            db.server_index.remove(&delete_server_name);
            save_db(&db);
            drop(db);
        }
    }
    NoneResponse {}
}

// TODO: consider a seperate update handler for the server
pub async fn set_server_handler(
    state: &Arc<AppState>,
    req: SetServerRequest,
    _addr: String,
) -> Result<NoneResponse, ErrorResponse> {
    let mut db = state.db.lock().await;
    if db.server_index.get(&req.servername).is_none() {
        return Err(ErrorResponse {
            error: "does not exist".to_string()
        })
    }
    db.current_server = req.servername.clone();
    save_db(&db);
    let mut mutable_server = state.current_server.lock().await;
    *mutable_server = Some(req.servername.to_string());

    Ok(NoneResponse {})
}

pub async fn init_server_handler(
    state: &Arc<AppState>,
    init_server_request: InitServerRequest,
    addr: String,
) -> Result<StreamResponse<String>, ErrorResponse> {


    let current_server: String = state.current_server.lock().await.clone().ok_or(ErrorResponse {
        error: "No current server".into(),
    })?;

    let db = state.db.lock().await;
    let Some(server_entry) = db.server_index.get(&current_server) else {
        return Err(ErrorResponse {
            error: "Server has not been created".to_owned(),
        });
    };
    let server = server_entry.clone();
    drop(db);

    let process: Arc<ServerProcesses> = {
        if let Some(process) = state.server_processes.get(&current_server) {
            process.clone()
        } else {
            let new_process = Arc::new(ServerProcesses {
                stdin_ref: Arc::new(Mutex::new(None)),
                active: Arc::new(AtomicBool::new(false)),
                proxy_tx: Arc::new(DashMap::new()),
                stage: Arc::new(RwLock::new(Stage::default()))
            });
            state
                .server_processes
                .insert(current_server.clone(), new_process.clone());
            new_process
        }
    };

    let (tx, rx) = mpsc::unbounded_channel();
    process.proxy_tx.insert(addr, tx);


    let status = process.active.clone();
    let stage = process.stage.clone();

    let filtered_location = if server.location.starts_with("server/") {
        server.location.clone()
    } else {
        format!("server/{}", server.location)
    };

    let provider = {
        if let Some(ProviderTypes::Provider(provider)) = convert_provider(
            state.clone(),
            vec![ProviderTypes::Name(current_server.clone())],
            ProviderReturnTypes::Provider,
        )
        .await
        {
            println!("[create_server] resolved provider={provider:?}");
            Some(provider)
        } else {
            println!("[create_server] convert_provider(Provider) returned None");
            None
        }
    };

    let path = {
        if let Some(ProviderTypes::Path(path)) = convert_provider(
            state.clone(),
            vec![ProviderTypes::Name(current_server.clone())],
            ProviderReturnTypes::Path,
        )
        .await
        {
            println!("[create_server] resolved path={path:?}");
            Some(path)
        } else {
            println!("[create_server] convert_provider(Path) returned None");
            None
        }
    };

    let provider_object = {
        if let Some(ProviderTypes::Object(obj)) = convert_provider(
            state.clone(),
            vec![
                ProviderTypes::Path(path.clone().unwrap_or(String::new())),
                ProviderTypes::Provider(provider.clone().unwrap_or(String::new())),
            ],
            ProviderReturnTypes::Object,
        )
        .await
        {
            println!("[create_server] resolved provider_object name={:?}", obj.0);
            Some(obj)
        } else {
            println!("[create_server] convert_provider(Object) returned None");
            None
        }
    };

    if let Some((name, provider_platforms)) = provider_object {
        println!("[create_server] provider_object name={name:?}");

        let provider_config = pick_platform(provider_platforms);
        println!(
            "[create_server] pick_platform result: {:?}",
            provider_config.is_some()
        );

        let mut prov: ProviderGame = match provider_config.clone() {
            Some(prov) => prov,
            None => {
                println!("[create_server] no platform available, returning error");
                return Err(ErrorResponse { error: "no platform".to_string() });
            }
        }
        .into();

        let set_loc_result = prov.set_location(filtered_location.clone());
        println!(
            "[create_server] set_location({filtered_location:?}) -> {set_loc_result:?}"
        );
        // let inner_cmd_tx = Arc::new(cmd_tx.clone());
        // tokio::spawn(async move {
        if let Some(cmd) = prov.pre_hook() {
            println!("[create_server] running pre_hook: {cmd:?}");
            let sandbox = resolve_sandbox(&state).await;
            let path = resolve_path(&state, &current_server).await;

            *stage.write().await = Stage::PreHook;

            run_command_live_output(
                &state,
                cmd,
                sandbox,
                path.unwrap_or(String::new()),
                provider_config.clone().unwrap(),
                current_server.clone(),
                "Pre-hook".into(),
                process.proxy_tx.clone(),
                Some(60000),
                Some(status.clone())
            )
            .await
            .ok();

            println!("[create_server] pre_hook done");
        } else {
            println!("[create_server] no pre_hook");
        }
        if let Some(cmd) = prov.install() {
            println!("[create_server] running install: {cmd:?}");
            let sandbox = resolve_sandbox(&state).await;
            let path = resolve_path(&state, &current_server).await;

            *stage.write().await = Stage::Install;

            run_command_live_output(
                &state,
                cmd,
                sandbox,
                path.unwrap_or(String::new()),
                provider_config.clone().unwrap(),
                current_server.clone(),
                "Install".into(),
                process.proxy_tx.clone(),
                Some(60000),
                Some(status.clone())
            )
            .await
            .ok();
            println!("[create_server] install done");
        } else {
            println!("[create_server] no install cmd");
        }

        if let Some(cmd) = prov.post_hook() {
            println!("[create_server] running post_hook: {cmd:?}");
            let sandbox = resolve_sandbox(&state).await;
            let path = resolve_path(&state, &current_server).await;

            *stage.write().await = Stage::PostHook;

            run_command_live_output(
                &state,
                cmd,
                sandbox,
                path.unwrap_or(String::new()),
                provider_config.clone().unwrap(),
                current_server.clone(),
                "Post-hook".into(),
                process.proxy_tx.clone(),
                Some(60000),
                Some(status),
            )
            .await
            .ok();

            *stage.write().await = Stage::Created;

            println!("[create_server] post_hook done");
        } else {
            println!("[create_server] no post_hook");
        }
        //});
    } else {
        println!("[create_server] no provider_object, skipping hooks");
    }

    println!("[create_server] returning Ok");

    let stream = unfold(rx, |mut rx| async {
        rx.recv().await.map(|value| (value, rx))
    });

    Ok(StreamResponse::new(stream))
}

async fn set_filter_handler(
    state: &Arc<AppState>,
    req: SetFilterRequest,
) -> NoneResponse {
    if let MetadataTypes::Filter(filter) = req.common.metadata {
        let mut db = state.db.lock().await;
        db.filter = filter.clone();
        save_db(&db);
    };
    NoneResponse {}
}
pub async fn console_handler(
    state: &Arc<AppState>,
    req: ConsoleRequest,
    _addr: String
) -> NoneResponse {
    let input = req.data.clone();
    if let Some(servername) = &*state.current_server.clone().lock().await {
        if let Some(process) = state.server_processes.get(servername) {
            let stdin_ref = &process.stdin_ref;
            let mut guard = stdin_ref.lock().await;
            if let Some(stdin) = guard.as_mut() {
                let _ = stdin.write_all(format!("{}\n", input).as_bytes()).await;
                let _ = stdin.flush().await;
                // let _ = cmd_tx.send(format!("Sent to server: {}", input)).await;
            }
            NoneResponse {}
        } else {
            NoneResponse {}
        }
    } else {
        NoneResponse {}
    }
}
pub async fn server_data_handler(
    state: &Arc<AppState>,
    _req: ServerDataRequest,
    _addr: String
) -> Result<ServerDataResponse, NoneResponse> {
    if let Some(current_server) = state.current_server.lock().await.clone() {
        let option_path = {
            if let Some(ProviderTypes::Path(path)) = convert_provider(
                state.clone(),
                vec![ProviderTypes::Name(current_server.clone())],
                ProviderReturnTypes::Path,
            )
            .await
            {
                Some(path)
            } else {
                None
            }
        };
        let provider = {
            if let Some(ProviderTypes::Provider(provider)) = convert_provider(
                state.clone(),
                vec![ProviderTypes::Name(current_server.clone())],
                ProviderReturnTypes::Provider,
            )
            .await
            {
                Some(provider)
            } else {
                None
            }
        };
        let provider_object = {
            if let Some(ProviderTypes::Object(object)) = convert_provider(
                state.clone(),
                vec![
                    ProviderTypes::Path(option_path.unwrap_or(String::new())),
                    ProviderTypes::Provider(provider.unwrap_or(String::new())),
                ],
                ProviderReturnTypes::Object,
            )
            .await
            {
                Some(object)
            } else {
                None
            }
        };

        if let Some((_, provider)) = provider_object {
            if let Some(platform) = pick_platform(provider) {
                let server_data_response = ServerDataResponse {
                    state: GetState {
                        name: platform.default_name.unwrap_or("".to_string()),
                        start_keyword: platform.start_keyword.unwrap_or("".to_string()),
                        stop_keyword: platform.stop_keyword.unwrap_or("".to_string()),
                    },
                };
                Ok(server_data_response)
            } else {
                Err(NoneResponse {})
            }
            //server_data_response
        } else {
            Err(NoneResponse {})
        }
    } else {
        Err(NoneResponse {})
    }
    //NoneResponse {}
}
pub async fn ping_handler(_state: &Arc<AppState>, _req: Ping) -> PingResponse {
    println!("got ping request");

    PingResponse {
        message: SimpleMessage {
            message: "pong".to_string(),
        },
    }
}
pub async fn server_state_handler(
    state: &Arc<AppState>,
    _req: ServerStateRequest,
    _addr: String
) -> Result<ServerStateResponse, NoneResponse> {
    let process = ensure_server_process(&state.clone(), None).await
        .map_err(|_| NoneResponse {})?;


    let status_bool = process.active.load(Ordering::SeqCst);

    let server_state_response: ServerStateResponse = ServerStateResponse {
        stage: process.stage.read().await.clone(),
        status: match status_bool {
            true => Status::Up,
            false => Status::Down
        }
    };
    Ok(server_state_response)
}

pub async fn server_state_updates_handler(
    state: &Arc<AppState>,
    _req: ServerStateUpdatesRequest,
    _addr: String
) -> Result<StreamResponse<String>, ErrorResponse> {
    let process = ensure_server_process(&state.clone(), None).await
        .map_err(|_| ErrorResponse {
            error: "There is no server to start".into(),
        })?;

    let (tx, rx) = watch::channel(Status::Unknown);
    tokio::spawn(async move {
        loop {
            let status_bool = process.active.load(Ordering::SeqCst);
            let status = match status_bool {
                    true => Status::Up,
                    false => Status::Down
                };
            let _ = tx.send(status);
        }
    });
    let stream = unfold(rx, |mut rx| async {
        let _ = rx.changed().await;
        let status_string: String = rx.borrow().clone().into();
        Some((status_string, rx))
    });
    // Ok(StreamResponse::new(stream))
    Ok(StreamResponse::new(stream))
}

pub async fn server_name_handler(
    _state: &Arc<AppState>,
    _req: ServerNameRequest,
    _addr: String
) -> ServerNameResponse {
    // let hostname_str = match hostname_ref.clone() {
    //     Ok(os) => os.to_string_lossy().to_string(),
    //     Err(e) => e.clone(),
    // };
    let hostname = hostname::get().unwrap_or("unknown".into());
    
    ServerNameResponse {
        common: MessagePayload {
            r#type: "command".to_string(),
            message: hostname.into_string().unwrap(),
            authcode: "0".to_string(),
        },
    }
}



#[cfg(feature = "grpc_experimental")]
async fn spawn_request_loop(
    //arc_state: Arc<AppState>,
    _conn_handler: &mut ConnectionHandler,
    _state: Arc<AppState>,
    //cmd_rx: &mut mpsc::Receiver<String>,
    _addr: String,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    Ok(())
}

#[cfg(not(feature = "grpc_experimental"))]
async fn spawn_request_loop(
    conn_handler: &mut ConnectionHandler,
    // router: Arc<Mutex<Router<Arc<AppState>>>>,
    arc_state: Arc<AppState>,
    addr: String,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::transport::node_transport::{Client, ClientEvent};

    println!("[{}] DEBUG: Connection task started", addr);

    // let arc_state = {
    //     let router_guard = router.lock().await;
    //     Arc::clone(router_guard.get_state())
    // };

    let (fs_in_tx, fs_in_rx) = flume::unbounded();
    let (fs_out_tx, fs_out_rx) = flume::unbounded();
    let filesystem = Arc::new(RwLock::new(FileSystemHandler::new(
        fs_out_tx,
        fs_in_rx,
        Direction::Local,
    )));

    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(128);
    let client = Client {
        output_tx: Arc::new(Mutex::new(Some(out_tx.clone()))),
        filesystem: filesystem.clone(),
    };
    arc_state.clients.inner.insert(addr.clone(), client);
    let _ = arc_state.clients.client_event.send(ClientEvent::Add(addr.clone()));

    // let mut needs_server_status_check = server_output_rx.is_none();

    // let inner_arc_state = arc_state.clone();

    // let inner_arc_state = arc_state.clone();
    // let inner_out_tx = out_tx.clone();
    // let needs_server_status_check = true;
    // tokio::spawn(async move {
    //     loop {
    //         if needs_server_status_check {
    //             check_server(
    //                 &inner_arc_state.clone(),
    //                 // &mut server_output_rx,
    //                 // &mut needs_server_status_check,
    //             )
    //             .await;
    //         }

    //         match server_msg.await {
    //             Ok(msg) => {
    //                 if let Err(e) = inner_out_tx.send(msg.into()).await {
    //                     eprintln!("Write error: {}", e);
    //                     break;
    //                 }
    //             }
    //             Err(broadcast::error::RecvError::Lagged(_)) => {
    //                 println!("[{}] Lagged behind server output, catching up", addr_clone);
    //                 continue;
    //             }
    //             Err(broadcast::error::RecvError::Closed) => {
    //                 needs_server_status_check = true;
    //                 continue;
    //             }
    //         }
    //         needs_server_status_check = false;
    //     }
    // });

    let (mut writer, mut reader) = conn_handler.split().unwrap();

    // let mut tick = tokio::time::interval(tokio::time::Duration::from_secs(1));
    // tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let inner_clients = arc_state.clients.clone();
    let inner_addr = addr.clone();
    tokio::spawn(async move {
        'outer: loop {
            tokio::select! {
                Ok(bytes) = fs_out_rx.recv_async() => {
                    let _ = writer.send(bytes).await;
                },
                Some(mut out) = out_rx.recv() => {
                    out.push(b'\n');
                    if let Err(e) = writer.send(out).await {
                        eprintln!("[{}] Write error: {}", inner_addr, e);
                        break 'outer;
                    };
                }

                result = reader.recv_into_buffer() => {
                    if let Err(e) = result {
                        // TODO: with tracing consider printing this to stderr, or with a feature flag, otherwise
                        // it messes with tests
                        println!("[{}] Connection closed: {}", inner_addr, e);
                        let _ = inner_clients.client_event.send(ClientEvent::Remove(inner_addr));
                        break 'outer;
                    }
                },

                // _ = tick.tick() => {}
            }
        }
    });

 
    loop {
        while let Ok(_) = conn_handler.next().await {
            let line_str_result = conn_handler.recv_line().await;
            if let Ok(mut line_str) = line_str_result {
                line_str = line_str
                    .trim_matches(|c: char| c.is_whitespace() || c == '\0')
                    .to_string();
                if let Some(stripped) = line_str.strip_prefix(r"\f") {
                    line_str = stripped.to_string();
                    if !line_str.starts_with('{') {
                        line_str = "{".to_owned() + &line_str;
                    }
                }

                if let Ok(json_value) = serde_json::from_str::<Value>(&line_str) {
                    log_requests(json_value.clone(), addr.to_string(), line_str.to_string());

                    if let Some(Value::String(message)) = json_value.get("message") {
                        if  message != "start_server" && message != "connect_server" && message != "init_server" {
                            match serde_json::from_value::<Box<dyn RequestByteExecutable>>(
                                json_value.clone(),
                            ) {
                                Ok(simple_request) => {
                                    let response = simple_request
                                        .execute(arc_state.clone(), addr.clone())
                                        .await;
                                    let _ = out_tx.send(response).await;
                                    continue;
                                }
                                Err(_) => {},
                            }
                        } else {
                            match serde_json::from_value::<Box<dyn RequestStreamExecutable>>(
                                json_value.clone(),
                            ) {
                                Ok(simple_request) => {
                                    let response_result = simple_request
                                        .execute_stream(arc_state.clone(), addr.clone())
                                        .await;
                                    match response_result {
                                        Ok(stream_lock) => {
                                            let inner_out_tx = out_tx.clone();
                                            tokio::spawn(async move {
                                                let mut binding = stream_lock.inner.lock().await;
                                                let stream = binding.as_mut().unwrap();
                                                while let Some(item) = stream.next().await {
                                                    let _ =
                                                        inner_out_tx.send(item.into_bytes()).await;
                                                }
                                            });
                                            continue;
                                        }
                                        Err(e) => {
                                            let _ =
                                                out_tx.send(serde_json::to_vec(&e).unwrap()).await;
                                            continue;
                                        }
                                    }
                                }
                                Err(_) => {
                                },
                            }
                        }
                    } 


                    match serde_json::from_value::<Structural<dyn RequestByteExecutable>>(
                        json_value.clone(),
                    ) {
                        Ok(simple_request) => {
                            let response = simple_request
                                .0.execute(arc_state.clone(), addr.clone())
                                .await;
                            let _ = out_tx.send(response).await;
                            continue;
                        }
                        Err(_) => {
                        },
                    }
                   match serde_json::from_value::<Structural<dyn RequestStreamExecutable>>(
                        json_value.clone(),
                    ) {
                        Ok(simple_request) => {
                            let response_result = simple_request
                                .0.execute_stream(arc_state.clone(), addr.clone())
                                .await;
                            match response_result {
                                Ok(stream_lock) => {
                                    let inner_out_tx = out_tx.clone();
                                    tokio::spawn(async move {
                                        let mut binding = stream_lock.inner.lock().await;
                                        let stream = binding.as_mut().unwrap();
                                        while let Some(item) = stream.next().await {
                                            let _ =
                                                inner_out_tx.send(item.into_bytes()).await;
                                        }
                                    });
                                    continue;
                                }
                                Err(e) => {
                                    let _ =
                                        out_tx.send(serde_json::to_vec(&e).unwrap()).await;
                                    continue;
                                }
                            }
                        }
                        Err(_) => {
                        },
                    }

                    match FileOperations::from_tagged_request_value(json_value.clone()){
                        Ok(request) => {
                            if let Ok(bytes) = request.execute_bytes() {
                                if let Err(e) = out_tx.send(bytes).await {
                                    println!("Got error with file request {}", e);
                                }
                                continue;
                            } else {
                                println!("Error with the file operation");
                            };
                        },
                        Err(_)  => {
                        }
                    }

                    println!("could not match request");
                }
 
            } else {
                let bytes = conn_handler.recv_bytes();
                let _ = fs_in_tx.send(bytes);
            }
        }
    }
}
//     Ok(())
// }

async fn ensure_server_directory() {}

// Main function, entrypoint to the program, initalizes the app state, serves a tcp connection
// at the specified and does most of the intial handling of data, including switching between modes (json and file)
// and forwards some messages to other functions to handle command or console data, does health checks and set up the forwarding
// and re-attaching of the server stdin to go back to the main server
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let config_local_url = get_env_var_or_arg("LOCALURL", Some(STATIC_LOCAL_URL.to_string()));

    let uid = unsafe { libc::getuid() };
    if uid != 0 {
        println!(
            "Not running as root (uid={}). The sandbox WILL NOT work/run",
            uid
        );
    }

    let arc_db = Arc::new(Mutex::new(load_db()));

    ensure_server_directory().await;

    let state = Arc::new(AppState {
        current_server: Arc::new(Mutex::new(None)),
        jailed_user: "server".to_string(),
        authenticated_origins: Arc::new(Mutex::new(Vec::new())),
        // server_running: Arc::new(AtomicBool::new(false)),
        clients: ClientManager::new(),
        server_processes: DashMap::new(),
        // output_tx: Arc::new(Mutex::new(None)),
        // cmd_tx: Mutex::new(None),
        // cmd_rx: Mutex::new(None),
        // stdin_ref: Arc::new(Mutex::new(None)),
        // server_output_tx: Arc::new(Mutex::new(None)),
        last_updated: Arc::new(Mutex::new(None)),
        db_conn: Arc::new(Mutex::new(Some(DbConn::first_connection().await))),
        db: Arc::clone(&arc_db),
    });

    let arc_conn_manager = Arc::new(Mutex::new(
        ConnectionManager::serve(state.clone(), config_local_url.clone().unwrap()).await?,
    ));
    println!("Listening on {}", config_local_url.unwrap());

    let db_current_server = state.db.lock().await.current_server.clone();
    *state.current_server.lock().await = if !db_current_server.is_empty() {
        Some(db_current_server)
    } else {
        drop(db_current_server);
        None
    };

    spawn_conn_background_tasks(state.clone(), Arc::clone(&arc_conn_manager)).await;
    loop {
        let mut conn_manager = arc_conn_manager.lock().await;
        let (mut conn_handler, addr_option) = conn_manager.accept_connection().await?;

        let addr = addr_option.unwrap_or("unknown".to_string());
        println!("New connection from: {}", addr);

        // let router_clone = conn_manager.get_arc_mutex_router().await;
        let inner_state = state.clone();
        tokio::spawn(async move { spawn_request_loop(&mut conn_handler, inner_state, addr).await });
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
struct AuthTcpMessage {
    password: String,
}

pub fn log_requests(json_value: Value, addr: String, raw_string: String) {
    // This is for logging all json values EXCEPT anything to do with filecontent
    // as if your transfering file content and log that, depending on how big the file it
    // it could crash if that was not filtered
    // it also checks for status messages to filter
    let mut cant_log = false;

    // TODO: serialize these into objects instead of getting from values?
    cant_log = json_value.get("in_response_to").is_some()
        && json_value.get("data").is_some()
        && json_value
            .as_object()
            .map(|o| o.len() == 2)
            .unwrap_or(cant_log);

    if let Ok(payload) = serde_json::from_value::<MessagePayload>(json_value.clone()) {
        if payload.r#type == "server_state" || payload.message == "server_state" {
            cant_log = true;
        }
    }

    if !cant_log {
        println!("[{}] Received JSON here line: {}", addr, raw_string.trim());
    }
}

// TODO: consider if nessesary under the new file management system
// Should be resused to ensure there is no path escape
#[allow(unused)]
async fn fix_path(path: String) -> String {
    let server_root = Path::new("server");

    if path.starts_with("server/") || path == "server" {
        let canonical = fs::canonicalize(&path)
            .await
            .unwrap_or_else(|_| server_root.to_path_buf());

        let canonical_server_root = fs::canonicalize(server_root)
            .await
            .unwrap_or_else(|_| server_root.to_path_buf());

        if canonical.starts_with(&canonical_server_root) {
            return canonical.to_string_lossy().into_owned();
        }

        let fixed = server_root.join(path.trim_start_matches("server/"));
        return fixed.to_string_lossy().into_owned();
    }

    let forced = server_root.join(path);

    let canonical_forced = fs::canonicalize(&forced).await.unwrap_or(forced);

    canonical_forced.to_string_lossy().into_owned()
}

// this function takes a tcp stream and forwards the data from that to the sender it returns, used a few times
pub async fn tcp_to_writer(stream: TcpStream) -> mpsc::Sender<Vec<u8>> {
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(1024);

    let (_reader, mut writer) = stream.into_split();

    tokio::spawn(async move {
        let mut total_bytes_written = 0u64;
        let mut message_count = 0u64;

        while let Some(msg) = rx.recv().await {
            message_count += 1;
            let msg_len = msg.len();

            match writer.write_all(&msg).await {
                Ok(()) => {
                    total_bytes_written += msg_len as u64;
                }
                Err(_) => {
                    break;
                }
            }

            if message_count.is_multiple_of(100) {
                if let Err(e) = writer.flush().await {
                    eprintln!("[tcp_to_writer] Failed to flush socket: {}", e);
                    break;
                }
            }
        }

        if let Err(e) = writer.flush().await {
            eprintln!("[tcp_to_writer] Failed final flush: {}", e);
        }

        println!(
            "[tcp_to_writer] Writer task exiting after {} messages and {} bytes",
            message_count, total_bytes_written
        );
    });

    tx
}


async fn resolve_sandbox(state: &Arc<AppState>) -> bool {
    if let Some(ProviderTypes::Sandbox(sandbox)) =
        convert_provider(state.clone(), vec![], ProviderReturnTypes::Sandbox).await
    {
        sandbox
    } else {
        true
    }
}

async fn resolve_path(state: &Arc<AppState>, servername: &str) -> Option<String> {
    if let Some(ProviderTypes::Path(path)) = convert_provider(
        state.clone(),
        vec![ProviderTypes::Name(servername.to_string())],
        ProviderReturnTypes::Path,
    )
    .await
    {
        Some(path)
    } else {
        None
    }
}

fn pick_platform(platform: Platforms) -> Option<ProviderConfig> {
    if cfg!(target_os = "linux") {
        platform.linux
    } else if cfg!(target_os = "windows") {
        platform.windows
    } else {
        None
    }
}

// use std::process::Command;
const PROVIDER_PATH: &str = "provider-db.json";

// This has been explained in the section for ProviderTypes and ProviderReturnTypes
// but i will recap it here
// an abstraction for now, that manages conversions between
// paths, names, objects, sandbox, etc
// you specify an order of operations, and an expected return type
// if it can find what was asked from some operation (starting from left to right because its a vector/array)
// it will return it, otherwise it will continue onto the next bit of information until it can return the request peice of data
// ProviderTypes is whats inputted and outputted,
// ProviderReturnTypes is what you expect to be returned (does not need an argument)
// TODO: try a struct with the builder pattern instead of this function
async fn convert_provider(
    state: Arc<AppState>,
    inputs: Vec<ProviderTypes>,
    expected_output: ProviderReturnTypes,
) -> Option<ProviderTypes> {
    let mut known_name: Option<String> = None;
    let mut known_path: Option<String> = None;
    let mut known_provider: Option<String> = None;
    let mut known_sandbox: Option<bool> = None;
    let mut known_object: Option<(String, Platforms)> = None;

    for input in inputs {
        match input {
            ProviderTypes::Name(name) => {
                known_name.get_or_insert(name);
            }
            ProviderTypes::Path(path) => {
                known_path.get_or_insert(path);
            }
            ProviderTypes::Provider(provider) => {
                known_provider.get_or_insert(provider);
            }
            ProviderTypes::Sandbox(sandbox) => {
                known_sandbox.get_or_insert(sandbox);
            }
            ProviderTypes::Object(object) => {
                known_object.get_or_insert(object);
            }
        }
    }

    if known_path.is_none() {
        if let Some(name) = &known_name {
            if let Some(path) = get_definite_path_from_name(&state, Some(name.clone())).await {
                known_path = Some(path);
            }
        }
    }

    if known_provider.is_none() {
        if let Some(name) = &known_name {
            if let Some(provider) = get_provider_from_servername(&state, Some(name.clone())).await {
                known_provider = Some(provider);
            }
        }
    }

    if known_sandbox.is_none() {
        if let Some(name) = &known_name {
            if let Some(sandbox) =
                get_providers_sandbox(&state, Some(name.clone()), known_path.clone()).await
            {
                known_sandbox = Some(sandbox);
            }
        }
    }

    if known_object.is_none() {
        if let Some(obj) = get_provider_object(
            known_provider.as_deref().or(known_name.as_deref()),
            known_path.as_deref(),
        )
        .await
        {
            known_object = Some(obj);
        }
    }

    let output = match expected_output {
        ProviderReturnTypes::Path => known_path.map(ProviderTypes::Path),
        ProviderReturnTypes::Provider => known_provider.map(ProviderTypes::Provider),
        ProviderReturnTypes::Sandbox => known_sandbox.map(ProviderTypes::Sandbox),
        ProviderReturnTypes::Object => known_object.map(ProviderTypes::Object),
    };

    if output.is_none() {
        println!("Output is None");
    }

    output
}

// Gets a provider out of a handpicked list of gameservers, including custom, at some point needs to be massively re-worked as
// it might be a bit messy having this is my rust code, the majority of the code and types are in provider.rs and it just relies on
// structs I created changing into this provider types, which is one of the few reasons why a better system is needed, it also takes a path to put the files in (not implimented yet)
async fn get_provider_object(
    option_name: Option<&str>,
    option_path: Option<&str>,
) -> Option<(String, Platforms)> {
    if option_name.is_none() || option_path.is_none() {
        return None;
    }
    let (path, name) = (option_path.unwrap(), option_name.unwrap());

    let mut path = path.to_string();
    if !path.starts_with("server/") {
        path = format!("server/{}", path);
        println!("Adjusted path to: {}", path);
    }

    let contents: Result<ProviderDbList, serde_json::Error> =
        serde_json::from_str(&match fs::read_to_string(PROVIDER_PATH).await {
            Ok(prov) => {
                println!("Read provider DB file OK ({} bytes)", prov.len());
                prov
            }
            Err(e) => {
                println!(
                    "ERROR: Failed to read PROVIDER_PATH='{}': {}",
                    PROVIDER_PATH, e
                );
                return None;
            }
        });
    if name == "custom" {
        let provider_json_path = format!("{}/provider.json", path);
        println!(
            "Looking for custom provider config at: {}",
            provider_json_path
        );

        match std::fs::read_to_string(&provider_json_path) {
            Ok(json_content) => {
                println!("Successfully read provider.json");
                match serde_json::from_str::<ProviderConfig>(&json_content) {
                    Ok(config) => {
                        println!("Loaded custom provider config successfully");
                        let mut custom = Custom::new();

                        if let Some(cmd) = config.pre_hook {
                            println!("Adding pre_hook: {}", cmd);
                            custom = custom.with_pre_hook(cmd);
                        }
                        if let Some(cmd) = config.install {
                            println!("Adding install: {}", cmd);
                            custom = custom.with_install(cmd);
                        }
                        if let Some(cmd) = config.post_hook {
                            println!("Adding post_hook: {}", cmd);
                            custom = custom.with_post_hook(cmd);
                        }
                        if let Some(cmd) = config.start {
                            println!("Adding start: {}", cmd);
                            custom = custom.with_start(cmd);
                        }

                        return Some((name.to_string(), custom.into()));
                    }
                    Err(e) => {
                        println!("ERROR: Failed to parse provider.json: {}", e);
                        return Some((name.to_owned(), Custom::new().into()));
                    }
                }
            }
            Err(e) => {
                println!(
                    "WARN: Could not read provider.json at {}: {}",
                    provider_json_path, e
                );
                return None;
            }
        }
    } else {
        println!("Looking up '{}' in provider DB at: {}", name, PROVIDER_PATH);

        let db = match contents {
            Ok(db) => {
                println!(
                    "Provider DB loaded, entries: {:?}",
                    db.list.keys().collect::<Vec<_>>()
                );
                db
            }
            Err(e) => {
                println!("ERROR: Failed to parse provider DB: {}", e);
                return None;
            }
        };

        if let Some((inner_provider_name, inner_provider)) = db
            .list
            .iter()
            .find(|(provider_name, _)| *provider_name == name)
        {
            println!("found provider: {}", inner_provider_name);
            return Some((inner_provider_name.to_string(), inner_provider.clone()));
        } else {
            println!(
                "'{}' not found in DB. Available: {:?}",
                name,
                db.list.keys().collect::<Vec<_>>()
            );
            None
        }
    }
}

// This function soley exists to get whether or not the sandbox is enabled for a specific server
// given either the path or name of the server
async fn get_providers_sandbox(
    state: &AppState,
    option_name: Option<String>,
    option_path: Option<String>,
) -> Option<bool> {
    let db = state.db.lock().await;
    if let Some(name) = option_name {
        db.server_index.iter().find(|server| *server.0 == name).map(|db_server| db_server.1.sandbox)
    } else if let Some(path) = option_path {
        db
            .server_index
            .iter()
            .find(|server| server.1.location == path).map(|db_server| db_server.1.sandbox)
    } else {
        None
    }
}

// Needs to be implimented, provider and servername should not forever remain the same thing and
// a index needs to be kept about what provider matches to which server, the code already store the data
// but at some point i need to decouple the two
async fn get_provider_from_servername(state: &AppState, name: Option<String>) -> Option<String> {
    if name.is_some() {
        let db = state.db.lock().await;
        let server_path = db
            .server_index
            .iter()
            .find(|(server_name, _)| name.clone().unwrap() == **server_name);
        if server_path.is_some() {
            if let Some((_, server_index)) = server_path {
                Some(server_index.provider.clone())
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    }
}

// paths are tagged (with the name), this is for nested servers within the server directory, so you can have the files of multiple servers in one node, and the string returned is added to the path
// that create server or anything about the server before the process is created or after the process finishes needs to know
async fn get_definite_path_from_name(state: &AppState, name: Option<String>) -> Option<String> {
    if name.is_some() {
        let db = state.db.lock().await;
        let server_path = db
            .server_index
            .iter()
            .find(|(server_name, _)| name.clone().unwrap() == **server_name);
        if server_path.is_some() {
            if let Some((_, server_index)) = server_path {
                Some(server_index.location.clone())
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    }
}
