import * as vscode from 'vscode';
import * as path from 'path';

import { createMcpClients, detectEditorInfo } from './configPaths';
import {
  checkGitHubAuthStatus,
  getGitHubSession,
  getGitHubToken,
  GITHUB_AUTH_PROVIDER_ID,
} from './githubAuth';
import { errorMessage } from './errors';
import { IdeBridgeController } from './ideBridgeController';
import { readJsonFile } from './jsonUtils';
import { McpInstaller } from './mcpInstaller';
import { McpProcess } from './mcpProcess';

let mcpProcess: McpProcess;
let ideBridge: IdeBridgeController | undefined;
let mcpInstaller: McpInstaller;
let outputChannel: vscode.OutputChannel;
let statusBarItem: vscode.StatusBarItem;
let isAuthenticated = false;

function getEditorInfo() {
  return detectEditorInfo(vscode.env.appName);
}

function log(line: string): void {
  outputChannel.appendLine(line);
}

async function loginToGitHub(): Promise<
  vscode.AuthenticationSession | undefined
> {
  try {
    outputChannel.appendLine('Initiating GitHub OAuth login...');

    const session = await getGitHubSession({ createIfNone: true });

    if (session) {
      outputChannel.appendLine(
        `Logged in to GitHub as ${session.account.label}`
      );
      isAuthenticated = true;

      await mcpInstaller.syncToken(session.accessToken);

      vscode.window.showInformationMessage(
        `Signed in to GitHub as ${session.account.label}. MCP configs updated!`
      );

      return session;
    }
  } catch (error) {
    const errorMsg = errorMessage(error);
    outputChannel.appendLine(`GitHub login failed: ${errorMsg}`);
    vscode.window.showErrorMessage(`GitHub login failed: ${errorMsg}`);
  }
  return undefined;
}

async function logoutFromGitHub(): Promise<void> {
  try {
    outputChannel.appendLine('Clearing GitHub token from MCP configs...');
    isAuthenticated = false;

    await mcpInstaller.syncToken(undefined);

    vscode.window.showInformationMessage(
      'GitHub token cleared from MCP configs. To fully sign out, use VS Code Account menu (bottom left).'
    );
  } catch (error) {
    const errorMsg = errorMessage(error);
    outputChannel.appendLine(`Error during logout: ${errorMsg}`);
    vscode.window.showErrorMessage(`Error clearing GitHub token: ${errorMsg}`);
  }
}

async function startMcpServer(): Promise<void> {
  try {
    const result = await mcpProcess.start();
    if (result === 'busy')
      vscode.window.showWarningMessage(
        'MCP server is already running or starting.'
      );
    if (result === 'started')
      vscode.window.showInformationMessage(
        'Octocode MCP server process started.'
      );
  } catch (err) {
    const message = errorMessage(err);
    outputChannel.appendLine(`Failed to start MCP server: ${message}`);
    vscode.window.showErrorMessage(`Failed to start MCP server: ${message}`);
  }
}

function stopMcpServer(): void {
  try {
    if (mcpProcess.stop())
      vscode.window.showInformationMessage('Octocode MCP server stopped.');
    else vscode.window.showWarningMessage('MCP server is not running.');
  } catch (err) {
    const message = errorMessage(err);
    outputChannel.appendLine(`Error stopping server: ${message}`);
    vscode.window.showErrorMessage(`Error stopping server: ${message}`);
  }
}

function updateStatusBar(
  running: boolean,
  authenticated = isAuthenticated
): void {
  try {
    isAuthenticated = authenticated;
    const authTooltip = authenticated
      ? 'GitHub: signed in.'
      : 'GitHub: not signed in. Sign in from the Octocode commands in the Command Palette.';

    if (running) {
      statusBarItem.text = '$(search) Octocode · Running';
      statusBarItem.tooltip = `Octocode MCP server is running.\n${authTooltip}\nClick to stop the server.`;
      statusBarItem.command = 'octocode.stopServer';
      statusBarItem.backgroundColor = undefined;
    } else {
      statusBarItem.text = '$(search) Octocode · Stopped';
      statusBarItem.tooltip = `Octocode MCP server is stopped.\n${authTooltip}\nClick to start the server.`;
      statusBarItem.command = 'octocode.startServer';
      statusBarItem.backgroundColor = undefined;
    }
    statusBarItem.name = 'Octocode';
    statusBarItem.accessibilityInformation = {
      label: `Octocode server ${running ? 'running' : 'stopped'}. ${authTooltip}`,
    };
    statusBarItem.show();
  } catch (err) {
    outputChannel.appendLine(`Error updating status bar: ${err}`);
  }
}

