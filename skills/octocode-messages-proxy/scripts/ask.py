"""Use when sending one message to a live Octocode peer through a small proxy and returning its reply in one call."""
import json
import os
import queue
import signal
import subprocess
import sys
import tempfile
import threading
import time
from uuid import uuid4

# Presence a joined operator keeps between renewals (the store's maximum is 10 minutes).
PRESENCE_MS = 600_000
WAIT_SLICE_MS = 15_000
STOP_GRACE_SECONDS = 5
CLEANUP_SIGNALS = (signal.SIGTERM, signal.SIGHUP)


def fail(message):
    raise SystemExit(message)


class Comm:
    """The octocode-agents-communication CLI, bound to one workspace and store."""

    def __init__(self, base, workspace, database=None):
        self.base, self.workspace, self.database = base, workspace, database

    def call(self, argv, payload=None, session=None):
        command = [*self.base, *argv]
        if payload is not None:
            command.append("-")
        if session:
            command += ["--session", session]
        command.append("--json")
        if self.database:
            command += ["--database", self.database]
        result = subprocess.run(command, input=None if payload is None else json.dumps(payload),
                                capture_output=True, text=True, cwd=self.workspace)
        if result.returncode:
            fail(f"{' '.join(argv)}: {result.stderr.strip() or result.stdout.strip() or result.returncode}")
        return json.loads(result.stdout)

    def items(self, command, session, payload=None):
        page_input = dict(payload or {})
        while True:
            page = self.call([command], page_input, session)
            yield from page.get("items", [])
            if "next" not in page:
                return
            page_input = page["next"]["input"]


def await_reply(comm, session, message_id, deadline, between=lambda: None):
    """The final answer (an inbox item whose replyTo is message_id and that has an outcome), or None at deadline.

    deadline is a time.monotonic() value; between runs once per pass before waiting, to renew presence or fail fast.
    Each wait asks only for deliveries newer than those already read, so other pending mail does not spin the loop.
    """
    seen = message_id
    while True:
        for item in comm.items("inbox", session):
            if item.get("replyTo") == message_id and "outcome" in item:
                return item
            seen = max(seen, item.get("id", 0))
        between()
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return None
        comm.call(["inbox-wait"], {"timeoutMs": int(min(remaining * 1000, WAIT_SLICE_MS)), "after": seen}, session)


def preflight(comm):
    """Refuse an installed package whose messages predate the parts schema this skill sends."""
    schema = comm.call(["schema", "send_message"]).get("inputSchema", {})
    if "parts" not in schema.get("required", []):
        fail("The installed octocode-agents-communication predates the parts message schema this skill sends "
             f"({' '.join(comm.base)}). Put a current build first on PATH as octocode-agents-communication.")


def resolve_worker(comm, operator_id, target):
    matches = {peer["id"]: peer for peer in comm.items("peers", operator_id)
               if target in (peer["id"], peer.get("name"), peer.get("vendorSession")) and peer["id"] != operator_id}
    if len(matches) != 1:
        fail(f"Expected one live peer named or identified {target!r}, found {len(matches)}. Run `comm peers` to list them.")
    return matches.popitem()[1]


def watch(process, log):
    """Copy proxy output to the log and report its ready session, vendor errors and exit."""
    events = queue.Queue()

    def read():
        for line in process.stdout:
            log.write(line)
            log.flush()
            if line.startswith("Vendor error"):
                events.put(("error", line.strip()))
            try:
                event = json.loads(line)
            except ValueError:
                continue
            if isinstance(event, dict) and event.get("type") == "ready":
                events.put(("ready", event["session"]))
        events.put(("exit", process.wait()))

    threading.Thread(target=read, daemon=True).start()
    return events


def stop(process):
    if process.poll() is not None:
        return
    if not signal_group(process, signal.SIGTERM):
        process.wait()
        return
    try:
        process.wait(STOP_GRACE_SECONDS)
    except subprocess.TimeoutExpired:
        signal_group(process, signal.SIGKILL)
        process.wait()


def signal_group(process, sig):
    """Signal the proxy's process group; False when nothing is left to signal.

    A proxy can exit between `poll()` and the signal: the group is then gone
    (ProcessLookupError), or only its exited, unreaped leader remains, which
    macOS answers with EPERM (PermissionError).
    """
    try:
        os.killpg(process.pid, sig)
    except (ProcessLookupError, PermissionError):
        return False
    return True


def proxy_failure(events, log_path):
    """A proxy error or exit seen so far, as a message, or None."""
    while True:
        try:
            kind, value = events.get_nowait()
        except queue.Empty:
            return None
        if kind in ("error", "exit"):
            return f"Proxy {'failed: ' + value if kind == 'error' else f'exited {value}'}; log: {log_path}"


def exit_on_signal(signum, _frame):
    raise SystemExit(128 + signum)


