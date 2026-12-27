use super::commands::Command;
use super::output::{error_envelope, write_json};
use super::{OutputMode, ToolPackage, build_version, stdout_is_terminal};
use clap::{CommandFactory, FromArgMatches, Parser};
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::config::RuntimeSurface;
use octocode_runtime_base::execution::availability::ToolAvailability;
use octocode_runtime_base::id::ToolId;
use serde_json::{Value, json};
use std::io::{self, Write};

/// The build profile: a dev-profile build (`build:dev`) runs with debug
/// assertions and unoptimized code, so its timings are not a release build's.
const BUILD_PROFILE: &str = if cfg!(debug_assertions) {
    "debug"
} else {
    "release"
};

/// What `--version --json` prints: the command, its version
/// ([`build_version`]) and its build profile ([`BUILD_PROFILE`]).
fn version_json(package: ToolPackage) -> Value {
    json!({
        "name": package.cli(),
        "version": build_version(),
        "profile": BUILD_PROFILE,
    })
}

#[derive(Parser)]
#[command(
    name = "octocode-mcp",
    version = build_version(),
    about = "Native Octocode research tools",
    after_help = ROOT_HELP_AFTER
)]
pub(crate) struct Args {
    #[arg(skip)]
    pub(super) package: ToolPackage,
    #[command(subcommand)]
    pub(super) command: Command,
    /// Print JSON instead of text: indented on a terminal, one line on a pipe.
    #[arg(long, global = true)]
    pub(super) json: bool,
}

