//! The Jupyter wire to one kernel: its five sockets, the requests the host sends and the raw
//! messages it receives. Messages come back as the JSON the kernel sent, so an `output` event
//! carries a kernel's content exactly as it was written.

use std::collections::HashSet;
use std::fmt::Write;
use std::time::Duration;

use jupyter_protocol::{
    ConnectionInfo, ExecuteRequest, InterruptRequest, JupyterMessage, KernelInfoRequest,
};
use jupyter_zmq_client::{
    ClientControlConnection, ClientHeartbeatConnection, ClientIoPubConnection, Connection,
    RawMessage, create_client_control_connection, create_client_heartbeat_connection,
    create_client_iopub_connection, create_client_shell_connection_with_identity,
    peer_identity_for_session,
};
use serde_json::Value;
use skyde_core::error::{Error, Result};
use tokio::sync::{Mutex, mpsc};
use tokio::task::JoinHandle;
use zeromq::SocketRecv;

/// How long a heartbeat may take to be answered.
const HEARTBEAT_WAIT: Duration = Duration::from_secs(3);

/// One message the kernel sent: its type, the request it answers and its content.
#[derive(Debug, Clone)]
pub struct Raw {
    /// The Jupyter message type (`stream`, `execute_reply`, `comm_msg`...).
    pub msg_type: String,
    /// The `msg_id` of the request it answers, when it answers one.
    pub parent: Option<String>,
    /// The message content.
    pub content: Value,
    /// The binary buffers after the four JSON parts (a comm's array bytes).
    pub buffers: Vec<Vec<u8>>,
}

impl Raw {
    /// The message in a received frame set; `None` when a part is not JSON.
    fn parse(raw: &RawMessage) -> Option<Self> {
        let header: Value = serde_json::from_slice(raw.jparts.first()?).ok()?;
        let parent: Value = serde_json::from_slice(raw.jparts.get(1)?).ok()?;
        Some(Self {
            msg_type: header["msg_type"].as_str()?.to_owned(),
            parent: parent["msg_id"].as_str().map(str::to_owned),
            content: serde_json::from_slice(raw.jparts.get(3)?).ok()?,
            buffers: raw
                .jparts
                .iter()
                .skip(4)
                .map(|part| part.to_vec())
                .collect(),
        })
    }
}

/// What a kernel link delivers to the session.
#[derive(Debug)]
pub enum Incoming {
    /// A message of the iopub channel (outputs, statuses, comms).
    IoPub(Raw),
    /// A reply of the shell channel.
    Shell(Raw),
    /// A channel failed: the kernel can no longer be followed.
    Failed(String),
}

/// A message of `connection`, parsed; a frame that is not a valid message is skipped.
async fn next_raw<S: SocketRecv>(connection: &mut Connection<S>) -> Result<Raw> {
    loop {
        let frames = connection
            .socket
            .recv()
            .await
            .map_err(|error| Error::transport(error.to_string()))?;
        if let Some(raw) = RawMessage::from_multipart(frames, &connection.mac)
            .ok()
            .and_then(|raw| Raw::parse(&raw))
        {
            return Ok(raw);
        }
    }
}

fn wire_error(error: &impl std::fmt::Display) -> Error {
    Error::transport(format!("kernel connection: {error}"))
}

/// The sockets of a kernel, connected but not yet followed.
pub struct Sockets {
    shell: Connection<zeromq::DealerSocket>,
    iopub: ClientIoPubConnection,
    control: ClientControlConnection,
    heartbeat: ClientHeartbeatConnection,
}

impl Sockets {
    /// Connect to the kernel described by `info` (its ports as this Mac reaches them).
    ///
    /// # Errors
    /// A socket could not connect.
    pub async fn connect(info: &ConnectionInfo) -> Result<Self> {
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(std::io::Error::other)?;
        let session = id.iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        let identity = peer_identity_for_session(&session).map_err(|e| wire_error(&e))?;
        Ok(Self {
            iopub: create_client_iopub_connection(info, "", &session)
                .await
                .map_err(|e| wire_error(&e))?,
            shell: create_client_shell_connection_with_identity(info, &session, identity)
                .await
                .map_err(|e| wire_error(&e))?,
            control: create_client_control_connection(info, &session)
                .await
                .map_err(|e| wire_error(&e))?,
            heartbeat: create_client_heartbeat_connection(info)
                .await
                .map_err(|e| wire_error(&e))?,
        })
    }

