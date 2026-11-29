//! Flotilla's Content Provider: one connection to the local flotillad,
//! whose tables hold the whole fleet, replicas included. It reads the
//! listing (`GET /tables`) once, then watches each subject and facet table
//! the listing marks, on a thread of its own, and wakes the host whenever
//! something comes; the host takes what came with [`Provider::poll`], as
//! the patches [`Subjects`] gives.
//!
//! The listing is asked for again after a failure, waiting 1s and doubling
//! to 30s; each table's watch reconnects as binnacle's transport does.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use binnacle_described::{HostRequest, Listing};
use binnacle_described_http::{Endpoint, Event, Options, Transport};
use wheelhouse_core::MetadataPatch;

use crate::subjects::Subjects;
use crate::Wake;

const FIRST_WAIT: Duration = Duration::from_secs(1);
const MOST_WAIT: Duration = Duration::from_secs(30);

/// The local flotillad's socket, as Flotilla's own clients find it:
/// `FLOTILLA_DAEMON_SOCKET`, else `run/flotilla.sock` in its config
/// directory (`$FLOTILLA_ROOT/config`, else `$XDG_CONFIG_HOME/flotilla`,
/// else `~/.config/flotilla`). `None` without a home to find it in.
pub fn local_daemon_socket(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(socket) = env("FLOTILLA_DAEMON_SOCKET").filter(|s| !s.is_empty()) {
        return Some(socket.into());
    }
    let config = match (env("FLOTILLA_ROOT"), env("XDG_CONFIG_HOME"), env("HOME")) {
        (Some(root), _, _) => PathBuf::from(root).join("config"),
        (None, Some(config), _) => PathBuf::from(config).join("flotilla"),
        (None, None, Some(home)) => PathBuf::from(home).join(".config/flotilla"),
        (None, None, None) => return None,
    };
    Some(config.join("run/flotilla.sock"))
}

/// What the thread sends the host.
enum Incoming {
    Listed(Listing),
    /// An event of the watch numbered `number` of table `table`.
    Watch {
        table: usize,
        number: u64,
        event: Event,
    },
}

/// How a table's watch stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Watch {
    Open,
    /// Ended, or failing to open, and being opened again.
    Retrying,
    /// Refused, and not opened again.
    Failed,
}

/// The provider: its subjects, once listed, and the thread that reads them.
pub struct Provider {
    subjects: Option<Subjects>,
    watches: Vec<Watch>,
    /// The latest watch opened for each table, whose events alone count.
    opened: Vec<u64>,
    requests: Option<tokio::sync::mpsc::UnboundedSender<(usize, u64, HostRequest)>>,
    incoming: mpsc::Receiver<Incoming>,
    woken: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Provider {
    /// Connects to the flotillad at `endpoint`; `wake` is called from
    /// another thread whenever something comes.
    pub fn start(endpoint: Endpoint, wake: Wake) -> std::io::Result<Provider> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let (requests, mut asked) = tokio::sync::mpsc::unbounded_channel::<(usize, u64, HostRequest)>();
        let (send, incoming) = mpsc::channel();
        let woken = Arc::new(AtomicBool::new(false));
        let pending = woken.clone();
        let wake = Arc::new(wake);
        let send = move |incoming: Incoming| {
            if send.send(incoming).is_ok() && !pending.swap(true, Ordering::AcqRel) {
                wake();
            }
        };
        let thread = thread::Builder::new().name("wheelhouse-provider".into()).spawn(move || {
            let local = tokio::task::LocalSet::new();
            local.block_on(&runtime, async move {
                let send = std::rc::Rc::new(send);
                let listing = {
                    let (send, endpoint) = (send.clone(), endpoint.clone());
                    tokio::task::spawn_local(async move {
                        let mut wait = FIRST_WAIT;
                        loop {
                            if let Ok(listing) = listing(&endpoint).await {
                                send(Incoming::Listed(listing));
                                return;
                            }
                            tokio::time::sleep(wait).await;
                            wait = (wait * 2).min(MOST_WAIT);
                        }
                    })
                };
                let transport = Transport::new(Options::new(endpoint));
                let mut watching: Vec<Option<tokio::task::JoinHandle<()>>> = Vec::new();
                while let Some((table, number, request)) = asked.recv().await {
                    if watching.len() <= table {
                        watching.resize_with(table + 1, || None);
                    }
                    if let Some(old) = watching[table].take() {
                        old.abort();
                    }
                    let (transport, send) = (transport.clone(), send.clone());
                    watching[table] = Some(tokio::task::spawn_local(async move {
                        transport.watch(&request, |event| send(Incoming::Watch { table, number, event })).await;
                    }));
                }
                listing.abort();
            });
            runtime.shutdown_background();
        })?;
        Ok(Provider {
            subjects: None,
            watches: Vec::new(),
            opened: Vec::new(),
            requests: Some(requests),
            incoming,
            woken,
            thread: Some(thread),
        })
    }

