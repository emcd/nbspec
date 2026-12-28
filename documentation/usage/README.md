# Usage reference

All commands operate on the project notebook, derived from the git remote
by default or named explicitly with `--notebook <name>`. The notebook is
held by [nb](https://github.com/xwmx/nb); `nbspec` orchestrates around it
but does not replace it (CI uses `nb.sh@7.24.0`; older and newer 7.x
releases should work but are not exercised in our test matrix).

- [Create](create.md) — scaffold a change namespace
- [Display](display.md) — status, readiness, work progress, drift
- [Survey](survey.md) — whole-notebook overview, inventory, completed
- [Render](render.md) — scratch trees and the complete-change diff
- [Validate](validate.md) — native grammar validation
- [Review](review.md) — content-bound verdicts
- [Merge](merge.md) — materialize, archive, retire
- [Import / Export](import-export.md) — OpenSpec filesystem interchange
- [Authoring](authoring.md) — writing changes in the notebook
- [Authoring verbs](authoring-verbs.md) — block-addressed add/modify/remove/rename/edit
- [MCP server](mcp-server.md) — `nbspec serve mcp`
- [Configuration](configuration.md) — settings, structures, registries, trust
