// The tool set of each non-default preset, declared once as a selector over the tool contract:
// a released tool joins where its section and family match (an empty selector keeps every
// released tool). The generator resolves each into the explicit list the contract emits.
import type { ToolPresetSelector } from '../schema.ts';

export const toolPresets: Record<string, ToolPresetSelector> = {
  full: {},
  // Tools that read only this machine (not ghCloneRepo, which fetches).
  local: { family: 'local' },
  // The GitHub readers (not ghCloneRepo, whose checkout only the local tools read).
  github: { section: 'external', family: 'github' },
  githubcode: {
    section: 'external',
    family: 'github',
    names: ['ghSearchCode', 'ghStructure', 'ghGetFileContent'],
  },
  githubhistory: {
    section: 'external',
    family: 'github',
    names: ['ghSearchHistory', 'ghGetHistoryItem', 'ghGetFileContent'],
  },
};
