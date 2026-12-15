# Security

Octocode runs on your machine. The CLI and MCP server share one set of path, credential and content rules. Results are screened for secrets before they reach the calling agent, except `structureSearch` code shape and `lspSearch`, which return [source as written](#source-as-written). To report a vulnerability, use the repository's [private security advisory channel](https://github.com/bgauryy/octocode/security/advisories/new).

## What leaves your machine

| Action | Sent to |
|---|---|
| Local file search, reads and graph builds | Files are processed locally. Graph snapshots go to the configured directory. |
| GitHub search, read, history, clone | GitHub or your Enterprise host, with that host's credential |
| Package lookup | The package registry and its source host |
| `securityCheck` | OSV, GitHub, public registries; deps.dev for a public repository's OpenSSF Scorecard. [Advisory egress](#advisory-egress) |
| `clasify` | The classification provider; for a `url` source, also that page's host. [Classification egress](#classification-egress) |

### Preview an outbound query

Set `preview: true` on a query row for `artifactSearch`, `securityCheck`, or a fresh `clasify` request. Its `data.preview` describes the recipients and selected data locally. Remote source contents are known only after a live fetch. Each row in a batch is independent. Set the flag on every row you want to preview. For `clasify evaluate`, the default preview summarizes local source captures. Keep `preview: true` and add `view: "details"` to inspect screened local text. Caller-supplied literal content stays visible in both views. Run a fresh query without the flag to contact the providers.

## Files and credentials

Relative paths resolve against `local.workspaceRoot` (default: the working directory); `local.allowedPaths` adds roots.

Octocode denies credential files before local reads, searches, language/AST queries, graph builds and classification. GitHub file reads, search text and patches apply the same denylist. Neither query flags nor configuration can enable access. `.env` is never exposed, including `.env.example` and other templates.

The path denylist uses literal names, path components and suffix comparisons, never regexes. Local checks use normalized absolute paths and check the canonical symlink target too. Relative requests resolve against the workspace before checking; GitHub paths resolve against the repository root. Checks are case insensitive, include filesystem spelling variants, and cannot be lifted by `includeHidden`, `includeIgnored`, `defaultExcludes: false` (`localSearch`: `--hidden`, `--no-ignore`) or an additional allowed root.

### Enforced denylist

The [policy source](../packages/octocode-native/crates/runtime-base/src/policy/discovery.rs) owns these exact rules. File names apply at any depth; a directory named `credentials`, `secrets` or `keys` is not denied merely for that word.

| Rule | Denied names or locations |
|---|---|
| Dotenv family | `.env`, `.env.*`, `.envrc`, `.flaskenv`, `*.env` |
| Sensitive directory and all descendants | `.git`, `.ssh`, `.aws`, `.docker`, `.azure`, `.kube`, `.terraform`, `.password-store`, `.thunderbird`, `.evolution`, `.vagrant`, `.minikube`, `.bitcoin`, `.ethereum`, `.electrum`, `.gnupg` |
| Credential files | `.npmrc`, `.pypirc`, `.netrc`, `.pgpass`, `.htpasswd`, `.vault-token`, `.s3cfg`, `.boto`, `.my.cnf`, `.dockercfg`, `.git-credentials`, `credentials`, `.credentials`, `kubeconfig`, `terraform.tfstate`, `terraform.tfvars`, `master.key`, `shadow`, `gshadow`, `wallet.dat`, `.secrets`, `.secret`, `secrets.json`, `secrets.yaml`, `secrets.yml`, `credentials.json`, `.credentials.json`, `credentials.yaml`, `credentials.yml`, `credentials.toml`, `credentials.tfrc.json`, `auth.json`, `auth.yaml`, `auth.yml`, `api-keys.json`, `api_keys.json`, `service-account.json`, `service_account.json`, `private-key.pem`, `private_key.pem`, `id_rsa`, `id_dsa`, `id_ecdsa`, `id_ed25519`, `keyfile`, `keyfile.json`, `.key`, `gcloud-service-key.json`, `firebase-adminsdk.json`, `google-services.json`, `googleservice-info.plist`, `_netrc`, `pgpass.conf`, `npmrc`, `htpasswd`, `k3s.yaml`, `rke2.yaml` |
| Credential file endings (with a nonempty stem) | `.key`, `.pem`, `.p12`, `.pfx`, `.jks`, `.keystore`, `.ppk`, `.kdbx`, `.gpg`, `.ovpn`, `.tfstate`, `.tfvars`, `.kubeconfig`, `.tfvars.json`, `_accesskeys.csv`, `.apps.googleusercontent.com.json` |
| SSH private-key name family | Names starting with `id_rsa`, `id_dsa`, `id_ecdsa` or `id_ed25519` without a following dot; includes `id_ed25519_github` and `id_ecdsa_sk`. Public `.pub` files outside denied directories remain readable. |
| Credential directory fragments | `/.config/gcloud/`, `/.config/gh/`, `/.config/hub/`, `/.mozilla/firefox/`, `/Library/Keychains/` |
| Files directly inside a `kubernetes` directory | `admin.conf`, `super-admin.conf`, `kubelet.conf`, `controller-manager.conf`, `scheduler.conf` |
| Backup/copy variants | Any repeated combination of `.old`, `.bak`, `.backup`, `.orig`, `.save`, `~` after the names above; trailing dots/spaces and case variants do not reopen them. |

These are path rules, not a claim that every denied file contains a secret: for example a public certificate stored as `.pem` is still denied. Arbitrarily renamed secret files cannot be identified from their path alone. Outside this list, known credential content is redacted using the rules below, except in the [source-as-written](#source-as-written) results.

## Secrets in tool input and results

Every registered tool passes the same input and output gates on CLI and MCP. A credential in query text is refused before execution; inline evidence (including `structureSearch` `content`) is redacted before a tool or classification provider receives it. Results, errors, nested object keys, continuations and cached results pass the output gate, except the result rows described in [source as written](#source-as-written). A field named `tool` or `next` grants no exemption to outside data.

The shared response pipeline seals both agent replies and nested tool reads before pagination, rendering or forwarding. Tool handlers compose data and errors; the response gate owns redaction. Source readers judge complete text before slicing it, and the response gate reuses verified source judgments instead of scanning those fragments again. Reloaded caches are new input and are checked again. The shared classification builder screens state, questions, model metadata and assets together before sizing or splitting.

Recognized secrets are replaced with a redaction marker in text results, and the row carries `redacted: true`. Line numbers stay the same. Recognized secrets are known token, key and connection-string formats, and the literal assigned to a key that names a credential (`password`, `secret`, `access_token`, `api_key`), also with a prefix (`SERVICE_API_KEY`, `serviceApiKey`, `?db_password=` in a URL), in any quotes, or quoted on the next line. The literal may also be written as a formatted string that interpolates nothing (`f"…"`, `$"…"`), in triple quotes or backticks over several lines, or as a YAML `|` or `>` block in a config file; a hidden value keeps its line breaks. A variable's name given as the value (`"DB_PASSWORD"`) and a version or dependency specifier are never treated as credentials, so `"jsonwebtoken": "^9.0.2"` in a manifest or lock file reads as written. The [pattern registry](../packages/octocode-native/crates/security/src/patterns.rs) defines all recognized formats. Detection uses fixed regexes and explicit private-key boundaries, with no entropy threshold or model-based guessing. Ordinary base64, public certificate text and generic `token` or `page_token` values remain unchanged unless a known credential format matches. Pattern matching can miss unfamiliar formats and cannot prove that a matching example is a live credential. Enable `output.redactUuid` to mask UUIDs in every result, or `output.redactEmails` to mask email addresses in GitHub tool results and in sources `clasify` captures; local tool results keep email addresses.

These forms still print unless the value itself has a known token format:

| Form | Example |
|---|---|
| A formatted string that interpolates | `api_key = f"{prefix}-…"`: it is built when the program runs, as cache keys and test values are |
| A value with a blank in it | `password = "two words"`, a block of prose |
| The later lines of a value in plain quotes | `PASSWORD="first⏎second"` |
| A raw `/` in a URL's password after digits alone, which read as a port | `postgres://app:123/b@db/app` |

### Source as written

`structureSearch` code shape (`match`, `symbols`, `syntaxTree`) and `lspSearch` return source text as written: a secret written in a readable source file appears in their matches, captures, names and hovers. This is a deliberate choice: these tools describe code by its exact text and positions, and redacting first shifted columns, changed what a pattern matched and could hide a match. To read a file with recognized secrets hidden, use `localFetch` or `localSearch`.

Only the source text is exempt. Everything else in those replies passes the output gate as every tool's does:

| Part of the reply | Redacted |
|---|---|
| Source text: hit and captured text, names, kinds, signatures, hover text, a language server's message about a match | No |
| Paths, folder names, roots, continuations, hints and warnings, including a compiler error a warning quotes | Yes |
| Any row that reports an error | Yes |

A path quoted inside hover text or a language server's message is source text here, so it is not redacted.

What still holds for these two tools:

- The path policy withholds credential files (the [denylist](#enforced-denylist), `.env`, private keys) and paths outside the allowed roots from them, as from every tool. Withholding a file is not redaction: it is never read.
- A result that holds a value the gate would hide is kept in process memory only, never written to disk.
- `output.redactUuid` still masks UUIDs in their results.
- When `clasify` reads them as a source, what it sends to the provider is redacted first, as `localFetch` redacts the files they cite: a value secret only by its context (a credential's name beside it, the lines of a key block) stays hidden even where a row shows it alone.

`localSearch`, `localFetch`, `structureSearch` listings (`tree`, `files`), the GitHub and package tools, `clasify` and the graph tools redact as described above.

## Trust for project code

| Setting | Default | Effect |
|---|---|---|
| `lsp.trustProjectConfig` | `false` | A project's language-server configuration cannot launch an executable until trusted |
| `lsp.trustFetchedCode` | `false` | No language server on fetched checkouts, materialized files or URL captures |

Language servers can run project code, so use them only on projects you trust. Check routing with `octocode-mcp lsp-server status <file>`.

## Classification egress

Listing catalog tools sends nothing. A `clasify` call sends questions, context (the call's `mainGoal` and a `clasify` row's `background`, never `reasoning`) and selected evidence to the provider, after access and redaction checks. The default provider is TypeSafe at `https://api.typesafe.ai` (model `jev-latest`); set `OCTOCODE_TYPESAFE_HOST` and `OCTOCODE_TYPESAFE_KEY` in home or process configuration, then restart MCP. URL captures fetch a public HTTPS page with no stored credential. PNG and JPEG pixels are not text-redacted: treat a sent image as disclosed. [Classification guide](OCTOCODE_CLASIFY.md)

## Advisory egress

`securityCheck` is on by default in the CLI and opt-in over MCP with `tools.enableSecurity` ([availability](CONFIGURATION.md#tool-availability-cli-and-mcp)). To see what your query sends before you run it, [preview it](#preview-an-outbound-query).

| Operation | What is sent |
|---|---|
| `package` | OSV receives the name and version when supplied, including names missing from a registry. The registry and GitHub can also receive the package coordinates; for npm, the downloads API receives the name and similar names for a lookalike check. deps.dev (`api.deps.dev`) receives `github.com/owner/name` of the source repository the registry names, only after GitHub identifies it as public. |
| `url` | Octocode reads coordinates from a registry page, package URL (purl) or GitHub advisory, repository or commit URL, then sends what the matching operation in this table sends. |
| `repository` | GitHub gets `owner/name`; after GitHub identifies the repository as public, OSV gets its advisory IDs and deps.dev (`api.deps.dev`) gets `github.com/owner/name` for its OpenSSF Scorecard |
| `commit` | OSV receives the full hash. Use a public commit. When you supply a repository, GitHub also receives the repository and hash. |
| `advisory` | OSV gets the ID; for a GHSA, GitHub also gets the ID and any repository given |

## GitHub credentials

Tool queries take identifiers, never tokens. The configured GitHub host determines which credential Octocode selects and where it sends it. [Token resolution](AUTHENTICATION.md#github-token-resolution)

Octocode stores your GitHub sign-in encrypted in its home. Protect `credentials.json` and the `.key` file beside it together: the key decrypts the file. `octocode-mcp auth logout` removes the saved sign-in. Credentials supplied with `config set` are written to the home `.env` in plain text.

[All user guides](README.md) · [Configuration](CONFIGURATION.md) · [Authentication](AUTHENTICATION.md) · [Privacy](../PRIVACY.md)
