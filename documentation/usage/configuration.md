# Configuration

Settings are TOML (`general.toml`) and layer, lowest to highest
precedence: embedded defaults, the user-global file (platform
configuration directory, e.g. `~/.config/nbspec/general.toml`), and the
per-project file (`.auxiliary/configuration/nbspec/general.toml`; the
directory is relocatable via `NBSPEC_CONFIG_DIR` or the user-global
`project_configuration_directory` setting).

| Setting | Default | Purpose |
|---------|---------|---------|
| `schema` | embedded `nbspec-default` | Structure name for changes that do not name one |
| `project_configuration_directory` | `.auxiliary/configuration` | Per-project configuration directory (meaningful in the user-global file; relative paths resolve against the project root) |
| `scratch_directory` | platform cache directory | Where rendered change trees land |
| `archives` | `true` | Whether merge writes a change archive |
| `archive_directory` | `documentation/archives` | Repository directory receiving archives (must stay inside the repository; Git LFS recommended, see Merge) |
| `trusted_projects` | empty | User-global only: projects whose registry entries may run (a repository must never self-authorize its own executables; the project-layer value is ignored) |

Structures (artifact sets, bindings, contracts, storage profiles)
follow the OpenSpec 1.x change-namespace model as
`structures/<name>.toml` beside the project settings. The default
structure ships proposal, specifications, designs, and reserved
decisions artifacts targeting
`documentation/{specifications,designs,decisions}` — and no tasks
artifact: the `work` todo note is the live execution record and ends
with the change. Flat `validators.toml` and `storage-drivers.toml`
registries list available extension executables; structure bindings
select them, and the user-global `trusted_projects` allowlist
authorizes the project before any launch.
