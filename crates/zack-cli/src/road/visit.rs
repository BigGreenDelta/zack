//! A visit on this computer: the server side of SSH for one visitor. Who it is was proven by the road
//! before the first byte arrived here, so this asks for no key and no password.
use super::host::{End, Host, Run, Said, Size, Start, Terminal, Work};
use russh::{
    Channel, ChannelId, ChannelMsg, ChannelOpenFailure, ChannelReadHalf, ChannelWriteHalf,
    keys::{Algorithm, PrivateKey},
    server::{self, Auth, Msg, Session},
};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    task::JoinSet,
};

/// How long a program that was left behind may keep the output of one that ended.
const QUIET: Duration = Duration::from_secs(1);
/// For tidying up before it is ended for sure.
const LEAVE: Duration = Duration::from_secs(2);
/// The same when the listener itself ends.
const TOLD: Duration = Duration::from_millis(500);
/// How many shells and ports one connection of `ssh` may have.
const MANY: usize = 64;

/// The settings of all visits. The key of this SSH server is new each time, because nobody checks it.
pub fn settings() -> Result<Arc<server::Config>, russh::Error> {
    let key = PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519);
    let key = key.map_err(russh::keys::Error::from)?;
    let mut settings = server::Config::default();
    settings.keys = vec![key];
    // The road tells when the visitor is gone.
    settings.inactivity_timeout = None;
    settings.max_channels = MANY;
    Ok(Arc::new(settings))
}

/// Everything that runs for this visitor.
type Works = Arc<Mutex<Vec<End>>>;
/// Hears all of it whenever more begins.
type Tell = Arc<dyn Fn(&[End]) + Send + Sync>;
struct Visitor {
    host: Arc<dyn Host>,
    works: Works,
    tell: Tell,
    /// Ends with the visitor.
    tasks: JoinSet<()>,
}
/// Serves one visitor until it is gone or `ended` comes. Then nothing that it started goes on. `false`:
/// `ended` came.
pub async fn serve(
    settings: Arc<server::Config>,
    host: Arc<dyn Host>,
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    ended: impl Future<Output = ()>,
    tell: Tell,
) -> bool {
    let works = Works::default();
    let visitor = Visitor {
        host,
        works: works.clone(),
        tell,
        tasks: JoinSet::new(),
    };
    let all = || std::mem::take(&mut *works.lock().unwrap_or_else(PoisonError::into_inner));
    /// Also when this future itself is dropped, because the listener ends.
    struct Rest<F: Fn() -> Vec<End>>(F);
    impl<F: Fn() -> Vec<End>> Drop for Rest<F> {
        fn drop(&mut self) {
            let all = self.0();
            if !all.is_empty() {
                // `zack hands` started what is in no session of ours, and ends it when it is told.
                all.iter().for_each(End::left);
                std::thread::sleep(TOLD);
                all.iter().for_each(End::now);
            }
        }
    }
    let rest = Rest(all);
    let served = async {
        if let Ok(session) = server::start_stream(settings, stream, visitor).await {
            let _ = session.1.await;
        }
    };
    let gone = tokio::select! {
        () = served => true,
        () = ended => false,
    };
    let works = (rest.0)();
    works.iter().for_each(End::left);
    if !gone {
        // Somebody took the right away.
        tokio::time::sleep(LEAVE).await;
        works.iter().for_each(End::now);
    }
    gone
}

impl server::Handler for Visitor {
    type Error = russh::Error;
    async fn auth_none(&mut self, _: &str) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
    }
    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        let (host, works) = (self.host.clone(), self.works.clone());
        let tell = self.tell.clone();
        self.tasks.spawn(session(channel, host, works, tell));
        Ok(())
    }
    /// `ssh -L`, only to this computer itself. Whoever has a shell here reaches the rest anyway, and
    /// this way nobody opens the network around it by accident.
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        let local = matches!(host, "localhost" | "127.0.0.1" | "::1");
        let Some(port) = u16::try_from(port).ok().filter(|_| local) else {
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        };
        let host = host.to_owned();
        self.tasks.spawn(async move {
            match TcpStream::connect((host, port)).await {
                Err(_) => reply.reject(ChannelOpenFailure::ConnectFailed).await,
                Ok(mut to) => {
                    reply.accept().await;
                    let mut from = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut from, &mut to).await;
                }
            }
        });
        Ok(())
    }
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(id)
    }
    async fn exec_request(
        &mut self,
        channel: ChannelId,
        _: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)
    }
    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        match name == "sftp" && self.host.files().is_some() {
            true => session.channel_success(channel),
            false => session.channel_failure(channel),
        }
    }
}

