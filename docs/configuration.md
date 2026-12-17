# Configuration

By default, `xpdelve` reads `$XDG_CONFIG_HOME/xpdelve/config.toml`, or
`~/.config/xpdelve/config.toml` when `XDG_CONFIG_HOME` is unset or empty. Use `--config PATH`
to select another file. Command-line arguments override configuration, which
overrides built-in defaults. Unknown fields and invalid or unsupported schema
versions are errors.

Use `:reload` in the command palette to reload the active configuration file.
Command-line arguments still take precedence. UI settings, themes, extra columns,
and the automatic refresh interval update immediately; trace settings apply to
the next trace run (press `r` to refresh now). Session filters, selection, and
pause state are preserved. If the file is missing or invalid, a small error modal
is shown and the current configuration remains active. Use Up/Down or `j`/`k` to
scroll the error and Esc or `q` to close it.

```toml
schema_version = 1
read_only = false
update_check = true

[trace]
program = "crossplane"
args = ["resource", "trace", "-o", "json"]
resource_args = ["{resource}"]
context_args = ["--context", "{context}"]
namespace_args = ["--namespace", "{namespace}"]
interval_seconds = 5
# timeout_seconds = 60
stdout_limit_bytes = 268435456
stderr_limit_bytes = 1048576
retry_backoff_max_seconds = 60

[overview]
# Limit the overview to these API groups and their subgroups. Empty shows every group.
scope = []

[ui]
color = "auto"
ascii = false
short = false
show_logical_name = false
show_external_name = false
show_management_policies = false

[skin]
# Omit name to detect a light/dark terminal and select Latte/Mocha.
name = "catppuccin-mocha"
# Paint the theme's background on the main screen and full-screen views
# (YAML, Describe, Events). Off by default so transparent terminals keep theirs.
# background = true

[skin.colors]
# Optional six-digit RGB overrides, with or without '#'.
# lavender = "#b4befe"
# red = "#f38ba8"
```

## Settings

