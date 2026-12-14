# xpdelve demo

This directory contains a disposable Crossplane environment used to record the
xpdelve animation in the project README. It runs on
[vCluster in Docker (vind)](https://www.vcluster.com/docs/vcluster/quick-start/docker)
and does not use the active Kubernetes context or any cloud provider.

The vind configuration disables its optional registry proxy and LoadBalancer
integration. Neither feature is needed by this demo, and disabling them keeps
cluster creation working in environments where Docker Hub access is restricted.

## Resource tree

The demo creates two root XRs in two namespaces. Each root is a nested
Crossplane v2 trace:

```text
xpdelve-demo namespace            xpdelve-demo-staging namespace
DemoPlatform/xpdelve-demo         DemoPlatform/xpdelve-demo
├── DemoNetwork/…-network         ├── DemoNetwork/…-network
│   ├── ConfigMap/…               │   ├── ConfigMap/…
│   ╰── NetworkPolicy/…           │   ╰── NetworkPolicy/…
╰── DemoApplication/…-app         ╰── DemoApplication/…-app
    ├── Deployment/…                  ├── Deployment/…
    ├── Service/…                     ├── Service/…
    ╰── ConfigMap/…                   ╰── ConfigMap/…
```

The full names are `xpdelve-demo-network`, `xpdelve-demo-network-settings`,
`xpdelve-demo-default-deny`, `xpdelve-demo-app`, `xpdelve-demo-web`, and
`xpdelve-demo-app-settings`. The two roots share the XR kinds and the nested
names, so each lives in its own namespace.

Every XR sets `spec.crossplane.compositionUpdatePolicy: Manual`. Crossplane pins
a Manual XR to the newest CompositionRevision when it creates the XR and never
moves it on its own.

## Revision drift

`task demo:reset` creates both trees, waits until both roots are Ready, and
then edits the `xpdelve-demo-network` and `xpdelve-demo-application`
Compositions. The edit changes an annotation in each Composition's first
resource, which makes Crossplane create a new CompositionRevision. The script
waits until each Composition has a higher revision than before. The platform
Composition stays as it was.

The result is four nested XRs that are one revision behind, under two roots
that are up to date. The overview shows `Available ↑` on the nested XRs once the
level is open that far, and the `v` filter shows them at any level. Every reset writes a new timestamp, so
every recording starts with fresh drift.

The network settings ConfigMap keeps a demonstration finalizer. To try a
delete by hand, open a trace with `t` and delete the root with `Ctrl+D`. The
cascade then waits on the ConfigMap, and you can remove
`demo.xpdelve.io/hold-for-recording` from xpdelve to let it finish. The reset
script clears the finalizer in both namespaces.

## The recording

`demo/xpdelve.tape` starts bare `xpdelve` on the overview, so it lists every
composite resource on the cluster. The recording starts once the summary panel reports
upgrades available, because the opening roots level hides the nested XRs that
show `Available ↑`.

1. The overview opens at the roots level. Press `[` and `]` to step through the
   expansion levels: kinds only, roots, nested XRs, and everything including
   managed resources.
2. Press `v` to show only the XRs with an upgrade available, plus their
   ancestors.
3. Press `a` to mark every upgrade, `u` to review it, and Enter to apply. Press
   `v` again so the rows stay visible while they go from `Upgrading…` to
   `Up to date`.
4. Press `[` to return to the nested level, which collapses the nested XRs.
   Press Space on one nested XR under each root, then `p` to pause both.
5. Move the highlight to the first root. The selected-row style hides the
   paused colour, so the two paused XRs only show in peach with `Paused` status
   once the highlight is elsewhere.
6. Press `t` to open the trace of the first root, then Esc to return to the
   overview with the paused rows still visible.

The recording was authored without access to a demo cluster. The first real
run needed shorter waits after the upgrade. Expect to adjust the pauses
between keys again.

## Prerequisites

- Docker with at least 4 GB of memory available
- `vcluster` 0.34 or newer
- Helm 3
- `kubectl`
- Crossplane CLI
- [VHS](https://github.com/charmbracelet/vhs) for recording

On macOS the missing demo-specific tools can be installed with:

```console
brew install loft-sh/tap/vcluster vhs
```

## Commands

Create the isolated cluster and install the demo:

```console
task demo:setup
```

The setup writes its kubeconfig to `target/demo/kubeconfig`. Scripts always
pass that file explicitly, so they cannot accidentally apply resources to the
current kubeconfig context.

Record the GIF after setup:

```console
task demo:record
```

The recording recreates both root XRs and their revision drift, builds the
release binary, and writes `docs/assets/xpdelve.gif`. To recreate only the
resource trees, run `task demo:reset`. To remove the entire vind cluster, run
`task demo:destroy`.
