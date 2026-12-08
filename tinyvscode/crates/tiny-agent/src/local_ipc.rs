//! Cross-platform zero-`unsafe` local IPC transport (`Unix` domain sockets and authenticated
//! `127.0.0.1` loopback token endpoints).

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};

const LOOPBACK_HEADER: &str = "tinyeditor-loopback-v1";
const TOKEN_HEX_LEN: usize = 64;
const MAX_AUTH_LINE_BYTES: usize = 128;
const MAX_ENDPOINT_FILE_BYTES: usize = 512;
const AUTH_TIMEOUT: Duration = Duration::from_secs(2);
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Bidirectional local IPC byte stream (Unix domain socket or authenticated loopback TCP).
#[derive(Debug)]
pub enum LocalStream {
    #[cfg(unix)]
    Unix(UnixStream),
    Tcp(TcpStream),
}

impl LocalStream {
    /// Connects to a local IPC endpoint: parses a `tinyeditor-loopback-v1` file when
    /// `endpoint_path` is a regular file, otherwise connects as a Unix domain socket on Unix.
    pub fn connect(endpoint_path: &Path) -> Result<Self> {
        let meta = fs::symlink_metadata(endpoint_path);
        if meta.as_ref().is_ok_and(fs::Metadata::is_file) {
            return connect_loopback(endpoint_path);
        }
        #[cfg(unix)]
        {
            let _ = meta;
            let shown = endpoint_path.display();
            let stream = UnixStream::connect(endpoint_path)
                .with_context(|| format!("connecting to Unix socket {shown}"))?;
            Ok(Self::Unix(stream))
        }
        #[cfg(not(unix))]
        {
            let shown = endpoint_path.display();
            let _ = meta.with_context(|| format!("reading IPC endpoint {shown}"))?;
            bail!("{shown} is not a regular loopback endpoint file")
        }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        match self {
            #[cfg(unix)]
            Self::Unix(stream) => stream.try_clone().map(Self::Unix),
            Self::Tcp(stream) => stream.try_clone().map(Self::Tcp),
        }
    }

    /// Forwards end-of-input while allowing outstanding responses to finish.
    pub fn shutdown_write(&self) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(stream) => stream.shutdown(Shutdown::Write),
            Self::Tcp(stream) => stream.shutdown(Shutdown::Write),
        }
    }

    pub fn shutdown(&self) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(stream) => stream.shutdown(Shutdown::Both),
            Self::Tcp(stream) => stream.shutdown(Shutdown::Both),
        }
    }

    /// Configures the read timeout on the underlying socket.
    pub fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(stream) => stream.set_read_timeout(dur),
            Self::Tcp(stream) => stream.set_read_timeout(dur),
        }
    }

    /// Configures the write timeout on the underlying socket.
    pub fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(stream) => stream.set_write_timeout(dur),
            Self::Tcp(stream) => stream.set_write_timeout(dur),
        }
    }
}

impl Read for LocalStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Unix(stream) => stream.read(buf),
            Self::Tcp(stream) => stream.read(buf),
        }
    }
}

impl Write for LocalStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Unix(stream) => stream.write(buf),
            Self::Tcp(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(stream) => stream.flush(),
            Self::Tcp(stream) => stream.flush(),
        }
    }
}

/// Local IPC listener accepting authenticated connections as [`LocalStream`].
#[derive(Debug)]
pub enum LocalListener {
    #[cfg(unix)]
    Unix(UnixListener),
    Loopback {
        listener: TcpListener,
        token_hex: String,
        port: u16,
    },
}

impl LocalListener {
    /// Binds a Unix domain socket (mode `0600`) on Unix, or a loopback token endpoint elsewhere.
    pub fn bind(endpoint_path: &Path) -> Result<Self> {
        #[cfg(unix)]
        {
            use std::fs::Permissions;
            use std::os::unix::fs::PermissionsExt as _;

            let shown = endpoint_path.display();
            let listener = UnixListener::bind(endpoint_path)
                .with_context(|| format!("binding Unix socket {shown}"))?;
            fs::set_permissions(endpoint_path, Permissions::from_mode(0o600))
                .with_context(|| format!("setting permissions 0600 on {shown}"))?;
            Ok(Self::Unix(listener))
        }
        #[cfg(not(unix))]
        {
            Self::bind_loopback_token(endpoint_path)
        }
    }

