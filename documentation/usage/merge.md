# Merge

Transfer durable documents to their configured repository targets with
provenance headers, and write the change archive. Verdict notes ride the
archive and never materialize into the repository.

Merge **refuses** without a current approving verdict (no verdict, stale
approval, outstanding revise, or an unparseable verdict note). `--force`
overrides the review gate, loudly. Hand-edited targets refuse without
`--force`; a refused merge writes nothing.

A target inherited from an earlier change succeeds when it still matches
its recorded provenance — the takeover is announced, never silent. A
foreign target that has drifted refuses without `--force`.

A successful merge with archiving enabled ends retired: the change
archive is verified and published, then the source namespace under
`proposals/` is deleted in one snapshot-bound transaction — the
tarball is the surviving record. Re-running merge reports
already-merged without writing anything. With `archives = false`,
merge materializes, warns loudly, and leaves the namespace in place
as the only record. Superseded and abandoned changes never merge,
under `--force` or otherwise.

Direct filesystem edits to the notebook (an agent editing notes
outside `nb`) must be committed — via `nb` or git — before any verb
that writes through a transaction (`create`, `review`, `merge`,
`import`). Uncommitted edits refuse with a dirty-baseline error
rather than being swept into someone else's checkpoint.

Change archives are compressed tarballs committed to the repository,
so track them with Git LFS — git cannot delta-compress non-textual
data, so without LFS every version of every tarball lives in history
forever. One line in `.gitattributes` covers all
current and future change archives:

```gitattributes
documentation/archives/*.tar.zst filter=lfs diff=lfs merge=lfs -text
```

nbspec never writes this rule itself (merge writes only durable
documents plus the archive, never repository configuration), so set
it up once per repository. The rule is safe to add at any time:
archives committed as raw blobs before the rule stay valid, and
merging after the rule stores new tarballs in LFS. Until the rule
exists, every merge warns (`no .gitattributes rule marks ... for Git
LFS`) — deliberately on every archive regardless of size, so the
setup is never silently skipped for small changes.

```sh
nbspec merge add-foo
```
