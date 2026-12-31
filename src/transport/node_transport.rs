
use arc_swap::ArcSwap;
use dashmap::DashMap;
use futures_util::{Stream, StreamExt, sink::Unfold, stream};
use general_networked_filesystem::core::{DirectoryResponse, FileRequest, LsRequest};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::{
    io::AsyncWriteExt, net::TcpStream, sync::{Mutex, Notify, RwLock, broadcast, mpsc::{self, UnboundedReceiver, UnboundedSender}, watch}, time::{sleep, timeout}
};
use tokio_util::sync::CancellationToken;
use crate::{OrchestratorClients, ServerCheckEvent, ServerStatus, ServerStatusInfo, StatusMethod, UserClient, transport::node_transport_spec::{CapabilitiesRequest, ConnectServerRequest, CreateServer, CreateServerRequest, CustomNodeTransportable, DeleteServerRequest, FileDownloadRequest, FileOperation, FileUploadRequest, FilterRequest, InitServerRequest, IntegrationKeyRequest, MigrateRequest, NodeTransportable, NodeTransportableMut, Ping, RemoteFile, ServerDataRequest, ServerStateRequest, ServernameRequest, SetServerRequest, StartServerRequest, StateActionType, StopServerRequest, StreamTransportable}};
use crate::{
    AuthTcpMessage, ConsoleData, IncomingMessage,
    IntegrationCommands, KubeLocalRequest, LogLine, NodeWithConn,
    Element, ModifyElementData, Node, NodesDatabase,
    K8sType, NodeEnabled, NodeType,
    get_env_var_or_arg,
    kubernetes::{GetK8sTypeRequest, VerifyIsK8sGameserverRequest},
};
use crate::{
    AppState, CONNECTION_RETRY_DELAY, CONNECTION_TIMEOUT, MessagePayload,
    MessagePayloadWithMetadata, MetadataTypes, SimpleMessage, StreamResult,
};
use std::{
    collections::HashMap, error::Error, fmt::Display, pin::Pin, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}
};
use tokio::io::AsyncReadExt;
use anyhow::anyhow;

pub struct PasswordRequest {
    pub password: String,
}

#[derive(Deserialize, Serialize)]
pub struct OkResponse {
    Ok: Value
}

impl CustomNodeTransportable for ServernameRequest {
    type Output = String;

    async fn custom_node_transport(&self, state: &AppState, connection_handler: &ConnectionHandler) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let bytes = convert_into_request(&MessagePayload {
            r#type: "command".to_string(),
            message: "server_name".to_string(),
            authcode: "0".to_string(),
        })?;

        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);
        // writer.write_all(cmd_msg.as_bytes()).await?;
        let (tx, mut proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let share_tx_guard = connection_handler.share_tx.clone();
        // drop(state);
        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);

        if let Ok(Some(bytes)) = timeout(
            Duration::from_millis(1000),
            proxy_rx.recv(),
        )
        .await
        {
            if let Ok(payload) = serde_json::from_slice::<IncomingMessage>(&bytes) {
                return Ok(payload.message);
            } else {
                return Ok("main".to_string());
            }
        } else {
            return Ok("main".to_string());
        }
    }
}

impl NodeTransportable for ServernameRequest {
    type Output = String;

    async fn node_transport(&self, state: &AppState) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };
        self.custom_node_transport(state, &connection_handler).await
    }
}
impl NodeTransportable for CapabilitiesRequest {
    type Output = ();

    async fn node_transport(&self, state: &AppState) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        let mut bytes = convert_into_request(&self)?;
        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);
        Ok(())
    }
}
impl NodeTransportable for PasswordRequest {
    type Output = ();

    async fn node_transport(&self, state: &AppState) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        let bytes = convert_into_request(&AuthTcpMessage {
            password: self.password.clone(),
        })?;

        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);
        Ok(())
    }
}



pub async fn node_pre_start_hook(arc_state: Arc<ArcSwap<AppState>>, ip: String) {
    let state = arc_state.load();
    let initial_node_password: String =
        get_env_var_or_arg("INITIAL_NODE_PASSWORD", Some(String::default())).unwrap();
    let password_request = PasswordRequest {
        password: initial_node_password,
    };
    let _ = password_request.node_transport(&state).await;

    let capability_request = CapabilitiesRequest {
        capabilities: vec!["all".to_string()],
    };
    let _ = capability_request.node_transport(&state).await;
}

// This handles the stream
// when it should terminate and the handshake
// how internally it gets or sends from the stream
// is up to the implimentation, among other things
pub async fn handle_stream(
    arc_state: Arc<ArcSwap<AppState>>,
    ip: String,
) {
    node_pre_start_hook(arc_state.clone(), ip.clone()).await;
}

