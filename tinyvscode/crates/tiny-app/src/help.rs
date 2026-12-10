//! Command-line usage.
pub const HELP: &str = "\
tinyeditor [OPTIONS] [FOLDER | WORKSPACE.code-workspace | FILE]

Opens FOLDER, a .code-workspace file, or the Welcome screen in one native window.

  --welcome            Open the Welcome screen with no folder open
  -r, --reuse-window   Switch the most recently active tinyeditor window to the target
  -n, --new-window     Open a new window even when launched without a target
  --profile NAME       Open in an isolated stack profile (<home>/profiles/NAME)
  --trust              Trust FOLDER: let git and the shell run what the folder configures
  --headless [FOLDER]  Serve FOLDER's workspace MCP tools headlessly without opening a GUI window
  --agents CMD ...     Manage agent profiles, MCP servers, Pi sources and credentials
                       list, use ID, save-profile ID, save-server ID, remove-profile ID,
                       remove-server ID, set-key ..., pi-source ..., import-pi FILE, workspace-mcp
  --agent-api ID       Serve a personal API agent over ACP on stdin/stdout
  --agent-mcp ID       Serve a personal API agent's chat tools over MCP
  --share-skills DIR    Serve skills under one absolute directory through a resource-only MCP server
  --workspace-skills  Serve skills for the trusted workspace attached through TINYEDITOR_SOCKET
  --mcp-server ID      Connect to one enabled personal MCP server over stdin/stdout
  --test-mcp-server ID Open a saved server explicitly for a connection test
  --mcp                Serve the tools of the window open on FOLDER (default: the current
                       folder) to a coding agent, as an MCP server on stdin/stdout
  --pty-daemon         Run the background PTY host that keeps shells alive across restarts
  --install PATH       Copy the color themes of a VS Code extension (a folder or a .vsix
                       file) into the themes folder, then exit. Nothing in it is run.
  --debuggers CMD ...  Debugger packages: list | add recipe.json | install NAME
  --lsp-health [DIR]   List each language's server and where it was found (or how to install one)
  --plugin CMD ...     Manage plugins: list, install [--dev] [--yes] <src>, uninstall
                       [--purge-data] <id>, keygen [dir], sign <dir> <key>, check <dir>
  --sandbox CMD ...    Manage isolated agent worktrees: create [--name ID] [FOLDER],
                       list [FOLDER], remove <ID> [FOLDER]
  --keys               Print the keyboard shortcuts, then exit
  -h, --help           Show this help
  -V, --version        Show the version

Files (in ~/.tinyeditor, or the folder TINYEDITOR_HOME names):
  config.toml        theme, font_size, shell, scrollback, menu_bar, [tasks], [lsp], [agent]
  themes/            *.toml themes and VS Code *-color-theme.json files
  plugins/           <name>/plugin.toml + plugin.wasm
  state.redb         recent workspaces, trusted folders, sessions, plugin storage

Environment:
  TINYEDITOR_THEME     Theme name; wins over config.toml
  TINYEDITOR_PLUGINS   Plugin folder; wins over ~/.tinyeditor/plugins
  TINYEDITOR_TIMING    Print startup timings and frame counts to stderr";
