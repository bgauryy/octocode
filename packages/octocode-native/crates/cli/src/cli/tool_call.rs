//! One tool command: its JSON input, where it runs, and what an interrupt does.
use super::commands::{self, ToolArgs};
use super::output::Printed;
use super::tool_package::ToolPackage;
use super::{OutputMode, cli_host, serve, start_failed};
use octocode_contract_types::ErrorCode;
use octocode_native::runtime::{Channel, HostLifetime, HostOptions, RuntimeError, ToolRuntime};
use octocode_runtime_base::contracts::text_query;
use octocode_runtime_base::id::ToolId;
use serde_json::Value;

/// Parse the query, then run it on the workspace's warm server (read-only
/// tools) or in this process.
pub(super) async fn run_tool(tool: commands::ToolCommand, mode: OutputMode) -> u8 {
    let mode = if tool.args.lean {
        OutputMode {
            json: true,
            lean: true,
        }
    } else {
        mode
    };
    let input = match tool_input(tool.name, &tool.args) {
        Ok(input) => input,
        // No query to run is a rejected call, printed as the runtime's are.
        Err(message) => {
            let rejected = RuntimeError {
                code: ErrorCode::InvalidInput,
                message,
                payload: None,
                validation_issues: None,
            };
            return Printed::finish(tool.name, Err(rejected), mode.json, &Value::Null, None)
                .print();
        }
    };
    if tool.args.all_pages {
        return super::all_pages::run(tool.name, input, mode).await;
    }
    let mut loaded = None;
    if !tool.args.stats
        && ToolId::from_name(tool.name).is_some_and(serve::runs_on_server)
        && let Some(code) = serve::call(tool.name, &input, mode, &mut loaded).await
    {
        return code;
    }
    let runtime = match in_process_runtime(loaded) {
        Ok(runtime) => runtime,
        Err(error) => return start_failed(&error, mode),
    };
    let code = execute(&runtime, tool.name, input, mode).await;
    if tool.args.stats {
        eprintln!("{}", stats_line(&runtime));
    }
    runtime.close().await;
    code
}

/// The `--stats` line: per provider, the requests sent and the reads answered
/// from saved answers while this process ran the call.
fn stats_line(runtime: &ToolRuntime) -> Value {
    let stats = runtime.provider_stats();
    let reading = |stats: &octocode_io::stats::RequestStats| {
        let seen = stats.snapshot();
        serde_json::json!({"requests": seen.requests, "reused": seen.reused})
    };
    serde_json::json!({"stats": {
        "github": reading(&stats.github),
        "packages": reading(&stats.packages),
        "classification": reading(&stats.classification),
    }})
}

/// The runtime a call runs on in this process, with `loaded` when the
/// config files were read already. Progress (a build's stages, a
/// rate-limit wait) goes to a terminal's stderr as notes; stdout keeps only
/// the result. It ends with the command ([`HostLifetime::OneCall`]): it
/// starts no language server in the background and writes what it saves
/// before it answers.
pub(super) fn in_process_runtime(
    loaded: Option<octocode_runtime_base::config::ConfigInput>,
) -> Result<ToolRuntime, RuntimeError> {
    if let Some(print) = progress_printer(stderr_is_terminal()) {
        octocode_io::notice::report_progress_to(print);
    }
    let runtime = ToolRuntime::from_host(HostOptions {
        loaded,
        lifetime: HostLifetime::OneCall,
        ..cli_host()
    })?;
    super::keep_facts_for(&runtime);
    Ok(runtime)
}

/// Where a CLI call's progress lines (a build's stages, a rate-limit wait, a
/// language server starting) go: to stderr as notes when it is a `terminal`,
/// for a person watching the call; nowhere otherwise, since a program reading
/// the streams gets them only when the call ends, beside the result that
/// already says what it needs. MCP relays progress by its own token.
pub(in crate::cli) fn progress_printer(
    terminal: bool,
) -> Option<impl Fn(&str) + Send + Sync + 'static> {
    terminal.then_some(|line: &str| eprintln!("{}", octocode_io::notice::as_note(line)))
}

pub(in crate::cli) fn stderr_is_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stderr().is_terminal()
}

/// The JSON input of a tool command, supplied inline or through --input;
/// with `--content -`, stdin is its one row's `content`.
pub(super) fn tool_input(tool: &str, args: &ToolArgs) -> Result<Value, String> {
    let cli = ToolPackage::for_name(tool).cli();
    if args.input.is_some() && !args.args.is_empty() {
        return Err(format!(
            "--input reads the query; drop the other arguments. Usage: {cli} {tool} --help"
        ));
    }
    if args.content_stdin
        && args
            .input
            .as_deref()
            .is_some_and(|path| path.as_os_str() == "-")
    {
        return Err(format!(
            "--content - and --input - both read stdin: pass the JSON as an argument or with --input FILE. Usage: {cli} {tool} --content - '<json>'"
        ));
    }
    let query = parse_query(tool, args.query_text()?)?;
    if !args.content_stdin {
        return Ok(query);
    }
    with_content(tool, query, stdin_text(std::io::stdin())?)
}

/// Text read from stdin for `--content -`: UTF-8, within the query's size.
pub(super) fn stdin_text(stdin: impl std::io::Read) -> Result<String, String> {
    let bytes = octocode_io::read::read_limited(stdin, commands::MAX_QUERY_BYTES)
        .map_err(|error| format!("Cannot read the content from stdin: {error}"))?
        .ok_or_else(content_too_large)?;
    String::from_utf8(bytes)
        .map_err(|_| "The content from stdin is not UTF-8 text; clasify judges text.".to_owned())
}

