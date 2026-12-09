//! An install's progress, output and end.

use super::*;

#[cfg(unix)]
#[test]
fn an_install_reports_progress_then_uses_the_server() {
    use std::os::unix::fs::PermissionsExt;

    // Scratch data under the repository's .octocode/tmp when the workspace sits in it.
    let repo_tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp");
    let base = if repo_tmp.is_dir() {
        repo_tmp
    } else {
        std::env::temp_dir()
    };
    let dir = tempfile::Builder::new()
        .prefix("lsp-offer-")
        .tempdir_in(base)
        .unwrap();
    let fake = dir.path().join("fake bin");
    std::fs::create_dir_all(&fake).unwrap();
    let npm_script = fake.join("npm");
    std::fs::write(
        &npm_script,
        "#!/bin/sh\nwhile [ $# -gt 0 ]; do case \"$1\" in --prefix) p=\"$2\"; shift;; esac; shift; done\n\
         echo fetching\nmkdir -p \"$p/node_modules/.bin\"\nprintf '#!/bin/sh\\n' > \"$p/node_modules/.bin/bash-language-server\"\n\
         chmod +x \"$p/node_modules/.bin/bash-language-server\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&npm_script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let home = dir.path().join("editor home");
    // The window's repaint request: here a channel the test waits on instead of polling.
    let (woke, wakes) = std::sync::mpsc::channel();
    let mut offers = LspOffers::new(
        &home,
        Arc::new(move || {
            let _ = woke.send(());
        }),
    );
    let system = std::env::var_os("PATH").unwrap_or_default();
    offers.installer.search_path =
        std::env::join_paths(std::iter::once(fake).chain(std::env::split_paths(&system))).unwrap();

    let shell_server = server("bash-language-server");
    offers.project_offer(Vec::new(), |_| false);
    let toast = offers
        .file_offer(
            offer(
                &["shell"],
                &["sh", "bash"],
                OfferAction::Install {
                    server: shell_server,
                    recipes: vec![npm("bash-language-server")],
                },
            ),
            "sh",
        )
        .expect("the project's plan is in and does not cover the key");
    let effects = offers.clicked(&toast.key, "lsp.install:bash-language-server");
    let [Effect::Post(progress)] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    assert_eq!(progress.key, "lsp.install.bash-language-server");
    assert!(progress.progress.is_some() && offers.installing() && !offers.should_ask("sh"));
    assert!(
        offers
            .clicked(&progress.key, "lsp.output:bash-language-server")
            .iter()
            .any(|e| matches!(e, Effect::Output { focus: true, .. }))
    );

    let deadline = Instant::now() + Duration::from_secs(30);
    let mut seen = Vec::new();
    // Poll only when woken: every event wakes, so the last wake brings the end.
    while offers.installing() {
        let left = deadline.saturating_duration_since(Instant::now());
        wakes
            .recv_timeout(left)
            .expect("the install wakes the window");
        seen.extend(offers.poll());
    }
    let program = shell_server
        .home_in(&servers_dir(&home))
        .join("node_modules/.bin/bash-language-server");
    let command = tiny_lsp::join_command(&[program.to_string_lossy().as_ref(), "start"]);
    assert!(
        seen.contains(&Effect::Use {
            server: shell_server.name.clone(),
            keys: vec!["sh".into(), "bash".into()],
            command
        }),
        "{seen:?}"
    );
    assert!(
        seen.iter().any(
            |e| matches!(e, Effect::Progress { progress, .. } if progress.line() == "fetching")
        )
    );
    assert!(
        seen.iter()
            .any(|e| matches!(e, Effect::Output { text, .. } if text == "fetching")),
        "the open Output tab follows"
    );
    assert!(
        seen.iter()
            .any(|e| matches!(e, Effect::Post(n) if n.title == "bash-language-server is ready"))
    );
}
