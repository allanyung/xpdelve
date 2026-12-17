# xpdelve design

## Purpose

`xpdelve` is an opinionated successor to `xpdig`. It preserves Crossplane trace
semantics and familiar workflows while adopting a responsive, asynchronous
Rust architecture and polished modal terminal UI inspired by Sofka.

The application is writable by default and provides `--readonly`. Linux and
macOS on amd64 and arm64 are the initial supported targets.

## Invocation

Bare `xpdelve` on a terminal opens the overview, a tree of every composite
resource (XR) on the cluster. Both stdin and stdout must be terminals. Without
a terminal, bare `xpdelve` prints help. `Mode::select` makes the choice, so the
rule lives in one place.

The canonical trace invocation is `xpdelve Kind/name`. `xpdelve Kind name` and
`xpdelve Kind.Group/name` are also accepted. There is no `trace` subcommand and
no static stdin or file mode. Reserved commands are `version`, `info`,
`self-update`, and `completion`.

`--scope` and `[overview] scope` limit the roots the overview shows to the given API
groups and their subgroups: every entry is a suffix match on a dot boundary. The flag is
an error together with a resource or a reserved command. `Scope::parse` in
`src/overview/scope.rs` is the one place that validates and lowercases entries for both, at
startup, not when the overview first loads. A single `*` means no limit. `:scope` changes the session scope from a picker built from
`GroupSummary` rows (every XR group with its type count, and an XR count for the groups the
load fetched) that each load stores; applying it cancels the running load and bumps the
generation, as a context switch does. A scope change also clears the skipped and stale lists, so the marker and `:skipped`
never describe the old scope, and keeps the retained objects, which are keyed by kind.

The scope also limits what a load fetches. `fetch_scoped_xrs` lists only the XR types whose
group the scope covers, then repeats for the XR types that the fetched XRs reference
through `resourceRefs` and that are not fetched yet, so nested XRs under an in-scope root
still appear. It stops after `SCOPE_CLOSURE_MAX_ROUNDS` (8) rounds and skips each type still
pending as `scope closure truncated`. A deadline in the first round (the in-scope types) fails
the load, as in the unlimited case. A deadline in a later round keeps everything fetched so
far, skips the unfinished types the same way, and lets the load succeed with the partial
marker. Managed kinds come from
the refs of every fetched XR. The unlimited scope covers every type, so it is one round,
as before. `build_forest` still filters roots by scope as a safety net.

An in-scope XR whose parent is out of scope would otherwise be a root. After the XR fetch,
`fetch_parents` (`src/overview/parents.rs`) reads each unfetched controller owner by name,
level by level up to `PARENT_CHAIN_MAX_LEVELS` (8), using the catalog for the plural and
scope and the bounded concurrency of the list helpers. It accepts a parent only when the UID
matches the owner reference and the parent's `resourceRefs` list a child that was fetched. A
parent that fails, mismatches, or has no served kind is recorded as skipped and its child
stays a root. An unlimited scope makes no request. Accepted parents enter `build_forest` as
`context`, which links them to XRs only (their managed resources never show), exempts them
from the scope filter, drops one with no child, and counts them in neither `total` nor
`managed`. They project as `NodeRole::Context`: `ProjectedNode::target()` returns `None` for
them, so no mark, action, upgrade plan, or trace starts from one; overview counts and
`Retained` skip them; rows render dimmed with a `(context)` suffix. Types per group come from discovery for every group, but XR counts exist only for
groups whose types all listed (fresh or restored from retained objects), so a group with a
type that timed out or failed shows its type count only, and no request is made just for counts.

The default source is `crossplane resource trace -o json`. A legacy `--cmd`
string is parsed as shell words but never run through a shell. Structured
configuration separates base, resource, context, and namespace arguments so
optional values cannot leave dangling flags.

## Runtime architecture

One Tokio-driven application loop owns UI state. Terminal input, refresh
timers, trace completion, Kubernetes actions, and external process completion
arrive as typed events over bounded channels. Rendering is synchronous and has
no side effects.

