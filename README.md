# nbspec

[![Tests Status](https://github.com/emcd/nbspec/actions/workflows/tester.yaml/badge.svg?branch=master&event=push)](https://github.com/emcd/nbspec/actions/workflows/tester.yaml)
[![Project License](https://img.shields.io/github/license/emcd/nbspec)](https://github.com/emcd/nbspec/blob/master/LICENSE.txt)
[![Package Version](https://img.shields.io/crates/v/nbspec)](https://crates.io/crates/nbspec/)
[![Documentation](https://docs.rs/nbspec/badge.svg)](https://docs.rs/nbspec/)

📐 **Notebook-first OpenSpec orchestration for spec-driven development.**

`nbspec` makes [nb](https://github.com/xwmx/nb) notebooks the sole home of
in-flight change proposals: proposal text, delta specifications, and design
notes live as notes; execution status lives as a todo checklist. The
repository never holds an in-flight change tree — review happens against
deterministic scratch renders, and only durable documents (specifications,
designs, decisions) plus a compressed change archive enter git history at
merge. Proposal churn never pollutes `rg` scans of the repository.

`nbspec` ships a default structure carrying the OpenSpec 1.x
requirement/scenario grammar for change namespaces, with structures
(serialized as TOML) generalizing artifacts, bindings, and validators
beyond any single format — and no runtime dependency on the `openspec`
binary. Release notes: [CHANGELOG.md](CHANGELOG.md).

## Installation 📦

Install the executable:

```sh
cargo install nbspec
```

Prerequisite: [`nb`](https://github.com/xwmx/nb) installed and on `$PATH`.
`nbspec` orchestrates around `nb` but does not replace it. CI uses
`nb.sh@7.24.0`; older and newer 7.x releases should work but are not
exercised in our test matrix.

## Usage 🚀

Proposals live in the project notebook (`proposals/<proposal-id>/`), never as
in-flight trees in the repository. The flow:

```sh
nbspec create add-foo --title "Add the foo capability"
# Author proposal, specifications, and designs as notebook notes with
# ordinary nb tooling; check work items off with `nb tasks do`.
nbspec validate proposal add-foo
nbspec render add-foo --diff | difit --clean   # review the complete change
nbspec review add-foo --verdict approve        # or --verdict revise --comment-file findings.md
nbspec merge add-foo                           # materializes durable documents, archives, retires the namespace
```

Documents describe implemented behavior, never in-flight state:
specifications describe the world *after* the change lands.

- Full command reference: [documentation/usage](documentation/usage/README.md)
- MCP server: [documentation/usage/mcp-server.md](documentation/usage/mcp-server.md)
- Configuration: [documentation/usage/configuration.md](documentation/usage/configuration.md)
- Agent-facing procedure: [documentation/agents/nbspec.md](documentation/agents/nbspec.md)

## Additional Indicia

[![Last Commit](https://img.shields.io/github/last-commit/emcd/nbspec)](https://github.com/emcd/nbspec/)
[![Copier](https://img.shields.io/endpoint?url=https://raw.githubusercontent.com/copier-org/copier/master/img/badge/badge-grayscale-inverted-border-orange.json)](https://github.com/copier-org/copier)
[![pre-commit](https://img.shields.io/badge/pre--commit-enabled-brightgreen?logo=pre-commit)](https://github.com/pre-commit/pre-commit)
[![Rust](https://img.shields.io/badge/language-Rust-orange?logo=rust)](https://www.rust-lang.org/)
[![Downloads](https://img.shields.io/crates/d/nbspec)](https://crates.io/crates/nbspec/)

## Contribution 🤝

Contribution to this project is welcome! However, it must follow the [code of
conduct](https://emcd.github.io/documentation-common/v1/sphinx-html/common/conduct.html)
for the project.

Please file bug reports and feature requests in the [issue
tracker](https://github.com/emcd/nbspec/issues) or submit
[pull requests](https://github.com/emcd/nbspec/pulls) to
improve the source code or documentation.

For development guidance and standards, please see the [development
guide](https://emcd.github.io/documentation-common/v1/sphinx-html/common/contribution.html).

## Other Projects by This Author 🌟

* [agentmux](https://github.com/emcd/agentmux/) ([agentmux](https://crates.io/crates/agentmux/) on crates.io)

  📡 Provides **relays for inter-agent communication** and a single pane of glass for managing multiple agent harness sessions.

* [cistella](https://github.com/emcd/cistella/) ([cistella](https://crates.io/crates/cistella/) on crates.io)

  🧱 A **sandboxing application** which **isolates agent sessions** via various technologies.

* [nb-mcp-server](https://github.com/emcd/nb-mcp-server/) ([nb-mcp-server](https://crates.io/crates/nb-mcp-server/) on crates.io)

  🗒️ An MCP server wrapping the `nb` CLI for **LLM-friendly note-taking**.

* [python-accretive](https://github.com/emcd/python-accretive/) ([accretive](https://pypi.org/project/accretive/) on PyPI)

  🌌 A Python library package which provides **accretive data structures** - collections which can grow but never shrink.

* [python-classcore](https://github.com/emcd/python-classcore/) ([classcore](https://pypi.org/project/classcore/) on PyPI)

  🏭 A Python library package which provides **foundational class factories and decorators** for providing classes with attributes immutability and concealment and other custom behaviors.

* [python-detextive](https://github.com/emcd/python-detextive/) ([detextive](https://pypi.org/project/detextive/) on PyPI)

  🕵️ A Python library which provides consolidated text detection capabilities for reliable content analysis. Offers MIME type detection, character set detection, and line separator processing.

* [python-dynadoc](https://github.com/emcd/python-dynadoc/) ([dynadoc](https://pypi.org/project/dynadoc/) on PyPI)

  📝 A Python library package which bridges the gap between **rich annotations** and **automatic documentation generation** with configurable renderers and support for reusable fragments.

* [python-falsifier](https://github.com/emcd/python-falsifier/) ([falsifier](https://pypi.org/project/falsifier/) on PyPI)

  🎭 A very simple Python library package which provides a **base class for falsey objects** - objects that evaluate to `False` in boolean contexts.

* [python-frigid](https://github.com/emcd/python-frigid/) ([frigid](https://pypi.org/project/frigid/) on PyPI)

  🔒 A Python library package which provides **immutable data structures** - collections which cannot be modified after creation.

* [python-ictr](https://github.com/emcd/python-ictr/) ([ictr](https://pypi.org/project/ictr/) on PyPI)

  🍦 **Non-Intrusive Debugging** - A Python library which provides flavored traces, configuration hierarchies, customized outputs, and ready-made recipes for logging and debug printing.

## License 📄

This project is licensed under the terms of the Apache-2.0 license.