// does the connection to the tcp server, wether initial or not, on success it will pass it off to the dedicated handler for the stream
// Changelog:
// No more blocking with stream, if the caller wants the server connection to not be blocking its the callers job to spawn it in
// its own thread
pub async fn connect_to_server(
    arc_state: Arc<ArcSwap<AppState>>,
    tcp_url: String,
    // user_clients: Arc<DashMap<i128, Arc<RwLock<UserClient>>>>,
    //ws_tx: broadcast::Sender<String>,
    end_if_timeout: bool,
) -> Result<ConnectionHandler, Box<dyn Error + Send + Sync>> {
    let user_clients = &arc_state.load().user_clients;
    loop {
        let deadline = Instant::now() + CONNECTION_TIMEOUT;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("overall connect timeout".into());
        }

        match timeout(remaining, TcpStream::connect(&tcp_url)).await {
            Ok(Ok(stream)) => {
                // let peer = stream.peer_addr()?;
       
                let state: AppState = (*arc_state.load_full()).clone();
                let ip = stream.peer_addr()?.ip().to_string();
                let (mut reader, mut writer) = stream.into_split();

                let mut connection_handler = ConnectionHandler::default();
                let connection_task = connection_handler.connection_task.clone();

                let share_tx_guard = connection_handler.share_tx.clone();
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
                connection_handler.proxy_tx = Some(tx);
                let arc_bytes_filter_method = connection_handler.byte_filter_method.clone();
                arc_state.store(Arc::new(state));

                let mut read_buf: Vec<u8> = Vec::new();
                let mut temp_buf = vec![0u8; 8192];

                tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            // _ = cancel_token.cancelled() => {
                            //     let _ = writer.shutdown();
                            //     break;
                            // },
                            _ = connection_task.notified() => {
                                let _ = writer.shutdown();
                                break;
                            },
                            read_res = reader.read(&mut temp_buf) => {
                                match read_res {
                                    Ok(0) => {
                                        break;
                                    },
                                    Ok(n) => {
                                        let bytes_filter_method = arc_bytes_filter_method.lock().await;
                                        match *bytes_filter_method {
                                            BytesFilterMethod::Line => {
                                                read_buf.extend_from_slice(&temp_buf[..n]);
                                                if read_buf.is_empty(){
                                                    continue;
                                                }
                                                while let Some(pos) = read_buf.windows(2).position(|b| b == "\n".as_bytes() || *b.last().unwrap() == b'\n'){
                                                    let full_segment: &Vec<u8> = &read_buf.drain(..=pos).collect();
                                                    let share_tx = share_tx_guard.lock().await;
                                                    for (_, tx) in share_tx.iter() {
                                                        let _ = tx.send(full_segment.clone());
                                                    }
                                                }
                                            },
                                            BytesFilterMethod::All => {
                                                let share_tx = share_tx_guard.lock().await;
                                                for (_, tx) in share_tx.iter() {
                                                    let _ = tx.send(temp_buf[..n].to_vec());
                                                }
                                            },
                                        }
                                    },
                                    Err(e) => {
                                        println!("Read error: {:#?}", e);
                                        break;
                                    },
                                }
                            }
  
                            receive_result = rx.recv() => {
                                if let Some(bytes) = receive_result {
                                    // if let Ok(utf8_string) = String::from_utf8(bytes.clone()){
                                    //     println!("got bytes to forward {:#?}", utf8_string);
                                    // }
                                    if let Err(e) = writer.write_all(&bytes).await {
                                        println!("Error writing {}", e);
                                    }

                                    if let Err(e) = writer.flush().await {
                                        println!("Error flushing writer: {}", e);
                                    };
                                }
                            }
                        }
                    }
                });

                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
                let state = arc_state.load();
                let shared_tx_guard = connection_handler.share_tx.clone();
                let mut share_tx = shared_tx_guard.lock().await;
                drop(state);
                let index = share_tx.len();
                share_tx.insert(index, tx);

                
                let inner_user_clients = user_clients.clone();
                tokio::spawn(async move {
                    handle_stream(Arc::clone(&arc_state), ip).await;
                });
                return Ok(connection_handler);
            }
            Ok(Err(e)) => {
                eprintln!("TCP connect error: {}", e);
                // arc_state.rcu(|state| {
                //     state.conn_status = Status::Down;
                //     state
                // });
            }
            Err(_) => {
                eprintln!("TCP connect timed out");
                if end_if_timeout {
                    return Err("connection attempt timed out".into());
                }
            }
        }

        sleep(CONNECTION_RETRY_DELAY).await;
    }
}


// for the initial connection attempt, which will determine if possibly I would need to create the container and deployment upon failure
// i will use rusts 'timeout' for x interval determined with CONNECTION_TIMEOUT
async fn attempt_connection(
    tcp_url: String,
) -> Result<TcpStream, Box<dyn std::error::Error + Send + Sync>> {
    timeout(CONNECTION_TIMEOUT, TcpStream::connect(tcp_url))
        .await?
        .map_err(Into::into)
}

