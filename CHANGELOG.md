# Changelog

Notable changes since v0.12.0. The 1.0.0 release candidates are
folded into the 1.0.0 entry.

## 1.0.0 (unreleased)

### Highlights

- **Overview.** Running `xpdelve` on a terminal with no arguments now opens an
  overview of every composite resource (XR) on the cluster, with the managed
  resources listed beneath each XR. It reads the Kubernetes API directly and
  needs no Crossplane CLI. Opening a trace from it (`t`) still does.
- **Revision drift and bulk upgrades.** The overview shows which XRs run an older
  Composition revision, marks collapsed rows that have upgrades below them, and
  lets you mark resources and apply upgrades, pause or unpause, and request a
  reconcile in bulk.
- **Revision diff.** The Composition inspector can show a diff between revisions,
  with changed lines tinted and the changed words emphasized.

### Added

- Delete (`Ctrl+D`), finalizer removal (`Ctrl+X`) and edit (`e`) now work in the overview. Delete confirms the
  marked XRs and managed resources, or the highlighted one when none are marked. Edit
  always acts on the highlighted resource.
- The trace screen has the same bordered `Summary` panel as the overview, with
  `Resources`, `Health`, and `Selected` rows. YAML, Describe, and Events views of a
  resource pin a `Summary` box with its namespace, status, and Composition above
  the text.
- Overview screen with its own table, summary panel, footer, and kind header rows.
  Roots start collapsed and `[` and `]` step through the expansion levels.
- `--scope API-GROUP` and `[overview] scope` limit the overview to API groups and
  their subgroups. Repeat the flag or separate groups with commas. `:scope` changes
  it while running.
- `:ctx` switches the Kubernetes context without leaving the terminal. The
  context name shows in the title.
- `:upgradable` filter, `:skipped` list of kinds that could not be listed, and `H`
  to cycle the health filter (overview and trace).
- Out-of-scope parents of in-scope XRs appear dimmed as context rows, so a scoped
  XR is not shown as a root when it has a parent.
- Screen-specific help: `?` lists only the keys that work on the current screen,
  and palette commands are hidden on screens where they do not apply.
- `install.sh` can install prereleases (`XPDELVE_PRERELEASE=1`) or a pinned version
  (`XPDELVE_VERSION`), and now verifies the release `.sha256` before installing.

- `xpdelve self-update` replaces the binary with the latest GitHub release.
  `--check` only reports whether a newer release exists, and `--to VERSION`
  installs a specific version. `:self-update` does the same from inside the app
  after a confirmation, and appears only while the header shows a newer release.
  The download is checked against the release's SHA-256 before anything is
  replaced, and a Homebrew, Nix, system, or `cargo build` binary is refused.

### Changed

- In read-only mode the right-click menu no longer lists Edit, Pause, and Reconcile.
- `?` help fills the lower part of the screen under the summary boxes instead of a
  pop-up, scrolls and searches like the YAML view (`/`, `n`, `N`), and now also opens from
  the YAML, Describe, Events, status, and inspector views and from the not-found screen,
  showing the keys that work there. The footers are tidier to match: `s:status`,
  `E:events`, and `Left/Right` are left to the help, the text views show shorter hints
  (`n/N` only once a search is set), the upgrade view lists `Enter:review` without
  the duplicate `u:review`, and the not-found screen shows `?:help`.
- Quitting while the mouse is moving no longer prints stray mouse reports
  such as `35;61;33M` at the shell prompt.
- **Breaking.** `--watch-interval` is now `--trace-interval`. It sets the trace
  refresh only, takes whole seconds of at least 1, and is rejected at the flag
  when invalid. The overview refreshes every 30 seconds and is not configurable.
- **Breaking.** The `--ns`, `--nw`, and `--wi` aliases are removed. Use `-n` or
  `--namespace`, `--no-watch`, and `--trace-interval`.
- `--no-watch` now starts with automatic refresh off for both the overview and
  traces. `P` turns it back on.
- The overview refreshes after a successful pause, unpause, reconcile, or upgrade,
  and keeps the previous snapshot if a load fails.
- The Kubernetes client now requests gzip. Revision discovery on a cluster with
  about 3,000 CompositionRevisions dropped from over 25 seconds, which hit the
  15 second timeout, to about 4 seconds.
- The update check shows newer prereleases when you run a prerelease build, and
  still shows a stable release that supersedes it. Stable builds only see stable
  releases.

### Safety

- `self-update` and `:self-update` are the only commands that download anything.
  They run only when asked, fetch the project's own release assets over HTTPS
  (redirects only to GitHub hosts), and verify the checksum first. `--readonly`
  guards cluster changes, so it does not block them.
- The overview lists Secrets by metadata only, so `data` and `stringData` never
  reach the process. Their annotations are reduced to `crossplane.io/*`.
- Overview loads are time-boxed per page. A kind that cannot be listed is skipped,
  reported by `:skipped`, and falls back to its objects from the last load.
- Mutations are unchanged: UID checks, resourceVersion preconditions, and
  `--readonly` apply everywhere.

### Migrating

| Before | Now |
| --- | --- |
| `--watch-interval 10` | `--trace-interval 10` |
| `--ns NAME` | `-n NAME` or `--namespace NAME` |
| `--nw` | `--no-watch` |
| `--wi 10` | `--trace-interval 10` |
