# Safety

`xpdelve` permits writes by default to preserve the intended interactive
workflow. Use `--readonly` or `read_only = true` to disable mutation bindings.

## Mutation Checks

- Every native mutation re-fetches the selected resource.
- The UID from the trace must match the live UID.
- Delete sends UID and resource-version preconditions to the API server.
- Annotation and finalizer patches atomically test UID and resourceVersion.
- A conflict is reported instead of silently overwriting concurrent changes.
- Requesting a reconcile sets only the `crossplane.io/reconcile-requested-at` annotation, to an RFC 3339 UTC timestamp, with the same UID and resourceVersion tests as other patches.
- Only one mutation per resource and four mutations globally may run at once. A bulk delete or pause counts as one running action per target and is rejected if any target is busy, or if four are already running.
- Bulk actions apply every check above to each resource independently, run sequentially, and report all failures. Marks are tied to UID, so a recreated resource is never targeted by an earlier mark. Read-only mode blocks all bulk mutations.

Mutation failures open in a large, wrapped, scrollable error view that remains
visible across trace refreshes until dismissed. The full message can be searched
or copied instead of being truncated to the status line.

Delete requires confirmation and defaults to foreground propagation. Press `c`
to cycle to background or orphan propagation. The application submits the
request and follows progress through subsequent traces rather than blocking
until Kubernetes garbage collection finishes.

Finalizer removal starts with nothing selected, requires choosing finalizer names,
and then shows a per-resource review of exactly what is removed and kept. When the
change is applied, each resource's live finalizers must still equal the reviewed
list; otherwise that resource fails and must be reviewed again, so a finalizer
added after the review is never removed unseen. Removing finalizers can bypass
controller cleanup and leave external resources behind.

Revision upgrades change only `compositionRevisionRef`. At apply time each resource
is re-fetched and must still use the Manual update policy, the same Composition,
and the reviewed current revision reference; the destination revision must still
exist and belong to the same Composition and composite type. The patch tests UID,
resourceVersion, and the old reference, so a concurrent change fails instead of
being overwritten. Automatic resources are never modified. Applying the reference
does not guarantee that reconciliation succeeds, and there is no automatic rollback.

## Overview

Overview discovery and listing are read-only API requests, so they run with
`--readonly`. In the overview, `p`, `f`, `u`, `Ctrl+D`, `Ctrl+X`, and `e` change resources, and each uses the
checks above unchanged, and `--readonly` disables all of them. Delete asks for
confirmation and lists every target. Finalizer removal keeps its picker and mandatory review. The tree's kind header rows are
synthetic and are never a target for any mutation. The overview needs the
Crossplane CLI only to open a trace. See [Overview](keys.md#overview).

## Sensitive Data

Secret values are displayed unredacted, in the live YAML modal, Describe output,
and extra columns. Access control is the Kubernetes RBAC of the user's
credentials: xpdelve shows what the API server lets that user read. The live
YAML modal omits `managedFields`. Text from the cluster and external commands is
sanitized to prevent terminal control sequences from executing. The trace
command and kubectl still run with the user's normal environment and
credentials; avoid placing credentials directly in custom command arguments.

The overview does not list Secret values. A Secret that an XR references is listed by
metadata only (`PartialObjectMetadataList`), so `data` and `stringData` never reach the
process, and its metadata is rebuilt from a whitelist that drops every annotation except
`crossplane.io/*`. That removes `kubectl.kubernetes.io/last-applied-configuration`, which can
carry the applied manifest. Opening a Secret row's YAML or Describe still reads the live
object, under the same RBAC rule as above.

## Network and Files

Besides the Kubernetes API and the Crossplane CLI, xpdelve makes one HTTPS GET to
`api.github.com` at most once every 24 hours to look for a newer release. The
request carries only a `User-Agent` of `xpdelve/<version>`; redirects are not
followed, the response is capped at 1 MiB, and the request times out after
10 seconds. Failures are ignored. Disable it with `--no-update-check` or
`update_check = false`. The result is cached in `update-check.toml` under the
state directory (`$XDG_STATE_HOME/xpdelve` or `~/.local/state/xpdelve`), which,
with the optional theme write to the configuration file, is all xpdelve writes,
unless you run `self-update`.

`xpdelve self-update` and `:self-update` are the one exception to "no other
requests". They run only on request, download the release archive and its
`.sha256` from `github.com` (redirects only to GitHub hosts, 64 MiB cap, 120 second
limit), verify the checksum, and replace the running binary by rename. See
[Installing an update](configuration.md#installing-an-update).