/// The first lines of both root helps: the command's uses. Run bare in a
/// terminal it prints this help, so the help first says that an MCP client
/// runs it bare.
fn root_uses() -> String {
    let cli = ToolPackage::Research.cli();
    let uses = [
        (
            cli.to_owned(),
            "run by an MCP client (stdin not a terminal): the MCP server",
        ),
        (format!("{cli} mcp"), "the MCP server, started by hand"),
        (
            format!("{cli} <command>"),
            "the CLI: a tool, schema, auth, config, install, ...",
        ),
    ];
    let width = uses.iter().map(|(form, _)| form.len()).max().unwrap_or(0);
    let lines = uses
        .iter()
        .map(|(form, what)| format!("  {form:width$}  {what}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("Octocode research tools: the MCP server and the CLI in one command.\n{lines}")
}

/// The long root help, composed by `help_command`: the uses
/// ([`root_uses`]), this opening (routing and the call envelope), each
/// listed tool's required fields, then the tail, so the fields are read
/// before the output rules.
pub(super) const ROOT_HELP_HEAD: &str = r#"Route by where the evidence is: this checkout (local tools, lspSearch), a package
(artifactSearch), another repo (gh tools); read the deciding span before a claim.
Which tool, how little to ask for: schema --view flow.

Tools: one JSON envelope: {"queries":[…]}, optionally with "responseChars" (page
size target; the rest pages, nothing dropped), or {"cursor":"…"} alone. One subject
per call, stated once beside queries or the cursor: "mainGoal" (the user's
question; clasify's judge reads it) and "reasoning" (why this call). --input
FILE|- reads the same JSON from a file or stdin; clasify --content - reads one
row's text from stdin."#;

/// The long root help after the required fields: discovery and output rules.
const ROOT_HELP_TAIL: &str = r#"Discovery, smallest first: schema <tool> --view variants (operations, required
fields, an example); schema <tool> (every field); schema --view full (all tools).
All tools run here, MCP opt-ins included, for example:
  ghCloneRepo '{"queries":[{"owner":"o","repo":"r"}]}', then local tools at location.path.

Output: text, on a terminal or a pipe; --json prints JSON.
For a single tool page, --lean prints compact JSON with one success under data.
Text shows control characters as pictures (␛, ␇, ␊); --json keeps them exact.
Text on stdout: search hits (line:text, context line-text), sites and outlines
under their file's path once, a lone one as path:line:…; path:N is always a line,
and [ … ] after a line or path lists its other fields; a text field every hit of
a file holds (role call) prints where its value changes and holds for the hits
after it. Files sharing a directory, hits and listings alike, print relative to
the # root: line before them. Counts by file are a table,
count first. A listing puts entries under their dir/ (one entry: dir/entry).
Any other result is indented key: value lines (a read's numbered lines
unindented); a field every item of a list shares follows the list's key in
[ … ]. Fractions print to 4 significant digits (--json keeps them exact). A
batch heads each row with ## results[N] (N: its query's place) and names it
on each of its # lines; objects every row shares print once before the rows.
After each row's content, as # lines on stdout: its status unless ok (empty,
error, outOfRange), each page state (length of total unit, after
offset), its warnings and hints, then the commands to run next. So stdout
alone tells no hits, a failure and a first page apart, and says how to read
the answer.
Every stderr line is a # note: the row's counters on one line, related leads
and notices, and progress when stderr is a terminal.
Errors: a failed row as above. A call rejected before it runs (invalid input,
timeout) prints the same way: errorCode and error, then # status: error; with
--json, the JSON envelope. Both are on stdout.
Exits: 0 success, 1 empty, 2 correctInput (invalid input or a missing target),
4 refused (auth, permission, policy), 5 unservable, 6 restart (stale page or
edit conflict), 7 transient (a retry can help), 130 interrupted. Every error row
states its errorClass. A batch exits 2 if any row is correctInput, else 4 if any
is refused, else 6 if any is restart, else 5 if any is unservable, else 7 when
every failure is transient, else 1 only when every row is empty or out of range,
else 0; stdout still carries every row's result.
More pages still exit 0: the reply ends with a # next: command while more remains; run it until none does."#;

/// The last lines of both root helps.
const ROOT_HELP_AFTER: &str = "Run: octocode-mcp <tool> '<json>' or --input FILE|-\nUse --help for output rules and exit codes; <tool> --help for JSON examples.";

/// How a parse error is reported: as JSON for `--json` anywhere; as text on
/// stderr otherwise.
pub(super) fn parse_error_mode(argv: &[std::ffi::OsString]) -> OutputMode {
    OutputMode::from(argv.iter().any(|arg| arg == "--json" || arg == "--lean"))
}

/// Clap's diagnostic without its "to pass '-L' as a value, use '-- -L'" tip:
/// an unknown flag is a flag the tool lacks (its help lists the ones it has),
/// never a positional value that starts with `-`.
pub(super) fn without_dash_dash_tip(rendered: &str) -> String {
    rendered
        .split_inclusive('\n')
        .filter(|line| !(line.contains("to pass '") && line.contains("as a value, use '-- ")))
        .collect()
}

/// Clap's diagnostic as text on stderr, colored when stderr is a terminal,
/// with secrets scrubbed.
pub(super) fn print_clap_error(error: &clap::Error) {
    let original = error.render().to_string();
    let sanitized =
        octocode_runtime_base::security::scrub_error_text(&without_dash_dash_tip(&original));
    if sanitized == original {
        let _ = error.print();
    } else {
        let _ = io::stderr().lock().write_all(sanitized.as_bytes());
    }
}

/// Clap's whole diagnostic as the JSON envelope: `error` is its error line
/// and `tip:` lines (the did-you-mean names), and every other line (possible
/// values, usage) is a `details` entry.
pub(super) fn clap_error_envelope(error: &clap::Error) -> Value {
    let rendered = without_dash_dash_tip(&error.render().to_string());
    let (message, details): (Vec<&str>, Vec<&str>) = rendered
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .partition(|line| line.starts_with("error: ") || line.starts_with("tip: "));
    let mut message = message
        .iter()
        .map(|line| line.strip_prefix("error: ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("; ");
    if message.is_empty() {
        message = match details.iter().find(|line| line.starts_with("Usage:")) {
            Some(usage) => format!("missing required argument or subcommand ({usage})"),
            None => "missing required argument or subcommand".to_owned(),
        };
    }
    // A rejected command line is the caller's input, like a bad query.
    error_envelope(ErrorCode::InvalidInput, &message, &details)
}

/// Where the command word runs when the parser refused it as a subcommand
/// but another package serves a tool of that name.
fn other_package_tool_note(
    package: ToolPackage,
    error: &clap::Error,
    argv: &[std::ffi::OsString],
) -> Option<String> {
    if error.kind() != clap::error::ErrorKind::InvalidSubcommand {
        return None;
    }
    let name = argv
        .iter()
        .skip(1)
        .filter_map(|arg| arg.to_str())
        .find(|arg| !arg.starts_with('-'))?;
    package.elsewhere_note(name)
}

pub(crate) fn parse_args() -> Result<Args, u8> {
    parse_args_from(std::env::args_os())
}

/// Which standard streams are a terminal: a bare invocation's command
/// depends on them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Terminals {
    pub(super) stdin: bool,
    pub(super) stdout: bool,
}

impl Terminals {
    fn of_this_process() -> Self {
        use std::io::IsTerminal;
        Self {
            stdin: io::stdin().is_terminal(),
            stdout: stdout_is_terminal(),
        }
    }
}

pub(super) fn parse_args_from<I, T>(argv: I) -> Result<Args, u8>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    parse_args_on(argv, Terminals::of_this_process())
}

/// The command a bare invocation runs. The research package is the MCP
/// server when stdin is not a terminal (an MCP client started it) and the
/// root help when it is (a person typed it). The graph selector answers a
/// pipe with the schema: its MCP server is `octocode-graph mcp`, which runs
/// in Node, not this binary.
fn bare_command(package: ToolPackage, terminals: Terminals) -> &'static str {
    match package {
        ToolPackage::Research if !terminals.stdin => "mcp",
        ToolPackage::Graph if !terminals.stdout => "schema",
        ToolPackage::Research | ToolPackage::Graph => "--help",
    }
}

