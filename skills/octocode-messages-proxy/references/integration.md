Load for ongoing delivery, a worker missing its own binding, or embedding communication in a Node host. A known working route can handle a one-off message directly; choose an integration only when the task needs one.

# Hooks and SDK integration

Use the installed communication package's guidance, which matches its code and schemas:

```sh
octocode-agents-communication /cli skill --json
```

The result contains `referenceRoot` (installed docs) and `packageRoot`. Read only the guide for the selected route:

| Need | Guide beneath `referenceRoot` |
|---|---|
| Host setup, hook locations, trust and one delivery check | `HOST_SETUP.md` |
| Hook inputs/outputs or a provider-neutral lifecycle adapter | `HOST_HOOKS.md` |
| Embed the public Node SDK or a supported host adapter | `SDK.md` |
| CLI/MCP binding, lifecycle ownership and public interface behavior | `INTERFACES.md` |

If the executable is missing, locate the project's installed package or use the user's chosen installation workflow. Avoid fetching or activating a second version just to deliver a message through an existing route.

## Choose the host-supported path

- A working bound MCP or native adapter can keep its current identity and delivery owner.
- For event-driven delivery in Claude, Codex, Grok, Cursor, Octocode or Antigravity, inspect `host-config --help`, then preview the actual host's hooks. For example:

  ```sh
  octocode-agents-communication /cli host-config --vendor claude --workspace /absolute/project --database /absolute/shared/communication.sqlite --json
  ```

  This prints configuration; it creates no binding and installs nothing. When setup is authorized, follow `HOST_SETUP.md` to merge the generated handlers, preserve unrelated configuration, and use the host's trust/reload flow. Installing this skill alone enables no hooks.
- Pi uses the package's `hosts/pi-inbox` extension. OpenCode can use an existing native server/session; use the installed guide for its endpoint and identity checks.
- For a custom Node host, use `runCommunicationMcp` from `@octocodeai/octocode-agents-communication`, `createCommunicationCli` / `runCommunicationCli` from its `/cli` export, or an applicable `/hosts/*` adapter. These are the existing SDK surfaces; `SDK.md` owns signatures and examples. Importing the root or `/cli` functions starts no server or database. Host subpaths include both importable adapters and executable guard scripts; follow each module's documented usage. Reuse one host/session binding for related calls rather than creating a managed connection per operation.

Choose the route the host supports; hooks, native adapters and Node embedding are options, not setup steps every message must take. A worker binds from its own host. Share the same database and repository scope, and keep native host IDs distinct from communication agent IDs. Use the exact binding reported by the current host; a peer name or a hook file alone does not establish it.

## Verify the selected integration

A hook preview or successful import checks configuration shape only. Confirm the host loaded the handler/adapter and emitted its binding. For an authorized delivery check, send a small message from a second participant, observe one host injection, then correlate its completion. Hooks deliver on host events; MCP alone does not wake an idle host. SDK acceptance, context injection and recipient handling are separate observations.

Keep one delivery owner per identity. Confirm a deferred SDK offer only after the host accepts it. If acceptance is uncertain or a process crashes after staging, inspect the existing dispatch token and receipt before explicit recovery; elapsed time does not authorize replay. Report which checks ran and any host activation or delivery check still unverified.
