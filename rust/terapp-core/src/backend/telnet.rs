use crate::backend::{BackendError, VmBackend, VmState};
use crate::config::{BackendKind, VmProfile};
use crate::remote::RemoteHostProfile;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc as tokio_mpsc;

pub const IAC: u8 = 255;
pub const DONT: u8 = 254;
pub const DO: u8 = 253;
pub const WONT: u8 = 252;
pub const WILL: u8 = 251;
pub const SB: u8 = 250;
pub const SE: u8 = 240;

pub const OPT_ECHO: u8 = 1;
pub const OPT_SGA: u8 = 3;
pub const OPT_TTYPE: u8 = 24;
pub const OPT_NAWS: u8 = 31;

const TTYPE_SEND: u8 = 1;
const TTYPE_IS: u8 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseState {
    Normal,
    Iac,
    Will,
    Wont,
    Do,
    Dont,
    SubnegStart,
    SubnegData,
    SubnegIac,
}

pub struct TelnetParser {
    state: ParseState,
    subneg_opt: u8,
    subneg_buf: Vec<u8>,
    pub naws_enabled: bool,
    pub server_sga: bool,
    pub cols: u16,
    pub rows: u16,
}

impl TelnetParser {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            state: ParseState::Normal,
            subneg_opt: 0,
            subneg_buf: Vec::new(),
            naws_enabled: false,
            server_sga: false,
            cols: cols.clamp(1, u16::MAX as usize) as u16,
            rows: rows.clamp(1, u16::MAX as usize) as u16,
        }
    }

    pub fn encode_naws(cols: u16, rows: u16) -> Vec<u8> {
        let mut out = Vec::with_capacity(12);
        out.extend_from_slice(&[IAC, SB, OPT_NAWS]);
        for b in cols.to_be_bytes().into_iter().chain(rows.to_be_bytes()) {
            out.push(b);
            if b == IAC {
                out.push(IAC);
            }
        }
        out.extend_from_slice(&[IAC, SE]);
        out
    }

    pub fn encode_outgoing(&self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len() + 4);
        let mut prev = 0u8;
        for &b in input {
            if b == IAC {
                out.push(IAC);
                out.push(IAC);
            } else if !self.server_sga && b == b'\r' {
                out.push(b'\r');
                out.push(b'\n');
            } else if !self.server_sga && b == b'\n' && prev != b'\r' {
                out.push(b'\r');
                out.push(b'\n');
            } else {
                out.push(b);
            }
            prev = b;
        }
        out
    }

    pub fn feed(&mut self, incoming: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut display = Vec::with_capacity(incoming.len());
        let mut replies = Vec::new();

        for &b in incoming {
            match self.state {
                ParseState::Normal => {
                    if b == IAC {
                        self.state = ParseState::Iac;
                    } else {
                        display.push(b);
                    }
                }
                ParseState::Iac => match b {
                    IAC => {
                        display.push(IAC);
                        self.state = ParseState::Normal;
                    }
                    WILL => self.state = ParseState::Will,
                    WONT => self.state = ParseState::Wont,
                    DO => self.state = ParseState::Do,
                    DONT => self.state = ParseState::Dont,
                    SB => {
                        self.subneg_buf.clear();
                        self.state = ParseState::SubnegStart;
                    }
                    _ => {
                        self.state = ParseState::Normal;
                    }
                },
                ParseState::Will => {
                    match b {
                        OPT_ECHO => {
                            replies.extend_from_slice(&[IAC, DO, OPT_ECHO]);
                        }
                        OPT_SGA => {
                            self.server_sga = true;
                            replies.extend_from_slice(&[IAC, DO, OPT_SGA]);
                        }
                        opt => {
                            replies.extend_from_slice(&[IAC, DONT, opt]);
                        }
                    }
                    self.state = ParseState::Normal;
                }
                ParseState::Wont => {
                    if b == OPT_SGA {
                        self.server_sga = false;
                    }
                    replies.extend_from_slice(&[IAC, DONT, b]);
                    self.state = ParseState::Normal;
                }
                ParseState::Do => {
                    match b {
                        OPT_NAWS => {
                            self.naws_enabled = true;
                            replies.extend_from_slice(&[IAC, WILL, OPT_NAWS]);
                            replies.extend_from_slice(&Self::encode_naws(self.cols, self.rows));
                        }
                        OPT_TTYPE => {
                            replies.extend_from_slice(&[IAC, WILL, OPT_TTYPE]);
                        }
                        OPT_SGA => {
                            replies.extend_from_slice(&[IAC, WILL, OPT_SGA]);
                        }
                        opt => {
                            replies.extend_from_slice(&[IAC, WONT, opt]);
                        }
                    }
                    self.state = ParseState::Normal;
                }
                ParseState::Dont => {
                    if b == OPT_NAWS {
                        self.naws_enabled = false;
                    }
                    replies.extend_from_slice(&[IAC, WONT, b]);
                    self.state = ParseState::Normal;
                }
                ParseState::SubnegStart => {
                    self.subneg_opt = b;
                    self.subneg_buf.clear();
                    self.state = ParseState::SubnegData;
                }
                ParseState::SubnegData => {
                    if b == IAC {
                        self.state = ParseState::SubnegIac;
                    } else if self.subneg_buf.len() < 1024 {
                        self.subneg_buf.push(b);
                    }
                }
                ParseState::SubnegIac => {
                    if b == IAC {
                        if self.subneg_buf.len() < 1024 {
                            self.subneg_buf.push(IAC);
                        }
                        self.state = ParseState::SubnegData;
                    } else if b == SE {
                        if self.subneg_opt == OPT_TTYPE && self.subneg_buf.first() == Some(&TTYPE_SEND)
                        {
                            replies.extend_from_slice(&[IAC, SB, OPT_TTYPE, TTYPE_IS]);
                            replies.extend_from_slice(b"xterm-256color");
                            replies.extend_from_slice(&[IAC, SE]);
                        }
                        self.subneg_buf.clear();
                        self.state = ParseState::Normal;
                    } else {
                        self.state = ParseState::Normal;
                    }
                }
            }
        }

        (display, replies)
    }
}

