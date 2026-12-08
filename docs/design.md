# xpdelve design

## Purpose

`xpdelve` is an opinionated successor to `xpdig`. It preserves Crossplane trace
semantics and familiar workflows while adopting a responsive, asynchronous
Rust architecture and polished modal terminal UI inspired by Sofka.

The application is writable by default and provides `--readonly`. Linux and
macOS on amd64 and arm64 are the initial supported targets.

## Invocation

The canonical invocation is `xpdelve Kind/name`. `xpdelve Kind name` and
`xpdelve Kind.Group/name` are also accepted. There is no `trace` subcommand and
no static stdin or file mode. Reserved commands are `version`, `info`, and
`completion`.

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

## Domain model

The typed trace envelope contains a generic Kubernetes JSON object, optional
trace error, and recursive children. UI identity is
`group/kind/namespace/name`; UID is revision and safety metadata. Unknown object
fields remain available for YAML, describe, and future Crossplane
versions.

Projection is depth-first and preserves hierarchy. Selection and expansion are
reconciled by identity across snapshots. UID changes indicate recreation.
Only the current successful snapshot remains in memory.

Ordinary resource health preserves xpdig's Ready/Synced priority and its
Crossplane v2 missing-condition exception. Package and package-revision roots
retain their Installed/Healthy, image/version, and desired-state semantics.

## UI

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

Problem statuses use fixed labels (`Deleted`, `Forbidden`, `Unauthorized`, `Error`, `Creating`, `Unready`,
`Unknown`, or `Warning`), with `Deleting` retaining precedence. `Deleted` uses
structured NotFound/404 trace errors; `Forbidden` and `Unauthorized` use structured 403/401
trace errors, map to warning health, and add a readable access summary to the details; `Creating` uses the reason on a false
readiness/health condition, without masking reconciliation/installation failures.
Successful status text and health colors are unchanged. Diagnostic text is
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
the selection changes. With an active filter summary on the left, the slots start
after the summary, or at the start of the reserved region when the summary is
longer. Inapplicable slots are dimmed, and narrow terminals drop the region. The `?` help lists every key regardless.

## Kubernetes operations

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

Secret values are shown as returned by the API; Kubernetes RBAC is the access
boundary. `managedFields` is omitted from YAML views. Text from Kubernetes and
external commands is sanitized before terminal rendering.
The application currently has no persistent logging, telemetry, crash upload,
or automatic update checks.

## Configuration and build

Configuration is `$XDG_CONFIG_HOME/xpdelve/config.toml` (default
`~/.config/xpdelve/config.toml`), schema version 1, with precedence
`CLI > config > defaults`. Runtime UI state is not persisted. The only other
file xpdelve writes is the daily release-check cache,
`$XDG_STATE_HOME/xpdelve/update-check.toml` (default
`~/.local/state/xpdelve/`). The check runs in a spawned task, never on the
input or render path, and its result only feeds the header.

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