    /// Ask the new kernel for its info until it answers on shell and shows its `idle` on iopub:
    /// that status proves our subscription is live, so no early output is lost. (The heartbeat
    /// is not used: it is not beating yet in a slow or loaded start.) `running` tells whether
    /// the kernel's process still exists.
    ///
    /// # Errors
    /// The kernel did not answer within `timeout`, or its process ended.
    pub async fn wait_ready<F, Fut>(&mut self, timeout: Duration, running: F) -> Result<()>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = bool> + Send,
    {
        let end = tokio::time::Instant::now() + timeout;
        let mut sent = HashSet::new();
        let mut replied = false;
        loop {
            let request: JupyterMessage = KernelInfoRequest {}.into();
            sent.insert(request.header.msg_id.clone());
            self.shell.send(request).await.map_err(|e| wire_error(&e))?;
            if let Ok(Ok(_)) =
                tokio::time::timeout(Duration::from_secs(1), next_raw(&mut self.shell)).await
            {
                replied = true;
            }
            if replied {
                while let Ok(Ok(message)) =
                    tokio::time::timeout(Duration::from_millis(500), next_raw(&mut self.iopub))
                        .await
                {
                    let ours = message.parent.is_some_and(|id| sent.contains(&id));
                    if ours && message.msg_type == "status" {
                        return Ok(());
                    }
                }
            }
            if tokio::time::Instant::now() > end {
                return Err(Error::transport(format!(
                    "the kernel did not answer within {} s",
                    timeout.as_secs()
                )));
            }
            if !running().await {
                return Err(Error::transport("the kernel exited while starting"));
            }
        }
    }

    /// Start following the kernel: its iopub and shell messages go to `incoming`.
    #[must_use]
    pub fn follow(self, incoming: mpsc::UnboundedSender<Incoming>) -> KernelLink {
        let (shell_send, mut shell_recv) = self.shell.split();
        let mut iopub = self.iopub;
        let (tx_io, tx_shell) = (incoming.clone(), incoming);
        let io_pump = tokio::spawn(async move {
            loop {
                match next_raw(&mut iopub).await {
                    Ok(raw) => {
                        let _ = tx_io.send(Incoming::IoPub(raw));
                    }
                    Err(error) => {
                        let _ = tx_io.send(Incoming::Failed(error.to_string()));
                        return;
                    }
                }
            }
        });
        let shell_pump = tokio::spawn(async move {
            loop {
                match next_raw(&mut shell_recv).await {
                    Ok(raw) => {
                        let _ = tx_shell.send(Incoming::Shell(raw));
                    }
                    Err(error) => {
                        let _ = tx_shell.send(Incoming::Failed(error.to_string()));
                        return;
                    }
                }
            }
        });
        KernelLink {
            shell: Mutex::new(shell_send),
            control: Mutex::new(self.control),
            heartbeat: Mutex::new(self.heartbeat),
            pumps: vec![io_pump, shell_pump],
        }
    }
}

/// A followed kernel: requests go out, its messages come to the session's channel.
pub struct KernelLink {
    shell: Mutex<Connection<zeromq::DealerSendHalf>>,
    control: Mutex<ClientControlConnection>,
    heartbeat: Mutex<ClientHeartbeatConnection>,
    pumps: Vec<JoinHandle<()>>,
}

impl KernelLink {
    /// Send `code` as an `execute_request` (no stdin); its `msg_id`. `silent` leaves no history
    /// and no output; the `expression` (`name`, source) is evaluated by the kernel after the code
    /// and comes back in the reply. `on_id` gets the id before the request leaves.
    ///
    /// # Errors
    /// The request could not be sent.
    pub async fn execute(
        &self,
        code: &str,
        silent: bool,
        expression: Option<(&str, &str)>,
        on_id: impl FnOnce(&str),
    ) -> Result<String> {
        let request: JupyterMessage = ExecuteRequest {
            code: code.to_owned(),
            silent,
            store_history: !silent,
            user_expressions: expression
                .map(|(name, source)| [(name.to_owned(), source.to_owned())].into()),
            allow_stdin: false,
            stop_on_error: true,
        }
        .into();
        let msg_id = request.header.msg_id.clone();
        // known before the kernel can answer, so no early output finds no cell
        on_id(&msg_id);
        self.shell
            .lock()
            .await
            .send(request)
            .await
            .map_err(|e| wire_error(&e))?;
        Ok(msg_id)
    }

    /// Send an `interrupt_request` on the control channel.
    ///
    /// # Errors
    /// The request could not be sent.
    pub async fn interrupt(&self) -> Result<()> {
        let request = JupyterMessage::new(InterruptRequest {}, None);
        self.control
            .lock()
            .await
            .send(request)
            .await
            .map_err(|e| wire_error(&e))
    }

    /// Whether the kernel answers a heartbeat.
    pub async fn alive(&self) -> bool {
        let beat = async { self.heartbeat.lock().await.single_heartbeat().await };
        matches!(tokio::time::timeout(HEARTBEAT_WAIT, beat).await, Ok(Ok(())))
    }
}

impl Drop for KernelLink {
    fn drop(&mut self) {
        for pump in &self.pumps {
            pump.abort();
        }
    }
}