/// [`parse_args_from`] with the terminal state given, so tests decide it.
pub(super) fn parse_args_on<I, T>(argv: I, terminals: Terminals) -> Result<Args, u8>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let mut argv: Vec<std::ffi::OsString> = argv.into_iter().map(Into::into).collect();
    // The graph distribution delegates to this same binary through a private selector.
    let package = if argv.get(1).is_some_and(|arg| arg == "__graph") {
        argv.remove(1);
        argv[0] = "octocode-graph".into();
        ToolPackage::Graph
    } else {
        ToolPackage::Research
    };
    if argv.len() == 1 {
        argv.push(bare_command(package, terminals).into());
    }
    match package_command(package)
        .try_get_matches_from(&argv)
        .and_then(|matches| Args::from_arg_matches(&matches))
    {
        Ok(mut args) => {
            args.package = package;
            Ok(args)
        }
        Err(error) => {
            let mode = parse_error_mode(&argv);
            if mode.json && error.kind() == clap::error::ErrorKind::DisplayVersion {
                return Err(write_json(&version_json(package)));
            }
            let show_raw_help = is_raw_help(&error, mode.json);
            let error = if show_raw_help {
                help_command(package)
                    .try_get_matches_from(&argv)
                    .err()
                    .unwrap_or(error)
            } else {
                error
            };
            let displays_text = is_raw_help(&error, mode.json)
                || error.kind() == clap::error::ErrorKind::DisplayVersion;
            if displays_text {
                let _ = error.print();
                return Err(clap_exit_code(&error));
            }
            let elsewhere = other_package_tool_note(package, &error, &argv);
            if !mode.json {
                print_clap_error(&error);
                if let Some(note) = elsewhere {
                    eprintln!("{note}");
                }
                return Err(clap_exit_code(&error));
            }
            let mut envelope = clap_error_envelope(&error);
            if let (Some(note), Some(message)) = (elsewhere, envelope["error"].as_str()) {
                envelope["error"] = json!(format!("{message}; {note}"));
            }
            write_json(&envelope);
            Err(2)
        }
    }
}

/// Project the one clap definition onto the installed package, including direct help.
fn package_command(package: ToolPackage) -> clap::Command {
    let all = Args::command();
    let mut command = clap::Command::new(package.cli())
        .version(build_version())
        .subcommand_required(true)
        .args(all.get_arguments().cloned())
        .subcommands(
            all.get_subcommands()
                .filter(|sub| {
                    let name = sub.get_name();
                    match ToolId::from_name(name) {
                        Some(id) => ToolPackage::of(id) == package,
                        // The graph distribution's selector keeps `schema`; its graph
                        // tools are CLI commands, never MCP tools, so it serves no MCP.
                        None => package == ToolPackage::Research || name == "schema",
                    }
                })
                .cloned(),
        );
    if package == ToolPackage::Graph {
        command = command.about("Create and query Octocode graph snapshots");
    } else {
        command = command.about(root_uses()).after_help(ROOT_HELP_AFTER);
    }
    command
}

/// The exit code clap gives `error`: 0 for help and version, 2 for a usage
/// error. Clap gives no other; one would read as a usage error.
fn clap_exit_code(error: &clap::Error) -> u8 {
    u8::try_from(error.exit_code()).unwrap_or(2)
}

pub(super) fn is_help(error: &clap::Error) -> bool {
    matches!(
        error.kind(),
        clap::error::ErrorKind::DisplayHelp
            | clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
    )
}

