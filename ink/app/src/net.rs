//! The network thread: asks Rado for the list, waits as `Backoff` says, sends the actions the UI asks for as they
//! come, and hands every outcome to the UI.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use ink_core::api::{self, Acted, Action, Fetched};
use ink_core::backoff::Backoff;
use ink_core::config::Config;
use ink_core::model::Failure;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IO_TIMEOUT: Duration = Duration::from_secs(10);

pub enum Command {
    /// An action, on the row with this key unless it is `Refresh`.
    Act(Action, Option<String>),
    /// Fetch the list now rather than at its next turn.
    Reload,
    /// The Tefter screen shows (true) or not: the poll's pace. Showing it fetches the list now.
    Tefter(bool),
}

pub enum Outcome {
    Listed(Result<Fetched, Failure>),
    Acted(Result<Acted, Failure>),
}

pub fn spawn(config: Config, tx: Sender<Outcome>, commands: Receiver<Command>) {
    thread::spawn(move || {
        let mut etag = None;
        let mut backoff = Backoff::default();
        let mut tefter = false;
        loop {
            let listed = fetch(&config, etag.as_deref());
            if let Ok(Fetched::Changed { etag: new, .. }) = &listed {
                etag.clone_from(new);
            }
            let next = Instant::now() + match &listed {
                // A rejected token shows the setup screen: no need to ask every 2 s.
                Ok(Fetched::Unauthorized) => backoff.answered(false),
                Ok(_) => backoff.answered(tefter),
                Err(_) => backoff.failed(),
            };
            if tx.send(Outcome::Listed(listed)).is_err() {
                return;
            }
            // An action doesn't move the list's next turn; a reload brings it forward.
            loop {
                match commands.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(Command::Act(action, key)) => {
                        if tx.send(Outcome::Acted(act(&config, action, key.as_deref()))).is_err() {
                            return;
                        }
                    }
                    Ok(Command::Tefter(shown)) => {
                        tefter = shown;
                        if shown {
                            break;
                        }
                    }
                    Ok(Command::Reload) | Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        }
    });
}

fn fetch(config: &Config, etag: Option<&str>) -> Result<Fetched, Failure> {
    api::parse_response(&exchange(config, &api::list_request(config, etag))?).map_err(Failure::Answer)
}

fn act(config: &Config, action: Action, key: Option<&str>) -> Result<Acted, Failure> {
    api::parse_action_response(&exchange(config, &api::action_request(config, action, key))?).map_err(Failure::Answer)
}

/// Sends one request and reads the whole answer.
fn exchange(config: &Config, request: &str) -> Result<Vec<u8>, Failure> {
    let unreachable = |_| Failure::Unreachable;
    let address = (config.host.as_str(), config.port).to_socket_addrs().map_err(unreachable)?.next().ok_or(Failure::Unreachable)?;
    let mut stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(unreachable)?;
    stream.set_read_timeout(Some(IO_TIMEOUT)).map_err(unreachable)?;
    stream.set_write_timeout(Some(IO_TIMEOUT)).map_err(unreachable)?;
    stream.write_all(request.as_bytes()).map_err(unreachable)?;
    // Rado answers with Connection: close, so the response ends where the stream does.
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(unreachable)?;
    Ok(raw)
}