// this is where it determines wether or not to try and create the container and deployment, as attempt_connection itself is used in various diffrent contexts (like it will constantly
// try to connect upon failing but it should not try to create the container and deployment every time it fails)
// I use anyhow here because it saves me having to try and downcast the error type
pub(crate) async fn try_initial_connection(
    conn_attempts: u64,
    conn_timeout: u64,
    create_handler: bool,
    arc_state: &Arc<ArcSwap<AppState>>,
    tcp_url: String,
) -> Result<(), anyhow::Error> {
    for _ in 0..conn_attempts {
        match attempt_connection(tcp_url.clone()).await {
            Ok(stream) => {
                println!("Initial connection succeeded!");
                // note, possibly I wont ever need to create a handler from the test of the intial connection
                // TODO: think about removing create_handler and just never create a handler here
                // I was considering to return the handler from here, but it wouldnt make sense to add that complexity
                // when I only create the initial tcp stream within the main function, it would involve either a thread here, or in the main function
                // and i rather keep this function focused on testing the connection (there might be a very NICHE case for making a handler here, but if there isnt ill remove it)
                if create_handler {

                    let state = arc_state.load();
                    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
                    let connection_handler = ConnectionHandler::default();
                    let mut share_tx = connection_handler.share_tx.lock().await;
                    let index = share_tx.len();
                    share_tx.insert(index, tx);
                    drop(share_tx);

                    let ip: String = stream.peer_addr()?.ip().to_string();

                    handle_stream(arc_state.clone(), ip).await;
                } else {
                    return Ok(());
                }
            }
            Err(e) => {
                eprintln!("Initial connection failed: {}", e);
            }
        }
        tokio::time::sleep(Duration::from_secs(conn_timeout)).await;
    }
    Err(anyhow!("Error on initial connection after"))
}


pub enum BytesFilterMethod {
    Line, 
    All
}

#[derive(Clone)]
pub struct ConnectionHandler {
    //stream: Option<&'static TcpStream>,
    pub(crate) proxy_tx: Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>,
    pub(crate) share_tx: Arc<Mutex<HashMap<usize, tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
    pub(crate) connection_task: Arc<Notify>,
    pub(crate) current_active_priority: Arc<Mutex<usize>>,
    pub(crate) byte_filter_method: Arc<Mutex<BytesFilterMethod>>,
}
impl ConnectionHandler {
    pub fn new() -> Self {
        ConnectionHandler {
            //stream: None,
            proxy_tx: None,
            share_tx: Arc::new(Mutex::new(HashMap::new())),
            current_active_priority: Arc::new(Mutex::new(0)),
            byte_filter_method: Arc::new(Mutex::new(BytesFilterMethod::Line)),
            connection_task: Arc::new(Notify::new()),
        }
    }
    pub fn end_connection(&self) {
        self.connection_task.notify_waiters();
    }
}
impl Default for ConnectionHandler {
    fn default() -> Self {
        ConnectionHandler {
            //stream: None,
            proxy_tx: None,
            share_tx: Arc::new(Mutex::new(HashMap::new())),
            current_active_priority: Arc::new(Mutex::new(0)),
            byte_filter_method: Arc::new(Mutex::new(BytesFilterMethod::Line)),
            connection_task: Arc::new(Notify::new()),
        }
    }
}

fn convert_into_request<S: Serialize>(s: S) -> Result<Vec<u8>, Box<dyn Error + Send + Sync>> {
    let mut new_bytes = Vec::new();
    new_bytes.extend(&serde_json::to_vec(&s)?);
    Ok(new_bytes)
}

impl NodeTransportable for LsRequest {
    type Output = DirectoryResponse;
    async fn node_transport(&self, state: &AppState) -> Result<DirectoryResponse, Box<dyn Error + Send + Sync>> {
        
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        let file_req_traint: &dyn FileRequest = self; 
        let mut bytes = Vec::new();
        match serde_json::to_vec(&file_req_traint) {
            Ok(b) => bytes.extend(b),
            Err(e) => {
                eprintln!("Serialization error: {}", e);
                return Err("Failed to serialize".into());
            }
        };
        if connection_handler.proxy_tx.is_none(){
            println!("no stream");
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);
        let (tx, mut proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let share_tx_guard = connection_handler.share_tx.clone();

        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);
        
        loop {
            if let Some(bytes) = proxy_rx.recv().await {
                if let Ok(response) = serde_json::from_slice::<DirectoryResponse>(&bytes) {
                    let mut share_tx = share_tx_guard.lock().await;
                    share_tx.remove(&index);
                    return Ok(response)
                } 
            } else {
                let mut share_tx = share_tx_guard.lock().await;
                share_tx.remove(&index);
                return Err("Receiver failed".into());
            }
        }
    }
}

