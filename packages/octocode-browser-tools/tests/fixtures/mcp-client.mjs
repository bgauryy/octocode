export const { connectStdio, cliFromMcp } =
  await import('@octocodeai/mcp-to-cli').catch(
    () => import('../../../mcp-to-cli/dist/index.js')
  );
