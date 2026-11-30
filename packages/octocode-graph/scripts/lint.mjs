// Run the repository's skill checker (the source octocode-mcp stages its bundled copy from).
await import(
  new URL(
    '../../../skills/octocode-skills/scripts/skill-review.mjs',
    import.meta.url
  ).href
);
