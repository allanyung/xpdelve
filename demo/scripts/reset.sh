#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
KUBECONFIG_PATH="$ROOT/target/demo/kubeconfig"
NAMESPACES="xpdelve-demo xpdelve-demo-staging"
DRIFT_COMPOSITIONS="xpdelve-demo-network xpdelve-demo-application"

if [ ! -f "$KUBECONFIG_PATH" ]; then
  printf 'demo kubeconfig not found; run task demo:setup first\n' >&2
  exit 1
fi

kc() {
  kubectl --kubeconfig "$KUBECONFIG_PATH" "$@"
}

latest_revision() {
  revisions=$(kc get compositionrevisions \
    --selector "crossplane.io/composition-name=$1" \
    --output jsonpath='{range .items[*]}{.spec.revision}{"\n"}{end}')
  printf '%s\n0\n' "$revisions" | sort -n | tail -n 1
}

for namespace in $NAMESPACES; do
  if kc get demoplatform/xpdelve-demo --namespace "$namespace" >/dev/null 2>&1; then
    kc delete demoplatform/xpdelve-demo --namespace "$namespace" --wait=false

    kc patch configmap/xpdelve-demo-network-settings \
      --namespace "$namespace" \
      --type=merge \
      --patch '{"metadata":{"finalizers":[]}}' >/dev/null 2>&1 || true
  fi
done

for namespace in $NAMESPACES; do
  if kc get demoplatform/xpdelve-demo --namespace "$namespace" >/dev/null 2>&1; then
    kc wait \
      --for=delete \
      demoplatform/xpdelve-demo \
      --namespace "$namespace" \
      --timeout=2m
  fi
done

kc apply -f "$ROOT/demo/manifests/04-instance.yaml"
for namespace in $NAMESPACES; do
  kc wait \
    --for=condition=Ready \
    demoplatform/xpdelve-demo \
    --namespace "$namespace" \
    --timeout=5m
done

# A spec change makes Crossplane cut a new CompositionRevision. The nested XRs use
# the Manual update policy, so they stay on the old one and show an upgrade.
stamp=$(date -u +%Y-%m-%dT%H:%M:%SZ)
for composition in $DRIFT_COMPOSITIONS; do
  before=$(latest_revision "$composition")
  kc patch "composition/$composition" \
    --type=json \
    --patch "[{\"op\":\"add\",\"path\":\"/spec/pipeline/0/input/resources/0/base/metadata/annotations\",\"value\":{\"demo.xpdelve.io/revision-bump\":\"$stamp\"}}]"

  waited=0
  while [ "$(latest_revision "$composition")" -le "$before" ]; do
    if [ "$waited" -ge 60 ]; then
      printf 'composition %s did not get a new revision within 60s\n' "$composition" >&2
      exit 1
    fi
    sleep 2
    waited=$((waited + 2))
  done
done

printf 'Demo resource trees reset\n'