| Setting | Purpose |
| --- | --- |
| `schema_version` | Configuration schema; currently must be `1` |
| `read_only` | Disable mutating actions when `true` |
| `update_check` | Check GitHub once a day for a newer release when `true` (the default). See [Update check](#update-check) |
| `trace.program` | Trace executable; defaults to `crossplane` |
| `trace.args` | Arguments placed immediately after the trace executable |
| `trace.resource_args` | Arguments containing exactly one standalone `{resource}` placeholder |
| `trace.context_args` | Arguments appended when `--context` is set; a non-empty list must contain exactly one standalone `{context}` placeholder |
| `trace.namespace_args` | Arguments appended when `--namespace` is set; a non-empty list must contain exactly one standalone `{namespace}` placeholder |
| `trace.interval_seconds` | Automatic refresh interval; must be at least one second |
| `trace.timeout_seconds` | Optional timeout for each trace process; omit it for no timeout |
| `trace.stdout_limit_bytes` | Maximum captured trace stdout size |
| `trace.stderr_limit_bytes` | Maximum captured trace stderr size |
| `trace.retry_backoff_max_seconds` | Maximum delay between retries after repeated failures |
| `overview.scope` | API groups, and their subgroups, whose root resources the overview shows; empty (the default) or `["*"]` shows every group. `--scope` replaces it. Read at startup; `:reload` does not re-read it. See [Overview](#overview) |
| `ui.color` | Color policy: `auto`, `always`, or `never` |
| `ui.ascii` | Use ASCII rather than Unicode tree lines when `true` |
| `ui.short` | Hide condition transition-time columns when `true` |
| `ui.show_logical_name` | Show the logical name column when `true`; hidden by default (`false`) |
| `ui.show_external_name` | Show the external name column when `true`; hidden by default (`false`) |
| `ui.show_management_policies` | Show the management policies column (`spec.managementPolicies`) when `true`; hidden by default (`false`). Toggle with `M` |
| `skin.name` | Built-in theme name; omit it for terminal-background detection |
| `skin.background` | Paint the theme's background on the main screen and full-screen views when `true`; default `false` keeps the terminal background. Popups are always painted |
| `skin.colors` | Optional per-swatch RGB overrides |
| `extra_columns` | Additional main-tree columns keyed by exact resource kind and API group |

Placeholders must be separate array entries, as shown in the example; embedded
forms such as `"--context={context}"` are invalid. Set `context_args` or
`namespace_args` to an empty array if a custom trace command does not accept the
corresponding option.

Automatic refresh begins enabled unless `--no-watch` is supplied. Pausing or
resuming it with `P` is session-only and is not stored in configuration.

`ui.show_logical_name` and `ui.show_external_name` set the initial visibility of
the `LOGICAL NAME` and `EXTERNAL NAME` columns. These display the
`crossplane.io/composition-resource-name` and `crossplane.io/external-name`
annotations on any resource kind, or `-` when absent or not a string. Both
settings default to `false` when omitted, including when the entire `[ui]`
section is absent; set either to `true` to show that column at startup.
Press `L` (Shift+L) or `X` (Shift+X) to toggle the corresponding column for the
current session without changing the config file. Trace refreshes retain the
toggles. Changing a setting and running `:reload` applies its new value
immediately; reloading an unchanged value preserves that column's session toggle.

## Overview

`[overview] scope` limits which composite resources the
[overview](keys.md#overview) shows as roots. It has no effect on a trace
opened with `xpdelve Kind/name`.

```toml
[overview]
scope = ["databricks.azure.dai.nn.nl", "example.org"]
```

Every entry is an API group and also matches all of its subgroups, on a dot
boundary. `databricks.azure.dai.nn.nl` matches itself, `allan.databricks.azure.dai.nn.nl`,
and `x.y.databricks.azure.dai.nn.nl`, but not `notdatabricks.azure.dai.nn.nl`. Matching
ignores case, and xpdelve stores entries in lowercase. Several entries combine: a group
is in scope when any entry matches.

A single `*` means no limit. An empty list does too. xpdelve rejects an empty entry,
an entry containing whitespace or `/`, an entry such as `*.example.org` (entries
already match subgroups, so drop the `*.`), any other use of `*`, and `*` combined
with other entries. It checks entries when it loads the configuration, so a mistake
fails at startup, and the error says where the value came from, for example
`invalid --scope: entry "*.x" already matches subgroups; drop the "*."` or
`invalid [overview] scope in <path>: ...`.

The `--scope API-GROUP` flag takes a group or a comma separated list, and you can
repeat it. When you pass the flag at all, its list replaces `scope` from the file,
and `--scope '*'` or `--scope=` clears a configured scope. The flag is an error with
a resource or with `version`, `info`, or `completion`.

The overview reads its scope once at startup. `:reload` does not re-read it, so
restart xpdelve after you edit `scope`.

The scope limits what each load fetches: only the XR types of the covered groups are
listed, plus the XR types that those XRs reference, so a nested XR from another group still
appears under an included root. An in-scope XR whose parent is outside the scope shows the
parent chain above it, up to 8 levels, as dimmed rows marked `(context)`. xpdelve reads
each parent by name through the controller `ownerReference` of the XR below it, with one
request per distinct parent per refresh, and shows it only when the UID matches and the
parent lists the child in `resourceRefs`. A parent that cannot be read stays out, its child
remains a root, and `:skipped` lists the reason. Context rows are read-only and show only the
in-scope branch: their other children and managed resources are not fetched. They are not
counted, marked, upgraded, deleted, or opened as a trace. The summary panel's Resources row
shows `N of M XRs`, where M counts the XRs that were fetched, without the context parents.

## Extra columns

Add columns to the existing main resource tree, in the trace and in the overview, with `[[extra_columns."Kind.group"]]`.
These definitions do not create new views or replace built-in columns. Every
extra column appears immediately before STATUS, including with `--short` and in
package traces.

```toml
[[extra_columns."Bucket.s3.aws.upbound.io"]]
name = "REGION"
path = "/spec/forProvider/region"
width = 14

[[extra_columns.Secret]]
name = "OWNER"
path = "/metadata/annotations/example.com~1owner"
```

Keys match the object's exact, case-sensitive **kind and API group**, not its
plural resource name or the CLI argument. Use a bare kind such as `Secret` for
the core API group. A definition applies to every matching resource, regardless
of API version, name, or namespace. Wildcards and per-instance overrides are not
supported.

### Fields and display

- `name` is the column header. Headers are trimmed and displayed in uppercase;
  comparison is case-insensitive.
- `path` is a non-empty JSON Pointer (RFC 6901) into the resource's trace JSON,
  such as `/status/atProvider/location` or `/spec/ports/0/port`. Escape `/` in a field
  name as `~1`, and `~` as `~0`. Dot notation and JSONPath expressions are not
  supported.
- `width` is optional. Omit it to size the column from its header and currently
  visible values. Set it to a display-cell width from 1 to 65535 for fixed-width
  truncation. Columns remain reachable through horizontal scrolling while
  OBJECT stays pinned on the left and STATUS stays pinned on the right.

Strings, numbers, and booleans render as text. Missing fields, nulls, objects,
and arrays show `-`; select individual fields or array elements to display them.
Terminal control sequences are made inert and newlines/tabs are flattened to
spaces. Values are shown unredacted, including Secret `data` and `stringData`;
choose paths accordingly.

Values come from the current trace snapshot and update on trace refresh, without
additional Kubernetes requests. Use `:reload` after editing configuration.
Extra values are not included in text filtering or find navigation.

### Mixed-resource trees

The table shows the union of extra columns configured for kinds in the currently
visible tree. Kind/text/health filtering, exclusions, and collapse can change
this union; vertical scrolling does not. A row without a matching definition
for a column shows `-`.

Resource keys are processed in lexical order, then columns in declaration order.
Headers shared across kinds produce a single column at their first occurrence;
each kind may use a different path. If any matching definition supplies a fixed
width for a shared header, the largest supplied width wins. Otherwise the shared
column is sized automatically.

Invalid resource keys, empty/control-character headers, collisions with built-in
headers, duplicate headers within a kind, malformed pointers, invalid widths,
and unknown fields are configuration errors. Existing configuration files need
no changes, and `schema_version` remains `1`.

## Themes

`skin.name` accepts:

- `catppuccin-mocha`, `catppuccin-latte`, `catppuccin-frappe`, `catppuccin-macchiato`
- `gruvbox-dark`, `gruvbox-light`
- `nord`, `dracula`
- `solarized-dark`, `solarized-light`
- `tokyo-night`, `one-dark`
- `rose-pine`, `rose-pine-dawn`
- `monokai`
- `flexoki-dark`, `flexoki-light`

If `skin.name` is omitted, xpdelve performs a best-effort terminal background
query before entering the alternate screen. Light terminals select Catppuccin
Latte; dark or undetectable terminals select Catppuccin Mocha.

The same query also gives xpdelve the terminal's background colour, which the
tinted rows of the [revision diff](keys.md#revision-diff) blend into while
`skin.background` is `false`. That keeps the tints dark on a dark terminal even
under a light skin, and the reverse. The query also runs when `skin.name` is set. It
is asked once at startup and waits at most 250 ms, and skin previews and `:reload`
reuse the answer, so restart xpdelve after switching the terminal between light
and dark. If the terminal does not answer, or `skin.background = true`, the tints
blend into the skin's own base colour instead.

The same themes can be selected interactively with `:skin`. Choosing a theme
applies it immediately and writes its name to `skin.name` in the active
configuration file. The default is `$XDG_CONFIG_HOME/xpdelve/config.toml` or
`~/.config/xpdelve/config.toml`; when
`--config` is used, that file is updated instead. Existing settings, comments,
and `skin.colors` overrides are retained.

By default xpdelve leaves the terminal background alone, which suits transparent
terminals; light themes such as `solarized-light` then only recolor the text.
Set `skin.background = true` to paint the theme's own background on the main
screen and the YAML, Describe, and Events views. Popups (help, command palette,
confirmations) are always painted.

`skin.colors` can override these palette swatches: `rosewater`, `flamingo`,
`pink`, `mauve`, `red`, `maroon`, `peach`, `yellow`, `green`, `teal`, `sky`,
`sapphire`, `blue`, `lavender`, `text`, `subtext1`, `subtext0`, `overlay1`,
`overlay0`, `surface2`, `surface1`, `surface0`, `base`, `mantle`, and `crust`.
Unknown theme names or swatches and malformed colors are configuration errors.

`ui.color` controls whether the resolved palette is emitted. `auto` respects
`NO_COLOR`, `always` overrides it, and `never` uses monochrome styles. Themes do
not paint the terminal background.

## Update check

Unless `update_check = false` (or `--no-update-check` is passed), xpdelve asks
the GitHub releases API for the latest release in the background at startup,
and shows `vX.Y.Z available` in the header when it is newer than the running
build. A stable build only hears about stable releases. A prerelease build
(`1.0.0-rc5`) also hears about newer prereleases, and still hears about a stable
release that supersedes it. The check never downloads or installs anything. The
setting is read at startup; `:reload` does not start or stop the check.

The result is cached in `$XDG_STATE_HOME/xpdelve/update-check.toml`, or
`~/.local/state/xpdelve/update-check.toml` when `XDG_STATE_HOME` is unset or
empty. At most one request is made per 24 hours, including after a failed
attempt, and a failure is silent. The cached release is shown even when the check
is disabled. If neither `XDG_STATE_HOME` nor `HOME` is set, the path is relative to
the working directory, like the configuration path. `xpdelve info` prints the
state directory and the latest known release.

### Installing an update

`xpdelve self-update` fetches the latest release straight from GitHub (ignoring the
24-hour cache, and even with `update_check = false`) and replaces the running binary
with it. `--check` only reports, and `--to VERSION` installs that version, older or
newer. Inside the app, `:self-update` asks for confirmation and does the same for
the release the header shows; it is offered only while a newer release is known.
Restart xpdelve afterwards to run the new version.

The release archive for your OS and architecture and its `.sha256` file come from the
project's GitHub release over HTTPS. The checksum must match before anything is
unpacked, and the new binary is written next to the old one and renamed over it, so a
failure leaves the old binary in place. Redirects are followed only to GitHub hosts.
A binary under a Homebrew `Cellar`, the Nix store, `/usr/bin`, or a cargo `target`
directory is refused with the right way to update it. The directory must be writable
by you. `--readonly` guards cluster changes and does not apply.
