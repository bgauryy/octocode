import * as fs from 'fs/promises';
import * as os from 'os';
import * as path from 'path';
import { describe, expect, it } from 'vitest';

import {
  createMcpClients,
  detectEditorInfo,
  getPlatformConfigBase,
} from '../src/configPaths';

describe('getPlatformConfigBase', () => {
  it('returns Application Support on macOS', () => {
    expect(
      getPlatformConfigBase({ platform: 'darwin', homeDir: '/Users/tester' })
    ).toBe('/Users/tester/Library/Application Support');
  });

  it('prefers APPDATA on Windows', () => {
    expect(
      getPlatformConfigBase({
        platform: 'win32',
        homeDir: 'C:\\Users\\tester',
        appData: 'C:\\Users\\tester\\AppData\\Roaming',
      })
    ).toBe('C:\\Users\\tester\\AppData\\Roaming');
  });

  it('falls back to ~/.config on Linux', () => {
    expect(
      getPlatformConfigBase({ platform: 'linux', homeDir: '/home/tester' })
    ).toBe('/home/tester/.config');
  });
});

describe('detectEditorInfo', () => {
  const baseOptions = {
    appData: 'C:\\Users\\tester\\AppData\\Roaming',
    homeDir: '/Users/tester',
    platform: 'darwin' as const,
  };

  it('detects Cursor on macOS', () => {
    expect(detectEditorInfo('Cursor', baseOptions)).toEqual({
      name: 'Cursor',
      configKey: 'mcpServers',
      mcpConfigPath: '/Users/tester/.cursor/mcp.json',
    });
  });

  it('detects Cursor on Windows with APPDATA', () => {
    expect(
      detectEditorInfo('Cursor', {
        appData: 'C:\\Users\\tester\\AppData\\Roaming',
        homeDir: 'C:\\Users\\tester',
        platform: 'win32',
      })
    ).toEqual({
      name: 'Cursor',
      configKey: 'mcpServers',
      mcpConfigPath: 'C:\\Users\\tester\\AppData\\Roaming/Cursor/mcp.json',
    });
  });

  it('detects Windsurf', () => {
    expect(detectEditorInfo('Windsurf', baseOptions)).toEqual({
      name: 'Windsurf',
      configKey: 'mcpServers',
      mcpConfigPath: '/Users/tester/.codeium/windsurf/mcp_config.json',
    });
  });

  it('falls back to VS Code', () => {
    expect(detectEditorInfo('Code - Insiders', baseOptions)).toEqual({
      name: 'VS Code',
      mcpConfigPath:
        '/Users/tester/Library/Application Support/Code - Insiders/User/mcp.json',
      configKey: 'servers',
    });
  });
});

describe('createMcpClients', () => {
  it('creates platform-aware MCP client paths', () => {
    const clients = createMcpClients({
      homeDir: '/Users/tester',
      platform: 'darwin',
    });

    expect(clients.cline.getConfigPath()).toBe(
      path.join(
        '/Users/tester/Library/Application Support',
        'Code',
        'User',
        'globalStorage',
        'saoudrizwan.claude-dev',
        'settings',
        'cline_mcp_settings.json'
      )
    );
    expect(clients.trae.getConfigPath()).toBe(
      '/Users/tester/Library/Application Support/Trae/mcp.json'
    );
  });

  it("puts Cline and Roo Code under the running editor's global storage", () => {
    // Cursor, Windsurf and VS Code Insiders keep each extension's settings under their own User folder.
    const globalStorage = '/Users/tester/Library/Application Support/Cursor/User/globalStorage';
    const clients = createMcpClients({ homeDir: '/Users/tester', platform: 'darwin', globalStorage });
    expect(clients.cline.getConfigPath()).toBe(
      path.join(globalStorage, 'saoudrizwan.claude-dev', 'settings', 'cline_mcp_settings.json')
    );
    expect(clients.rooCode.getConfigPath()).toBe(
      path.join(globalStorage, 'rooveterinaryinc.roo-cline', 'settings', 'mcp_settings.json')
    );
  });

  it('reports a client present when its extension is installed or its editor folder exists', async () => {
    const homeDir = await fs.mkdtemp(path.join(os.tmpdir(), 'octocode-clients-'));
    try {
      const installed = new Set(['saoudrizwan.claude-dev']);
      const clients = createMcpClients({ homeDir, platform: 'linux', hasExtension: id => installed.has(id) });
      expect(clients.cline.isPresent?.()).toBe(true);
      expect(clients.rooCode.isPresent?.()).toBe(false);
      expect(clients.trae.isPresent?.()).toBe(false);
      await fs.mkdir(path.join(homeDir, '.config', 'Trae'), { recursive: true });
      expect(clients.trae.isPresent?.()).toBe(true);
    } finally {
      await fs.rm(homeDir, { recursive: true, force: true });
    }
  });
});