async function autoInstallForEditor(
  config: vscode.WorkspaceConfiguration,
  editorInfo: ReturnType<typeof getEditorInfo>
): Promise<void> {
  try {
    const autoInstall = config.get<boolean>('autoInstallMcp', true);
    if (autoInstall && editorInfo.mcpConfigPath) {
      let needsInstall = true;

      const existingConfig = await readJsonFile<
        Record<string, Record<string, unknown>>
      >(editorInfo.mcpConfigPath);
      if (existingConfig?.[editorInfo.configKey]?.octocode) {
        needsInstall = false;
      }

      if (needsInstall) {
        const wasInstalled = await mcpInstaller.install(
          {
            name: editorInfo.name,
            path: editorInfo.mcpConfigPath,
            configKey: editorInfo.configKey,
          },
          false
        );
        if (wasInstalled === 'installed') {
          vscode.window.showInformationMessage(
            `Octocode MCP server has been configured. Restart ${editorInfo.name} to enable it.`
          );
        }
      }
    }
  } catch (autoInstallErr) {
    outputChannel.appendLine(`Auto-install failed: ${autoInstallErr}`);
  }
}

export async function activate(
  context: vscode.ExtensionContext
): Promise<void> {
  try {
    outputChannel = vscode.window.createOutputChannel('Octocode MCP');

    const editorInfo = getEditorInfo();

    outputChannel.appendLine(
      `Octocode MCP extension activated in ${editorInfo.name}`
    );

    statusBarItem = vscode.window.createStatusBarItem(
      vscode.StatusBarAlignment.Right,
      100
    );
    context.subscriptions.push(statusBarItem, outputChannel);
    mcpInstaller = new McpInstaller({
      clients: createMcpClients({
        // This extension's storage sits beside every other extension's in the
        // running editor, so Cline and Roo Code resolve in Cursor or Insiders too.
        globalStorage: path.dirname(context.globalStorageUri.fsPath),
        hasExtension: id => vscode.extensions.getExtension(id) !== undefined,
      }),
      editorInfo: getEditorInfo,
      getToken: () => getGitHubToken(log),
      output: log,
      info: message => vscode.window.showInformationMessage(message),
      error: message => vscode.window.showErrorMessage(message),
    });
    mcpProcess = new McpProcess({
      getToken: () => getGitHubToken(log),
      output: message => outputChannel.appendLine(message),
      state: running => updateStatusBar(running),
      error: error => {
        outputChannel.appendLine(`MCP server error: ${error.message}`);
        vscode.window.showErrorMessage(`MCP server error: ${error.message}`);
      },
    });
    context.subscriptions.push({ dispose: () => mcpProcess.stop() });

    ideBridge = new IdeBridgeController({ output: log });
    context.subscriptions.push(ideBridge);
    await ideBridge.activate();

    const initialAuthStatus = await checkGitHubAuthStatus(log);
    isAuthenticated = initialAuthStatus.authenticated;
    updateStatusBar(false, isAuthenticated);

    if (initialAuthStatus.authenticated) {
      const { tokenSource, accountName } = initialAuthStatus;
      const account = accountName ? ` as ${accountName}` : '';
      outputChannel.appendLine(
        `GitHub authenticated via ${tokenSource}${account}`
      );
    }

    const config = vscode.workspace.getConfiguration('octocode');

    context.subscriptions.push(
      vscode.commands.registerCommand('octocode.startServer', () => {
        return startMcpServer();
      })
    );

    context.subscriptions.push(
      vscode.commands.registerCommand('octocode.stopServer', () => {
        stopMcpServer();
      })
    );

    context.subscriptions.push(
      vscode.commands.registerCommand('octocode.showStatus', () => {
        if (mcpProcess.running) {
          vscode.window.showInformationMessage(
            "Octocode MCP server is running.\n\nTo use with AI assistants, the server should be configured in your editor's MCP settings."
          );
        } else {
          vscode.window.showInformationMessage(
            "Octocode MCP server is not running.\n\nUse 'Octocode MCP: Start Server' to start it, or install it in your editor's MCP config for automatic startup."
          );
        }
      })
    );

    context.subscriptions.push(
      vscode.commands.registerCommand('octocode.loginGitHub', async () => {
        await loginToGitHub();
        const status = await checkGitHubAuthStatus(log);
        updateStatusBar(mcpProcess.running, status.authenticated);
      })
    );

    context.subscriptions.push(
      vscode.commands.registerCommand('octocode.logoutGitHub', async () => {
        await logoutFromGitHub();
        const status = await checkGitHubAuthStatus(log);
        updateStatusBar(mcpProcess.running, status.authenticated);
      })
    );

    context.subscriptions.push(
      vscode.commands.registerCommand('octocode.showAuthStatus', async () => {
        const status = await checkGitHubAuthStatus(log);
        if (status.authenticated) {
          const source =
            status.tokenSource === 'oauth' ? 'GitHub OAuth' : 'manual token';
          const account = status.accountName ? ` as ${status.accountName}` : '';
          vscode.window.showInformationMessage(
            `GitHub: Authenticated${account} (via ${source})`
          );
        } else {
          const action = await vscode.window.showInformationMessage(
            'GitHub: Not authenticated. Sign in to access private repositories.',
            'Sign in to GitHub'
          );
          if (action === 'Sign in to GitHub') {
            await loginToGitHub();
          }
        }
      })
    );

    context.subscriptions.push(
      vscode.authentication.onDidChangeSessions(async e => {
        if (e.provider.id === GITHUB_AUTH_PROVIDER_ID) {
          try {
            outputChannel.appendLine('GitHub auth session changed');

            const session = await getGitHubSession({ silent: true });

            if (session) {
              outputChannel.appendLine(
                `Session updated for ${session.account.label}`
              );
              isAuthenticated = true;
              await mcpInstaller.syncToken(session.accessToken);
            } else {
              outputChannel.appendLine('Session cleared');
              isAuthenticated = false;
              await mcpInstaller.syncToken(undefined);
            }

            updateStatusBar(mcpProcess.running, isAuthenticated);
          } catch (error) {
            const message = errorMessage(error);
            outputChannel.appendLine(`GitHub token sync failed: ${message}`);
            vscode.window.showErrorMessage(
              `GitHub token sync failed: ${message}`
            );
          }
        }
      })
    );

    context.subscriptions.push(
      vscode.commands.registerCommand('octocode.installMcp', () =>
        mcpInstaller.installForEditor(editorInfo)
      )
    );

    const registerInstallCommand = (command: string, clientKey: string) => {
      context.subscriptions.push(
        vscode.commands.registerCommand(command, async () => {
          await mcpInstaller.installForClient(clientKey);
        })
      );
    };

    registerInstallCommand('octocode.installForCline', 'cline');
    registerInstallCommand('octocode.installForRooCode', 'rooCode');
    registerInstallCommand('octocode.installForTrae', 'trae');

    context.subscriptions.push(
      vscode.commands.registerCommand('octocode.installForAll', () =>
        mcpInstaller.installForAll()
      )
    );

    await autoInstallForEditor(config, editorInfo);

    outputChannel.appendLine('Octocode MCP extension ready.');
  } catch (activationError) {
    console.error('Failed to activate Octocode MCP:', activationError);
    if (activationError instanceof Error) {
      vscode.window.showErrorMessage(
        `Octocode MCP failed to activate: ${activationError.message}`
      );
    }
  }
}

export async function deactivate(): Promise<void> {
  mcpProcess?.stop();
  await ideBridge?.stop();
}
