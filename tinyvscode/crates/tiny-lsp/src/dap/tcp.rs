//! Connect to an already-running adapter without spawning or owning its process.
use super::{Session, transport};
use anyhow::{Context, Result, ensure};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, mpsc};

impl Session {
    pub(super) fn connect(
        address: &str,
        trusted: bool,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        ensure!(trusted, "Debug adapters are disabled in restricted folders");
        let address: SocketAddr = address.parse().context("TCP adapter needs tcp://IP:port")?;
        let (outbox, queue) = transport::Outbox::new();
        let (stop, stopped) = mpsc::channel();
        let (events, receiver) = mpsc::sync_channel(64);
        let reader_stop = stop.clone();
        std::thread::spawn(move || {
            let socket = match TcpStream::connect(address).and_then(|socket| {
                socket.set_nodelay(true)?;
                Ok(socket)
            }) {
                Ok(socket) => socket,
                Err(error) => {
                    let _ = events.send(Err(error.to_string()));
                    wake();
                    return;
                }
            };
            let pair = socket
                .try_clone()
                .and_then(|input| socket.try_clone().map(|output| (input, output)));
            let (input, output) = match pair {
                Ok(pair) => pair,
                Err(error) => {
                    let _ = events.send(Err(error.to_string()));
                    wake();
                    return;
                }
            };
            let writer_stop = reader_stop.clone();
            std::thread::spawn(move || {
                transport::write_loop(input, queue, || {
                    let _ = writer_stop.send(());
                });
            });
            super::read_events(output, events, wake, reader_stop);
            let _ = stopped.recv();
            let _ = socket.shutdown(Shutdown::Both);
        });
        Ok(Self {
            outbox,
            stop,
            events: receiver,
            sequence: 0,
            endpoint: Arc::new(std::sync::Mutex::new(Some(address))),
        })
    }
}
