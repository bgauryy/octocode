//! A direct worker stays tied to the account and personal definition it started with.
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use super::{State, history::History};

type CredentialProbe = dyn Fn() -> Result<Option<String>> + Send + Sync + 'static;

pub(in crate::agent) struct Binding {
    probe: Box<CredentialProbe>,
    salt: [u8; 32],
    expected: [u8; 32],
    revoked: AtomicBool,
}

impl Binding {
    pub fn prepare(
        root: &History,
        credential: Option<&str>,
        probe: impl Fn() -> Result<Option<String>> + Send + Sync + 'static,
    ) -> Result<(History, Arc<Self>)> {
        root.prepare()?;
        let salt = private_salt(&root.0)?;
        let expected = fingerprint(&salt, credential);
        let scope = History(root.0.join(hex::encode(expected)), root.1);
        scope.prepare()?;
        Ok((
            scope,
            Arc::new(Self {
                probe: Box::new(probe),
                salt,
                expected,
                revoked: AtomicBool::new(false),
            }),
        ))
    }

    /// A stable provider routing hint without sending the account fingerprint or workspace path.
    pub(in crate::agent) fn routing_key(&self, cwd: &str, advisory: bool) -> String {
        let mut digest = Sha256::new();
        digest.update(b"tinyeditor cache route v1");
        digest.update(self.expected);
        digest.update([u8::from(advisory)]);
        digest.update(cwd.as_bytes());
        hex::encode(digest.finalize())
    }

    pub(in crate::agent) fn check(&self) -> Result<()> {
        const REVOKED: &str = "The provider credential or profile changed. Reopen this connection.";
        ensure!(!self.revoked.load(Ordering::Acquire), REVOKED);
        let current_matches = (self.probe)().is_ok_and(|credential| {
            fingerprint(&self.salt, credential.as_deref()) == self.expected
        });
        if !current_matches {
            self.revoked.store(true, Ordering::Release);
        }
        ensure!(!self.revoked.load(Ordering::Acquire), REVOKED);
        Ok(())
    }
}

pub(in crate::agent) fn authorize(state: &Mutex<State>) -> Result<()> {
    let binding = {
        let state = state.lock().expect("turn state mutex");
        ensure!(!state.cancelled, "Turn cancelled");
        state.binding.clone()
    };
    if let Some(binding) = binding {
        binding.check()?;
    }
    super::workspace_tools::ensure_active(state)
}

fn fingerprint(salt: &[u8; 32], credential: Option<&str>) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"tinyeditor direct account scope v1");
    hash.update(salt);
    if let Some(secret) = credential {
        hash.update([1]);
        hash.update(secret.as_bytes());
    } else {
        hash.update([0]);
    }
    hash.finalize().into()
}

fn private_salt(directory: &Path) -> Result<[u8; 32]> {
    let path = directory.join("account-scope-salt");
    if fs::symlink_metadata(&path).is_err_and(|error| error.kind() == ErrorKind::NotFound) {
        let mut staging = tempfile::Builder::new()
            .rand_bytes(32)
            .tempfile_in(directory)?;
        let salt = staging
            .path()
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .and_then(|name| name.strip_prefix(".tmp"))
            .context("Could not generate account scope salt")?
            .as_bytes()
            .to_owned();
        staging.write_all(&salt)?;
        staging.as_file().sync_all()?;
        if let Err(error) = staging.persist_noclobber(&path)
            && error.error.kind() != ErrorKind::AlreadyExists
        {
            return Err(error.error).context("Could not preserve account scope");
        }
    }
    ensure!(
        fs::symlink_metadata(&path)?.is_file(),
        "Invalid account scope salt"
    );
    let mut salt = Vec::new();
    File::open(path)?.take(33).read_to_end(&mut salt)?;
    salt.try_into()
        .map_err(|_| anyhow::anyhow!("Invalid account scope salt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> tempfile::TempDir {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
        fs::create_dir_all(&path).unwrap();
        tempfile::tempdir_in(path).unwrap()
    }

    #[test]
    fn journal_scope_is_stable_for_the_same_key_and_changes_with_the_account() {
        let dir = scratch();
        let root = || History(dir.path().to_path_buf(), None);
        let account = |key| {
            let (history, _) = Binding::prepare(&root(), key, || Ok(None)).unwrap();
            history.0
        };
        let initial = account(Some("example-key"));
        assert_eq!(initial, account(Some("example-key")));
        assert_ne!(initial, account(Some("another-key")));
        assert_ne!(initial, account(None));
        assert!(!initial.to_string_lossy().contains("example-key"));
    }

    #[test]
    fn routing_hints_are_stable_within_the_account_workspace_and_agent_role() {
        let dir = scratch();
        let route = |key: &'static str, cwd, advisory| {
            let (_, scope) =
                Binding::prepare(&History(dir.path().to_owned(), None), Some(key), || Ok(None)).unwrap();
            scope.routing_key(cwd, advisory)
        };
        let expected = route("secret-one", "/my-repo", false);
        assert_eq!(expected, route("secret-one", "/my-repo", false));
        assert_ne!(expected, route("secret-two", "/my-repo", false));
        assert_ne!(expected, route("secret-one", "/other-repo", false));
        assert_ne!(expected, route("secret-one", "/my-repo", true));
        assert!(expected.len() == 64 && expected.bytes().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn a_revoked_binding_stays_fenced_and_errors_dont_echo_values() {
        let dir = scratch();
        let active = Arc::new(AtomicBool::new(true));
        let worker = active.clone();
        let (_, binding) = Binding::prepare(
            &History(dir.path().to_path_buf(), None),
            Some("bound-fixture-key"),
            move || {
                if worker.load(Ordering::Acquire) {
                    Ok(Some("bound-fixture-key".into()))
                } else {
                    anyhow::bail!("untrusted diagnostic with secret value")
                }
            },
        )
        .unwrap();
        let state = Mutex::new(State {
            binding: Some(binding),
            ..State::default()
        });
        authorize(&state).unwrap();
        active.store(false, Ordering::Release);
        let err = authorize(&state).unwrap_err().to_string();
        assert!(err.contains("credential or profile changed"));
        assert!(!err.contains("secret value"));
        active.store(true, Ordering::Release);
        assert!(authorize(&state).is_err());
    }

    #[test]
    fn a_revoked_binding_never_opens_the_provider_connection() {
        use crate::direct::{self, Message, Request, Wire};
        let scratch = scratch();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (_, binding) = Binding::prepare(
            &History(scratch.path().to_path_buf(), None),
            Some("bound-fixture-key"),
            || Ok(Some("replacement-fixture-key".into())),
        )
        .unwrap();
        let request = Request {
            options: direct::TurnOptions::default(),
            wire: Wire::OpenAiChat,
            base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            model: "fixture".to_owned(),
            secret: Some("bound-fixture-key".to_owned()),
            messages: vec![Message::User("queued request".to_owned())],
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let _turn = direct::start_inner(request, None, Some(binding), None, None, move |result| {
            tx.send(result).unwrap();
        })
        .unwrap();
        let err = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap_err();
        assert!(err.to_string().contains("credential or profile changed"));
        listener.set_nonblocking(true).unwrap();
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }
}
