# MCP Server

`nbspec serve mcp` starts a Model Context Protocol server on stdio that
exposes one tool per CLI verb (`create`, `display`, `validate`,
`render`, `merge`, `review`, `import`, `export`, `survey`, `add`,
`modify`, `remove`, `rename`, `edit`). The notebook resolves once at startup (the
`--notebook` flag is inherited from the parent CLI) and holds that
notebook for the server lifetime — there is no per-tool override.

The `import` and `export` tools report a `paused` status for
active change trees: the structured payload records the pause
and its prerequisite (a notebook transaction/checkpoint
primitive). Legacy archive trees convert to deterministic
tar.zst archives. See `nbspec import --help` and
`documentation/agents/nbspec.md` for the full pause contract.

Start the MCP server with an explicit notebook:

```sh
nbspec serve mcp --notebook myproject
```

Or run it inside the project's git checkout to derive the notebook
name from the working directory:

```sh
nbspec serve mcp
```

Register the server with an MCP-aware client (Claude Desktop, OpenCode,
etc.) by adding an entry to its `mcpServers` configuration:

```json
{
  "mcpServers": {
    "nbspec": {
      "command": "nbspec",
      "args": ["serve", "mcp"]
    }
  }
}
```

The `validate` tool returns text plus structured diagnostics: on
success, `{ valid: true, proposal_id, documents_checked, structure }`;
on failure, `{ valid: false, proposal_id, diagnostics: [...] }` where
each entry carries `note`, `artifact_id`, `line` (nullable), and
`message`. Clients branch on the structured payload; agents that
prefer text can still scrape the conventional
`note:line: [artifact] message` lines.

The `survey` tool takes a `view` parameter (`overview` by
default, or `archives`; see [Survey](survey.md)). The overview
returns summary counts, proposal entries with typed
work/valid/gate fields, and the artifacts inventory rows; the
archives view returns completed proposals only.