    /// Binds `127.0.0.1:0` with a 32-byte random auth token and writes the `tinyeditor-loopback-v1`
    /// descriptor to `endpoint_path`. Available on all platforms for direct testing.
    pub fn bind_loopback_token(endpoint_path: &Path) -> Result<Self> {
        let token_hex = encode_hex(&generate_token_bytes()?);
        let listener = TcpListener::bind(("127.0.0.1", 0)).context("binding loopback listener")?;
        let port = listener
            .local_addr()
            .context("reading loopback listener address")?
            .port();
        write_loopback_endpoint(endpoint_path, port, &token_hex)?;
        Ok(Self::Loopback {
            listener,
            token_hex,
            port,
        })
    }

    /// Accepts one incoming connection, verifying `"AUTH <token>\n"` in constant time for loopback.
    pub fn accept(&self) -> Result<LocalStream> {
        match self {
            #[cfg(unix)]
            Self::Unix(listener) => {
                let (stream, _) = listener.accept().context("accepting Unix IPC connection")?;
                let _ = stream.set_nonblocking(false);
                Ok(LocalStream::Unix(stream))
            }
            Self::Loopback {
                listener,
                token_hex,
                ..
            } => accept_loopback(listener, token_hex),
        }
    }

    /// Moves the underlying listener into or out of non-blocking mode.
    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(listener) => listener.set_nonblocking(nonblocking),
            Self::Loopback { listener, .. } => listener.set_nonblocking(nonblocking),
        }
    }
}

fn accept_loopback(listener: &TcpListener, token_hex: &str) -> Result<LocalStream> {
    let (mut stream, _) = listener
        .accept()
        .context("accepting loopback IPC connection")?;
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    stream
        .set_read_timeout(Some(AUTH_TIMEOUT))
        .context("setting loopback IPC auth read timeout")?;
    let authed = read_auth_line(&mut stream)
        .ok()
        .is_some_and(|line| verify_auth_line(&line, token_hex));
    if !authed {
        let _ = stream.shutdown(Shutdown::Both);
        bail!("unauthenticated loopback IPC client");
    }
    stream
        .set_read_timeout(None)
        .context("clearing loopback IPC auth read timeout")?;
    Ok(LocalStream::Tcp(stream))
}

fn generate_token_bytes() -> Result<[u8; 32]> {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 32];
        let mut file = File::open("/dev/urandom").context("opening /dev/urandom")?;
        file.read_exact(&mut buf).context("reading /dev/urandom")?;
        Ok(buf)
    }
    #[cfg(not(unix))]
    {
        Ok(generate_fallback_token_bytes())
    }
}

#[cfg(any(not(unix), test))]
pub(crate) fn generate_fallback_token_bytes() -> [u8; 32] {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher as _, Hasher as _};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    let mut out = [0u8; 32];
    let pid = std::process::id();
    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u128, |d| d.as_nanos());
    let mono = Instant::now();
    for (idx, chunk) in out.chunks_exact_mut(8).enumerate() {
        let state = RandomState::new();
        let mut hasher = state.build_hasher();
        hasher.write_usize(idx);
        hasher.write_u32(pid);
        hasher.write_u128(now_nanos);
        hasher.write_u128(mono.elapsed().as_nanos());
        chunk.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    out
}

fn encode_hex(bytes: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(TOKEN_HEX_LEN);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn write_loopback_endpoint(endpoint_path: &Path, port: u16, token_hex: &str) -> Result<()> {
    let shown = endpoint_path.display();
    if fs::symlink_metadata(endpoint_path).is_ok_and(|m| m.file_type().is_symlink()) {
        bail!("{shown} is a symbolic link; refusing to write loopback IPC endpoint");
    }
    let body = format!("{LOOPBACK_HEADER}\nport={port}\ntoken={token_hex}\n");
    #[cfg(unix)]
    {
        use std::fs::{OpenOptions, Permissions};
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};

        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(endpoint_path)
            .with_context(|| format!("creating loopback endpoint {shown}"))?;
        file.write_all(body.as_bytes())
            .and_then(|()| file.flush())
            .with_context(|| format!("writing loopback endpoint {shown}"))?;
        fs::set_permissions(endpoint_path, Permissions::from_mode(0o600))
            .with_context(|| format!("setting permissions 0600 on {shown}"))?;
    }
    #[cfg(not(unix))]
    fs::write(endpoint_path, body.as_bytes())
        .with_context(|| format!("writing loopback endpoint {shown}"))?;
    Ok(())
}

