import { existsSync } from 'fs';
import * as os from 'os';
import * as path from 'path';
import type { ConfigKey } from './mcpConfig';

export type McpClientDef = {
  name: string;
  getConfigPath: () => string;
  configKey: ConfigKey;
  /** Whether the client is installed; a bulk install skips one that is not. Absent: always installed. */
  isPresent?: () => boolean;
};

export type EditorInfo = {
  configKey: ConfigKey;
  name: string;
  mcpConfigPath: string | null;
};

type PlatformOptions = {
  appData?: string;
  homeDir?: string;
  platform?: NodeJS.Platform;
};

type ClientOptions = PlatformOptions & {
  /**
   * The running editor's `User/globalStorage` folder, which holds each
   * extension's settings (Cursor, Windsurf and VS Code Insiders each have
   * their own). Absent: VS Code's.
   */
  globalStorage?: string;
  /** Whether this editor has the extension with that id installed. */
  hasExtension?: (id: string) => boolean;
};

const CLINE_ID = 'saoudrizwan.claude-dev';
const ROO_CODE_ID = 'rooveterinaryinc.roo-cline';

function resolvePlatformOptions(
  options: PlatformOptions = {}
): Required<PlatformOptions> {
  return {
    appData: options.appData ?? process.env.APPDATA ?? '',
    homeDir: options.homeDir ?? os.homedir(),
    platform: options.platform ?? process.platform,
  };
}

export function getPlatformConfigBase(options: PlatformOptions = {}): string {
  const { appData, homeDir, platform } = resolvePlatformOptions(options);

  if (platform === 'darwin') {
    return path.join(homeDir, 'Library', 'Application Support');
  }

  if (platform === 'win32') {
    return appData || path.join(homeDir, 'AppData', 'Roaming');
  }

  return path.join(homeDir, '.config');
}

export function createMcpClients(
  options: ClientOptions = {}
): Record<string, McpClientDef> {
  const globalStorage = () =>
    options.globalStorage ??
    path.join(getPlatformConfigBase(options), 'Code', 'User', 'globalStorage');
  const installed = (id: string) => () => options.hasExtension?.(id) ?? true;
  return {
    cline: {
      name: 'Cline',
      getConfigPath: () =>
        path.join(
          globalStorage(),
          CLINE_ID,
          'settings',
          'cline_mcp_settings.json'
        ),
      configKey: 'mcpServers',
      isPresent: installed(CLINE_ID),
    },
    rooCode: {
      name: 'Roo Code',
      getConfigPath: () =>
        path.join(
          globalStorage(),
          ROO_CODE_ID,
          'settings',
          'mcp_settings.json'
        ),
      configKey: 'mcpServers',
      isPresent: installed(ROO_CODE_ID),
    },
    trae: {
      name: 'Trae',
      getConfigPath: () =>
        path.join(getPlatformConfigBase(options), 'Trae', 'mcp.json'),
      configKey: 'mcpServers',
      // Trae is its own editor: present when its configuration folder exists.
      isPresent: () =>
        existsSync(path.join(getPlatformConfigBase(options), 'Trae')),
    },
  };
}

export function detectEditorInfo(
  appName: string,
  options: PlatformOptions = {}
): EditorInfo {
  try {
    const normalizedAppName = appName.toLowerCase();
    const { homeDir, platform } = resolvePlatformOptions(options);

    if (normalizedAppName.includes('cursor')) {
      const cursorConfigPath =
        platform === 'win32'
          ? path.join(getPlatformConfigBase(options), 'Cursor', 'mcp.json')
          : path.join(homeDir, '.cursor', 'mcp.json');
      return {
        name: 'Cursor',
        configKey: 'mcpServers',
        mcpConfigPath: cursorConfigPath,
      };
    }

    if (normalizedAppName.includes('windsurf')) {
      return {
        name: 'Windsurf',
        configKey: 'mcpServers',
        mcpConfigPath: path.join(
          homeDir,
          '.codeium',
          'windsurf',
          'mcp_config.json'
        ),
      };
    }

    if (normalizedAppName.includes('antigravity')) {
      return {
        name: 'Antigravity',
        configKey: 'mcpServers',
        mcpConfigPath: path.join(
          homeDir,
          '.gemini',
          'antigravity',
          'mcp_config.json'
        ),
      };
    }

    if (normalizedAppName.includes('trae')) {
      return {
        name: 'Trae',
        configKey: 'mcpServers',
        mcpConfigPath: path.join(
          getPlatformConfigBase(options),
          'Trae',
          'mcp.json'
        ),
      };
    }

    return {
      name: 'VS Code',
      configKey: 'servers',
      mcpConfigPath: path.join(
        getPlatformConfigBase(options),
        normalizedAppName.includes('insiders') ? 'Code - Insiders' : 'Code',
        'User',
        'mcp.json'
      ),
    };
  } catch {
    return {
      name: 'VS Code',
      configKey: 'servers',
      mcpConfigPath: null,
    };
  }
}