// NodeTransportable
impl NodeTransportable for DeleteServerRequest {
    type Output = ();
    async fn node_transport(&self, state: &AppState) -> Result<(), Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };
 
        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        let msg = MessagePayloadWithMetadata {
            r#type: "command".to_string(),
            message: "delete_server".to_string(),
            authcode: "0".to_string(),
            metadata: self.metadata.clone(),
        };

        let mut bytes = match convert_into_request(&msg) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("Serialization error: {}", e);
                return Err("Failed to serialize".into());
            }
        };

        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);

        Ok(())
    }
}



impl StreamTransportable for CreateServerRequest {
    type Output = ();
    async fn stream_transport(
        &mut self,
        arc_state: Arc<ArcSwap<AppState>>,
    ) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = arc_state.load().current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        let bytes = convert_into_request(&self.details.clone()).unwrap();

        let state = arc_state.load();
        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);
        let (tx, proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let share_tx_guard = connection_handler.share_tx.clone();
        drop(state);
        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);

        let console_task = ConsoleTask {
            share_tx_guard: share_tx_guard.clone(),
            input: proxy_rx,
        };

        let stream = stream::unfold(console_task, move |mut console_task| {
            async move {
                loop {
                    match console_task.input.recv().await {
                        Some(bytes) => {
                            if let Ok(value) = serde_json::from_slice::<ConsoleData>(&bytes) {
                                return Some((value, console_task));
                            }
                        }
                        None => {
                            let mut share_tx = console_task.share_tx_guard.lock().await;
                            share_tx.remove(&index);
                            return None;
                        }
                    }
                }
            }
        });

        *self.interface.console_out.lock().await = Some(stream.boxed());
        let _ = self.interface.active_event.send_replace(ConsoleEvent::Starting);

        Ok(())
    }
}


impl StreamTransportable for InitServerRequest {
    type Output = ();
    async fn stream_transport(
        &mut self,
        arc_state: Arc<ArcSwap<AppState>>,
    ) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = arc_state.load().current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        let bytes = convert_into_request(&IncomingMessage {
            message: "init_server".to_string(),
            message_type: "".to_string(),
            authcode: "0".to_string(),
        }).unwrap();

        let state = arc_state.load();
        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);
        let (tx, proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let share_tx_guard = connection_handler.share_tx.clone();
        drop(state);
        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);

        let console_task = ConsoleTask {
            share_tx_guard: share_tx_guard.clone(),
            input: proxy_rx,
        };

        let stream = stream::unfold(console_task, move |mut console_task| {
            async move {
                loop {
                    match console_task.input.recv().await {
                        Some(bytes) => {
                            if let Ok(value) = serde_json::from_slice::<ConsoleData>(&bytes) {
                                return Some((value, console_task));
                            }
                        }
                        None => {
                            let mut share_tx = console_task.share_tx_guard.lock().await;
                            share_tx.remove(&index);
                            return None;
                        }
                    }
                }
            }
        });

        *self.interface.console_out.lock().await = Some(stream.boxed());
        let _ = self.interface.active_event.send_replace(ConsoleEvent::Starting);

        Ok(())
    }
}

struct ConsoleTask {
    share_tx_guard: Arc<Mutex<HashMap<usize, mpsc::UnboundedSender<Vec<u8>>>>>,
    input: mpsc::UnboundedReceiver<Vec<u8>>
}

#[derive(Default, Debug)]
enum ConsoleEvent {
    #[default]
    None,
    Starting,
    Started
}
#[derive(Clone, Default)]
pub struct ConsoleInterface {
    active_event: Arc<watch::Sender<ConsoleEvent>>,
    close_task_event: Arc<Notify>,
    console_out: Arc<Mutex<Option<Pin<Box<dyn Stream<Item = ConsoleData> + Send + 'static>>>>>,
    console_in: Arc<Mutex<Option<UnboundedSender<Vec<u8>>>>>,
    proxy_out: Arc<RwLock<Vec<UnboundedSender<ConsoleData>>>>,
    proxy_in: Arc<Mutex<Option<broadcast::Sender<ConsoleData>>>>
}