fn read_auth_line(stream: &mut TcpStream) -> Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(80);
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => bail!("EOF before loopback IPC auth"),
            Ok(_) => {
                if byte[0] == b'\n' {
                    if buf.last() == Some(&b'\r') {
                        buf.pop();
                    }
                    return Ok(buf);
                }
                if buf.len() >= MAX_AUTH_LINE_BYTES {
                    bail!("loopback IPC auth line exceeds {MAX_AUTH_LINE_BYTES} bytes");
                }
                buf.push(byte[0]);
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err.into()),
        }
    }
}

fn verify_auth_line(line: &[u8], expected_hex: &str) -> bool {
    let Some(got) = line.strip_prefix(b"AUTH ") else {
        return false;
    };
    if expected_hex.len() != TOKEN_HEX_LEN || got.len() != TOKEN_HEX_LEN {
        return false;
    }
    expected_hex
        .bytes()
        .zip(got.iter().copied())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

fn connect_loopback(endpoint_path: &Path) -> Result<LocalStream> {
    let shown = endpoint_path.display();
    let file = File::open(endpoint_path).with_context(|| format!("opening {shown}"))?;
    let mut bytes = Vec::with_capacity(MAX_ENDPOINT_FILE_BYTES);
    file.take((MAX_ENDPOINT_FILE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .with_context(|| format!("reading {shown}"))?;
    if bytes.len() > MAX_ENDPOINT_FILE_BYTES {
        bail!("loopback endpoint {shown} exceeds {MAX_ENDPOINT_FILE_BYTES} bytes");
    }
    let text = std::str::from_utf8(&bytes).with_context(|| format!("{shown} is not UTF-8"))?;
    let (port, token) = parse_loopback_endpoint(text)?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
        .with_context(|| format!("connecting to {shown} (127.0.0.1:{port})"))?;
    let _ = stream.set_nodelay(true);
    let auth_line = format!("AUTH {token}\n");
    stream
        .write_all(auth_line.as_bytes())
        .and_then(|()| stream.flush())
        .context("sending loopback IPC auth token")?;
    Ok(LocalStream::Tcp(stream))
}

fn parse_loopback_endpoint(text: &str) -> Result<(u16, String)> {
    let mut lines = text.lines();
    let header = lines.next().context("empty loopback IPC endpoint file")?;
    if header.trim_end_matches('\r') != LOOPBACK_HEADER {
        bail!("unexpected loopback IPC header `{header}`");
    }
    let (mut port, mut token) = (None, None);
    for raw in lines {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if let Some(val) = line.strip_prefix("port=") {
            if port.is_some() {
                bail!("duplicate `port` in loopback IPC endpoint file");
            }
            let parsed: u16 = val.parse().context("invalid loopback IPC port")?;
            if parsed == 0 {
                bail!("loopback IPC port must be non-zero");
            }
            port = Some(parsed);
        } else if let Some(val) = line.strip_prefix("token=") {
            if token.is_some() {
                bail!("duplicate `token` in loopback IPC endpoint file");
            }
            if val.len() != TOKEN_HEX_LEN || !val.bytes().all(|b| b.is_ascii_hexdigit()) {
                bail!("invalid loopback IPC auth token");
            }
            token = Some(val.to_owned());
        } else {
            bail!("unexpected line `{line}` in loopback IPC endpoint file");
        }
    }
    Ok((
        port.context("missing `port` in loopback IPC endpoint file")?,
        token.context("missing `token` in loopback IPC endpoint file")?,
    ))
}
