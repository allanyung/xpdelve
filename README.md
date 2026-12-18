# xpdelve

A responsive terminal explorer for Crossplane. See every composite and managed
resource on a cluster, spot Composition revision drift, upgrade or pause resources
in bulk, and open any composite as a live resource trace.

![xpdelve demo](docs/assets/xpdelve.gif)

## Features

- **Overview.** Every composite resource (XR) and the managed resources beneath it
  in one tree, with health and revision drift. It reads the Kubernetes API and
  needs no Crossplane CLI.
- **Trace.** Opens any XR as an interactive tree from `crossplane resource trace -o json`.
  The current tree stays usable while refresh runs in the background.
- **Bulk actions.** Upgrade Composition revisions, pause or unpause, and request a
  reconcile, delete, finalizer removal, and `kubectl edit`.
- **Inspection.** Live YAML, status, events, `kubectl describe`, and a read-only
  Composition and XRD inspector with a revision diff.
- **Navigation.** Find, filter by text, kind, health, or upgrade availability, switch
  kube contexts and API-group scopes without leaving the terminal.
- **Safety.** Every mutation checks UID and resourceVersion. `--readonly` disables
  them all, and cluster text is sanitized before it reaches the terminal. See
  [Safety](docs/safety.md).

## Installation

| Method | How |
| --- | --- |
| Install script | `curl -fsSL https://raw.githubusercontent.com/allanyung/xpdelve/main/install.sh \| sh` |
| Manual download | Extract a [release](https://github.com/allanyung/xpdelve/releases) archive and put `xpdelve` on your `PATH` |
| From source | `task build` (see [Development](#development)) |

The install script puts the latest release in `~/.local/bin/xpdelve` and removes
the Gatekeeper quarantine attribute on macOS.

To install the newest release including prereleases, set `XPDELVE_PRERELEASE=1`:

```console
curl -fsSL https://raw.githubusercontent.com/allanyung/xpdelve/main/install.sh | XPDELVE_PRERELEASE=1 sh
```

To pin a version, set `XPDELVE_VERSION` (for example `1.0.0-rc1`).

<details>
<summary>Manual installation details</summary>

Release archives are named `xpdelve_VERSION_OS_ARCH.tar.gz`:

| OS | x86_64 | arm64 |
| --- | --- | --- |
| Linux | `Linux_x86_64` | `Linux_arm64` |
| macOS | `Darwin_x86_64` | `Darwin_arm64` |

```console
tar -xzf xpdelve_VERSION_Linux_x86_64.tar.gz
install -m 0755 xpdelve ~/.local/bin/xpdelve
```

Linux archives use the GNU ABI and are built on Ubuntu 22.04. Windows and musl
builds are not provided. macOS binaries are unsigned and not notarized, so
Gatekeeper may block them. Remove the quarantine attribute after extracting:

```console
xattr -d com.apple.quarantine ~/.local/bin/xpdelve
```

</details>

### Prerequisites

| Need | Used for | Required |
| --- | --- | --- |
| Linux or macOS | Running xpdelve | Yes |
| Kubeconfig access to a cluster | Everything | Yes |
| Crossplane CLI that provides `crossplane resource trace -o json` | Opening a trace (the overview works without it) | For traces |
| `kubectl` | Describe and Edit | Optional |
| Rust 1.98.1, a C compiler and linker, CMake | Building from source | Source builds only |
| [go-task](https://taskfile.dev/) | The contributor workflow | Recommended for source builds |

## Usage

```console
xpdelve                                          # overview of every composite resource
xpdelve --context development                    # overview of another context
xpdelve --scope example.org                      # overview limited to an API group
xpdelve ObjectStorage/example                    # trace one resource
xpdelve --namespace default ObjectStorage example
xpdelve --context development ObjectStorage/example
```

Bare `xpdelve` opens the overview. `Kind/name` opens that resource's trace. Both
need stdin and stdout to be terminals. Without a terminal, `xpdelve` prints help.

### Common options

| Option | Purpose |
| --- | --- |
| `--config PATH` | Read configuration from a different file |
| `--context NAME` | Use a specific Kubernetes context |
| `--kubeconfig PATH` | Use a specific kubeconfig for trace and Kubernetes operations |
| `-n`, `--namespace NAME` | Trace a resource in a specific namespace |
| `--scope API-GROUP` | Limit the overview to these API groups and their subgroups. Repeat it or separate groups with commas (`*` means no limit) |
| `--readonly` | Disable mutating actions |
| `--short` | Hide condition transition-time columns |
| `--no-watch` | Start with automatic refresh disabled |
| `--trace-interval SECONDS` | Set the trace refresh interval (whole seconds, at least 1) |
| `--cmd COMMAND` | Override the trace command prefix without invoking a shell |
| `--no-update-check` | Do not check GitHub for a newer release |

`xpdelve self-update` replaces the binary with the latest release (`--check` only
reports, `--to VERSION` picks a version).

Run `xpdelve --help` for the full reference. Generate shell completions with
`xpdelve completion SHELL`.

## Overview

The overview lists XRs as a tree. Each XR has the managed resources it composes
beneath it. XRs that no other XR references are roots, grouped under a header row
per kind. Kind headers start open and roots start collapsed, so the first screen
lists the roots. `]` opens deeper levels and `[` closes them.

| You see | Meaning |
| --- | --- |
| Summary panel | Scope, counts, available upgrades, health, and paused XRs (a trace shows counts, health, and the selected row) |
| `UPGRADE`, `CURRENT`, `LATEST`, `COMPOSITION` | Which XRs run an older Composition revision |
| `N ↑` on a collapsed XR | `N` upgradable XRs beneath it (`99+` above 99) |
| Warning marker on the Resources row | Kinds that could not be listed. `:skipped` lists the reasons |
| Top line `ctx:NAME` | The kube context. `:ctx` switches it |

The overview refreshes every 30 seconds and keeps the previous snapshot if a load
fails. `r` refreshes now, `P` pauses automatic refresh, and `--no-watch` turns it
off. Secrets are listed by metadata only.

| Key | Action |
| --- | --- |
| `Enter` | Show problem details |
| `t` | Open the trace of the highlighted XR (needs the Crossplane CLI). `Esc` returns |
| `Space`, `a` | Mark the highlighted resource, or every visible XR with an upgrade |
| `u` | Review and apply revision upgrades |
| `p`, `f` | Pause or unpause, request a reconcile |

`:upgrade` works only in a trace. See the
[overview guide](docs/keys.md#overview) for the details.

### Overview scope

By default the overview shows every API group. Limit it with `--scope`, or in the
configuration file:

```toml
[overview]
scope = ["apples.example.org", "oranges.example.org"]
```

Each entry matches the group and its subgroups, so `example.org` also covers
`bananas.example.org` but not `notexample.org`. A narrow scope also makes each
refresh cheaper. The scope is read once at startup and can be changed while
running with `:scope`. See [overview configuration](docs/configuration.md#overview)
for validation rules and how out-of-scope parents appear.

## Keys

Essentials only. The [keybinding guide](docs/keys.md) has the full reference,
including [keys by screen](docs/keys.md#keys-by-screen). Press `?` in xpdelve to see
the keys that work on the current screen.

| Key | Action |
| --- | --- |
| `j`/`k`, `g`/`G` | Move, jump to first or last |
| `Left`/`Right`, `[`/`]` | Collapse or expand one row, or the whole tree |
| `h`/`l` | Scroll the middle columns |
| `/`, `Ctrl+F`, `n`/`N` | Filter, find, next or previous match |
| `H` | Cycle the health filter |
| `:` | Open the command palette |
| `Enter` | Show problem details |
| `d`, `y`, `s`, `E` | Describe, live YAML, status, events |
| `i`, `I` | Inspect the Composition or the XRD |
| `Space`, `p`, `f` | Mark, pause or unpause, reconcile |
| `r`, `P` | Refresh now, pause automatic refresh |
| `?`, `q` | Help, quit |

Write actions are hidden with `--readonly`. `Ctrl+D` deletes the marked resources (or the
highlighted one) after a confirmation, and `e` runs `kubectl edit` on the highlighted
resource. `Ctrl+X` removes finalizers from the marked resources (or the highlighted one).

### Palette commands

Type these after `:`. Commands that do not apply to the current screen are not offered.

| Command | Action |
| --- | --- |
| `:health`, `:clear`, `:exclude` | Filter by health, clear the kind filter, hide kinds |
| `:composition`, `:xrd` | Open the inspector on that tab |
| `:upgrade` | Trace: open the revision upgrade view |
| `:upgradable` | Overview: show only resources with an upgrade |
| `:ctx`, `:scope`, `:skipped` | Overview: switch context, change scope, list skipped kinds |
| `:skin`, `:reload`, `:quit` | Pick a theme, reload configuration, quit |
| `:self-update` | Install the newer release (shown only when one is out) |

### Mouse

Click selects a row, double-click opens its live YAML, right-click opens an action
menu, and dragging across text copies it on release. See [Mouse](docs/keys.md#mouse).

## Configuration

Configuration is read from `$XDG_CONFIG_HOME/xpdelve/config.toml`, or
`~/.config/xpdelve/config.toml` when `XDG_CONFIG_HOME` is unset. Use `--config PATH`
to select another file. Precedence is CLI, then configuration file, then defaults.
See [`docs/configuration.md`](docs/configuration.md) for every setting.

### Extra tree columns

Add columns for any resource kind and API group:

```toml
[[extra_columns."Bucket.s3.aws.upbound.io"]]
name = "REGION"
path = "/spec/forProvider/region"
```

Paths use JSON Pointer syntax. Unrelated rows show `-`. See
[extra columns](docs/configuration.md#extra-columns) for matching and display rules.

### Themes

xpdelve supports the same built-in theme catalog as Sofka. Without `skin.name` it
picks Catppuccin Latte or Mocha from the detected terminal background, and falls
back to Mocha. Pick and save a theme with `:skin`. See
[themes](docs/configuration.md#themes).

## Sofka integration

`xpdelve` can be launched for the selected resource from
[`sofka`](https://github.com/nklmilojevic/sofka). Put `xpdelve` on your `PATH`,
then add this plugin to your Sofka configuration:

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

Select a Crossplane resource in Sofka and press `ctrl-t` to open its trace. Sofka
supplies the namespace, context, resource, API group, and name through `args`.

## Safety

- Mutations re-fetch the object and verify its UID. Deletes use UID and resourceVersion
  preconditions. Patches test both atomically.
- `--readonly` disables every mutation. Overview discovery and listing only read.
- Terminal text from the cluster is sanitized. Secret values are shown as the API
  returns them, so Kubernetes RBAC is the access boundary. The overview lists
  Secrets by metadata only.
- The only automatic outbound request is a once-a-day check of the GitHub releases
  API, with no cluster data. Disable it with `--no-update-check` or
  `update_check = false`. `xpdelve self-update` and `:self-update` download a
  release only when you ask.

See [`docs/safety.md`](docs/safety.md) for the full list of checks.

## Documentation

| Document | Contents |
| --- | --- |
| [`docs/keys.md`](docs/keys.md) | Every keybinding, the overview, filters, the inspector, mouse |
| [`docs/configuration.md`](docs/configuration.md) | Settings, scope, extra columns, themes, update check |
| [`docs/safety.md`](docs/safety.md) | Mutation checks, sensitive data, network and files |
| [`docs/design.md`](docs/design.md) | Architecture and rationale |
| [`docs/migration-from-xpdig.md`](docs/migration-from-xpdig.md) | Moving from xpdig |

## Development

```console
task build
task test
task lint
task check
task run -- ObjectStorage/example
```

Task is the supported contributor interface. Cargo remains the underlying build
system and can be used directly.

To prepare a release from a clean `main` branch, provide the version without a `v` prefix:

```console
task release VERSION=1.0.0
```

The task updates the package version and lockfile, runs the local CI gate, then
creates a release commit and annotated tag. It prints the command for pushing them
and does not push.

## Credits and license

xpdelve started as an opinionated Rust successor to
[`xpdig`](https://github.com/brunoluiz/xpdig), with an architecture influenced by
[`sofka`](https://github.com/nklmilojevic/sofka). Portions are adapted from both
under Apache-2.0. See [`NOTICE`](NOTICE) for detailed provenance.

Licensed under Apache License, Version 2.0. See `LICENSE` and `NOTICE`.
