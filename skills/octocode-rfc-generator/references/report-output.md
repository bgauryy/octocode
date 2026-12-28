Load for saved reports. Use the skill’s `output.md` for status, sections and destination.

<!-- Generated copies: edit skills/common/references/report-output.md, then run skills/common/build.mjs. -->
# Report output

## Artifact ownership

Use the requested destination or `<workspace>/.octocode/<skill-name>/`. Keep scratch in `<workspace>/.octocode/tmp/<skill-name>/`. Start from the project root or working directory, outside any installation or nested `.octocode/`. Edit project files in place. Revise the selected report or use a fresh path dated in the user’s timezone.

Keep raw evidence, citations, full values, failures, schemas and continuations. Link full records behind selections and state unread scope. For build claims record version and digest. Remove temporary binaries and dependencies when finished.

## Report header

For cataloged or rendered reports, supply YAML `status` and `question`, then a `#` title. State the answer once, below the title or in the required Answer, Summary or Finding section. Fill required sections with evidence or explain what is missing. Comments and subheadings alone count as empty. Include confidence or a pending action only when useful.

## Choose the format

Honor explicit format and destination. Resolve routine choices without a follow-up question.

| Request | Deliver | Avoid |
|---|---|---|
| Advice, excerpt or quick finding | Answer in chat unless a record is required | Files, report headers and renderer calls |
| Project document or code change | Use its native format and checks | Adding report metadata to the project file |
| Saved Octocode report | Editable Markdown by default, with the required sections | Automatically creating a viewer |
| Requested or accepted HTML report | Render from the final Markdown and retain the source | Opening a browser for the user without a request |
| Structured data | Use the requested schema, or JSON or CSV for reuse | Prose or fences around raw machine input |

Consult [presentation](presentation.md) for format choices, [evidence](evidence.md) for proof and [handoffs](protocol-catalog.md#catalog) for coordination.

- Cite beside claims with document-relative links or `path/file.ts:42`. Keep captures durable and test links. Tag code fences. Reserve `<details>` with `<summary>` for optional detail.
- Give images useful alt text and attribution. Resolve local paths from the Markdown within the workspace, encoding spaces as `%20`. HTTPS images need a connection. Link external content instead of embedding iframes.

## Visual and data contracts

Use [Mermaid](report-mermaid.md) for diagrams, [graph or chart JSON](report-widgets.md) for interactive data, and installed `octocode-graph` for code maps. State the takeaway, source, units and uncertainty. Provide labels beyond color and add `accTitle` and `accDescr` where supported. The viewer handles styles, controls, data tables and fallbacks. Omit custom scripts, SVG, CSS and initialization directives.

## Render and retrieve

[Validate the final revision](report-render.md#validate-before-delivery) with `--check` for Markdown or `--strict` for HTML. [Inspect HTML or find earlier reports](report-render.md#render-and-retrieve) as needed.