impl ConsoleInterface {
    pub async fn spawn(&mut self, _state: Arc<ArcSwap<AppState>>) -> Result<(), Box<dyn Error + Send + Sync>>{
        loop {
            if matches!(*self.active_event.borrow(), ConsoleEvent::Starting){
                break;
            } else {
                let _ = self.active_event.subscribe().changed().await;
            }
        }
        let Some(ref mut console_out) = *self.console_out.lock().await else {
            return Err("no console out".into())
        };

        let (proxy_in_tx, mut proxy_in_rx) = broadcast::channel::<ConsoleData>(32);

        *self.proxy_in.lock().await = Some(proxy_in_tx);
        *self.proxy_out.write().await = Vec::new();

        let _ = self.active_event.send_replace(ConsoleEvent::Started);
        let close_task_event = self.close_task_event.clone();

        loop {
            tokio::select! {
                console_data_res = console_out.next() => {
                    if let Some(console_data) = console_data_res {
                        let proxy_out = self.proxy_out.read().await;
                        for tx in &*proxy_out {
                            let _ = tx.send(console_data.clone());
                        }
                    } else {
                        break;
                    }
                },
                Ok(message) = proxy_in_rx.recv(), if self.console_in.lock().await.is_some()  => {
                    let _ = self.console_in.lock().await.as_ref().unwrap().send(serde_json::to_vec(&message).unwrap());
                }
                _ = close_task_event.notified() => {
                    println!("breaking console");
                    break;
                }
            }
        }
        let _ = self.active_event.send(ConsoleEvent::None);
        Err("Console disconnected".into())
    }
    pub async fn stdin(&self) -> Option<broadcast::Sender<ConsoleData>> {
        self.proxy_in.lock().await.clone()
    }
    pub async fn stdout(&mut self) -> Option<UnboundedReceiver<ConsoleData>> {
        let (proxy_out_tx, proxy_out_rx) = mpsc::unbounded_channel();
        self.proxy_out.write().await.push(proxy_out_tx);
        if matches!(*self.active_event.borrow(), ConsoleEvent::Started) {
            Some(proxy_out_rx)
        } else {
            None
        }
    }
    pub fn is_blocked(&self) -> bool {
        if self.console_out.try_lock().is_err() {
            true
        } else if self.console_in.try_lock().is_err(){
            true
        } else if self.proxy_in.try_lock().is_err(){
            true
        } else if self.proxy_out.try_write().is_err(){
            true
        } else {
            false
        }
    }
    pub fn active(&self) -> bool {
        if matches!(*self.active_event.borrow(), ConsoleEvent::Started){
            true
        } else {
            false
        }
    }
    pub async fn closed(&self) {
        self.close_task_event.notified().await;
    }
    pub fn close(&self) {
        self.close_task_event.notify_waiters();
    }
    pub async fn activate(&self){
        loop {
            if !matches!(*self.active_event.borrow(), ConsoleEvent::Started){
                let _ = self.active_event.subscribe().changed().await;
            } else {
                break;
            }
        }
    }
}

impl StreamTransportable for StartServerRequest {
    type Output = ();
    async fn stream_transport(
        &mut self,
        arc_state: Arc<ArcSwap<AppState>>,
    ) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {


        let state = arc_state.load();
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        let bytes = match convert_into_request(&MessagePayload {
            r#type: "command".to_string(),
            message: "start_server".to_string(),
            authcode: "".to_string(),
        }) {
            Ok(bytes) => bytes,
            Err(e) => {
                return Err(format!("failed to build request: {:?}", e).into());
            }
        };

        let priority = *connection_handler.current_active_priority.lock().await;
        if priority > 0 {
            return Err("high priority task is occuring and cant be interfered with".into());
        }

        if connection_handler.proxy_tx.is_none() {
            return Err("no stream".into());
        }
        let proxy_tx = connection_handler.proxy_tx.clone().unwrap();

        if let Err(e) = proxy_tx.send(bytes) {
            println!("error sending to proxy in start request");
        } 
        drop(state);

        let (tx, proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();

        let share_tx_guard = connection_handler.share_tx.clone();
        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);

        let console_task = ConsoleTask {
            share_tx_guard: share_tx_guard.clone(),
            input: proxy_rx,
        };

        let stream = stream::unfold(console_task, move |mut console_task| {
            async move {
                loop {
                    match console_task.input.recv().await {
                        Some(bytes) => {
                            match serde_json::from_slice::<ConsoleData>(&bytes) {
                                Ok(value) => {
                                    return Some((value, console_task));
                                }
                                Err(_) => {}
                            }
                        }
                        None => {
                            let mut share_tx = console_task.share_tx_guard.lock().await;
                            let _ = share_tx.remove(&index);
                            return None;
                        }
                    }
                }
            }
        });

        *self.interface.console_out.lock().await = Some(stream.boxed());
        *self.interface.console_in.lock().await = Some(proxy_tx.clone());

        let _ = self.interface.active_event.send_replace(ConsoleEvent::Starting);

        Ok(())
    }
}

impl NodeTransportable for StopServerRequest {
    type Output = ();
    async fn node_transport(&self, state: &AppState) -> Result<(), Box<dyn Error + Send + Sync>> {

        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        let msg = serde_json::to_vec(&MessagePayload {
            r#type: "command".to_string(),
            message: "stop_server".to_string(),
            authcode: "".to_string(),
        });
        if let Err(_) = msg {
            return Err("Failed to serialize".into());
        };
        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(msg.unwrap());
        Ok(())
    }
}
impl StreamTransportable for ConnectServerRequest {
    type Output = ();

