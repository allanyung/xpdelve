# Keybindings

## Contents

- [Quick reference](#quick-reference)
- [Main view](#main-view)
- [Overview](#overview)
- [Finding things](#finding-things)
- [Command palette](#command-palette)
- [Viewers](#viewers)
- [Inspector](#inspector)
- [Revision upgrade view](#revision-upgrade-view)
- [Changing resources](#changing-resources)
- [Help](#help)
- [Mouse](#mouse)
- [Session](#session)

## Quick reference

These tables cover both screens. Bare `xpdelve` opens the
[overview](#overview), and `xpdelve Kind/name` opens that resource's trace.
The `?` help shows only the keys that work on the current screen. The keys that
differ between the screens are listed once, here. See [Help](#help) for how the
help itself behaves:

### Keys by screen

The trace column also covers the trace upgrade view where it says so. Anything not
listed here works the same on both screens.

| Key | Trace | Overview |
| --- | --- | --- |
| `[` | Collapse every subtree below the root | One expansion level toward kinds only |
| `]` | Expand every subtree | One expansion level toward everything |
| `Enter` | Show problem details (review upgrades in the upgrade view) | Show problem details |
| `t` | Unused | Open the trace of the highlighted XR |
| `v` | Upgrade view only: toggle the upgradable filter | Toggle the upgradable filter |
| `a` | Upgrade view only: mark every visible upgradable resource | Mark every visible upgradable resource |
| `u` | Upgrade view only: review upgrades | Review upgrades |
| `Esc` | Clear marks, then filters. In a trace opened from the overview, then go back. In the upgrade view: marks, then the filter, then leave the view | Clear marks, then filters |
| `p`, `f` | Pause, reconcile (not in the upgrade view) | Pause, reconcile |
| `Ctrl+D`, `Ctrl+X`, `e` | Delete and remove finalizers (marked, else highlighted), edit (highlighted only) | Same |
| `:upgrade` | Open the revision upgrade view | Not offered |
| `:upgradable` | Offered in the upgrade view only | Toggle the upgradable filter |
| `:ctx`, `:scope`, `:skipped` | Not offered | Open the context picker, the scope picker, or the skipped kinds report |

### Move and expand

| Key | Action |
| --- | --- |
| `j`/`k`, Up/Down | Select next or previous resource |
| `PageUp`/`PageDown`, `Ctrl+K`/`Ctrl+J` | Move up or down one page |
| `g`/`G`, Home/End | Select first or last resource |
| Right | Expand the subtree or select its first child |
| Left | Collapse the subtree or select its parent |
| `[` | Trace: collapse every subtree below the root. Overview: one expansion level toward the group rows |
| `]` | Trace: expand every subtree. Overview: one expansion level toward fully expanded |
| Mouse wheel | Scroll the tree |

### Columns

| Key | Action |
| --- | --- |
| `h`/`l`, Shift+Left/Right | Scroll columns left or right |
| Thumbwheel, Shift+wheel | Scroll columns left or right |
| `L` | Show or hide the logical name column |
| `X` | Show or hide the external name column |
| `M` | Show or hide the management policies column |

### Find and filter

| Key | Action |
| --- | --- |
| `:` | Open the command palette |
| `/` | Filter rows, keeping matching ancestor paths |
| `Ctrl+F` | Find text without hiding rows |
| `n`/`N` | Next or previous find match |
| `H` (Shift+H) | Cycle the health filter: all, unhealthy, healthy |
| `v` | Overview and upgrade view: toggle showing only resources with an upgrade available |
| `Esc` | Clear marks first, then find and all filters; in a trace opened from the overview, then return to the overview |

### View

| Key | Action |
| --- | --- |
| `Enter` | Show problem details, when available |
| `t` | Overview: open the trace of the highlighted XR |
| `d` | Open `kubectl describe` output |
| `y` | Open live YAML |
| `s` | Show the resource status |
| `E` | Load related events |
| `i`/`I` | Inspect the Composition or XRD |
| `c` | Copy the canonical resource identifier |

### Mark and change

Write actions are hidden by `--readonly`.

| Key | Action |
| --- | --- |
| `Space` | Mark or unmark the highlighted resource |
| `p` | Pause or unpause |
| `f` | Request an immediate reconcile |
| `Ctrl+D` | Delete the marked resources, or the highlighted one when none are marked. A confirmation lists every target |
| `Ctrl+X` | Choose finalizers to remove from the marked resources, or the highlighted one |
| `e` | Run `kubectl edit` on the highlighted resource, ignoring marks |
| `a` | Overview and upgrade view: mark every visible resource that has an upgrade |
| `u` | Overview and upgrade view: review revision upgrades |

### Palette commands

| Command | Action |
| --- | --- |
| `:clear` | Remove the kind filter |
| `:exclude` | Choose kinds to hide |
| `:health` | Filter by health |
| `:upgradable` | Overview: toggle the upgrades-available-only filter |
| `:ctx` | Overview: switch kube context |
| `:scope` | Overview: change the API group scope |
| `:skipped` | Overview: list the kinds the last load left out |
| `:composition` | Inspect the Composition |
| `:xrd` | Inspect the XRD |
| `:upgrade` | Open the revision upgrade view (trace only) |
| `:skin` | Pick a theme |
| `:reload` | Reload the configuration |
| `:self-update` | Install the newer release (offered only while one is known) |
| `:quit` | Exit |

### Session

| Key | Action |
| --- | --- |
| `r` | Refresh now |
| `P` | Pause or resume automatic refresh of the current screen |
| `?` | Show help (also in the YAML, Describe, Events, and inspector views) |
| `q`/`Ctrl+C` | Quit or cancel |

## Main view

This section describes the trace screen. The overview screen shares its navigation,
filtering, viewers, and palette. See [Overview](#overview) for the
differences.

### Moving and expanding

| Key | Action |
| --- | --- |
| `j`, Down | Select next resource |
| `k`, Up | Select previous resource |
| `PageDown`, `Ctrl+J` | Move down one page (also pages text viewers, help, and pickers) |
| `PageUp`, `Ctrl+K` | Move up one page (also pages text viewers, help, and pickers) |
| `g`, Home | Select first resource |
| `G`, End | Select last resource |
| Right | Expand the selected subtree or select its first child |
| Left | Collapse the subtree or select its parent |
| `[` | Trace: collapse every subtree below the root, leaving the root expanded. Overview: one expansion level toward the group rows |
| `]` | Trace: expand every subtree. Overview: one expansion level toward fully expanded |

Expandable rows reserve a fixed disclosure slot immediately before the resource
name. `▾` marks an expanded row and `▸` a collapsed row; ASCII mode uses `-` and
`+`. A leaf's tree branch extends through the same slot, so toggling a row never
shifts resource names or table columns while leaf rows remain visually connected
to the tree.

In the overview, `[` and `]` step through [expansion levels](#expansion-levels) and
keep the highlighted resource, or its nearest visible parent. In a trace `[` selects
the first row and `]` expands everything. With a text, health, or upgradable filter
active, collapse state is ignored, so matches stay visible.

While a text, health, or upgradable filter is active, collapse state is ignored, so a
row whose children are shown reads as expanded (`▾`), and Left and Right only move to
the parent or the first visible child without changing which rows are collapsed. The
kind filter keeps collapse state.

Enter and Space never expand or collapse a row. Use Left/Right or `[`/`]` to
control expansion. Space toggles a bulk-action mark on the main screen; Enter and
Space retain their existing roles in dialogs, pickers, and text inputs.

### Marking resources

| Key | Action |
| --- | --- |
| `Space` | Mark or unmark the highlighted resource for bulk actions; the cursor does not move |

Checkboxes are hidden until something is marked. Marking the first resource adds
a four-cell `[ ]`/`[x]` column to every row, pinned beside `OBJECT` while the other
columns scroll; unmarking the last resource removes it again. While the checkboxes are
visible, clicking a row's `[ ]` toggles that resource without moving the cursor. The
panel title shows the marked count, including how many marked resources are
currently hidden by filters or collapsed rows. Marks are tied to the
resource UID, so a resource that is removed or recreated is unmarked on refresh.
Esc clears marks first; a second Esc clears the filters as before.

### Columns

| Key | Action |
| --- | --- |
| `h`, Shift+Left | Scroll columns left by four terminal cells |
| `l`, Shift+Right | Scroll columns right by four terminal cells |
| `L` (Shift+L) | Show or hide the logical name column |
| `X` (Shift+X) | Show or hide the external name column |
| `M` (Shift+M) | Show or hide the management policies column |

`OBJECT` stays pinned on the left and `STATUS` stays pinned against the inner
right edge. Only the columns between them and their headers scroll together,
including configured extra columns. When enabled, `LOGICAL NAME` is the first
scrolling column and `EXTERNAL NAME` follows it. They show the
`crossplane.io/composition-resource-name` and `crossplane.io/external-name`
annotations respectively, on any resource kind, or `-` when absent or not a
string. Both columns are hidden by default; `L` (Shift+L) and `X` (Shift+X)
toggle them independently for the current session. Set `[ui]`
`show_logical_name = true` or `show_external_name = true` to start with the
corresponding column visible. Refreshes and configuration reloads retain each
column's visibility unless its configured setting changes. Lowercase
`l` still scrolls right. `M` (Shift+M) toggles a `MANAGEMENT POLICIES` column
after the other two, showing `spec.managementPolicies` (`*` for the default,
otherwise the comma-joined names, or `-` when absent); set
`show_management_policies = true` to start with it visible. STATUS text is left-aligned within its
column, with one reserved space before the right border, sized from visible
rows, and capped at 24 terminal cells or one third of
the inner width (with a six-cell minimum on supported terminals). Longer values
are truncated with an ellipsis; the model text remains unchanged. The object
column occupies at most 60% of the space remaining after reserving STATUS, its
right padding, and the dividers; longer names are compacted.

Middle columns can be partially visible at either edge of their viewport. A
horizontal scrollbar appears on the existing bottom border beneath this middle
region when it overflows, with static, centred `▪` squares in the subtle colour,
a dotted track, and arrowheads. The left arrow sits below the gap just after the
OBJECT divider; the right arrow stops before the STATUS divider. An arrow is
dimmed when that end has been reached. Subtle vertical dividers separate both
pinned columns from the scrolling headers and resource cells. ASCII mode
uses `|` for the divider and `<`, `>`, `.`, and `-` for the scrollbar.
Resizing, refreshing, filtering, and collapsing preserve the scroll position,
clamped to the remaining content. Columns are not hidden automatically in narrow
windows; `ui.short` or `--short` can explicitly omit the transition-time columns.
The footer's `h/l:scroll` slot, the last of the three footer slots, is active
only when the middle columns overflow and there is space to scroll them, and is
dimmed otherwise.

Over the tree, a mouse thumbwheel (native horizontal-wheel events) or
Shift+vertical-wheel scrolls the columns in four-cell steps. Terminal support is
required for these mouse events. Ordinary vertical-wheel behavior is unchanged.

### Status labels

Problematic resources display short status labels:

| Label | Meaning |
| --- | --- |
| `Deleted` | Structured NotFound/404 trace errors; the referenced object is not found |
| `Forbidden`, `Unauthorized` | 403/401 trace errors where the user lacks access to read the object (shown as warnings) |
| `Error` | Other trace or reconciliation/installation failures |
| `Creating` | False readiness/health conditions with reason `Creating` |
| `Resuming` | A resource that is not paused has `Synced=False` with reason `ReconcilePaused` and nothing else wrong; Crossplane keeps that condition for a moment after an unpause. Health is Unknown (neutral colour), and `SYNCED` still shows `False` |
| `Unready` | Other false readiness/health conditions |
| `Unknown`, `Warning` | Unknown states or those condition reasons |
| `Deleting` | The resource is being deleted |

- `Deleting` takes precedence while a resource is being deleted.
- Reconciliation/installation failures take precedence over `Creating`.
- `Resuming` applies only when `ReconcilePaused` is exactly the `Synced` reason, `Ready` is true or absent, no condition has reason `Warning` or `Unknown`, and the resource is not paused and is not a package. Anything else keeps its usual label, so a real failure still shows `Error`. A paused resource keeps its existing status. `Deleting` and trace-error labels win over `Resuming`.
- The `Unhealthy` health filter lists every resource that is not healthy, so it includes `Resuming` rows along with `Unknown` and `Warning` ones. The overview panel counts them under `need attention` for the same reason. `status:resuming` finds them.
- `Deleted` does not require that xpdelve previously observed the object.
- Successful statuses remain unchanged, and missing conditions alone are not
  errors. A resource that reports neither `Ready` nor `Synced` shows `-`. In a trace its
  health is `Unknown`. In the overview it counts as healthy (a ProviderConfig, an
  EnvironmentConfig, a ConfigMap) unless it is expected to report: it is a composite, it has
  `spec.providerConfigRef`, or another object of the same kind reports a condition. Those stay
  `Unknown`. Health colors retain their existing meanings.

### Problem details

| Key | Action |
| --- | --- |
| `Enter` | Show the selected resource's problem details, when available |

Press Enter to open a wrapped, scrollable details view containing the full trace
error and any problematic Ready/Synced (or package-specific) conditions. A
condition without a reason or message still reports its state. A resource that
is being deleted also shows its deletion time and complete `status` (for example
a `Terminating` condition from a blocking finalizer or usage). Details come from
the current trace snapshot, require no API request, and remain fixed while the
view is open, even across refreshes. Esc or `q` closes it. The footer's
`Enter:details` slot is active only when the selected resource has details
available, not simply when it is unhealthy, and is dimmed otherwise. The `s` key continues to show the resource's raw status YAML.

### Table title and active filters

The table title shows every active filter, so the footer always keeps the key hints:
`Resources [3/8] · /query · Kind: XDb · Health: Unhealthy · Upgradable · Excluded: a, b ·
Find: text`, then the marked count. With more than two excluded kinds it reads
`Excluded kinds: N`. On a narrow table xpdelve drops parts in this order: excluded kinds,
find, kind, health, `/query`, upgradable, the upgrade view's available count, and the
marked count, ending with `…`. `Resources [n/m]` always stays.

### Trace header

The trace header shows the root resource, its namespace as `ns:NAME` (`ns:<cluster>`
for a cluster-scoped root), and `[read-only]` when mutations are disabled. The
namespace comes from the trace result. Before the first trace completes it is the
`--namespace` value, if given. On narrow terminals the namespace is dropped first.

### Trace summary panel

Below the header, a bordered `Summary` panel shows the same kind of facts as the overview's
panel: `Resources` (`N XRs · M managed`, with `M managed` left out when there are none),
`Health` (`all healthy` or the number that need attention, with paused resources and an
active health filter appended), and `Selected` (the highlighted row's name, Composition, and
revision). On terminals 100 columns wide or more `Resources` and `Health` share a row, so the
panel has two rows. Narrower terminals use three. Terminals shorter than 24 rows hide it.

### Root not found

If the root resource can no longer be found, xpdelve clears the stale trace and
stops automatic polling. Press `r` to retry manually. A successful retry restores the
tree and normal refresh behavior.

### Footer hints

This section covers the trace footer. The [overview footer](#overview-footer) differs.

The left side of the main footer never depends on the selected row or the tree
scroll position: only `--readonly` (which hides `ctrl-d`, `p`, `f`, and `e`) and
the terminal width change it. Three fixed slots, in the order `Enter:details`,
`i/I:inspect`, and `h/l:scroll`, follow the left-hand hints after a dim `│`
separator. Because the left side does not depend on the selection, the slots
always occupy the same columns for a given terminal width.
A slot is dimmed when it does not apply (no status details, the row is not a
composite or claim, the tree does not overflow horizontally) and shows its key
in the key color when it does. The separator and slots take 44 columns
beside the left hints and are dropped entirely on terminals narrower than 92
columns, so the left side keeps
`?:help`, `::command`, `/:filter`, `d:describe`, and `y:YAML`; the keys still
work and stay in `?` and the context menu. Each left hint has a priority. When the terminal is too narrow for
the full footer, the lowest-priority hints are dropped first (the later one on a
tie) and a hint is never cut in half. `?:help` is always kept in the main view and
`Esc` in the other views; press `?` to see every key. The same fitting applies to
the upgrade view and the YAML, Describe, Events, error, inspector, and help footers.

The footer keeps only the keys you reach for most. `s:status`, `E:events`, and
`Left/Right:collapse/expand` are left out because `?` lists them. The text views
show `n/N:next/prev match` only once a search term is set, and the inspector's `i/I`
are listed in `?`, not the footer, because `Tab` switches the tabs.

## Overview

Run `xpdelve` with no resource on a terminal to open the overview. It lists
every composite resource (XR) on the cluster in one tree and needs no Crossplane
CLI. Press `t` on an XR to open its trace, which does need the CLI. See
[Overview scope](configuration.md#overview) to limit which API groups appear.

```text
 Overview  ctx:example-cluster [read-only]                                         xpdelve v0.0.0
╭ Summary ─────────────────────────────────────────────────────────────────────────────────────╮
│Scope       all groups (6 types)                Resources   4 XRs · 2 roots · 2 kinds         │
│Upgrades    1 available · 0 marked              Health      1 need attention · 1 paused       │
│Selected    db-orders  database-aws  rev 3 (1 behind latest 4)                                │
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
╭ Resources [6/6] ─────────────────────────────────────────────────────────────────────────────╮
│OBJECT                     │ NAMESPACE  UPGRADE      CURRENT  LATEST  READY  SYNCED │ STATUS   │
│▾ Database.example.org (2) │                                                        │          │
│╰─ ▾ Database/db-orders    │ shop       Available ↑  3        4       True   True   │ Available│
│   ╰─── Network/db-orders  │ shop       Automatic    -        -       True   True   │ Available│
│▾ Cache.example.org (1)    │                                                        │          │
│╰─── Cache/cache-web       │ shop       Up to date   7        7       True   True   │ Available│
╰──────────────────────────────────────────────────────────────────────────────────────────────╯
 ::command  /:filter  ?:help  d:describe  y:YAML   │  Enter:details  i/I:inspect  h/l:scroll
```

The sketch is abbreviated. It omits the `COMPOSITION` column and any extra
columns, which scroll with `h`/`l`. The real screen shows as many columns as
your terminal width allows.

### Tree

The tree has four kinds of rows.

- A kind header, such as `Database.example.org (2)`, groups the root resources
  of one kind and API group. Headers are synthetic. They are never a target for
  Enter, marks, or any action. They show in a distinct group colour (the theme's
  mauve, bold), except that a header whose roll-up health is warning or unhealthy
  keeps that problem colour so it stays visible when everything is collapsed.
- A root resource is an XR that no other XR references.
- A nested XR sits under the XR that lists it in `spec.crossplane.resourceRefs`.
- A managed resource (MR) sits under the XR that lists it there. xpdelve tells an XR
  from an MR by the Composition the object references. `Usage` and `ClusterUsage`
  objects are not shown.

Children keep the order of the parent's `resourceRefs`, so nested XRs and managed
resources interleave as Crossplane lists them. A resource that several parents
reference appears once, under one parent that xpdelve picks the same way on every
load, so every object has exactly one row. A managed resource that no listed XR
references is not shown.

Kind headers start open and every root XR starts collapsed, so the first screen
lists the roots. The first load applies this, and so does a refresh to each XR that has not been
on screen before. An XR you expanded stays expanded across refreshes. Text,
health, and upgradable filters ignore collapse state, so a match stays visible.

### Expansion levels

`[` and `]` step the overview through four levels. Each press applies its target
level, even at an end, so it also resets rows you opened or closed by hand with
Left and Right. Those hand toggles change rows but not the level.

| Level | What shows |
| --- | --- |
| Kinds | Only the kind header rows |
| Roots | Kind headers open, every root XR shown with its children hidden |
| Nested | Roots open, nested XRs with children closed |
| Everything | Nothing collapsed |

`]` opens one level (Kinds, Roots, Nested, Everything) and `[` closes one. The
status line says the new level (`Showing kinds`, `Showing roots`, `Showing nested
XRs`, `Showing everything`), or `Already showing kinds` or `Already showing
everything` when a press at an end changes nothing you can see. The level starts at
Roots, and a row that is new to a refresh follows the current level. Switching
context with `:ctx` resets the level. The highlighted resource stays highlighted
when it is still visible, and otherwise its nearest visible parent is, so
expanding never moves the highlight to another row.

Managed resource rows use the same columns. `UPGRADE`, `CURRENT`, `LATEST`, and
`COMPOSITION` show `-`, and `NAMESPACE`, `READY`, `SYNCED`, and `STATUS` are
filled. `Space`, `p`, `f`, `d`, `y`, `s`, `E`, and `c` work on them as on any
resource. `a`, `u`, and `v` never consider them. `i` and `I` report that the row
is not a composite resource. Rows are sorted by kind, API group,
namespace, and name. Selection, expansion, and marks follow the resource's
group, kind, namespace, and name, so they survive a refresh.

### Summary panel

The top line reads `Overview  ctx:<context>`, with `[read-only]` when mutations are
off. The context is the `--context` value, else the kubeconfig's current context. xpdelve
reads it once at startup, before connecting, so the badge also shows while the connect
is slow or has failed. The badge is left out when neither is known and when the line
is too narrow to hold it whole.

The bordered `Summary` panel below shows five facts. On terminals 100 columns wide
or more it puts them in three rows, two to a line.

| Row | Content |
| --- | --- |
| Scope | API groups shown (`all groups` when unrestricted) and the number of XR types found |
| Resources | `N XRs · M managed · R roots · K kinds`. `N` reads `N of T` when the scope hides some XRs, and `M managed` is left out when there are none |
| Upgrades | Resources with an upgrade available and the marked count, or `checking...` and `unavailable` while revisions load or fail |
| Health | `all healthy` or the number of XRs and managed resources that need attention, followed by ` · P paused` when `P` XRs are paused |
| Selected | The highlighted row: its name, Composition, and revision, or a header's kind and child count |

The wide rows are `Scope | Resources`, `Upgrades | Health`, and `Selected`. Below
100 columns the panel drops `Scope` and shows one fact per row: `Resources`,
`Upgrades`, `Health`, `Selected`, so it grows from three rows to four. The panel
is hidden when the terminal has fewer than 24 rows. Before the first load
completes, only `Scope` (wide) and a `Resources loading...` placeholder show. The
panel always reserves its rows, so the table does not move when data arrives.

### Columns

The overview table shows `OBJECT`, `NAMESPACE`, `UPGRADE`, `CURRENT`, `LATEST`,
`READY`, `SYNCED`, `COMPOSITION`, any
[configured extra columns](configuration.md#extra-columns), and `STATUS`.
`OBJECT` and `STATUS` stay pinned while the middle columns scroll with `h`/`l`.
`UPGRADE`, `CURRENT`, and `LATEST` use the same values as the
[revision upgrade view](#revision-upgrade-view). A collapsed XR with upgradable XRs
beneath it shows `N ↑` in `UPGRADE` (`^` in ASCII mode, `99+` above 99), in
the same colour as `Available ↑` unless the row is selected. `N` counts every upgradable XR in
the collapsed subtree, including the row itself when it has an upgrade of its own (one with
six upgradable XRs beneath it and its own upgrade shows `7 ↑`; its own upgrade is still
visible in `CURRENT` and `LATEST`). A collapsed XR with an upgrade of its own and nothing
upgradable beneath it shows `Available ↑`, and an expanded row shows no marker. A group header adds at most 64
cells to the width of `OBJECT`, and the usual `OBJECT` limit still applies. When a
header does not fit, xpdelve shortens the kind from its end first and keeps
`.group (N)` whole. If the group still does not fit, it keeps the group's first
label and its last cells and drops the middle, so `…pieter.…dai.nn.nl (1)` still
shows which branch it is.

### Upgradable filter

`v` or `:upgradable` shows only the resources that have an upgrade available, the
same set that `a` marks, and keeps their ancestors (kind headers and parent XRs)
so the tree still reads correctly. Other siblings are hidden. The filter combines
with the `/` text filter, the kind filter, the health filter, and `:exclude`: a
resource must pass all of them to show, and only its ancestors are kept
regardless. Like the text filter, it ignores collapsed rows while it is on. The
table title shows `Upgradable`, and the summary panel's Upgrades row does not
change.

Toggling keeps the highlighted resource when it still shows, and otherwise
selects the first row. The filter survives refreshes and opening a trace, and
`Esc` clears it with the other filters. While the revisions are loading the table
says `Checking Composition revisions...`, if discovery failed it says `Revision
discovery failed`, and if nothing has an upgrade it says `No resources with
upgrades available`. `v` does nothing in a plain trace, and `:upgradable` is not offered
there.

### Marking and upgrades

| Key | Action |
| --- | --- |
| `Space` | Mark or unmark the highlighted resource |
| `a` | Mark every visible resource that has an upgrade; collapsed and filtered rows are not newly marked |
| `u` | Review upgrades for the marked resources, or the highlighted one when none are marked |
| `p` | Pause or unpause the marked or highlighted resources |
| `f` | Request an immediate reconcile of the marked or highlighted resources, as in the trace |
| `Esc` | Clear marks, then filters |

`u` opens the same review as the trace's upgrade view and `Enter` applies it.
Resources in the selection that have no upgrade are skipped and the review
counts them. Only a `Manual` update policy is eligible, only the highest
revision of the resource's current Composition is offered, and the patch tests
the UID and resourceVersion and changes nothing else. Revisions are discovered
on every refresh. `--readonly` disables `u`, `p`, and `f`, and `a` still marks.

### Open a trace and return

`t` on an XR opens its trace, using the XR's own namespace and
the Crossplane CLI. On a header or a managed resource it only sets the status
`Open the trace from an XR row`. If the CLI is not installed, the status line says so and the
overview stays open. The trace screen is the [main view](#main-view). The overview's
selection, expansion, filters, marks, and scroll position are kept aside. Press
Esc in the trace to clear its marks and filters, then press it again to return.
The overview then refreshes once.

### Refresh

The overview reads `[overview] scope` and `--scope` once at startup, so `:reload`
does not re-read the scope.

The overview refreshes every 30 seconds, one load at a time. If a load fails, the
previous list stays on screen and the status line shows the error. A load gives up after 25 seconds,
and no single request may take longer than 15, so one hung request cannot stall a
refresh: a slow kind is skipped (`timed out after 15s`) and listing stops at the
deadline with what it has (`load deadline reached`). The overview gives up connecting to a cluster after
20 seconds (`timed out connecting after 20s`); a direct trace does not. `r` refreshes
now. `P` pauses automatic refresh of the current screen, and `--no-watch` starts
with it off. `--trace-interval` sets the trace interval only. After a successful pause, unpause, reconcile, or upgrade the overview also refreshes
3 and 8 seconds after the action finished, so a row does not show a transitional
status until the next 30 second refresh. These extra refreshes run only while the
overview is on screen and automatic refresh is on. While a trace is open the overview
does not refresh.

Each load finds the XR types and a catalog of every served kind through one
aggregated API discovery request. It lists every XR type across all namespaces,
then every kind of managed resource that those XRs reference, with at most 8
requests in flight, filtered by the `crossplane.io/composite` label that
Crossplane puts on composed resources. Each refresh therefore reads every
referenced managed resource kind. On a large cluster that is a few seconds of
list calls and tens of megabytes. A kind that cannot be listed, for example because
RBAC denies it, is skipped, and so is a referenced kind the cluster does not
serve. Core group kinds that XRs reference, such as `ServiceAccount` and `ConfigMap`, are
listed like any other. A `Secret` is listed by metadata only, so its `data` never reaches
xpdelve, and a kind that RBAC forbids is skipped as `not readable`.

### Skipped kinds

A load that leaves kinds out never writes to the status line. The Resources row of the
summary panel carries a marker instead, and it stays until a load lists everything:
`⚠ N kinds skipped` (warning color) for kinds with nothing to show, `⚠ N kinds stale` for kinds
whose objects come from an earlier load because this one failed or timed out, and
`M not readable` (subtle) for kinds RBAC forbids. A kind that is skipped for a reason that can
heal (a timeout, the deadline, a server error, a failed core discovery) keeps the objects of
its last successful listing for up to 10 loads in a row, so one flapping kind does not empty
the screen. A kind that is gone (404 or 410), unauthorized, or forbidden never shows old objects. Each page of
a long list gets the 15 second request timeout, and the whole load keeps its 25 second
deadline. Rows you expanded or collapsed stay as you left them across a load that skipped
a kind, and are tidied up after a clean one.

`:skipped` opens a text report of every skipped, stale, and unreadable kind with its reason.

### Overview footer

The footer's left side holds `Space:mark`, `::command`, `/:filter`, `v:upgradable`,
`t:trace`, `?:help`, `d:describe`, and `y:YAML`. Without `--readonly` it also holds
`a:mark upgradable`, `u:upgrade`, `p:pause`, `f:reconcile`, `ctrl-d:delete`, and
`e:edit`. As the line narrows, hints drop in this order: `v:upgradable`, `t:trace`,
`ctrl-d:delete`, `f:reconcile`, `e:edit`, `a:mark upgradable`, `u:upgrade`, `p:pause`, and
`Space:mark`. `::command`, `/:filter`, `d:describe`,
`y:YAML`, and `?:help` stay. The three fixed slots follow
the dim `│` and the first is `Enter:details`. It is active when the highlighted row
has problem details and dimmed on a header or a row without them.
`i/I:inspect` and `h/l:scroll` behave as in the [main view](#footer-hints), and
the slots are dropped below 92 columns.

### Changing the scope

`:scope` opens a checklist of the API groups that have composite resources on the
cluster, with the XR type count of each from discovery, whatever the current scope, and
the XR count (`N types · M XRs`) for the groups whose types the last load listed in full. A group outside the
scope shows `N types` only, because xpdelve does not list its XRs. It lists
the groups from the last load, or says `Loading API groups...` until the first load
lands. The first row, `All groups (no limit)`, is checked when the scope is unlimited.
Otherwise the groups the current scope covers are checked. Every scope entry also
covers its subgroups, so checking `databricks.azure.dai.nn.nl` includes
`allan.databricks.azure.dai.nn.nl`.

| Key | Action |
| --- | --- |
| Type | Filter the groups by a case-insensitive substring |
| `Backspace` | Delete a filter character |
| `Up`, `Down`, `Ctrl+K`, `Ctrl+J`, `PageUp`, `PageDown` | Move |
| `Space` | Check or uncheck the highlighted row. Checking a group clears `All groups`, and `All groups` clears the others |
| `Enter` | Apply. With nothing checked, the highlighted row alone |
| `Esc` | Cancel |

While the filter text is a valid scope entry that is not already a group, a row
`+ use "<text>" (and subgroups)` appears so you can scope to a parent group that has no
composites of its own. The footer previews `N groups selected · M XR types`.

Applying keeps only the entries not covered by another, sets the scope for this session,
and refreshes at once. The previous list stays on screen until the new one lands, and a
load already running for the old scope is cancelled. Marks, filters, and expansion
stay. Nothing is written to the configuration file, `:reload` does not re-read the
scope, and `:ctx` keeps the session scope.

### Switching contexts

`:ctx` lists the contexts of the active kubeconfig (`--kubeconfig`, else the default
loading rules), sorted by name, each with its cluster. The context in use is marked
`●` (`*` in ASCII mode). Plain characters filter by a case-insensitive substring of the
name or cluster, so `q`, `j`, and `k` are typed text here, unlike in the other pickers.
Backspace deletes, Up and Down or Ctrl+K and Ctrl+J move, Enter switches, and Esc
cancels. Choosing the context already in use closes the picker. While a switch is still
connecting it cancels that switch (`Switch cancelled`), and when no client exists because
the startup connect failed it connects again.

The switch is only available on the overview, so `:ctx` is not offered in the palette
anywhere else. It is refused while a change such as a pause is still running, and
before the first connection attempt has finished.

While a switch is connecting, `t`, pause, reconcile, upgrade, delete, finalizer removal,
and edit are refused with `Switching context; wait for it to finish`, because their
result would land on the wrong cluster. Describe, YAML, events, and the inspector still
work, and their results are dropped if the switch commits first. If the startup connect
fails, the overview shows `Not connected: <reason>. Press r to retry.`; `r`, or `:ctx`
on the context in use, starts a new connect.

xpdelve keeps the current view and client usable while it connects, with the status
`Connecting to <context>...`. On success it starts over on the new cluster: the
snapshot, selection, scroll, expansion, marks, filters, excluded kinds, and revision
inventory reset, and describe, edit, and traces use the new context. The theme, the
column toggles, ASCII mode, `--readonly`, and the refresh pause stay. On failure the
status reads `Could not connect to <context>: <reason>` and nothing else changes. The
switch is never written to the configuration file.

### Not available in the overview

`:upgrade` is not offered in the overview. The overview has no `:upgrade` view
because its table already carries the upgrade columns.

## Finding things

| Key | Action |
| --- | --- |
| `/` | Filter rows while retaining matching ancestor paths; applies as you type, Enter keeps it, Esc restores the previous filter |
| `Ctrl+F` | Find text without hiding rows; applies as you type |
| `n`, `N` | Select the next or previous find match |
| `H` (Shift+H) | Cycle the health filter through all, unhealthy, and healthy, like `:health` |
| `v` | Overview only: toggle the upgrades-available-only filter |
| `Esc` | Clear find, text filter, kind filter, health filter, and the upgradable filter |

The `/` text filter supports plain text and field-qualified queries. Plain text
matches the resource identifier, status label, or problem details. `status:` also
searches problem details, including messages no longer shown in the table.
Field names and values are case-insensitive:

| Field | Example |
| --- | --- |
| `kind` | `kind:secret` |
| `group` | `group:example.io` |
| `namespace` | `namespace:default` |
| `status` | `status:waiting` |
| `ready` | `ready:true` |
| `synced` | `synced:unknown` |

The `ready` and `synced` fields accept `true`, `false`, or `unknown`. Text-filter
matches retain their ancestor paths. The kind selected from the command palette
is a separate exact-match filter and does not retain non-matching ancestors.

Typing in the `/` prompt (and in the `Ctrl+F` find prompt) applies immediately:
rows filter and matching text is highlighted as you type, and the active filter
appears in the table title (`Resources [3/8] · /query`). Enter keeps the text and
Esc restores whatever was active before the prompt opened. Matched characters in
the table are bold yellow (bold and underlined on the selected row); a field
filter such as `status:error` marks only that column. The `/` find inside the
YAML, Describe, and Events views also highlights while typing, and Esc restores
the previous search.

Esc from the main view clears the kind filter, `/` text filter, find query, and
health filter together; it does not reset excluded kinds.

## Command palette

| Key | Action |
| --- | --- |
| `:` | Open the resource-kind command palette |

Press `:` (`::command` in the main-view legend) to open the command palette. It
lists each unique resource kind in the current trace or overview. Type to fuzzy-filter the
list, use Up/Down to move the selection, and press Enter to show only resources
whose kind exactly matches the selection. Non-matching resources, including
ancestor rows, are hidden. If the same kind occurs in more than one API group,
each entry is qualified as `Kind.group` and filters only that group.

The selected kind is shown as `Kind: <name>` in the table title and remains active
across trace refreshes.

### Palette commands

| Command | Action |
| --- | --- |
| `:clear` | Remove the active kind filter; an independent `/` text filter remains active |
| `:exclude` | Choose resource kinds to hide for the current session |
| `:upgrade` | Trace only: open the [revision upgrade view](#revision-upgrade-view) |
| `:composition` | Open the inspector on the Composition tab for the selected composite or claim |
| `:xrd` | Open the inspector on the XRD tab for the selected composite or claim |
| `:health` | Show all resources, only healthy resources, or resources requiring attention |
| `:upgradable` | Overview and upgrade view: toggle the upgrades-available-only filter, like `v` |
| `:ctx` | Overview only: open the [context picker](#switching-contexts) |
| `:scope` | Overview only: open the [scope picker](#changing-the-scope) |
| `:skipped` | Overview only: open the [skipped kinds report](#skipped-kinds) |
| `:skin` | Open the built-in theme picker; applying a theme also saves it to the active configuration file |
| `:reload` | Reload the active configuration file, preserving command-line overrides and session state; an invalid file leaves the current settings unchanged |
| `:self-update` | Ask, then replace this binary with the newer release shown in the header; restart to use it. Offered only while a newer release is known. See [Update check](configuration.md#update-check) |
| `:quit` | Exit xpdelve through the normal shutdown path |

The palette offers only the commands that work on the current screen: `:upgrade` on a
trace, `:upgradable` on the overview and in the upgrade view, `:ctx`, `:scope`, and `:skipped` on the
overview, `:self-update` only while a newer release is known, and every other command everywhere. Commands appear once you type.

Esc while the palette is open closes it without changing the current kind.

### Exclusion picker

The exclusion picker identifies entries by API group and kind, with `Usage`
kinds listed first. Checked entries are hidden. Use Up/Down or `j`/`k` to move,
Space to toggle an entry, `a` to show all kinds, `x` to hide all kinds, and `o`
to show only the highlighted kind. Enter applies the staged choices; Esc or `q`
cancels them. Hiding a kind also hides the complete subtree below each matching
resource. Exclusions survive trace refreshes but last only for the current
xpdelve session.

### Health picker

The health picker offers `All`, `Unhealthy`, and `Healthy`. `Unhealthy` includes
warning and unknown states so resources requiring attention are not omitted. In the
overview a resource that reports neither `Ready` nor `Synced` counts as healthy unless it is
expected to report (see [Problem statuses](#status-labels)), so `Healthy` lists it and
`Unhealthy` does not.
Matching resources retain their ancestor paths for tree context. Health filters
combine with text and kind filters, remain active across trace refreshes, and
are cleared with the other filters by Esc from the main view.

### Theme picker

In the theme picker, Up/Down or `j`/`k` changes the selection, Enter applies and
saves it, and Esc or `q` cancels. The active configuration file defaults to
`$XDG_CONFIG_HOME/xpdelve/config.toml`, or `~/.config/xpdelve/config.toml`.

## Viewers

| Key | Action |
| --- | --- |
| `d` | Open captured `kubectl describe` output |
| `y` | Open live YAML |
| `s` | Show the selected resource status |
| `E` | Load related Kubernetes events |
| `c` | Copy the canonical resource identifier with OSC 52 |

When the view belongs to one resource and the terminal has room, YAML, Describe, and
Events views pin a `Summary` box above the text, as the inspector does. It shows the
`Resource`, its `Namespace` (`<cluster>` when cluster-scoped), its `Status`, and its
`Composition` when it has one, and the text panel's title
becomes `YAML`, `Describe`, or `Events`. On a terminal too short to leave the text room, the
box is hidden and the title carries the resource as before.

Content modals use `j`/`k` or Up/Down, PageUp/PageDown, and `g`/`G` for vertical
navigation. Describe, event, and error content wraps long lines. YAML wraps by
default; press `w` to toggle wrapping. `h`/`l` or Left/Right scroll unwrapped
YAML horizontally. `/` starts modal-local search: the prompt shows `search /`, matches
highlight as you type, and the title shows the term with `[current/total]` matching
lines. `n` jumps to the next match and `N` to the previous one. `c` copies the
whole document to the clipboard. In Describe, live YAML, Events, resource details, and mutation errors,
drag across text to copy it on mouse release; visual soft wraps do not add
newlines to the copied text. Hold a drag at the top or bottom edge of a text view
to scroll and extend the selection; wheel scrolling also preserves an active drag.

## Inspector

| Key | Action |
| --- | --- |
| `i` | Inspect the Composition of the selected composite or claim (opens the inspector on the Composition tab) |
| `I` | Inspect the XRD of the selected composite or claim (opens the inspector on the XRD tab) |

`i`, `I`, `:composition`, and `:xrd` open a read-only full-screen inspector for the
selected composite or claim; on any other resource they report that it is not a
composite or claim. The inspector is two stacked, bordered panels with a one-row
footer of key hints below both.

The top panel is the summary. Its title is the tab strip alone,
`Composition │ XRD  Tab:switch`, with the active tab highlighted and the other
dimmed; on narrow terminals the `Tab:switch` hint is dropped first. The summary never
scrolls. On both tabs its first row is `Resource`, the selected resource. On the
Composition tab the rows that follow are the Composition `Name`, its mode, the pinned
revision with how far it lags the latest revision (`revision 4 (2 behind latest 6)`, lag in
the warning color), and a `Functions` list with each distinct function and its health
(healthy green, unhealthy red, unknown or unavailable dimmed). After a few functions the
rest collapse into a `+N more` row. On the XRD tab they are the XRD group, kind,
and claim kind (when the XRD has one); the `Version vX (flags):` headings in the field tree
carry the versions. Labels are dimmed and padded to a fixed column; long values, including
a long resource name, are cut with `…`.

Values are coloured by field, from the active skin's palette (as in the Sofka header):
`Resource` peach; Composition `Name` green; XRD `Kind` in the group colour (bold mauve,
the same as the group rows in the overview); `Mode` and `Claim kind` plain mauve; XRD
`Group` sapphire; function names sky; the revision number in the normal text
colour, its lag in the warning (yellow) colour and `(current)` green. Without colours,
`Resource`, `Name`, the XRD `Kind` and the lag marker are bold instead.

The summary takes only the rows it needs, at most a third of the screen. Both panels are
shown in every state from the first frame, so the layout does not change as data arrives:
while the inspector is loading or after a failure, or when a Composition or XRD cannot be
read, the summary holds only the `Resource` row and the content panel shows `Loading`,
`Error` (`Could not load: …`), or `not available (reason)` under its usual title. The
summary is hidden only when the terminal is too short for it to leave the content room. The
inspector is then a single panel whose title carries the resource and the tab strip
(`Root/root — Composition │ XRD  Tab:switch`), so the resource and tabs stay visible; there
the hint is dropped first, then the resource name is shortened, so the tab names stay
visible. The resource is shown once: as the `Resource` row when the summary is visible, in
the title otherwise.

The bottom panel is the content. Its title names what it shows (`CompositionRevision YAML`
or `Composition YAML` on the Composition tab, `Fields` on the XRD tab) followed by
the search query and match count (`· /query [2/5]`). On the Composition tab it holds the
whole source object as YAML without `metadata.managedFields` (keys are sorted
alphabetically, as returned by the API client), highlighted like the YAML view; on the
XRD tab the field tree for each version with `name: type` and `*` for required
fields. Types are colored (string, number, boolean, and object/array each differ) and `*`
is shown in red. Search (`/`, `n`, `N`), match highlighting, mouse selection, and `c`
(copy) operate on the content panel only; the summary is not searchable and is not
copied. The search prompt replaces the footer row while it is active.

| Key | Action |
| --- | --- |
| `Tab`, `Shift+Tab` | Switch between the Composition and XRD tabs |
| `i`, `I` | Jump to the Composition or XRD tab |
| `d` | Composition tab: toggle the diff between the pinned revision and the latest revision; another `d` returns to the YAML |
| `j`/`k`, Up/Down, PageUp/PageDown, `g`/`G` | Scroll |
| `w` | Toggle wrapping; `h`/`l` scroll horizontally when unwrapped |
| `/`, `n`, `N` | Search, next match, previous match |
| `c` | Copy the whole content (YAML or field tree, not the summary) |
| `Esc`, `q` | Close |

### Revision diff

When a Composition's pinned revision is behind the latest one (the `Pinned` row shows
`N behind latest M`), `d` on the Composition tab replaces the YAML with a unified diff of
the two CompositionRevisions. The diff compares `spec` only. Metadata, status, and
`spec.revision` are left out, so it shows what the Composition author changed, usually
pipeline steps and their `input`. The content is one `@@ -old,len +new,len @@` header per
change, each followed by its lines with three lines of context. A `+` or `-` in front
marks an added or removed line. There are no `---`/`+++` file header lines. The title
carries the revision numbers: `Diff revision 4 -> 6 (+3 -1)`. If the specs are identical,
the content says so.

Lines keep the YAML view's syntax colours (keys, numbers, strings, booleans). Added lines
sit on a faint green background and removed lines on a faint red one, each mixed from the
skin's own green or red into the terminal's background colour, so the rows stay faint on a
transparent terminal and when the skin is light but the terminal is dark, or the reverse. When
the terminal does not report its background, or `skin.background` paints the skin's, the
skin's base colour is used instead (see
[themes](configuration.md#themes)). The background runs to
the right edge of the content, including on wrapped rows. When a line is edited (a removed
line and the added line that replaces it), the words that differ are stressed with a
stronger background: in a changed image tag only the changed digits, not the whole URL. Lines that are only added or removed
have no stressed words, since the whole line is already marked. `@@` headers are blue.
Without colours there are no backgrounds, the `+`/`-` sign is bold, and the changed words
are bold and underlined. A search match still shows over the backgrounds.

The summary panel, search, selection, wrapping, and `c` (copy) work as on the YAML. `d`
again returns to the YAML, and switching tabs leaves the diff. Esc still closes the
inspector. Both revisions are fetched with GET requests when `d` is pressed, so the diff
works with `--readonly`. When there is nothing to compare (already on the latest revision,
not pinned to a revision, or the XRD tab), `d` shows a short message instead.

Switching tabs resets scroll and search and does not refetch. The inspector opens
immediately while it loads, survives background refreshes, and works with `--readonly`:
every request is a GET. A Composition, function, or XRD that cannot be read (for
example because of RBAC) shows `not available (reason)` in its tab instead of an error.

## Revision upgrade view

Run the `:upgrade` command to open a view of the same resource tree that shows which resources can
move to a newer Composition revision. The `SYNCED`/`READY` columns are replaced by
`CURRENT` and `LATEST` revision numbers and an `UPGRADE` indicator. Revisions are
discovered in the background with the Kubernetes API. The last result is cached for
the session: re-entering the view shows it immediately (the title says `refreshing`)
while a fresh discovery runs, and if that refresh fails the cached results stay
visible, marked `cached, refresh failed`. `r` refreshes both the trace
and the revisions, and `Esc` (after clearing any marks) returns to the normal view.
Running `:upgrade` while already in the view changes nothing and keeps your marks.
The panel border turns peach
(the theme's `peach` colour) while this view is open, so it is easy to tell apart from
the normal view. The main footer shows `:upgrade` beside the command hint.

| `UPGRADE` | Meaning | Colour |
| --- | --- | --- |
| `Up to date` | Already on the highest revision | green |
| `Available ↑` | A higher revision exists (`^` in ASCII mode) | peach |
| `Automatic` | Update policy is Automatic (or unset); left alone | subtle |
| `No revision` / `Unknown` | No revision reference, or one that is not known | subtle |
| `Upgrading…` | An upgrade was just applied; shown until a trace reflects the new revision (`...` in ASCII mode) | sky |
| `Upgraded ✓` | A trace now shows the new revision; the row stays listed, even under the upgradable filter, until you leave the upgrade view (`Upgraded OK` in ASCII mode) | green |
| `Unavailable` | Revision discovery failed | red |
| `-` | No Composition reference (not a composite resource) | subtle |

Upgrade keys are the same in both screens: `Space` marks, `a` marks every visible
upgradable resource, `u` reviews, and `v` filters. The upgrade view also accepts
`Enter` to review. Outside the overview and the upgrade view, `u` and `v` are unused.

The only upgrade offered is to the highest `spec.revision` of the Composition the
resource already uses, among revisions of the same composite type. Only resources
on the `Manual` update policy are eligible; xpdelve never changes update policies.
Both `spec.compositionRevisionRef` and the Crossplane v2 layout under
`spec.crossplane` are supported.

`Space` (or clicking the checkbox) marks the highlighted resource when it has an
upgrade available; `a` marks every visible resource with an upgrade, so collapsed
or filtered-out rows are not newly marked. Marks here are separate from the marks
used for delete and pause, and the title shows the available and marked counts.
`Enter` or `u` opens a review of the marked resources, or of the highlighted one when
nothing is marked, and `Enter` again applies it. `v` toggles the same
upgrades-available-only filter as the overview (retaining ancestors, and shown as
`upgradable` in the title). Esc clears marks first, then the filter, then leaves the
view, and leaving also clears the filter. The filter exists only while the upgrade
view is open. Each resource takes two lines: its
name (shortened in the middle when long) and then `current -> latest` with the
Composition, so the revision change is always visible. Each resource's
`compositionRevisionRef` is replaced, nothing else; a paused resource stays paused.
Delete, pause, reconcile, edit, and finalizer removal are unavailable in this view, and
read-only mode disables applying. The upgrade view has its own right-click menu; see [Mouse](#mouse).

## Changing resources

| Key | Action |
| --- | --- |
| `p` | Pause or unpause the marked resources, or the highlighted one when none are marked |
| `f` | Request an immediate reconcile of the marked resources, or the highlighted one, by setting `crossplane.io/reconcile-requested-at` to the current UTC time |
| `Ctrl+D` | Open delete confirmation for the marked resources, or the highlighted one |
| `Ctrl+X` | Choose finalizers to remove from the marked resources, or the highlighted one, then review the exact changes |
| `e` | Run `kubectl edit` |

`p` toggles the `crossplane.io/paused` annotation: pausing sets it to `"true"` and
unpausing removes it. When every target is unpaused it pauses them, when every
target is paused it unpauses them, and for a mix it asks whether to pause all or
unpause all. Resources already in the requested state are skipped.

When `p` or `f` would act on marked resources and some of them are not visible, because a
filter hides them or they sit under a collapsed row, xpdelve first asks
`N of M marked resources are hidden. Apply to all M?`. `Enter` applies, and `Esc` cancels.
A highlighted resource with no marks never asks. Delete, finalizer removal, and upgrade
already list their targets in their own review, so they do not need this step. This
applies in the trace and the overview.

Bulk delete and pause run one resource at a time, each with its own UID and
resourceVersion checks. A failure does not stop the others; the error view lists
every failed resource. Successful targets are unmarked; failed ones stay marked
for a retry.

`Ctrl+X` opens a picker listing each distinct finalizer across the targets, with
the number of resources that hold it. Nothing is preselected, and there is no
remove-all shortcut. Choosing a name removes it from every target that has it and
leaves all other finalizers alone. Enter moves to a mandatory, scrollable review
listing, for every resource, which finalizers will be removed, which are kept, and
which resources are skipped because they hold none of the chosen names. In the
picker, `j`/`k` move, Space toggles and Enter reviews; in the review, `j`/`k` and
PageUp/PageDown scroll, Enter removes, Backspace returns to the picker with the
selection intact, and Esc cancels.

Within delete confirmation, `c` cycles foreground, background, and orphan
propagation. Foreground is always the initial choice.

If a delete, pause, unpause, or finalizer-removal operation fails, xpdelve opens
a large, persistent error view instead of placing the full message in the status
line. The view remains open across trace refreshes until Esc or `q` closes it.

## Help

`?` opens the help from the overview, the trace, the revision upgrade view, the
not-found screen, and the YAML, Describe, Events, status, and inspector views. It does not
open in pop-ups and pickers, which have their own keys, and while you type into a prompt or a
search, where `?` is a character.

The help fills the lower part of the screen, everything under the summary boxes. On the
overview and trace that replaces the table and the footer row, so the header and
`Summary` panel stay in view. In a text view it replaces the text panel and its footer row,
so the `Summary` box of a YAML, Describe, Events, or inspector view stays. Closing the help
returns to the view as you left it, with its scroll and search intact.

It scrolls and searches like the YAML view. `j`/`k`, the arrow keys, `PgUp`/`PgDn`,
`Ctrl+J`/`Ctrl+K`, `g`/`G`, `Home`/`End`, and the mouse wheel scroll. `/` starts a search,
Enter finds the first match, `n` and `N` step through the matches, and the title shows
the term with `[current/total]` matching lines. Esc cancels a search being typed, and
otherwise, as `q` and `?` do, closes the help.

The text views show their own keys (scrolling, search, wrapping, copy, and the
inspector's tabs and diff) instead of the tree keys, because those are the keys that work there.

## Mouse

### Main table

The main resource table supports drag-to-copy,
while a click without dragging selects the clicked resource row and a
double-click opens its live YAML.
Tree copying uses the displayed text, including both pinned columns and the visible
portion of horizontally scrolled columns.

| Gesture | Action |
| --- | --- |
| Click | Select the clicked resource row |
| Click on `[ ]` | Toggle the mark while checkboxes are visible |
| Double-click | Open the resource's live YAML |
| Drag | Copy the displayed text on release |
| Wheel | Scroll the tree |
| Thumbwheel, Shift+wheel | Scroll columns in four-cell steps |
| Right-click | Open the resource menu |

### Right-click menu

Right-clicking a resource opens a menu for YAML, Status, Events, Describe, Edit,
Pause (Unpause when it is already paused), and Reconcile. Inspection items come
first; Edit, Pause, and Reconcile follow and act on the clicked resource only. They
are disabled in read-only mode.

Composites and claims also get `Composition` and `XRD` items after the
inspection items. They are enabled in read-only mode.

In the upgrade view the right-click menu is different: YAML, Status, Events, and
Describe, then (only for a resource with an upgrade available) `Mark upgrade` or
`Unmark upgrade` and `Review upgrade`. Review applies to the clicked resource alone,
regardless of other marks, and is omitted in read-only mode. Edit, Pause, and
Reconcile are not offered there.

## Session

| Key | Action |
| --- | --- |
| `r` | Refresh immediately |
| `P` | Pause or resume automatic refresh for this session |
| `?` | Show help |
| `q`, `Ctrl+C` | Quit or cancel the application |