def ask(args, comm, operator, plan_proxy, proxy_command):
    """Relay one message to a worker through a fresh proxy; return the process exit code.

    SIGTERM and SIGHUP end the run through SystemExit, so the cleanup in `finally` (stop the proxy, leave the joined
    operator) also runs when a harness or terminal kills the relay; the default action would skip it.
    """
    previous = {sig: signal.signal(sig, exit_on_signal) for sig in CLEANUP_SIGNALS}
    try:
        return _ask(args, comm, operator, plan_proxy, proxy_command)
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)


def _ask(args, comm, operator, plan_proxy, proxy_command):
    preflight(comm)
    suffix = uuid4().hex[:8]
    joined = not args.session
    if joined:
        if not operator["vendor"]:
            fail("No agent host found in the process tree: pass --operator-vendor or --session.")
        operator_id = comm.call(["join"], {"name": f"message-operator-{suffix}", "vendor": operator["vendor"]})["id"]
    else:
        binding = comm.call(["binding"], session=args.session)
        if not binding.get("active"):
            fail("--session is not a live binding in this workspace and store.")
        operator_id = args.session
    process = log = None
    try:
        renewed = 0.0

        def keep_present():
            nonlocal renewed
            if joined and time.monotonic() - renewed > 30:
                comm.call(["heartbeat"], {"ttlMs": PRESENCE_MS}, operator_id)
                renewed = time.monotonic()

        keep_present()
        worker = resolve_worker(comm, operator_id, args.to)
        vendor, model = plan_proxy(worker["vendor"])
        plan = {"operator": {**operator, "id": operator_id}, "worker": {k: worker.get(k) for k in ("id", "name", "vendor")},
                "proxy": {"vendor": vendor, "model": model}}
        if args.dry_run:
            print(json.dumps(plan))
            return 0
        task = (f"Operator: {operator_id}. Authorized worker: {worker['id']}. Relay only between these identities "
                "and return the worker's actual replies and outcomes.")
        # The log of one run is workspace scratch: removed on success, kept (and named) when the run fails.
        log_dir = os.path.join(comm.workspace, ".octocode", "tmp", "octocode-messages-proxy")
        os.makedirs(log_dir, exist_ok=True)
        log = tempfile.NamedTemporaryFile("w", prefix="proxy-", suffix=".log", dir=log_dir, delete=False)
        print(f"Starting {vendor} proxy with {model}; log: {log.name}", file=sys.stderr, flush=True)
        # A signal between the child's start and this assignment would leave a proxy nothing stops: hold it until bound.
        signal.pthread_sigmask(signal.SIG_BLOCK, CLEANUP_SIGNALS)
        try:
            process = subprocess.Popen(proxy_command(vendor, model, f"octocode-messages-proxy-{suffix}", task),
                                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                                       cwd=comm.workspace, start_new_session=True)
        finally:
            signal.pthread_sigmask(signal.SIG_UNBLOCK, CLEANUP_SIGNALS)
        events = watch(process, log)
        ready_deadline = time.monotonic() + args.ready_timeout
        while True:
            try:
                kind, value = events.get(timeout=max(0.0, ready_deadline - time.monotonic()))
            except queue.Empty:
                fail(f"Proxy not ready within {args.ready_timeout}s; log: {log.name}")
            if kind == "ready":
                proxy_id = value
                break
            fail(f"Proxy {'failed: ' + value if kind == 'error' else f'exited {value}'} before it was ready; log: {log.name}")
        plan["proxy"]["id"] = proxy_id
        deadline = time.monotonic() + args.timeout
        context = args.context or f"ask-{suffix}"
        receipt = comm.call(["send_message"], {
            "to": proxy_id, "parts": [{"data": {"to": worker["id"], "parts": [{"text": args.text}]}}],
            "reasoning": "Relay one message and return the worker's reply", "replyRequired": True,
            "key": args.key or f"ask-{suffix}", "contextId": context}, operator_id)
        def between():
            if failure := proxy_failure(events, log.name):
                fail(f"{failure}. Message {receipt['id']} stays pending.")
            keep_present()

        answer = await_reply(comm, operator_id, receipt["id"], deadline, between)
        if answer is None:
            fail(f"No reply within {args.timeout}s to message {receipt['id']}; log: {log.name}")
        comm.call(["complete"], {"message": answer["id"]}, operator_id)
        print(json.dumps({**plan, "reply": answer.get("parts", []), "outcome": answer["outcome"],
                          "sent": receipt["id"], "answer": answer["id"], "contextId": context}, ensure_ascii=False))
        log.close()
        os.unlink(log.name)
        return 0 if answer["outcome"] == "completed" else 1
    finally:
        if process:
            stop(process)
        if log:
            log.close()
        if joined:
            try:
                comm.call(["leave"], {}, operator_id)
            except SystemExit as error:
                print(f"Could not leave operator binding {operator_id}: {error}", file=sys.stderr)