Trace acquisition is asynchronous. JSON parsing, tree projection,
reconciliation, and other CPU work run outside the input/render path. Results
carry generations, allowing stale work to be discarded. The previous complete
tree remains interactive until a validated immutable snapshot can be swapped
in atomically.

Only one trace process runs at a time. Manual refresh cancels the active Unix
process group and starts a new generation. Timer and action refresh requests
coalesce. Output is bounded, stdout and stderr remain separate, and exactly one
complete Crossplane trace JSON document is accepted.

### Overview pipeline

The overview reuses the trace screen's snapshot, selection, filter, and render
paths. Only the source differs. A load runs as one spawned task:

```text
Kubernetes::discover           one aggregated discovery request: XR types + kind catalog
  Kubernetes::list_xrs         every XR type across all namespaces, 8 in flight
    overview::managed_kinds       referenced kinds, minus Usage/ClusterUsage and XR types
      Kubernetes::list_managed those kinds, 8 in flight, label-selected
    build_forest               link XRs and managed resources, apply the scope (spawn_blocking)
      Snapshot::project_forest header rows plus the forest
        AppEvent::OverviewLoaded  generation checked, then apply_overview
```

The overview does not call the Crossplane CLI. `src/overview/` holds the pure parts
(type selection, the discovery catalog, managed kind derivation, `Scope`, `build_forest`). The refresh logic
and the per-screen view state live in `src/app/screen.rs`.
Rendering that only the overview needs (the table title that carries the active filters, the
context and scope pickers, and the hidden-marks confirmation) lives in `src/app/overview_render.rs`.

The refresh contract matches the trace's. One load runs at a time, and a
request made during a load sets a pending flag that starts one more load when
the first lands. Each load carries a generation, so a result from before a
screen change is discarded. A failed load leaves the previous snapshot on screen
and reports the error in the status line. The interval is a fixed 30 seconds.
`P` and `--no-watch` stop the timer, and `r` loads immediately. A load is time-boxed: each
discovery request and each page of a paged list gets `OVERVIEW_REQUEST_TIMEOUT` (15 s)
and a whole load gets `OVERVIEW_LOAD_DEADLINE` (25 s, below the 30 s interval). A type
with a page that exceeds it is skipped as `timed out after 15s`. At the deadline, listing
managed resources keeps what finished and skips the rest as `load deadline reached`,
while discovery or XR listing hitting it fails the load, so the previous snapshot stays.
Expired requests are dropped, which cancels them. The CompositionRevision discovery
runs under the same request timeout, so its refreshing flag is always released, and
the overview's own connects (startup, the `:ctx` switch, and a reconnect), discovery included,
get `CONNECT_TIMEOUT` (20 s) and fail with `timed out connecting after 20s`. The decision is
the pure `connect_policy(mode)`. `Kubernetes::connect` itself is unbounded, and a direct
trace never gets the limit, so a slow credential plugin can finish. Opening a trace aborts the running load and frees its
slot, so `Esc` back starts the refresh at once.

The session keeps the objects of the last load that listed each kind (`Retained`, a
list of `Arc<Value>` per (group, kind), pruned to the kinds still referenced). When a later load
skips a kind for a reason that can heal, `reuse_stale` puts those
objects back and reports the kind as stale. Reasons are typed (`SkipReason`). Transient ones
are a page timeout, the load deadline, `scope closure truncated`, a failed core discovery,
and 5xx, 408, 429, or connection errors. `not readable` (403), `kind not served`, 401, and
404 or 410 (the kind is gone) are not, so a deleted CRD's objects never linger. A kind is
served stale for at most `RETAINED_MAX_STALE_LOADS` (10) loads in a row, after which it is a
plain skip and its objects are dropped. If `/api` discovery fails, core kinds that XRs reference
are skipped as `core API discovery failed` (transient) instead of `kind not served`, and fall
back to their retained objects. `Retained` is built after projection from the snapshot's own
`Arc<Value>`s (`Retained::from_snapshot`), so it costs a pointer per object and no second copy;
only a kind that is actually skipped clones its objects, at that moment. `seen` and the collapsed set are pruned only after a load with no such
skips, so a flapping kind cannot reset the rows a user expanded.