    async fn stream_transport(
        &mut self,
        arc_state: Arc<ArcSwap<AppState>>,
    ) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let state = arc_state.load();
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };


        let bytes = convert_into_request(&MessagePayload {
            r#type: "command".to_string(),
            message: "connect_server".to_string(),
            authcode: "".to_string(),
        }).unwrap();

        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let proxy_tx = connection_handler.proxy_tx.clone().unwrap();
        let _ = proxy_tx.send(bytes);
        drop(state);
        
         let (tx, proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let share_tx_guard = connection_handler.share_tx.clone();
        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);
        
        let console_task = ConsoleTask {
            share_tx_guard: share_tx_guard.clone(),
            input: proxy_rx,
        };

        let stream = stream::unfold(console_task, move |mut console_task| {
            async move {
                loop {
                    match console_task.input.recv().await {
                        Some(bytes) => {
                            if let Ok(value) = serde_json::from_slice::<ConsoleData>(&bytes) {
                                return Some((value, console_task));
                            }
                        }
                        None => {
                            let mut share_tx = console_task.share_tx_guard.lock().await;
                            share_tx.remove(&index);
                            return None;
                        }
                    }
                }
            }
        });

        *self.interface.console_out.lock().await = Some(stream.boxed());
        *self.interface.console_in.lock().await = Some(proxy_tx.clone());
        let _ = self.interface.active_event.send_replace(ConsoleEvent::Starting);
        Ok(())
    }
}

impl NodeTransportable for MigrateRequest {
    type Output = ();
    async fn node_transport(&self, state: &AppState) -> Result<(), Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        match serde_json::to_vec(&self.common) {
            Ok(bytes) => {
                if connection_handler.proxy_tx.is_none(){
                    return Err("no stream".into());
                }
                if let Err(err) = connection_handler.proxy_tx.clone().unwrap().send(bytes) {
                    eprintln!("Failed to send request over broadcast: {}", err);
                }
            }
            Err(err) => eprintln!("Failed to serialize request: {}", err),
        }

        Ok(())
    }
}

impl NodeTransportable for SetServerRequest {
    type Output = ();
    async fn node_transport(&self, state: &AppState) -> Result<(), Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };
        if *connection_handler.current_active_priority.lock().await > 0 {
            // if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        let bytes = convert_into_request(&self).unwrap();

        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        connection_handler.proxy_tx.clone().unwrap().send(bytes).map_err(|_| "proxy channel closed")?;
        Ok(())
    }
}
// NodeTransportable

impl NodeTransportable for ServerDataRequest {
    type Output = ();
    async fn node_transport(&self, state: &AppState) -> Result<(), Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        let msg = MessagePayload {
            r#type: "command".to_string(),
            message: "server_data".to_string(),
            authcode: "0".to_string(),
        };

        let bytes = convert_into_request(&msg).unwrap();

        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);

        Ok(())
    }
}


impl NodeTransportable for FilterRequest {
    type Output = ();
    async fn node_transport(&self, state: &AppState) -> Result<(), Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        let filter_request = MessagePayloadWithMetadata {
            r#type: "command".to_string(),
            message: "set_filter".to_string(),
            metadata: MetadataTypes::Filter(self.filter.clone()),
            authcode: "0".to_string(),
        };
        let _ = connection_handler
            .proxy_tx
            .clone()
            .unwrap()
            .send(serde_json::to_vec(&filter_request).unwrap());

        Ok(())
    }
}

// }

impl NodeTransportable for Ping {
    type Output = ();
    async fn node_transport(&self, state: &AppState) -> Result<(), Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        let ping = SimpleMessage {
            message: "ping".to_string(),
        };
        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }

        let _ = connection_handler
            .proxy_tx
            .clone()
            .unwrap()
            .send(serde_json::to_vec(&ping).unwrap());
        Ok(())
    }
}

impl NodeTransportable for IntegrationKeyRequest {
    type Output = ();
    async fn node_transport(&self, state: &AppState) -> Result<(), Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        match serde_json::to_vec(&self.key) {
            Ok(bytes) => {
                if connection_handler.proxy_tx.is_none(){
                    return Err("no stream".into());
                }
                
                // Tells the remote server to enable RCON
                //if let Some(internal_tx) = &state.internal_tx {
                if let Err(err) = connection_handler.proxy_tx.clone().unwrap().send(bytes) {
                    eprintln!("Failed to send to TCP stream: {}", err);
                }
                //}
            }
            Err(err) => eprintln!("Failed to serialize request: {}", err),
        }

        Ok(())
    }
}

// #[derive(Deserialize, Serialize, Clone)]
// pub struct ServerStateRequest {
//     #[serde(flatten)]
//     pub common: IncomingMessage,
//     pub state_action: StateActionType
// }

