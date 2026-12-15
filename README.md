# xpdelve

`xpdelve` is a responsive terminal explorer for Crossplane. Run it with no
arguments to see every composite resource on the cluster in one overview, then
open any of them as a resource trace. The trace invokes
`crossplane resource trace -o json`, projects the result into an interactive
tree, and keeps the current tree usable while refresh work runs in the
background. The overview is read through the Kubernetes API and needs no
Crossplane CLI.

The project started as an opinionated Rust successor to
[`xpdig`](https://github.com/brunoluiz/xpdig), with an architecture influenced
by [`sofka`](https://github.com/nklmilojevic/sofka). Portions are adapted from
both projects under Apache-2.0; see [`NOTICE`](NOTICE) for detailed provenance.

It has since grown from a trace viewer into an operations tool for Crossplane
clusters. It browses every composite and managed resource on a cluster, shows
which composites are behind on their Composition revision, upgrades or pauses
them in bulk, and switches between kube contexts and API-group scopes without
leaving the terminal.

![xpdelve demo](docs/assets/xpdelve.gif)

## Status

xpdelve provides a cluster-wide overview of composite and managed resources with
revision drift and health, bulk revision upgrades, pause and reconcile, live
trace browsing, resilient refresh, tree find/filter, native Kubernetes
inspection and mutations, and kubectl-backed Describe and Edit workflows.

## Installation

### Install script

Install the latest release for the current platform to
`~/.local/bin/xpdelve`:

```console
curl -fsSL https://raw.githubusercontent.com/allanyung/xpdelve/main/install.sh | sh
```

The installer also removes the Gatekeeper quarantine attribute on macOS.

To install the newest release including prereleases, set `XPDELVE_PRERELEASE=1`.
To pin a version, set `XPDELVE_VERSION` (for example `0.3.0-rc1`):

```console
curl -fsSL https://raw.githubusercontent.com/allanyung/xpdelve/main/install.sh | XPDELVE_PRERELEASE=1 sh
```

### Manual installation

Download the archive for your platform from the GitHub release:

- `xpdelve_VERSION_Linux_x86_64.tar.gz`
- `xpdelve_VERSION_Linux_arm64.tar.gz`
- `xpdelve_VERSION_Darwin_x86_64.tar.gz`
- `xpdelve_VERSION_Darwin_arm64.tar.gz`

Extract the archive and place `xpdelve` somewhere on your `PATH`:

```console
tar -xzf xpdelve_VERSION_Linux_x86_64.tar.gz
install -m 0755 xpdelve ~/.local/bin/xpdelve
```

Linux archives use the GNU ABI and are built on Ubuntu 22.04. macOS binaries
are currently unsigned and not notarized. Windows and musl builds are not
currently provided.

On macOS, Gatekeeper may prevent the unsigned binary from running. Remove the
quarantine attribute after extracting it:

```console
xattr -d com.apple.quarantine ~/.local/bin/xpdelve
```

## Prerequisites

### Runtime

- Linux or macOS
- A Crossplane CLI version that provides `crossplane resource trace -o json`, for traces (the overview does not need it until you open one)
- `kubectl` for Describe and Edit actions
- Access to a Kubernetes cluster through the normal kubeconfig environment

### Building From Source

- Rust 1.98.1
- A C compiler, linker, CMake, and platform development tools
- [go-task](https://taskfile.dev/) for the recommended contributor workflow

## Usage

```console
xpdelve
xpdelve --context development
xpdelve --scope example.org
xpdelve ObjectStorage/example
xpdelve --namespace default ObjectStorage example
xpdelve --context development ObjectStorage/example
```

With no resource, xpdelve opens the overview on a terminal. It needs both
stdin and stdout to be terminals. Without a terminal, `xpdelve` prints help.
With `Kind/name`, it opens that resource's trace, as before. See
[Overview](#overview).

By default, configuration is read from `$XDG_CONFIG_HOME/xpdelve/config.toml`, or
`~/.config/xpdelve/config.toml` when `XDG_CONFIG_HOME` is unset; use
`--config PATH` to select another file. See
[`docs/configuration.md`](docs/configuration.md).

### Common options

| Option | Purpose |
| --- | --- |
| `--config PATH` | Read configuration from a different file |
| `--context NAME` | Use a specific Kubernetes context |
| `-n`, `--namespace NAME` | Trace a resource in a specific namespace |
| `--no-update-check` | Do not check GitHub for a newer release |
| `--kubeconfig PATH` | Use a specific kubeconfig for trace and Kubernetes operations |
| `--readonly` | Disable mutating actions |
| `--short` | Hide condition transition-time columns |
| `--no-watch` | Start with automatic refresh disabled |
| `--watch-interval SECONDS` | Set the automatic refresh interval |
| `--cmd COMMAND` | Override the trace command prefix without invoking a shell |
| `--scope API-GROUP` | Limit the overview to these API groups and their subgroups; repeat it or separate groups with commas (`*` means no limit) |

Run `xpdelve --help` for the complete CLI reference. Shell completions can be
generated with `xpdelve completion SHELL`.

### Overview

The overview lists the composite resources (XRs) on the cluster as a tree. Each
XR has the managed resources it composes beneath it (`Usage` and `ClusterUsage`
objects are left out). XRs that no other XR references are roots, grouped under a
header row for each kind. A resource referenced by several parents appears once.
Kind headers start open and every root XR shows with its children hidden; `]` opens them. The summary
panel reports the scope, counts, available upgrades, health, and paused XRs, and
the top line shows the kube context. The `NAMESPACE`, `UPGRADE`, `CURRENT`,
`LATEST`, and `COMPOSITION` columns show which XRs have a newer Composition
revision. A collapsed XR with upgradable XRs beneath it shows `N ↑`, coloured like `Available ↑`, in
`UPGRADE` (`99+` above 99). `N` counts the XR itself when it has an upgrade of its own.

xpdelve reads the overview through API discovery and refreshes it every 30
seconds. Each refresh lists the XR types in the [scope](#overview-scope) and the
managed kinds those XRs reference. Secrets are listed by metadata only. `r`
refreshes now, `P` pauses automatic refresh, and `--no-watch` turns it off. A kind
you cannot list is skipped, a marker on the Resources row counts it, and
`:skipped` lists the reasons. `:ctx` switches the kube context, and `:scope`
changes the scope while xpdelve runs.

Enter shows a resource's problem details. `t` on an XR opens its trace, which
needs the Crossplane CLI, and Esc returns to the overview once marks and filters
are clear. `Space` marks, `a` marks every visible XR with an upgrade, `u` reviews
upgrades, `p` pauses or unpauses, and `f` requests a reconcile. `p` and `f` ask
first when marked resources are hidden by a filter or a collapsed row. Upgrades
use the same guarded patch as the trace's upgrade view. Delete, finalizer
removal, edit, and `:upgrade` work only in a trace. See
[docs/keys.md](docs/keys.md#overview) for the full guide.

#### Overview scope

By default the overview shows every API group. Limit it with `--scope`, which you
can repeat, or with the configuration file:

```toml
[overview]
scope = ["apples.example.org", "oranges.example.org"]
```

Each entry matches the group and all of its subgroups, so `example.org` also
covers `bananas.example.org` but not `notexample.org`. `*` means no limit. The flag
replaces the configured list, and it is an error with a resource or a utility
command. Only the XR types in scope, and the nested XR types they reference, are
fetched, so a narrow scope also makes each refresh cheaper. Nested XRs from other
groups still appear under an included root. An XR in scope that sits under an XR
outside the scope shows that parent chain above it as dimmed `(context)` rows. They
are read-only: not counted, marked, upgraded, or traced, and nothing beneath them
except the in-scope branch is shown. See
[overview configuration](docs/configuration.md#overview).

### Trace header

The trace header shows the root resource, its namespace as `ns:NAME` (`ns:<cluster>`
for a cluster-scoped root), and `[read-only]` when mutations are disabled. The
namespace comes from the trace result; before the first trace completes it is
the `--namespace` value, if given. On narrow terminals the namespace is dropped
first.

### Sofka Integration

`xpdelve` can be launched for the selected Kubernetes resource from
[`sofka`](https://github.com/nklmilojevic/sofka). Ensure `xpdelve` is available
on your `PATH`, then add this plugin to your Sofka configuration file:

```toml
[[plugins]]
key = "ctrl-t"
palette = "xpdelve"
name = "Crossplane Delve"
command = "xpdelve"
args = ["-n", "$NAMESPACE", "--context", "$CONTEXT", "$RESOURCE.$GROUP/$NAME"]
mutating = false
output = "terminal"
timeout = "10s"
```

Select a Crossplane resource in Sofka and press `ctrl-t` to open its resource trace
in `xpdelve`. Sofka supplies the selected resource's namespace, kubeconfig
context, resource, API group, and name through the variables in `args`.

## Keys

This is the quick reference. See [docs/keys.md](docs/keys.md) for the full keybinding guide.
The overview and the trace share most keys. Where a key differs, the table says which screen it applies to. Press `?` in xpdelve to see only the keys that work on the current screen, or see [keys by screen](docs/keys.md#keys-by-screen).

### Move and expand

| Key | Action |
| --- | --- |
| `j`/`k` or `Up`/`Down` | Move through resources |
| `g`/`G`, `Home`/`End` | Select the first or last resource |
| `Right` | Expand or select the first child |
| `Left` | Collapse or select the parent |
| `[`/`]` | Collapse or expand the tree. In a trace `[` collapses below the root and `]` expands everything. In the overview they step through four levels (kinds, roots, nested XRs, everything), see [docs/keys.md](docs/keys.md#expansion-levels) |
| Mouse wheel | Move through the tree, or scroll text views and help (three rows per wheel event) |

### Columns

| Key | Action |
| --- | --- |
| `h`/`l`, Shift+Left/Right | Scroll middle columns while resource names and status stay pinned (thumbwheel or Shift+wheel also works over the tree) |
| `L` (Shift+L) | Show or hide the logical name column (`crossplane.io/composition-resource-name`); config `ui.show_logical_name = true` |
| `X` (Shift+X) | Show or hide the external name column (`crossplane.io/external-name`); config `ui.show_external_name = true` |
| `M` (Shift+M) | Show or hide the management policies column (`spec.managementPolicies`, `*` for the default); config `ui.show_management_policies = true` |

All three optional columns are hidden by default.

### Find and filter

| Key | Action |
| --- | --- |
| `:` | Choose a resource kind (command palette) |
| `/` | Filter the tree (applies and highlights as you type; `Esc` restores the previous value) |
| `Ctrl+F` | Find in the tree (applies and highlights as you type; `Esc` restores the previous value) |
| `n`/`N` | Next or previous match |
| `H` (Shift+H) | Cycle the health filter: all, unhealthy, healthy (same as `:health`); overview and trace |
| `v` | Overview and trace upgrade view: show only resources with an upgrade available, plus their ancestors (toggle) |
| `Esc` | Clear marks, then filters (including `v`); in a trace opened from the overview, then return to the overview |

### View

| Key | Action |
| --- | --- |
| `Enter` | Show resource problem details when available, including the full status of a deleting resource |
| `t` | Overview: open the trace of the highlighted XR (not on headers or managed resources) |
| `d` | Describe the resource |
| `y` | Show live YAML |
| `s` | Show status |
| `E` | Show events |
| `i`, `I` | Open the read-only inspector for the selected composite or claim, on its Composition or XRD tab (`Tab`/`Shift+Tab` switch tabs, `d` diffs the pinned revision against the latest on the Composition tab, works with `--readonly`; see [docs/keys.md](docs/keys.md#inspector)) |
| `c` | Copy the canonical resource identifier using OSC 52 |

### Mark and change

These actions apply to the highlighted resource, or to all marked resources. Write actions are hidden with `--readonly`.

| Key | Action |
| --- | --- |
| `Space` | Mark or unmark the highlighted resource (`Esc` clears marks) |
| `a` | Overview and trace upgrade view: mark every visible resource that has an upgrade |
| `u` | Overview and trace upgrade view: review revision upgrades for the marked or highlighted resources (the upgrade view also accepts `Enter`) |
| `p` | Pause or unpause Crossplane resources (mixed selections ask which direction) |
| `f` | Request an immediate reconcile by setting `crossplane.io/reconcile-requested-at` to the current time |
| `ctrl+d` | Trace only: delete with a propagation-policy confirmation |
| `ctrl+x` | Trace only: remove chosen finalizers after a per-resource review (nothing is preselected) |
| `e` | Trace only: run `kubectl edit` |

### Palette commands

Type these after `:`. Details are in [Command palette, filtering, and exclusion](#command-palette-filtering-and-exclusion).

| Command | Action |
| --- | --- |
| `:upgrade` | Trace only: open the revision upgrade view (`Space`/`a` mark, `Enter` review, `u` or `Enter` review, `v` filter, `Esc` back; see [docs/keys.md](docs/keys.md#revision-upgrade-view)) |
| `:composition` | Open the inspector on the Composition tab |
| `:xrd` | Open the inspector on the XRD tab |
| `:clear` | Clear the selected kind filter |
| `:exclude` | Hide resource kinds from the tree for the current session |
| `:health` | Filter resources by health status |
| `:upgradable` | Overview: toggle the upgrades-available-only filter (same as `v`) |
| `:ctx` | Overview: switch to another kubeconfig context (type to filter, `Enter` to switch) |
| `:scope` | Overview: choose which API groups (and their subgroups) the overview shows (type to filter, `Space` toggles, `Enter` applies) |
| `:skipped` | Overview: list the kinds the last load skipped, showed stale, or could not read |
| `:skin` | Open the theme picker |
| `:reload` | Reload the active configuration file |
| `:quit` | Close xpdelve |

### Session

| Key | Action |
| --- | --- |
| `r` | Refresh |
| `P` | Pause automatic refresh of the current screen |
| `?` | Show help |
| `q` | Quit |

### Footer hints

The footer's left side never changes as the selection moves. It drops the least important hints on narrow terminals, so `?` always lists every key. Three fixed slots (`Enter:details`, `i/I:inspect`, `h/l:scroll`) follow the left-hand hints after a dim `│`. They are dimmed when they do not apply to the selected row or tree, and are omitted on terminals narrower than 92 columns. Write actions are hidden with `--readonly`. See [docs/keys.md](docs/keys.md#footer-hints) for details.

### Extra tree columns

Configure extra columns for any resource kind/API group in the configuration
file (`$XDG_CONFIG_HOME/xpdelve/config.toml`, default
`~/.config/xpdelve/config.toml`):

```toml
[[extra_columns."Bucket.s3.aws.upbound.io"]]
name = "REGION"
path = "/spec/forProvider/region"
```

Definitions apply to all matching resources. The main tree shows the union of
configured columns for visible kinds, immediately before STATUS; unrelated rows
show `-`. Paths use JSON Pointer syntax, and an optional `width` fixes a column's
width. See [extra-column configuration](docs/configuration.md#extra-columns)
for matching, shared headers, and display rules.

### Command palette, filtering, and exclusion

Press `:`—shown as `::command` in the main-view legend—to open the command
palette. It lists the unique resource kinds in the current trace or overview. Type to
fuzzy-filter the list, use Up/Down to select a kind, and press Enter to show only
resources of that exact kind. Non-matching resources and ancestors are hidden,
and the kind selection remains active across trace refreshes. Duplicate kind
names from different API groups appear as separate `Kind.group` entries and are
filtered independently.

To restore the full tree, open the palette, type `clear`, and select the
`:clear` entry. `:clear` removes only the selected kind, so an independent
`/` text filter remains active. Esc closes an open palette without changing the
selection; Esc from the main view clears the kind, text, and find filters
together without changing excluded kinds.

Enter `:exclude` to hide resource kinds from the tree for the current session.
The picker distinguishes kinds by API group and lists `Usage` kinds first.
Checked entries are hidden, along with their complete subtrees. Use Space to
toggle an entry, `a` to show all, `x` to hide all, or `o` to show only the
highlighted kind, then press Enter to apply. Exclusions remain active across
trace refreshes but are not written to configuration.

Enter `:skin` to open the theme picker. Moving the selection with Up/Down
previews each built-in theme live. Enter keeps the highlighted theme and saves it
as `skin.name` in the active configuration file (normally
`$XDG_CONFIG_HOME/xpdelve/config.toml`, or `~/.config/xpdelve/config.toml`); Esc restores the previous theme and writes
nothing.

Enter `:quit` to close xpdelve from the command palette.

Enter `:reload` to reload the active configuration file without restarting.
Command-line overrides and session filters, selection, and pause state are
preserved. Invalid configuration leaves the current settings unchanged.

Enter `:health` to filter resources by health status. Choose `All` to show every
resource, `Unhealthy` to show only resources requiring attention (including
warning and unknown states), or `Healthy` to show only resources without problems.
Matching resources retain their ancestor paths for tree context. The health filter
combines with text and kind filters and remains active across trace refreshes.
Press `H` (Shift+H) to cycle the same filter without the picker. On the overview,
the Health row of the summary panel then adds `showing Unhealthy` or
`showing Healthy`. Press Esc from the main view to clear the health filter along with kind, text,
and find filters.

See [the full keybinding and filtering guide](docs/keys.md) for palette controls
and the distinction between kind filtering, text filtering, and find.

## Deletion and trace recovery

Delete confirmation defaults to foreground propagation. Press `c` in the
confirmation to cycle through foreground, background, and orphan behavior.

If the root resource can no longer be found, xpdelve clears the stale trace and
stops automatic polling. Press `r` to retry manually; successful recovery
restores the tree and normal refresh behavior.

## Mouse Support

On the main resource table, click a row to select it, double-click to open its
live YAML, or drag across displayed text to highlight and copy it on release.
Right-click a row for YAML, Edit, Status, Events, and Describe actions (plus Composition and XRD on composites and claims). Describe,
live YAML, Events, Error, and SmallError views offer the same drag-to-copy behavior;
visual soft wraps are not included as newlines.
Hold a text-view drag at the top or bottom edge to scroll and extend the
selection beyond the visible screen. The mouse wheel also preserves an active drag.
Describe, YAML, and Events use the full terminal and wrap long lines. Content
views support `/` search (with `n`/`N` for the next and previous match, shown as
`[current/total]` in the title), `c` to copy the whole document, and vertical
scrolling. In YAML, `w` toggles wrapping;
`h`/`l` or Left/Right scroll unwrapped YAML horizontally.

## Themes

xpdelve supports the same built-in theme catalog as Sofka. Omit `skin.name` to
select Catppuccin Latte or Mocha based on the detected terminal background; if
detection fails, xpdelve defaults to Mocha. You can also configure a named theme
and optional swatch overrides, or select and persist a theme interactively with
`:skin`.

See [`docs/configuration.md`](docs/configuration.md#themes) for available themes
and configuration options.

## Safety

Native mutations re-fetch the selected object and verify its UID. Deletes also
use UID and resource-version server preconditions; patches test UID and
resourceVersion atomically. Untrusted cluster text is sanitized before terminal
rendering. Secret values are displayed as returned by the API; Kubernetes RBAC
is the access boundary. Use `--readonly` to disable mutations.
Overview discovery and listing only read, and Secrets are listed by metadata only,
so their values are never bulk fetched. Header rows in the overview tree are never
a mutation target.

xpdelve makes one outbound request, to the GitHub releases API, at most once a
day to look for a newer release; it sends no cluster data. Disable it with
`--no-update-check` or `update_check = false`. The cache is the only file
written besides the configuration; see
[`docs/configuration.md`](docs/configuration.md#update-check).

## Development

```console
task build
task test
task lint
task check
task run -- ObjectStorage/example
```

Task is the supported contributor interface. Cargo remains the underlying Rust
build system and can also be used directly.

To prepare a release from a clean `main` branch, provide its version without a
`v` prefix:

```console
task release VERSION=0.1.1
```

The task updates Cargo's package version and lockfile, runs the local CI gate,
then creates a release commit and annotated tag. It prints the command for
pushing the commit and tag; it does not push them automatically.

## License

Licensed under Apache License, Version 2.0. See `LICENSE` and `NOTICE`.