A successful action on the overview screen also schedules two settle refreshes, at
`OVERVIEW_SETTLE_DELAYS` (3 s and 8 s after the action finished), because the first
refresh often reads an object Crossplane is still reconciling. Each action bumps
a `settle_epoch`, and an `AppEvent::OverviewSettle { epoch }` is ignored unless its
epoch is the latest, the overview is the active screen, and automatic refresh is not
paused or disabled. A settle refresh does not start the CompositionRevision discovery;
regular, manual, and first loads do. A settle refresh goes through `begin_overview_refresh`, so it
coalesces with a running load instead of overlapping it.

The overview screen and the trace screen are never both live. Opening a trace moves
the overview's view fields (snapshot, selection, expansion, filters, marks, scroll,
status) into a `ViewStash` with one exhaustive swap, so a field added later
fails to compile until it is handled. Returning swaps them back, cancels the
trace, and requests one overview refresh. The overview does not refresh while a
trace is open.

The startup connect task first resolves the effective context name (`--context`, else the
kubeconfig's current context) and sends it as `AppEvent::ContextResolved`, so the title
badge and the `:ctx` marker do not wait for the connect.

Every Kubernetes connect carries an epoch, and `AppEvent::KubernetesReady` returns it.
The startup connect is epoch 0. `:ctx` bumps the epoch, so a result from an older
connect is ignored (`Connection::classify`). A context switch is transactional: the
old client and view stay live while the new client connects. On success
`commit_context_switch` swaps the client and resets per-cluster state in one step,
using the same exhaustive swap as the trace screen for view fields, a revision
inventory reset, and a new overview generation, so a load still running against the
old cluster is cancelled: the session keeps the `AbortHandle` of the running load and
the app keeps the one of the revision discovery, and the commit aborts both and frees
the load slot, so the first load on the new cluster starts at once even if the old
cluster hangs. A result that had already left a cancelled task is still dropped by the
generation check, and it cannot free the slot of the new load, because the slot holds
the generation of the task that owns it. Two loads on one cluster still never overlap.
Read-only content requests (describe, YAML, events, the inspector) carry a
`ContentEpoch` that advances only when a switch commits, and their results are dropped
when it differs. `Connection::is_switching` is the one predicate every gate asks: while a
switch is pending `t` and every mutation entry point (the ones behind `ensure_writable`)
refuse with a status, so nothing starts on the old cluster and finishes on the new one,
and `commit_context_switch` refuses unless the overview is the active screen. Choosing the
context in use cancels a pending switch by bumping the epoch. After a failed startup
connect there is no client: the overview does not sit loading, shows `Not connected`, and
`r` or `:ctx` on the current context starts a new connect under a fresh epoch. On failure
of a switch only the status changes.

## Domain model

The typed trace envelope contains a generic Kubernetes JSON object, optional
trace error, and recursive children. UI identity is
`group/kind/namespace/name`; UID is revision and safety metadata. Unknown object
fields remain available for YAML, describe, and future Crossplane
versions.

Projection is depth-first and preserves hierarchy. Selection and expansion are
reconciled by identity across snapshots. UID changes indicate recreation.
Only the current successful snapshot remains in memory.

The overview adds two things. Rows have a role, `Resource` or `Header`. A header is
a synthetic row that groups the roots of one kind and API group. It has no
object, no UID, and no cluster identity. `ProjectedNode::target()` returns `None`
for a header, and every action, mark, and mutation builds its target through
that method, so a header can never be mutated, by construction rather than by
checks at each call site.

`build_forest` turns a flat list of XRs and a flat list of managed resources into a
forest. An object's identity is group, kind, namespace, and name, the same key as
the trace uses. Only XRs contribute edges, from `spec.crossplane.resourceRefs`. A
reference with a namespace is exact. Without one, the parent's namespace is tried
and then no namespace, so a cluster-scoped kind never gets an invented namespace.
Children keep `resourceRefs` order. Only XRs can be roots, and they are the XRs no
other XR references, so a managed resource nobody references is dropped. A managed
resource is told from an XR in the projected tree by a flag the forest sets from which
list the object came from (`TraceNode::composite`, read by `ProjectedNode::is_composite`),
not by a new role, so the mutation guards stay the same for every `Resource` node. An XR
with no Composition yet is still an XR, and `t` opens it. Trace JSON carries no such flag,
so a trace-built node falls back to `spec.compositionRef`. Every XR appears exactly
once. Breadth-first placement from the roots gives a node that several parents
reference to the first parent that reaches it, and cycles with no root are
seeded in key order, so the result is the same on every load. Nested XRs from
groups outside the scope still resolve under an included root when a load fetched them
(see the scope closure above). Only roots are filtered by scope. The count of distinct
fetched XRs before filtering is kept for the summary panel, and the number of managed resources placed is kept beside it.

Ordinary resource health preserves xpdig's Ready/Synced priority and its
Crossplane v2 missing-condition exception. Package and package-revision roots
retain their Installed/Healthy, image/version, and desired-state semantics.

## UI

The overview screen has a one-line header, a bordered `Summary` panel, and the
resource table. The header reads `Overview  ctx:<context>` and mirrors how a trace
shows `<resource>  ns:<namespace>`: the same badge styling, dropped when the line
is too narrow. The panel shows Scope, Resources, Upgrades, Health (with the paused
count appended), and Selected. It is a pure projection of state the app already
holds, so rendering stays free of side effects. Its content rows are reserved from
the first frame so the table does not move when data arrives. Terminals of 100
columns or more use three rows (`Scope | Resources`, `Upgrades | Health`,
`Selected`). Narrower terminals drop Scope and use four rows. The trace screen shares the
panel with `Resources | Health` and `Selected` (two rows, three when narrow), because
its upgrade data is only loaded on demand. `panel_row_count` decides, and
`screen_layout` places everything else from it. Terminals shorter than 24 rows hide the
panel. YAML, Describe, and Events views reuse the inspector's `InspectorHeader` and
`ContentLayout` summary box instead of the full panel, so they stay full-screen.

The overview's `v` filter shows only resources with an upgrade available. It passes a per-node predicate, built from the revision inventory, into `Snapshot::visible_indices`, which retains matches and their ancestors as the health filter does. The visible-row cache keys on the flag and, only while the flag is on, the revision stamp.

The overview columns are `OBJECT`, `NAMESPACE`, `UPGRADE`, `CURRENT`, `LATEST`,
`READY`, `SYNCED`, `COMPOSITION`, configured extra columns, and `STATUS`.
Upgrade state sits before `COMPOSITION` because it is the decision the screen
exists to support. Header rows use the theme's semantic `group_row` style (mauve, bold; bold only without colours), unless their roll-up health is warning or unhealthy, which keeps the problem colour. They fill only `OBJECT`, with kind labels capped at 64
cells (`compact_header_label` shortens the kind first, then the middle of the group, keeping the count) so one long group name does not widen the column for every row. The overview
footer has its own hint groups (`overview_footer_groups`) and a first slot,
`t:trace` hint, and its first slot stays `Enter:details`. Every XR with children starts
collapsed. `OverviewSession.seen` holds the identities already on
screen, so `apply_overview` collapses only nodes new to it. A refresh never undoes a
user's expand. `OverviewSession.expansion` (`Kinds`, `Roots`, `Nested`, `Everything`; the default is `Roots`) is the single source of truth for which rows start collapsed: `Expansion::collapses` serves both `[`/`]` stepping and the new-row rule in `apply_overview`, and applying a level marks every current identity as seen.

The main view is a full-width, initially expanded tree. Ordinary traces display
`OBJECT`, `GROUP`, `SYNCED`, `SYNCED LAST`, `READY`, `READY LAST`, and `STATUS`,
with optional `LOGICAL NAME` and `EXTERNAL NAME` columns.
Package traces use their Installed/Healthy schema. Middle columns retain their
natural widths; `OBJECT` and `STATUS` have bounded widths to leave space for the
scrolling columns. Transition-time columns are omitted only with `ui.short` or
`--short`. When enabled, `LOGICAL NAME` is the first scrolling column in both
schemas, followed by `EXTERNAL NAME`. They show the
`crossplane.io/composition-resource-name` and `crossplane.io/external-name`
annotations on any resource kind, or `-` when absent or not a string.
Both are hidden by default and can be toggled independently with `L` (Shift+L)
and `X` (Shift+X). Visibility is session-local and survives refreshes and
configuration reloads unless the corresponding `ui.show_logical_name` or
`ui.show_external_name` setting changes. Both settings default to `false` and
determine initial visibility. Toggling preserves
the horizontal scroll offset, clamped to the remaining content.

Problem statuses use fixed labels (`Deleted`, `Forbidden`, `Unauthorized`, `Error`, `Creating`, `Resuming`, `Unready`,
`Unknown`, or `Warning`), with `Deleting` retaining precedence. `Deleted` uses
structured NotFound/404 trace errors; `Forbidden` and `Unauthorized` use structured 403/401
trace errors, map to warning health, and add a readable access summary to the details; `Creating` uses the reason on a false
readiness/health condition, without masking reconciliation/installation failures. `Resuming` covers the moment after an unpause, when Crossplane still reports `Synced=False` with reason
`ReconcilePaused` until its next reconcile. It has the same rank as `Creating`, applies only to unpaused non-package resources whose `ReconcilePaused` reason is the only problem, and uses neutral Unknown health instead of red.
A resource that reports neither `Ready` nor `Synced` has `Unknown` health and status `-` in a trace. The overview settles that after projection (`settle_conditionless_health`): such a resource is `Healthy` unless it is expected to report, meaning it is a composite, it has `spec.providerConfigRef`, or another object of its kind reports a condition. Expected ones stay `Unknown`. The settled health feeds the counts, the header roll-up, and the health filter. Successful status text and health colors are unchanged. Diagnostic text is
projected separately and remains searchable by find, plain-text filters, and
`status:` filters. Enter opens snapshot-local problem details in a persistent,
wrapped text modal. Its footer hint appears only when the selected row has
details available. Enter and Space do not
toggle tree expansion; Space marks rows for bulk delete and pause. Left/Right and `[`/`]` control expansion. Events use `E`,
while `e` remains edit.

Horizontal scrolling is always available with `h`/`l`, Shift+Left/Right, a
thumbwheel, or Shift+wheel; there is no width-mode toggle.
`OBJECT` remains pinned on the left and `STATUS` on the right. STATUS takes its
natural width up to 24 cells, further capped to one third of the inner width
(with a six-cell minimum on supported terminals), plus one reserved space before
the right border. OBJECT is capped at 60% of the space remaining after STATUS,
its right padding, and both dividers. Only the middle columns and
headers scroll by terminal cells. Long statuses are rendered as single-line,
grapheme-safe ellipsized text without changing the model. The scroll offset is
preserved and clamped as the viewport or content changes. Middle overflow is
indicated by a scrollbar on the existing bottom border, and a right-aligned
footer hint, only when the middle viewport has usable space. Vertical dividers
in the subtle style separate both pinned columns from the scrolling content;
the scrollbar uses static, centred `▪` squares in the subtle style and a dotted
track, with arrowheads dimmed at the limits. The left arrow sits below the gap
immediately after the OBJECT divider, while the right arrow stops before STATUS.
Both have ASCII alternatives and remain distinguishable in monochrome.

Describe, YAML, and Events use the full terminal; confirmation dialogs remain
compact. Content views provide local search plus vertical navigation. Describe
and event content wraps long lines; YAML wrapping defaults on and can be
toggled. Unwrapped YAML also provides horizontal navigation. YAML, event, and
detail content receive lightweight semantic highlighting. Normal
borders use the active theme's lavender swatch, following Sofka's
focused-content role; destructive confirmation borders use the active theme's
red swatch. Color is the desired default but symbols and text carry the same
meaning; `NO_COLOR`, monochrome, theme customization, and ASCII tree lines are
supported. Mouse capture is enabled in content views so dragging can select and
copy their underlying text. The main resource table also captures mouse input
for row selection, drag-to-copy, double-click, and context-menu actions. Views
that do not provide mouse interaction preserve native terminal selection.

The theme is resolved once before entering the alternate screen and stored in
application state. Renderers request semantic styles instead of embedding RGB
values. Named palettes and swatch overrides follow Sofka's palette model;
xpdelve retains its independent `auto`/`always`/`never` color policy and does not
paint the terminal background.

Find highlights and navigates without hiding rows. Filter limits rows while
retaining ancestor paths. Field-qualified filters initially include kind,
group, namespace, status, ready, and synced.

The `:` command palette is backed by typed actions rather than raw command
strings. Its initial catalog contains the unique resource kinds in the current
snapshot; fuzzy selection applies an exact kind filter without retaining
non-matching ancestors. Kinds that collide across API groups appear as separate
`Kind.group` entries, and the filter retains the group as part of its identity.
The typed `:clear` action removes the kind constraint without changing the
independent text or find queries. The typed `:exclude`
action opens a session-only group/kind picker. Checked kinds and their complete
subtrees are omitted; exclusions survive snapshot refreshes, and newly observed
kinds remain visible by default. Usage kinds receive priority in the picker.
The typed `:skin` action opens a built-in-theme picker; accepting a choice
applies it to the live theme and atomically persists `skin.name` without
replacing unrelated configuration. The typed `:quit` action exits through the
normal application shutdown path. The typed `:reload` action reloads the active
configuration file without restarting. The typed `:health` action filters
resources by health status.

Footer hints are structured data in `src/app/footer.rs`: ordered groups of
hints, each with a priority. `fit_hints` drops the lowest-priority hints (the
later one on a tie) until the line fits the footer width, which excludes the
slot region, and never emits a partial hint. Only the session decides
which left hints exist (write actions only when not read-only), so the left
side never moves with the selection. Selection-dependent hints (`Enter:details`,
`i/I:inspect`, `h/l:scroll`) occupy fixed slots drawn right after the fitted
left hints, behind a dim `│` separator. The width reserved for the separator and
slots depends only on the terminal width (`slot_region_width`) and the left hints
depend only on that width and `--readonly`, so the slots keep their columns while
the selection changes. Active filters never touch the footer: they show in the table
title (see below). Inapplicable slots are dimmed, and narrow terminals drop the region. The `?` help lists every key regardless.

The table title carries every active filter: `/query`, `Kind: …`, `Health: …`,
`Upgradable`, `Excluded: …` (or `Excluded kinds: N`), and `Find: …`, joined by ` · ` after
`Resources [n/m]`, followed by the upgrade view's available count and the marked count.
`fit_title` fits it to the table width by dropping parts in a fixed order (excluded kinds,
find, kind, health, `/query`, upgradable, the available count, then the marked count),
ending with `…` when it dropped something. `Resources [n/m]` never drops.

## Kubernetes operations

The overview finds XR types with one aggregated discovery request
(`application/json;g=apidiscovery.k8s.io;v=v2;as=APIGroupDiscoveryList`) and keeps
the resource types in the `composite` category. A cluster that does not return
an `APIGroupDiscoveryList` fails the load with a message that says so. Each type
is then listed across all namespaces in pages of 500, with at most 8 requests in
flight. A type that cannot be listed does not fail the load. It is skipped,
recorded with its kind, group, and first error line. A marker on the summary panel's
Resources row counts skipped, stale, and unreadable kinds, and `:skipped` lists them. The
status line is never written for a skip. The same discovery response carries a
catalog of every served kind. After the XRs are listed, the kinds that their
`resourceRefs` name (minus `Usage`, `ClusterUsage`, and XR types) are resolved
through it and listed the same way, filtered by the label
`crossplane.io/composite`. On the cluster used to design this, the selected lists
held exactly the objects that XRs reference, with about 70% of the objects, and a full
refresh took about two seconds and about 45 MB more resident memory. A referenced
kind missing from the catalog is skipped and reported. The core group is served at `/api`,
so discovery also fetches `/api` with the same aggregated Accept header, concurrently with
`/apis`, and merges it into the catalog (a failing `/api` leaves the catalog without core
kinds). XR type selection still ignores the core group. Core kinds that XRs reference, such
as `ServiceAccount` and `ConfigMap`, are listed like any other kind at `/api/v1`. `Secret`
is listed metadata only (`Api::list_metadata`, `PartialObjectMetadataList`), so no `data`
reaches the process, and the row has apiVersion, kind, and metadata. The metadata is rebuilt
from a whitelist (`scrub_secret_metadata`): name, namespace, uid, resourceVersion,
generation, the timestamps, labels, ownerReferences, finalizers, and only the
`crossplane.io/` annotations. Foreign annotations such as
`kubectl.kubernetes.io/last-applied-configuration`, which can hold the whole applied manifest,
are dropped. A kind the API refuses to
list with 403 is skipped as `not readable`, not reported as an error. Viewing a Secret row
with `y`, `d`, or `s` uses the live single-object path, where RBAC is the boundary, as
before. Discovery and listing are read-only, so they run under `--readonly`.

Kube-rs discovery resolves dynamic resources. Native APIs provide live YAML,
events, delete, finalizer removal, pause, and unpause. Every mutation re-fetches
and validates the target. `kubectl describe` provides captured content for the
full-screen Describe view. `kubectl edit` remains the permanent edit workflow.

Delete defaults to foreground propagation. Its confirmation modal uses `c` to
cycle Foreground, Background, and Orphan. Finalizer removal starts with nothing
selected, then requires a per-resource review before it is applied. Successful mutations request an immediate trace
refresh without blocking navigation.

Revision discovery lists CompositionRevisions asynchronously through kube-rs, one
request at a time with generation-checked results. The last successful inventory
is cached for the session and refreshed on every entry to the upgrade view, so
re-entering is instant. Availability is projected from the cache and the current
trace purely at render time, so rendering stays side-effect free. The upgrade
view reuses the resource tree with its own marks; only the highest revision of the
resource's current Composition is ever offered.

## Security

The overview adds no new write path. Upgrades and pause use the trace screen's
guarded mutations unchanged, and header rows cannot be targets. Secret values are
shown as returned by the API; Kubernetes RBAC is the access
boundary. `managedFields` is omitted from YAML views. Text from Kubernetes and
external commands is sanitized before terminal rendering.
The application currently has no persistent logging, telemetry, crash upload,
or automatic update checks. The only download is `self-update`, which runs on request.

## Configuration and build

Configuration is `$XDG_CONFIG_HOME/xpdelve/config.toml` (default
`~/.config/xpdelve/config.toml`), schema version 1, with precedence
`CLI > config > defaults`. Runtime UI state is not persisted. The only other
file xpdelve writes is the daily release-check cache,
`$XDG_STATE_HOME/xpdelve/update-check.toml` (default
`~/.local/state/xpdelve/`). The check runs in a spawned task, never on the
input or render path, and its result only feeds the header. `src/install.rs` replaces the binary on request.

Cargo compiles and tests the Rust project. `Taskfile.yml` is the supported
workflow for contributors and CI. The project is Apache-2.0 licensed;
materially adapted code is recorded in `NOTICE` and the affected source files.

## Sync indicator

The bottom-right corner shows whether the trace on screen can be trusted:
`● live` (green), `● paused` or `● static` (`--no-watch`), `● stale` (red, the
last trace failed and the previous snapshot is still shown), and `syncing`
(yellow) before the first snapshot arrives. While a trace process runs the dot
is replaced by an 8-dot braille spinner (`|/-\` with `ui.ascii`); the label is
unchanged, so routine background refreshes do not flicker. Refreshes no longer
write to the status line, so action results and errors stay visible until
replaced.