/// Under `--json`, only explicit `--help` (`DisplayHelp`) prints raw help text;
/// `DisplayHelpOnMissingArgumentOrSubcommand` returns the structured JSON error.
fn is_raw_help(error: &clap::Error, json: bool) -> bool {
    if json {
        error.kind() == clap::error::ErrorKind::DisplayHelp
    } else {
        is_help(error)
    }
}

/// Help lists tools allowed by configuration; schema and execution also
/// check provider readiness. A hidden tool keeps its own help. Help starts
/// no runtime, cache maintenance, provider request, or config warnings.
pub(super) fn hide_unavailable_tools(mut command: clap::Command) -> clap::Command {
    use octocode_runtime_base::config::{acquire_config_input, resolve_config};
    let (Ok(cwd), Some(home)) = (std::env::current_dir(), std::env::home_dir()) else {
        return command;
    };
    let surface = RuntimeSurface::Cli;
    let input = acquire_config_input(octocode_io::env::vars_lossy(), cwd, home, surface);
    let config = resolve_config(&input);
    let availability = ToolAvailability::resolve(&config, surface);
    for tool in ToolId::ALL {
        if command.find_subcommand(tool.as_str()).is_some()
            && !availability.is_available(tool.as_str())
        {
            command = command.mut_subcommand(tool.as_str(), |sub| sub.hide(true));
        }
    }
    command
}

/// The help command: unavailable tools hidden, each tool's help ending with
/// what the query needs (required fields and one runnable example) and where
/// its output fields are explained, and the root help with each available
/// tool's required fields by operation, all from the embedded CLI
/// presentation.
pub(super) fn help_command(package: ToolPackage) -> clap::Command {
    let command = ToolId::ALL
        .into_iter()
        .filter(|tool| ToolPackage::of(*tool) == package)
        .fold(
            hide_unavailable_tools(package_command(package)),
            |command, tool| {
                let name = tool.as_str();
                use octocode_runtime_base::contracts::{cli_tool_help, cli_tool_short_help};
                let (Some(short), Some(full)) = (cli_tool_short_help(name), cli_tool_help(name))
                else {
                    return command;
                };
                let output = super::schema::output_command(name);
                command.mut_subcommand(name, |sub| {
                    sub.after_help(format!("{short}\nOutput fields: {output}"))
                        .after_long_help(format!("{full}\nOutput fields: {output}"))
                })
            },
        );
    if package == ToolPackage::Graph {
        return command;
    }
    let listed: Vec<(&str, Vec<String>)> = ToolId::ALL
        .into_iter()
        .map(ToolId::as_str)
        .filter(|name| {
            command
                .find_subcommand(name)
                .is_some_and(|sub| !sub.is_hide_set())
        })
        .filter_map(|name| Some((name, super::schema::required_by_operation(name)?)))
        .collect();
    let head = format!("{}\n\n{}", root_uses(), ROOT_HELP_HEAD);
    let (tail, after) = (ROOT_HELP_TAIL, ROOT_HELP_AFTER);
    if listed.is_empty() {
        return command.long_about(format!("{head}\n\n{tail}"));
    }
    // --help reads the fields before the output rules; -h, after the commands.
    let fields = required_fields_block(&listed);
    command
        .long_about(format!("{head}\n\n{fields}\n\n{tail}"))
        .after_help(format!("{fields}\n\n{after}"))
        .after_long_help(after)
}

/// The root help's required fields: one entry per listed tool, its parts
/// (`required_by_operation`) wrapped at `;` under the fields column, then
/// where every form and the output fields are explained.
fn required_fields_block(listed: &[(&str, Vec<String>)]) -> String {
    const WIDTH: usize = 88;
    let width = listed.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    let indent = " ".repeat(width + 4);
    let mut block = String::from(
        "Required query fields (\"operation a|b: f\": operation \"a\" or \"b\", plus f):",
    );
    for (name, parts) in listed {
        let mut line = format!("  {name:width$}  ");
        for (index, part) in parts.iter().enumerate() {
            let piece = if index + 1 < parts.len() {
                format!("{part};")
            } else {
                part.clone()
            };
            let start = line.len() == width + 4;
            if !start && line.len() + 1 + piece.len() > WIDTH {
                block.push('\n');
                block.push_str(line.trim_end());
                line.clone_from(&indent);
            } else if !start {
                line.push(' ');
            }
            line.push_str(&piece);
        }
        block.push('\n');
        block.push_str(&line);
    }
    block.push_str(
        "\nBefore a tool's first call: octocode-mcp <tool> --help (every form, examples).\n\
         What output fields mean: schema <tool> --view output",
    );
    block
}