/// Language and looks of the other terminal. Everything else could change what runs here.
fn passes(name: &str) -> bool {
    name == "LANG" || name == "COLORTERM" || name.starts_with("LC_")
}
async fn session(mut channel: Channel<Msg>, host: Arc<dyn Host>, works: Works, began: Tell) {
    let mut what = Start::default();
    loop {
        match channel.wait().await {
            Some(ChannelMsg::RequestPty {
                term,
                col_width,
                row_height,
                ..
            }) => {
                what.terminal = Some(Terminal {
                    kind: term,
                    size: size(col_width, row_height),
                });
            }
            Some(ChannelMsg::SetEnv {
                variable_name: name,
                variable_value: value,
                ..
            }) if passes(&name) && what.env.len() < 32 => what.env.push((name, value)),
            Some(ChannelMsg::RequestShell { .. }) => break,
            Some(ChannelMsg::Exec { command, .. }) => {
                what.run = Some(Run::read(&String::from_utf8_lossy(&command)));
                break;
            }
            Some(ChannelMsg::RequestSubsystem { name, .. }) if name == "sftp" => {
                what.run = host.files().map(|program| Run::Words(vec![program]));
                break;
            }
            Some(ChannelMsg::Close) | None => return,
            Some(_) => {}
        }
    }
    let (read, write) = channel.split();
    let status = match host.start(what) {
        Ok(work) => {
            let Work {
                input,
                output,
                ended,
                resize,
                end,
            } = work;
            {
                let mut works = works.lock().unwrap_or_else(PoisonError::into_inner);
                works.push(end);
                began(&works);
            }
            let said = tell(output, ended, &write);
            tokio::pin!(said);
            tokio::select! {
                status = &mut said => status,
                () = listen(read, input, resize) => said.await,
            }
        }
        Err(e) => {
            let _ = write.extended_data_bytes(1, format!("zack: {e}\n")).await;
            126
        }
    };
    let _ = write.eof().await;
    let _ = write.exit_status(status).await;
    let _ = write.close().await;
}
/// Takes what the visitor types.
async fn listen(
    mut read: ChannelReadHalf,
    input: tokio::sync::mpsc::Sender<Vec<u8>>,
    resize: Box<dyn Fn(Size) + Send + Sync>,
) {
    let mut input = Some(input);
    while let Some(message) = read.wait().await {
        match message {
            ChannelMsg::Data { data } => {
                if let Some(to) = &input
                    && to.send(data.to_vec()).await.is_err()
                {
                    input = None;
                }
            }
            ChannelMsg::Eof => input = None,
            ChannelMsg::WindowChange {
                col_width,
                row_height,
                ..
            } => resize(size(col_width, row_height)),
            _ => {}
        }
    }
}
/// Passes on what the work says, until it ended and is quiet. Returns its status.
async fn tell(
    mut output: tokio::sync::mpsc::Receiver<Said>,
    mut ended: tokio::sync::oneshot::Receiver<u32>,
    write: &ChannelWriteHalf<Msg>,
) -> u32 {
    let (mut out, mut error) = (write.make_writer(), write.make_writer_ext(Some(1)));
    let mut status = None;
    loop {
        let said = tokio::select! {
            said = output.recv() => said,
            code = &mut ended, if status.is_none() => {
                status = Some(code.unwrap_or(1));
                continue;
            }
            () = tokio::time::sleep(QUIET), if status.is_some() => None,
        };
        let passed = match said {
            Some(Said::Out(part)) => out.write_all(&part).await,
            Some(Said::Error(part)) => error.write_all(&part).await,
            None => break,
        };
        if passed.is_err() {
            break;
        }
    }
    match status {
        Some(status) => status,
        // It closed its output and goes on.
        None => ended.await.unwrap_or(1),
    }
}
fn size(columns: u32, rows: u32) -> Size {
    let fits = |n: u32| u16::try_from(n.clamp(1, 1000)).unwrap_or(1000);
    Size {
        columns: fits(columns),
        rows: fits(rows),
    }
}
