# Review

Record a verdict bound to the change's **current** rendered content;
any later edit stales it. Each verdict is one immutable note under
`proposals/<proposal-id>/verdicts/`. A newer verdict from the same
reviewer supersedes their older one.

Revise verdicts require a findings comment: `--comment` takes literal
text; `--comment-file` reads a file, or stdin when the path is `-`
(the two flags conflict).

```sh
nbspec review add-foo --verdict approve
nbspec review add-foo --verdict revise --comment "findings at reviews/9"
nbspec review add-foo --verdict revise --comment-file findings.md
nbspec render add-foo --diff | summarize \
  | nbspec review add-foo --verdict revise --comment-file -
```