    /// Takes what came since the host last looked, opens the watches it
    /// asks for, and returns the patches that bring the core up to date.
    pub fn poll(&mut self) -> Vec<MetadataPatch> {
        self.woken.store(false, Ordering::Release);
        while let Ok(incoming) = self.incoming.try_recv() {
            match incoming {
                Incoming::Listed(listing) => {
                    let subjects = Subjects::new(&listing);
                    let count = subjects.tables().count();
                    self.subjects = Some(subjects);
                    self.watches = vec![Watch::Open; count];
                    self.opened = vec![0; count];
                }
                Incoming::Watch { table, number, event } => {
                    let Some(subjects) = self.subjects.as_mut() else { continue };
                    if self.opened.get(table) != Some(&number) {
                        continue;
                    }
                    match event {
                        Event::Message(message) => {
                            self.watches[table] = Watch::Open;
                            subjects.receive(table, message);
                        }
                        Event::Ended => {
                            self.watches[table] = Watch::Retrying;
                            subjects.ended(table);
                        }
                        Event::Retrying { .. } => self.watches[table] = Watch::Retrying,
                        Event::Failed { .. } | Event::Unserved(_) => self.watches[table] = Watch::Failed,
                        _ => {}
                    }
                }
            }
        }
        let Some(subjects) = self.subjects.as_mut() else { return Vec::new() };
        for (table, request) in subjects.requests() {
            self.opened[table] += 1;
            if let Some(requests) = &self.requests {
                let _ = requests.send((table, self.opened[table], request));
            }
        }
        subjects.changes()
    }

    /// Every fact given so far, as patches, for a core that has none.
    pub fn snapshot(&self) -> Vec<MetadataPatch> {
        self.subjects.as_ref().map(Subjects::snapshot).unwrap_or_default()
    }

    /// The listing came and every table's watch is open.
    pub fn connected(&self) -> bool {
        self.subjects.is_some() && self.watches.iter().all(|w| *w == Watch::Open)
    }

    /// The server refused a listed table's watch, which isn't opened again
    /// until the provider starts again: what that table holds is missing,
    /// so the fleet the provider gives isn't complete.
    pub fn refused(&self) -> bool {
        self.watches.contains(&Watch::Failed)
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        // Closing the channel ends the thread's loop; the watches still
        // open, and a listing still connecting, are dropped with its
        // runtime, so the join waits for no request.
        self.requests.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The server's listing, `GET /tables`.
#[cfg(unix)]
async fn listing(endpoint: &Endpoint) -> Result<Listing, String> {
    use http_body_util::BodyExt;
    let Endpoint::Unix(path) = endpoint else {
        return Err("flotillad is reached on its Unix socket".into());
    };
    let stream = tokio::net::UnixStream::connect(path).await.map_err(|e| e.to_string())?;
    let (mut sender, connection) =
        hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(stream)).await.map_err(|e| e.to_string())?;
    let connection = tokio::task::spawn_local(connection);
    let request = hyper::Request::get("/tables")
        .header(hyper::header::HOST, "localhost")
        .header(hyper::header::ACCEPT, "application/json")
        .body(http_body_util::Empty::<hyper::body::Bytes>::new())
        .map_err(|e| e.to_string())?;
    let response = sender.send_request(request).await.map_err(|e| e.to_string())?;
    let status = response.status();
    let body = response.into_body().collect().await.map_err(|e| e.to_string())?.to_bytes();
    connection.abort();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    Listing::from_json_bytes(&body).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
async fn listing(_: &Endpoint) -> Result<Listing, String> {
    Err("flotillad is reached on its Unix socket".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_daemon_socket_is_found_as_flotilla_finds_it() {
        fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
            move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| OsString::from(v))
        }
        const ALL: [(&str, &str); 4] =
            [("FLOTILLA_DAEMON_SOCKET", "/s.sock"), ("FLOTILLA_ROOT", "/r"), ("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")];
        assert_eq!(local_daemon_socket(env(&ALL)), Some("/s.sock".into()));
        assert_eq!(local_daemon_socket(env(&ALL[1..])), Some("/r/config/run/flotilla.sock".into()));
        assert_eq!(local_daemon_socket(env(&ALL[2..])), Some("/x/flotilla/run/flotilla.sock".into()));
        assert_eq!(local_daemon_socket(env(&ALL[3..])), Some("/h/.config/flotilla/run/flotilla.sock".into()));
        assert_eq!(local_daemon_socket(env(&[])), None);
    }
}