impl NodeTransportable for ServerStateRequest {
    type Output = ServerStatusInfo;
    async fn node_transport(&self, state: &AppState) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {

        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        let priority = *connection_handler.current_active_priority.lock().await;
        if priority > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        let bytes = convert_into_request(&json!({
            "type": "command".to_string(),
            "message": "server_state".to_string(),
            "authcode": "0".to_string(),
            // "state_action": &StateActionType::Immediate,
        }))
        .unwrap();

        if connection_handler.proxy_tx.is_none() {
            return Err("no stream".into());
        }
        if let Err(e) = connection_handler.proxy_tx.clone().unwrap().send(bytes) {
            println!("error sending to proxy for server state request");
        }

        let (tx, mut proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let share_tx_guard = connection_handler.share_tx.clone();
        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);

        let timeout = sleep(Duration::from_secs(20));
        tokio::pin!(timeout);

        loop {
            tokio::select! {
                response = proxy_rx.recv() => {
                    if let Some(bytes) = response {
                        match parse_success::<ServerStatusInfo, CommonError>(&bytes) {
                            Ok(status) => {
                                return Ok(status)
                            },
                            Err(_) => {},
                        }
                    } else {
                        break;
                    }
                }
                _ = &mut timeout, if self.timeout => {
                    break;
                }
            }
        }

        let mut share_tx = share_tx_guard.lock().await;
        share_tx.remove(&index);

        Err("Could not get the response".into())
    }
}

impl StreamTransportable for ServerStateRequest {
    type Output = watch::Receiver<ServerStatusInfo>;

    async fn stream_transport(
        &mut self,
        arc_state: Arc<ArcSwap<AppState>>,
    ) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let state = arc_state.load();

        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }
        drop(state);

        let state = arc_state.load();
        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }

        let bytes = convert_into_request(&json!({
            "type": "command".to_string(),
            "message": "server_state_updates".to_string(),
            "authcode": "0".to_string(),
            // "state_action": &StateActionType::OnUpdate,
        }))
        .unwrap();

        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);
        let (tx, mut proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let share_tx_guard = connection_handler.share_tx.clone();
        drop(state);
        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);

        let (watch_tx, watch_rx) = watch::channel(ServerStatusInfo::default());
        tokio::spawn(async move {
            while let Some(bytes) = proxy_rx.recv().await {
                match parse_success::<ServerStatusInfo, CommonError>(&bytes){
                    Ok(status_info) => {
                        let _ = watch_tx.send(status_info);
                    },
                    Err(_) => {},
                }
            }
            let mut share_tx = share_tx_guard.lock().await;
            share_tx.remove(&index);
        });
        

        Ok(watch_rx)
    }
}



struct PriorityGuard {
    priority: Arc<tokio::sync::Mutex<usize>>,
}

impl Drop for PriorityGuard {
    fn drop(&mut self) {
        println!("resetting priority");
        if let Ok(mut p) = self.priority.try_lock() {
            *p = 0;
        } else {
            let priority = self.priority.clone();
            tokio::spawn(async move {
                *priority.lock().await = 0;
            });
        }
        println!("reset priority");
    }
}

struct BytesFilterMethodGuard {
    bytes_filter_method: Arc<tokio::sync::Mutex<BytesFilterMethod>>,
}

impl Drop for BytesFilterMethodGuard {
    fn drop(&mut self) {
        if let Ok(mut p) = self.bytes_filter_method.try_lock() {
            *p = BytesFilterMethod::Line;
        } else {
            let priority = self.bytes_filter_method.clone();
            tokio::spawn(async move {
                *priority.lock().await = BytesFilterMethod::Line;
            });
        }
    }
}

impl FileUploadRequest {
    pub fn new(file: general_networked_filesystem::wrapper::FileRequest) -> FileUploadRequest {
        FileUploadRequest {
            file
        }
    }
}

impl StreamTransportable for FileUploadRequest {
    type Output = (flume::Receiver<Vec<u8>>, Arc<CancellationToken>);
    async fn stream_transport(
        &mut self,
        arc_state: Arc<ArcSwap<AppState>>,
    ) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let state = arc_state.load();

        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };

        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if connection_handler.proxy_tx.is_none() {
            return Err("no stream".into());
        }

        let (tx, mut proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let share_tx_guard = connection_handler.share_tx.clone();
        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);
        let (flume_tx, flume_rx) = flume::bounded(32);
        
        let task_end = Arc::new(CancellationToken::new());

        let file_stream = self.file.stream.clone();
        let inner_task_end = task_end.clone();
        tokio::spawn(async move {
            let priority_handle = connection_handler.current_active_priority.clone();
            *priority_handle.lock().await = 1;

            drop(state);
            let _guard = PriorityGuard { priority: priority_handle };

            loop {
                tokio::select! {
                    biased;
                    Some(bytes) = proxy_rx.recv() => {
                        if let Err(_) = flume_tx.send_async(bytes).await {
                            break;
                        }
                    }
                    Ok(bytes) = file_stream.recv_async() => {
                        let tx = {
                            connection_handler.proxy_tx.clone()
                        };
                        let Some(tx) = tx else {
                            break;
                        };
                        if let Err(e) = tx.send(bytes) {
                            break;
                        }
                    },
                    _ = inner_task_end.cancelled() => {
                        break;
                    }
                }
            }
            
        });

        Ok((flume_rx, task_end))
    }
}

