#!/usr/bin/env node
// octocode-graph mcp: the MCP server (mcp-server.ts) with the saved-graph tools and the engine's graph tools.
import { serve } from '../mcp-server.ts';

await serve('mcp');