fn content_too_large() -> String {
    format!(
        "The query with its stdin content exceeds {} MiB.",
        commands::MAX_QUERY_BYTES >> 20
    )
}

/// `query` with `content` as its one row's `content`. The row must leave the
/// input to stdin: a row judges one of `content`, `source` or `resources`.
pub(super) fn with_content(tool: &str, mut query: Value, content: String) -> Result<Value, String> {
    let cli = ToolPackage::for_name(tool).cli();
    let usage = format!("Usage: {cli} {tool} --content - '{{\"queries\":[{{…}}]}}'");
    let rows = query
        .get_mut("queries")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| {
            format!("--content - fills a query row's content; the JSON has no queries. {usage}")
        })?;
    let [row] = rows.as_mut_slice() else {
        return Err(format!(
            "--content - fills exactly one query row's content; the JSON has {} rows. {usage}",
            rows.len()
        ));
    };
    let row = row.as_object_mut().ok_or_else(|| {
        format!("--content - fills a query row's content; the row is not an object. {usage}")
    })?;
    if let Some(field) = ["content", "source", "resources"]
        .into_iter()
        .find(|field| row.contains_key(*field))
    {
        return Err(format!(
            "--content - supplies the row's content; drop its `{field}`: a row judges one input."
        ));
    }
    row.insert("content".into(), Value::String(content));
    let bytes = serde_json::to_vec(&query).map_or(usize::MAX, |json| json.len());
    if !u64::try_from(bytes).is_ok_and(|bytes| bytes <= commands::MAX_QUERY_BYTES) {
        return Err(content_too_large());
    }
    Ok(query)
}

/// The JSON form's query text, parsed.
fn parse_query(tool: &str, text: Option<String>) -> Result<Value, String> {
    let text_field = ToolId::from_name(tool).and_then(text_query::field);
    let query_text = text.ok_or_else(|| {
        let cli = ToolPackage::for_name(tool).cli();
        let form = if text_field.is_some() {
            "'<command line>' or '<json>'"
        } else {
            "'<json>'"
        };
        format!("Missing query. Usage: {cli} {tool} {form} or --input FILE|-")
    })?;
    // A tool whose query is one command line takes that line as the query:
    // the one row holding it. A JSON envelope starts with `{`.
    if let Some(field) = text_field
        && !query_text.trim_start().starts_with('{')
    {
        return Ok(serde_json::json!({"queries": [{field: query_text.trim()}]}));
    }
    serde_json::from_str::<Value>(&query_text)
        .map_err(|parse_error| format!("Invalid JSON query: {parse_error}"))
}

/// What an interrupted call says while its cancelled work drains.
pub(in crate::cli) const CANCELLING: &str = "Cancelling; press Ctrl-C again to exit now.";

#[derive(Debug, PartialEq, Eq)]
pub(in crate::cli) enum Interrupted {
    /// The cancelled work finished.
    Drained,
    /// A second interrupt arrived first.
    Forced,
}

/// Wait for cancelled `execution` to finish, unless `second` (the next
/// interrupt) arrives first.
pub(in crate::cli) async fn drain_after_interrupt<T>(
    execution: impl std::future::Future<Output = T>,
    second: impl std::future::Future,
) -> Interrupted {
    tokio::select! {
        _ = execution => Interrupted::Drained,
        _ = second => Interrupted::Forced,
    }
}

/// A tool call that ended: as printed, or with an exit code and nothing to
/// print (an interrupt).
pub(in crate::cli) enum Answered {
    Printed(Box<Printed>),
    Exit(u8),
}

/// Execute one tool call and print its result. Exits with the code of the
/// runtime's [`ExitClass`](octocode_runtime_base::response::exit::ExitClass).
async fn execute(runtime: &ToolRuntime, tool: &str, input: Value, mode: OutputMode) -> u8 {
    match answer(runtime, tool, input, mode).await {
        Answered::Printed(printed) => (*printed).print(),
        Answered::Exit(code) => code,
    }
}

/// Execute one tool call in this process: the call as printed in JSON or
/// text (`json_out`), or 130 when an interrupt cancelled it.
pub(super) async fn answer(
    runtime: &ToolRuntime,
    tool: &str,
    input: Value,
    mode: OutputMode,
) -> Answered {
    const REQUEST: &str = "cli-1";
    let admission = match runtime.admit(REQUEST.into()) {
        Ok(admission) => admission.requiring_persistent_continuations(),
        Err(error) => {
            return Answered::Printed(Box::new(Printed::finish(
                tool,
                Err(error),
                mode,
                &input,
                None,
            )));
        }
    };
    let query = if mode.lean {
        super::lean::projection_query(tool, &input)
    } else if mode.json {
        Value::Null
    } else {
        input.clone()
    };
    let execution = runtime.execute(admission, tool.into(), input, Channel::Cli);
    tokio::pin!(execution);
    let result = tokio::select! {
        result = &mut execution => result,
        signal = tokio::signal::ctrl_c() => {
            if signal.is_err() {
                execution.await
            } else {
                runtime.requests.cancel(REQUEST);
                eprintln!("{}", octocode_io::notice::as_note(CANCELLING));
                if drain_after_interrupt(&mut execution, tokio::signal::ctrl_c()).await
                    == Interrupted::Forced
                {
                    // Work that ignores cancellation must not hold the
                    // terminal hostage: the user asked twice. Returning would
                    // drop the runtime in `main`, which joins its blocking
                    // threads, so the process exits here instead.
                    std::process::exit(130);
                }
                return Answered::Exit(130);
            }
        }
    };
    let cwd = std::env::current_dir().ok();
    Answered::Printed(Box::new(Printed::finish(
        tool,
        result,
        mode,
        &query,
        cwd.as_deref(),
    )))
}
