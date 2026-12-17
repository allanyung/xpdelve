# Migrating from xpdig

The canonical invocation changes from `xpdig trace Kind/name` to
`xpdelve Kind/name`. `Kind name` remains accepted. Static stdin mode and k9s
integration are intentionally not provided.

Existing `--context`, `--namespace`, `--short`, `--no-watch`, and `--cmd`
workflows remain available. `--cmd` now uses shell-word parsing but does not
invoke a shell. `--watch-interval` is now `--trace-interval`, because it sets
the trace refresh only; the overview refreshes every 30 seconds.

Notable behavior changes:

- Trace stdout and stderr are kept separate, and failed commands exit or retry
  with a nonzero-status diagnostic.
- Refresh failures retain the previous interactive tree and retry.
- Tree branches can be collapsed, and find and filter are separate operations.
- `Ctrl+D` is delete only; page navigation uses PageDown/PageUp or `Ctrl+J`/`Ctrl+K`; `Ctrl+F` starts find.
- Delete defaults to foreground cascading and permits changing propagation in
  the confirmation modal.
- Kubernetes inspection and mutations use native APIs, except for permanent
  `kubectl edit` and captured `kubectl describe` integration.
- Mutations validate live UID/resourceVersion data before acting.