enum TelnetCmd {
    Input(Vec<u8>),
    Resize(u16, u16),
    Disconnect,
}

pub struct TelnetBackend {
    cmd_tx: Option<tokio_mpsc::UnboundedSender<TelnetCmd>>,
    state: Arc<Mutex<VmState>>,
}

impl TelnetBackend {
    pub fn connect_session(
        tokio_rt: &tokio::runtime::Runtime,
        profile: &RemoteHostProfile,
        tx_out: Sender<Vec<u8>>,
        cols: usize,
        rows: usize,
    ) -> Result<Self, String> {
        let host = profile.host.clone();
        let port = if profile.port == 0 { 23 } else { profile.port };
        let stream = tokio_rt.block_on(async {
            match tokio::time::timeout(
                Duration::from_secs(15),
                TcpStream::connect((host.as_str(), port)),
            )
            .await
            {
                Ok(Ok(s)) => {
                    let _ = s.set_nodelay(true);
                    Ok(s)
                }
                Ok(Err(e)) => Err(format!("Koneksi Telnet ke {host}:{port} gagal: {e}")),
                Err(_) => Err(format!("Timeout koneksi Telnet ke {host}:{port} (15 detik).")),
            }
        })?;

        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<TelnetCmd>();
        let state = Arc::new(Mutex::new(VmState::Running));
        let state_bg = Arc::clone(&state);

        let _ = tx_out.send(
            format!("\x1b[33m[Telnet (PLAINTEXT) terhubung ke {host}:{port}]\x1b[0m\r\n")
                .into_bytes(),
        );

        tokio_rt.spawn(async move {
            let (mut reader, mut writer) = stream.into_split();
            let mut parser = TelnetParser::new(cols, rows);
            let mut buf = [0u8; 4096];

            loop {
                tokio::select! {
                    read_res = reader.read(&mut buf) => {
                        match read_res {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                let (display, replies) = parser.feed(&buf[..n]);
                                if !replies.is_empty() && writer.write_all(&replies).await.is_err() {
                                    break;
                                }
                                if !display.is_empty() && tx_out.send(display).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    cmd = cmd_rx.recv() => {
                        match cmd {
                            Some(TelnetCmd::Input(bytes)) => {
                                let encoded = parser.encode_outgoing(&bytes);
                                if writer.write_all(&encoded).await.is_err() {
                                    break;
                                }
                            }
                            Some(TelnetCmd::Resize(c, r)) => {
                                parser.cols = c.max(1);
                                parser.rows = r.max(1);
                                if parser.naws_enabled {
                                    let naws = TelnetParser::encode_naws(parser.cols, parser.rows);
                                    if writer.write_all(&naws).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            Some(TelnetCmd::Disconnect) | None => {
                                let _ = writer.shutdown().await;
                                break;
                            }
                        }
                    }
                }
            }
            if let Ok(mut st) = state_bg.lock() {
                *st = VmState::Stopped;
            }
            let _ = tx_out.send(b"\r\n\x1b[33m[Telnet terputus]\x1b[0m\r\n".to_vec());
        });

        Ok(Self {
            cmd_tx: Some(cmd_tx),
            state,
        })
    }
}

impl VmBackend for TelnetBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::RemoteTelnet
    }

    fn start(
        &mut self,
        _profile: &VmProfile,
        _tx_out: Sender<Vec<u8>>,
        _cols: usize,
        _rows: usize,
    ) -> Result<(), BackendError> {
        Ok(())
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        if let Some(tx) = self.cmd_tx.as_ref() {
            tx.send(TelnetCmd::Input(bytes.to_vec()))
                .map_err(|_| BackendError::Unavailable("Sesi Telnet sudah berakhir".into()))?;
        }
        Ok(())
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        if let Some(tx) = self.cmd_tx.as_ref() {
            let _ = tx.send(TelnetCmd::Resize(
                cols.clamp(1, u16::MAX as usize) as u16,
                rows.clamp(1, u16::MAX as usize) as u16,
            ));
        }
    }

    fn stop(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(TelnetCmd::Disconnect);
        }
        if let Ok(mut st) = self.state.lock() {
            *st = VmState::Stopped;
        }
    }

    fn state(&self) -> VmState {
        self.state
            .lock()
            .map(|s| s.clone())
            .unwrap_or(VmState::Stopped)
    }
}

impl Drop for TelnetBackend {
    fn drop(&mut self) {
        self.stop();
    }
}
