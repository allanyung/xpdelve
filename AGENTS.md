# Repository guidance

## Commands and verification

- Rust is pinned to **1.98.1** with Clippy/rustfmt in `rust-toolchain.toml`; native builds need a C compiler/linker and CMake (TLS uses aws-lc).
- `Taskfile.yml` is the contributor interface. `task build`, `task test`, and `task run -- Kind/name` use Cargo with `--locked`; `task fmt` formats sources.
- `task check` runs formatting check, Clippy, and tests as parallel dependencies. `task ci` runs **fmt-check → lint → test → release build** sequentially. Lint is `cargo clippy --locked --all-targets -- -D warnings`.
- Focus tests with `task test -- --lib app::tests::mutation_failure_opens_persistent_error_modal` (substitute the test/module filter); run CLI integration tests with `task test -- --test cli`.
- Most tests are inline module tests; UI tests are in `src/app/tests/` (shared helpers in `mod.rs`, one `*_tests.rs` file per feature) and use Ratatui `TestBackend`, not a real terminal. The normal suite needs no cluster or Crossplane CLI; trace process tests invoke `/bin/sh` and exercise Unix process-group cancellation.

## Execution boundaries

- Bare `xpdelve` on a terminal (stdin and stdout) opens the overview of every composite resource (`Mode::select` in `src/app.rs`); without a terminal it prints help, and `Kind/name` opens a trace. The overview needs no Crossplane CLI, only opening a trace from it does. `--scope` and `[overview] scope` limit the roots shown (each entry matches the group and its subgroups; `Scope::parse` is the only validator), and the overview scope is read once at startup.
- This is one Cargo package with a library and binary. `src/main.rs` handles CLI/config setup; `src/app.rs` defines shared UI types and re-exports `src/app/runtime.rs::run`. Runtime owns the Tokio event loop; input/state/render behavior is split into its private sibling modules.
- `src/trace.rs` runs the external Crossplane trace command; `src/model.rs` parses/projects snapshots. Live YAML, events, and mutations use kube-rs in `src/kubernetes.rs`; Describe and Edit use kubectl through the app runtime.
- The overview pipeline lives in `src/overview/` (`discovery.rs`, `scope.rs`, `fetch.rs`, `parents.rs`, `forest.rs`): `discover` (aggregated discovery of `/apis` and `/api`: XR types plus a kind catalog) → `fetch_scoped_xrs` (only the scope's XR types plus the nested XR types they reference) → `fetch_parents` (out-of-scope controller parents of in-scope XRs, read by name up to 8 levels, shown dimmed as `NodeRole::Context` and never an action target) → `managed_kinds` → `list_managed` (8 in flight, label-selected, a 15 s timeout per page, Secrets by metadata only, unlistable kinds skipped and shown by `:skipped`, skipped kinds falling back to the `Retained` objects of the last load) → `build_forest`, driven by the single-flight, generation-checked refresh in `src/app/screen.rs` (30 s, previous snapshot stays on failure). Opening a trace swaps the overview into a `ViewStash`; extend that struct when adding per-screen view state. `OverviewSession.seen` makes nested XRs start collapsed once; MRs are plain `Resource` nodes told from XRs by `ProjectedNode::is_composite`. Overview kind header rows are synthetic (`NodeRole::Header`) and `ProjectedNode::target()` returns `None` for them and for `Context` rows, so build every action target through it.
- Keep trace parsing off the input/render path (`spawn_blocking`), rendering side-effect-free, and completion events generation-checked. Only one trace process runs at a time; refresh requests coalesce, and the previous snapshot stays usable during refresh/failure.
- `Identity` equality/hash deliberately exclude API **version** and UID: selection/expansion track group/kind/namespace/name. UID separately detects recreation and guards mutations.
- `--cmd` is shell-word parsing, **not shell execution**. Trace stdout must be one complete JSON document; stderr is captured separately. Do not introduce shell interpolation or merge the streams.

## Runtime and safety

- When adding or changing keybindings, update `docs/keys.md` (the full reference; the `README.md` Keys section is an essentials table, so touch it only when a headline key or palette command changes), and in-app help (the screen-tagged `HELP` table in `src/app/help.rs`) in the same change. Update relevant footer hints in `src/app/render.rs` and `src/app/footer.rs` (`main_footer_groups`, `overview_footer_groups`) and keybinding/UI tests in `src/app/tests/` (`footer_tests.rs`, `help_tests.rs`, `palette_tests.rs`); overview-only or trace-only keys also need the `Screen` guard in `src/app/input.rs` and tag the matching `HELP` entries with the screens they apply to (the `?` help shows only the current screen's keys, without prefixes), and update the "Keys by screen" table in `docs/keys.md`; palette commands declare the screens that offer them in `PaletteAction::available_on` (an exhaustive match, so a new command forces the decision) and are hidden elsewhere, never refused with a status message; the main footer's left side holds hints that do not depend on the selected resource, in the order navigation/display, discovery, then actions; selection-dependent hints live in fixed slots after the left-hand hints behind a dim `│` (`Enter:details`, `i/I:inspect`, `h/l:scroll`), dimmed when they do not apply and dropped entirely on narrow terminals.

- Live tracing requires **both stdin and stdout to be terminals**; there is no stdin/file trace mode or `trace` subcommand. For noninteractive smoke checks use `task run -- version` or `task run -- --help`.
- The app is writable by default. For inspection use `task run -- --readonly --context CONTEXT Kind/name`; runtime needs Crossplane CLI and kubeconfig access, plus kubectl for Describe/Edit.
- Preserve native mutation safeguards: re-fetch and match trace UID; deletes use UID/resourceVersion preconditions, patches atomically test both. Keep read-only gating, confirmation flows, and per-resource/global mutation limits.
- Preserve terminal-text sanitization (`src/text.rs`). Secret contents are shown as-is; Kubernetes RBAC is the access boundary. Details: `docs/safety.md`.
- Configuration uses `CLI > config > defaults`, validates unknown fields strictly, and defaults to `$XDG_CONFIG_HOME/xpdelve/config.toml` or `~/.config/xpdelve/config.toml`; the update-check cache lives in `$XDG_STATE_HOME/xpdelve` or `~/.local/state/xpdelve`. Config changes/reload must retain CLI overrides; theme persistence must preserve unrelated settings. See `docs/configuration.md`.

## Changelog

- User-visible changes (new or changed behavior, flags, keys, config, fixes) get a line in the same commit under the unreleased section of `CHANGELOG.md`, in the matching Added, Changed, or Safety group. Refactors, tests, and docs-only changes do not.

## Operational gotchas

- `task install` downloads the latest published release; it does **not** install the local build. `task package` builds the local release binary.
- Live demo setup is separate from tests: `task demo:setup` creates a disposable vind cluster using Docker/vcluster/Helm. Keep explicit `target/demo/kubeconfig` arguments in demo scripts so they never target the active context. `task demo:record` resets the root resource and overwrites `docs/assets/xpdelve.gif`; prerequisites are in `demo/README.md`.
- `task release VERSION=x.y.z` (or `x.y.z-rc1` for a prerelease) requires clean `main`, updates manifest/lockfile, runs CI, and **creates a commit and annotated tag**; it does not push. Pushing `v*` tags triggers release publication, with tag/package version matching enforced; tags with a `-suffix` are published as GitHub prereleases.
- Adapted xpdig/Sofka code carries source attribution comments and entries in `NOTICE`; preserve these and record materially adapted code there. Architecture rationale is in `docs/design.md`.
