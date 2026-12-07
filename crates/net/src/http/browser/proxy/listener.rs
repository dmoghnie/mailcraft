//! A loopback listener owned by one script run. Closing it interrupts both tunnel directions.
use crate::Result;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

struct Tunnel {
    // Taking the pair marks the tunnel closed, including during DNS resolution.
    sockets: Mutex<Option<(TcpStream, Option<TcpStream>)>>,
}
impl Tunnel {
    fn attach(&self, server: &TcpStream) -> io::Result<()> {
        let mut sockets = self.sockets.lock().unwrap_or_else(|e| e.into_inner());
        let (_, outbound) = sockets.as_mut().ok_or(io::ErrorKind::ConnectionAborted)?;
        *outbound = Some(server.try_clone()?);
        Ok(())
    }
    fn close(&self) {
        if let Some((client, server)) = self.sockets.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = client.shutdown(Shutdown::Both);
            if let Some(server) = server {
                let _ = server.shutdown(Shutdown::Both);
            }
        }
    }
}

#[derive(Default)]
struct State {
    closed: bool,
    active: Vec<Arc<Tunnel>>,
}
type Shared = Arc<Mutex<State>>;
pub struct Proxy {
    address: SocketAddr,
    state: Shared,
    listener: Option<JoinHandle<()>>,
}

impl Proxy {
    pub fn start(blocked: Vec<String>) -> Result<Self> {
        Self::start_with_policy(blocked.into())
    }
    pub fn start_with_policy(blocked: mailcraft_model::job::BrowserNetworkPolicy) -> Result<Self> {
        let socket = TcpListener::bind(("127.0.0.1", 0))?;
        socket.set_nonblocking(true)?;
        let address = socket.local_addr()?;
        let state = Shared::default();
        let shared = state.clone();
        let listener = thread::Builder::new().name("script-browser-proxy".into()).spawn(move || {
            let blocked = Arc::new(blocked);
            while !shared.lock().unwrap_or_else(|e| e.into_inner()).closed {
                match socket.accept() {
                    Ok((client, _)) => accept(client, &shared, blocked.clone()),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::park_timeout(Duration::from_millis(10)),
                    Err(_) => break,
                }
            }
        })?;
        Ok(Self { address, state, listener: Some(listener) })
    }
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}
impl Drop for Proxy {
    fn drop(&mut self) {
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.closed = true;
            for tunnel in &state.active {
                tunnel.close();
            }
        }
        if let Some(listener) = self.listener.take() {
            listener.thread().unpark();
            let _ = listener.join();
        }
    }
}

fn remove(state: &Shared, tunnel: &Arc<Tunnel>) {
    state.lock().unwrap_or_else(|e| e.into_inner()).active.retain(|t| !Arc::ptr_eq(t, tunnel));
}
fn accept(client: TcpStream, state: &Shared, blocked: Arc<mailcraft_model::job::BrowserNetworkPolicy>) {
    let Ok(watched) = client.try_clone() else { return };
    let tunnel = Arc::new(Tunnel { sockets: Mutex::new(Some((watched, None))) });
    {
        let mut slots = state.lock().unwrap_or_else(|e| e.into_inner());
        if slots.closed || slots.active.len() >= 16 {
            return;
        }
        slots.active.push(tunnel.clone());
    }
    let running = tunnel.clone();
    let shared = state.clone();
    if thread::Builder::new()
        .name("script-browser-tunnel".into())
        .spawn(move || {
            let _ = serve(client, &blocked, &running);
            running.close();
            remove(&shared, &running);
        })
        .is_err()
    {
        remove(state, &tunnel);
    }
}

fn serve(mut client: TcpStream, blocked: &mailcraft_model::job::BrowserNetworkPolicy, tunnel: &Tunnel) -> Result<()> {
    // Accepted sockets can inherit the listener's nonblocking mode on BSD systems.
    // A tunnel worker waits for each direction, including the TLS handshake after CONNECT.
    client.set_nonblocking(false)?;
    client.set_read_timeout(Some(Duration::from_secs(5)))?;
    client.set_write_timeout(Some(Duration::from_secs(5)))?;
    // Read at most 16 KiB; Chromium waits for the 200 response before sending TLS bytes.
    let mut header = Vec::new();
    let mut input = BufReader::new((&client).take(16 * 1024));
    loop {
        let start = header.len();
        if input.read_until(b'\n', &mut header)? == 0 {
            return Ok(());
        }
        if &header[start..] == b"\r\n" {
            break;
        }
    }
    let line = header.split(|&b| b == b'\n').next().and_then(|s| s.strip_suffix(b"\r")).and_then(|s| std::str::from_utf8(s).ok()).unwrap_or_default();
    let Ok(mut server) = super::connect_with_policy(line, blocked) else {
        client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
        return Ok(());
    };
    tunnel.attach(&server)?;
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
    client.set_read_timeout(None)?;
    server.set_read_timeout(None)?;
    let mut outgoing = server.try_clone()?;
    let mut incoming = client.try_clone()?;
    let upload = thread::Builder::new().name("script-browser-upload".into()).spawn(move || {
        let _ = io::copy(&mut incoming, &mut outgoing);
        let _ = outgoing.shutdown(Shutdown::Write);
    })?;
    let _ = io::copy(&mut server, &mut client);
    tunnel.close();
    let _ = upload.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fragmented_connect_header_survives_a_pause_between_writes() {
        let proxy = Proxy::start(vec!["example.org".into()]).unwrap();
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        client.write_all(b"CONNECT www.example.org:443 ").unwrap();
        thread::sleep(Duration::from_millis(100));
        client.write_all(b"HTTP/1.1\r\n\r\n").unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 403"));
    }

    #[test]
    fn dropping_proxy_interrupts_waiting_clients() {
        let proxy = Proxy::start(vec!["example.org".into()]).unwrap();
        let mut client = TcpStream::connect(proxy.address()).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        client.write_all(b"CONNECT www.example.org:443 HTTP/1.1\r\n\r\n").unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 403"));
        let mut waiting = TcpStream::connect(proxy.address()).unwrap();
        waiting.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        waiting.write_all(b"CONNECT ").unwrap();
        drop(proxy);
        let result = waiting.read(&mut [0; 1]);
        assert!(matches!(result, Ok(0)) || result.is_err_and(|e| e.kind() == io::ErrorKind::ConnectionReset));
    }
}