impl StreamTransportable for FileDownloadRequest {
    // type Output = BoxStream<'static, Result<Vec<u8>, std::io::Error>>;
    type Output = flume::Receiver<Vec<u8>>;
    async fn stream_transport(
        &mut self,
        arc_state: Arc<ArcSwap<AppState>>,
    ) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let state = arc_state.load();
        
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };

        if connection_handler.proxy_tx.is_none() {
            return Err("no stream".into());
        }
        let byte_filter_method_handle = connection_handler.byte_filter_method.clone();
        let priority_handle = connection_handler.current_active_priority.clone();
        *byte_filter_method_handle.lock().await = BytesFilterMethod::All;
        *priority_handle.lock().await = 1;
        drop(state);

        let inner_task_end = self.task_end.clone();
        tokio::spawn(async move {
            let _bytes_filter_method_guard = BytesFilterMethodGuard { bytes_filter_method: byte_filter_method_handle };
            let _priority_guard = PriorityGuard { priority: priority_handle };
            inner_task_end.cancelled().await;
        });

        let stream = self.file.stream.clone();
        let inner_arc_state = arc_state.clone();
        tokio::spawn(async move {
            while let Ok(bytes) = stream.recv_async().await {
                let tx = {
                    let state = inner_arc_state.load();
                    let Some(ref current_node) = state.current_node else {
                        break;
                    };
                    let connection = current_node.connection.clone();
                    let Some(ref connection_handler) =  connection else {
                        break;
                    };

                    connection_handler.proxy_tx.clone()
                };
                if let Some(tx) = tx {
                    if let Err(e) = tx.send(bytes){
                        println!("{:#?}", e);
                    }
                } else {
                    break;
                }
            }
        });

        let state = arc_state.load();
        let (tx, mut proxy_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let share_tx_guard = connection_handler.share_tx.clone();
        let mut share_tx = share_tx_guard.lock().await;
        let index = share_tx.len();
        share_tx.insert(index, tx);
        drop(share_tx);
        let (flume_tx, flume_rx) = flume::bounded(32);
        tokio::spawn(async move {
            while let Some(bytes) = proxy_rx.recv().await {
                let _ = flume_tx.send_async(bytes).await;
            }
        });
        Ok(flume_rx)
    }
}

impl FileDownloadRequest {
    pub fn new(file: general_networked_filesystem::wrapper::FileRequest, task_end: Arc<CancellationToken>) -> FileDownloadRequest {
        FileDownloadRequest {
            file,
            task_end
        }
    }
}

impl NodeTransportable for FileOperation {
    type Output = ();

    async fn node_transport(&self, state: &AppState) -> Result<Self::Output, Box<dyn Error + Send + Sync>> {
        let Some(ref current_node) = state.current_node else {
            return Err("No current node".into());
        };
        let connection = current_node.connection.clone();
        let Some(connection_handler) =  connection else {
            return Err("No connection working".into());
        };
        if *connection_handler.current_active_priority.lock().await > 0 {
            return Err("high priority task is occuring and cant be interfered with".into())
        }

        let bytes = convert_into_request(&self).unwrap();

        if connection_handler.proxy_tx.is_none(){
            return Err("no stream".into());
        }
        let _ = connection_handler.proxy_tx.clone().unwrap().send(bytes);
        Ok(())
    }
}

#[derive(Debug)]
enum CommonError {
    None
}

impl TryFrom<String> for CommonError {
    type Error = ();
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Ok(CommonError::None)
    }
}

impl Display for CommonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let _ = f.write_str("got an error");
        Ok(())
    }
}
impl Error for CommonError {
    
}

enum ResponseError<E: Error>{
    Serde(serde_json::Error),
    Other(E),
    Any(Box<dyn Error>),
    NotCorrectResponse
}

fn parse_success<S: DeserializeOwned, E: Error + TryFrom<String>>(bytes: &[u8]) -> Result<S, ResponseError<E>> {
    if let Ok(ok_response) = serde_json::from_slice::<OkResponse>(&bytes) {
        if let Ok(response) = serde_json::from_value::<S>(ok_response.Ok) {
            return Ok(response)
        } else {
            return Err(ResponseError::Any("Could not parse as specific Ok varient".into()))
        }
    } else {
        return Err(ResponseError::Any("Could not parse as anything".into()))
    }
}