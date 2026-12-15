<!-- nbspec: change=add-diagnostic-codes notebook=nbspec note=proposals/add-diagnostic-codes/specifications/markdown-storage.md hash=sha256:3297ab3192b43c602755b2456ac9b3560d0ae3234d35cad651dd173e6ae6d27f -->
# markdown-storage

## Requirements

### Requirement: Markdown storage diagnostic detail codes

The Markdown storage registry owns these `detail` values under
the `invalid-storage-format` umbrella: `missing-h1-heading`.
Diagnostics for Markdown storage-shape violations SHALL carry
`code` = `invalid-storage-format` and `detail` from this
list. New detail codes join this registry only via spec delta
here.

#### Scenario: Missing H1 carries the storage detail

- **WHEN** validation reports an authored document with no H1
  heading outside fenced code
- **THEN** the diagnostic carries `code` =
  `invalid-storage-format` and `detail` =
  `missing-h1-heading`
