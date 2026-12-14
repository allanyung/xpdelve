use std::fmt::Display;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use json_patch::Patch as JsonPatch;
use kube::api::{
    Api, DeleteParams, GroupVersionKind, ListParams, Patch, PatchParams, Preconditions,
    PropagationPolicy,
};
use kube::config::{KubeConfigOptions, Kubeconfig};
use kube::core::DynamicObject;
use kube::discovery::{ApiCapabilities, ApiResource, Discovery, Scope};
use kube::{Client, Config};
use serde_json::{Value, json};
use tokio::sync::{Mutex, RwLock};

use crate::inspect::{
    self, CompositionView, DefinitionView, FunctionHealth, Inspectable, Inspection, Section,
};
use crate::model::Identity;
use crate::overview::{
    self, ManagedKind, OVERVIEW_REQUEST_TIMEOUT, OverviewDiscovery, OverviewFetch, XrType,
};
use crate::text;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeletePropagation {
    Foreground,
    Background,
    Orphan,
}

impl DeletePropagation {
    pub fn next(self) -> Self {
        match self {
            Self::Foreground => Self::Background,
            Self::Background => Self::Orphan,
            Self::Orphan => Self::Foreground,
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Self::Foreground => "Dependents are deleted before the resource.",
            Self::Background => "The resource is removed while dependents delete asynchronously.",
            Self::Orphan => "The resource is removed, but its dependents are retained.",
        }
    }
}

impl std::fmt::Display for DeletePropagation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Foreground => formatter.write_str("Foreground"),
            Self::Background => formatter.write_str("Background"),
            Self::Orphan => formatter.write_str("Orphan"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Target {
    pub identity: Identity,
    pub expected_uid: Option<String>,
}

/// What the upgrade view needs to know about one CompositionRevision.
#[derive(Clone, Debug)]
pub struct CompositionRevisionInfo {
    pub name: String,
    pub composition: String,
    pub number: i64,
    pub composite_kind: String,
    pub composite_group: String,
}

const COMPOSITION_LABEL: &str = "crossplane.io/composition-name";

fn revision_info(object: &DynamicObject) -> Option<CompositionRevisionInfo> {
    let composite_api_version = object
        .data
        .pointer("/spec/compositeTypeRef/apiVersion")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Some(CompositionRevisionInfo {
        name: object.metadata.name.clone()?,
        composition: object
            .metadata
            .labels
            .as_ref()?
            .get(COMPOSITION_LABEL)?
            .clone(),
        number: object.data.pointer("/spec/revision")?.as_i64()?,
        composite_kind: object
            .data
            .pointer("/spec/compositeTypeRef/kind")
            .and_then(Value::as_str)?
            .to_owned(),
        composite_group: composite_api_version
            .split_once('/')
            .map_or("", |(group, _)| group)
            .to_owned(),
    })
}

/// `spec.<field>` or, for Crossplane v2 XRs, `spec.crossplane.<field>`.
fn crossplane_spec_pointer(object: &DynamicObject, field: &str) -> Option<String> {
    ["/spec", "/spec/crossplane"]
        .iter()
        .map(|base| format!("{base}/{field}"))
        .find(|pointer| object.data.pointer(pointer).is_some())
}

/// The single live fetch behind one mutation: every decision and every
/// precondition comes from this one object.
struct PatchContext {
    api: Api<DynamicObject>,
    current: DynamicObject,
    uid: String,
    resource_version: String,
}

fn precondition_tests(uid: &str, resource_version: &str) -> [Value; 2] {
    [
        json!({"op": "test", "path": "/metadata/uid", "value": uid}),
        json!({"op": "test", "path": "/metadata/resourceVersion", "value": resource_version}),
    ]
}

const MIN_DISCOVERY_REFRESH_INTERVAL: Duration = Duration::from_secs(5);

pub struct Kubernetes {
    client: Client,
    discovery: RwLock<Discovery>,
    last_refresh: Mutex<Option<Instant>>,
    context: Option<String>,
}

/// The context the client talks to: the requested one, else the kubeconfig's current context.
fn resolved_context(requested: Option<&str>, kubeconfig: Option<&Kubeconfig>) -> Option<String> {
    requested
        .map(str::to_owned)
        .or_else(|| kubeconfig?.current_context.clone())
}

/// The context a client started with these arguments will talk to: the requested one, else
/// the kubeconfig's current context. Reads the kubeconfig only when nothing was requested,
/// so it can run before connecting and still name the context if the connect fails.
pub fn resolve_context_name(kubeconfig: Option<&Path>, requested: Option<&str>) -> Option<String> {
    if requested.is_some() {
        return resolved_context(requested, None);
    }
    let config = match kubeconfig {
        Some(path) => Kubeconfig::read_from(path).ok(),
        None => Kubeconfig::read().ok(),
    };
    resolved_context(None, config.as_ref())
}

impl Kubernetes {
    async fn verified_patch_context(&self, target: &Target) -> Result<PatchContext> {
        let expected_uid = target
            .expected_uid
            .as_deref()
            .context("trace object has no UID; refresh before mutating it")?;
        let (api, current) = self.api_and_current(target).await?;
        let uid = current
            .metadata
            .uid
            .clone()
            .context("live object has no UID")?;
        let resource_version = current
            .metadata
            .resource_version
            .clone()
            .context("live object has no resourceVersion")?;
        ensure_uid(expected_uid, &uid, &target.identity)?;
        Ok(PatchContext {
            api,
            current,
            uid,
            resource_version,
        })
    }

    pub async fn connect(kubeconfig: Option<&Path>, context: Option<&str>) -> Result<Arc<Self>> {
        let context_name = resolved_context(
            context,
            match kubeconfig {
                Some(path) => Kubeconfig::read_from(path).ok(),
                None => Kubeconfig::read().ok(),
            }
            .as_ref(),
        );
        let options = KubeConfigOptions {
            context: context.map(str::to_owned),
            cluster: None,
            user: None,
        };
        let config = match kubeconfig {
            Some(path) => {
                let kubeconfig = Kubeconfig::read_from(path)
                    .with_context(|| format!("failed to read kubeconfig {}", path.display()))?;
                Config::from_custom_kubeconfig(kubeconfig, &options).await?
            }
            None if context.is_some() => Config::from_kubeconfig(&options).await?,
            None => Config::infer().await?,
        };
        let client = Client::try_from(config)?;
        let discovery = discover(&client).await?;
        Ok(Arc::new(Self {
            client,
            discovery: RwLock::new(discovery),
            last_refresh: Mutex::new(Some(Instant::now())),
            context: context_name,
        }))
    }

    pub fn context_name(&self) -> Option<String> {
        self.context.clone()
    }

    pub async fn yaml(&self, target: &Target) -> Result<String> {
        let mut object = self.get_current(target).await?;
        object.metadata.managed_fields = None;
        serde_yaml::to_string(&object)
            .map(|yaml| text::sanitize(&yaml))
            .context("failed to render object as YAML")
    }

    pub async fn events(&self, target: &Target) -> Result<String> {
        let object = self.get_current(target).await?;
        let uid = object
            .metadata
            .uid
            .as_deref()
            .context("live object has no UID")?;
        let candidates = [
            GroupVersionKind::gvk("events.k8s.io", "v1", "Event"),
            GroupVersionKind::gvk("", "v1", "Event"),
        ];
        let (resource, capabilities) = self.resolve_any(&candidates, "an Events API").await?;
        let events = match target.identity.namespace.as_deref() {
            Some(namespace) => {
                Api::<DynamicObject>::namespaced_with(self.client.clone(), namespace, &resource)
            }
            None => Api::<DynamicObject>::all_with(self.client.clone(), &resource),
        };
        if capabilities.scope != Scope::Namespaced {
            bail!("the discovered Events API has an unexpected scope");
        }
        let field = if resource.group == "events.k8s.io" {
            "regarding.uid"
        } else {
            "involvedObject.uid"
        };
        let list = events
            .list(
                &ListParams::default()
                    .fields(&format!("{field}={uid}"))
                    .limit(500),
            )
            .await?;
        if list.items.is_empty() {
            return Ok("No related events found.".into());
        }
        let mut lines = Vec::with_capacity(list.items.len());
        for event in list.items {
            let event_type = event
                .data
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("?");
            let reason = event
                .data
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("?");
            let message = event_message(&event.data);
            let count = event_count(&event.data);
            lines.push(text::sanitize(&format!(
                "{event_type:<8} {reason:<28} x{count}  {message}"
            )));
        }
        Ok(lines.join("\n"))
    }

    /// Confirms the live object can be read before an interactive kubectl command takes over the terminal.
    pub async fn check_readable(&self, target: &Target) -> Result<()> {
        self.get_current(target).await.map(|_| ())
    }

    pub async fn kubectl_resource(&self, target: &Target) -> Result<String> {
        let (resource, _) = self.resolve(&target.identity).await?;
        let resource = if resource.group.is_empty() {
            resource.plural
        } else {
            format!("{}.{}", resource.plural, resource.group)
        };
        Ok(format!("{resource}/{}", target.identity.name))
    }

    pub async fn delete(&self, target: &Target, propagation: DeletePropagation) -> Result<()> {
        let context = self.verified_patch_context(target).await?;
        let propagation_policy = match propagation {
            DeletePropagation::Foreground => PropagationPolicy::Foreground,
            DeletePropagation::Background => PropagationPolicy::Background,
            DeletePropagation::Orphan => PropagationPolicy::Orphan,
        };
        context
            .api
            .delete(
                &target.identity.name,
                &DeleteParams {
                    propagation_policy: Some(propagation_policy),
                    preconditions: Some(Preconditions {
                        uid: Some(context.uid),
                        resource_version: Some(context.resource_version),
                    }),
                    ..DeleteParams::default()
                },
            )
            .await?;
        Ok(())
    }

    /// Sets `crossplane.io/reconcile-requested-at` to the current time, which makes
    /// Crossplane reconcile the resource immediately.
    pub async fn request_reconcile(&self, target: &Target) -> Result<()> {
        let context = self.verified_patch_context(target).await?;
        let operations = reconcile_patch_operations(
            &context.uid,
            &context.resource_version,
            context.current.metadata.annotations.is_some(),
            &reconcile_timestamp(),
        );
        patch(&context.api, &target.identity.name, operations).await?;
        Ok(())
    }

    pub async fn set_paused(&self, target: &Target, paused: bool) -> Result<()> {
        const KEY: &str = "crossplane.io/paused";
        let context = self.verified_patch_context(target).await?;
        let annotations = context.current.metadata.annotations.as_ref();
        let current_value = annotations.and_then(|annotations| annotations.get(KEY));
        if (paused && current_value.is_some_and(|value| value == "true"))
            || (!paused && current_value.is_none())
        {
            return Ok(());
        }

        let mut operations = precondition_tests(&context.uid, &context.resource_version).to_vec();
        let path = "/metadata/annotations/crossplane.io~1paused";
        if paused {
            if annotations.is_none() {
                operations.push(json!({"op": "add", "path": "/metadata/annotations", "value": {}}));
            }
            operations.push(json!({"op": "add", "path": path, "value": "true"}));
        } else {
            operations.push(json!({"op": "test", "path": path, "value": current_value}));
            operations.push(json!({"op": "remove", "path": path}));
        }
        patch(&context.api, &target.identity.name, operations).await?;
        Ok(())
    }

    /// Removes `remove` from the target, but only if its finalizers still equal the
    /// reviewed list, so nothing the user did not see is ever removed.
    pub async fn remove_finalizers(
        &self,
        target: &Target,
        expected: &[String],
        remove: &[String],
    ) -> Result<()> {
        let context = self.verified_patch_context(target).await?;
        let current_finalizers = context
            .current
            .metadata
            .finalizers
            .clone()
            .unwrap_or_default();
        if current_finalizers != expected {
            bail!("finalizers changed since they were reviewed; review them again");
        }
        let finalizers: Vec<_> = current_finalizers
            .iter()
            .filter(|finalizer| !remove.contains(finalizer))
            .cloned()
            .collect();
        if finalizers.len() == current_finalizers.len() {
            return Ok(());
        }
        let mut operations = precondition_tests(&context.uid, &context.resource_version).to_vec();
        operations.push(json!({"op": "add", "path": "/metadata/finalizers", "value": finalizers}));
        patch(&context.api, &target.identity.name, operations).await?;
        Ok(())
    }

    async fn revision_api(&self) -> Result<Api<DynamicObject>> {
        let candidates = [
            GroupVersionKind::gvk("apiextensions.crossplane.io", "v1", "CompositionRevision"),
            GroupVersionKind::gvk(
                "apiextensions.crossplane.io",
                "v1beta1",
                "CompositionRevision",
            ),
        ];
        let (resource, _) = self
            .resolve_any(&candidates, "CompositionRevisions")
            .await?;
        Ok(Api::all_with(self.client.clone(), &resource))
    }

    /// The composite resource types and the catalog of every other served kind, from one
    /// aggregated discovery request, because only that response carries resource categories.
    pub async fn discover(&self) -> Result<OverviewDiscovery> {
        let request = http::Request::get("/apis")
            .header(
                http::header::ACCEPT,
                "application/json;g=apidiscovery.k8s.io;v=v2;as=APIGroupDiscoveryList",
            )
            .body(Vec::new())
            .context("failed to build the discovery request")?;
        let list: Value = self
            .client
            .request(request)
            .await
            .context("failed to fetch API discovery")?;
        if list.get("kind").and_then(Value::as_str) != Some("APIGroupDiscoveryList") {
            bail!("the overview needs a cluster that supports aggregated API discovery");
        }
        Ok(OverviewDiscovery::from_resources(
            overview::parse_aggregated_discovery(&list),
        ))
    }

    /// Lists every instance of `types` cluster-wide. A type that cannot be listed is
    /// reported in `skipped` and never fails the fetch. Objects follow the order of `types`.
    pub async fn list_xrs(
        &self,
        types: &[XrType],
        deadline: tokio::time::Instant,
    ) -> OverviewFetch {
        self.list_kinds(types, None, deadline).await
    }

    /// Lists every instance of the managed resource `kinds` cluster-wide, with the same
    /// bounds and skip behaviour as [`Self::list_xrs`]. `selector` narrows each list.
    pub async fn list_managed(
        &self,
        kinds: &[ManagedKind],
        selector: Option<&str>,
        deadline: tokio::time::Instant,
    ) -> OverviewFetch {
        self.list_kinds(kinds, selector, deadline).await
    }

    async fn list_kinds(
        &self,
        types: &[XrType],
        selector: Option<&str>,
        deadline: tokio::time::Instant,
    ) -> OverviewFetch {
        overview::list_bounded(
            types,
            OVERVIEW_REQUEST_TIMEOUT,
            Some(deadline),
            |xr_type| async move {
                self.list_type(&xr_type, selector).await.map_err(|error| {
                    text::sanitize(&format_error(&error))
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_owned()
                })
            },
        )
        .await
    }

    async fn list_type(&self, xr_type: &XrType, selector: Option<&str>) -> Result<Vec<Value>> {
        let api_version = format!("{}/{}", xr_type.group, xr_type.version);
        let resource = ApiResource {
            group: xr_type.group.clone(),
            version: xr_type.version.clone(),
            api_version: api_version.clone(),
            kind: xr_type.kind.clone(),
            plural: xr_type.plural.clone(),
        };
        let api = Api::<DynamicObject>::all_with(self.client.clone(), &resource);
        let mut objects = Vec::new();
        let mut params = ListParams::default().limit(500);
        if let Some(selector) = selector {
            params = params.labels(selector);
        }
        loop {
            let list = api.list(&params).await?;
            for mut item in list.items {
                item.metadata.managed_fields = None;
                let mut object = serde_json::to_value(item)?;
                object["apiVersion"] = Value::String(api_version.clone());
                object["kind"] = Value::String(xr_type.kind.clone());
                objects.push(object);
            }
            match list.metadata.continue_.filter(|token| !token.is_empty()) {
                Some(token) => params = params.continue_token(&token),
                None => return Ok(objects),
            }
        }
    }

    pub async fn composition_revisions(&self) -> Result<Vec<CompositionRevisionInfo>> {
        let api = self.revision_api().await?;
        let mut revisions = Vec::new();
        let mut params = ListParams::default().limit(500);
        loop {
            let list = api.list(&params).await?;
            revisions.extend(list.items.iter().filter_map(revision_info));
            match list.metadata.continue_.filter(|token| !token.is_empty()) {
                Some(token) => params = params.continue_token(&token),
                None => return Ok(revisions),
            }
        }
    }

    /// Points the XR at `to`, but only if it is still exactly in the reviewed state: a
    /// Manual XR of the same Composition whose revision reference is still `from`.
    pub async fn upgrade_revision(
        &self,
        target: &Target,
        composition: &str,
        from: &str,
        to: &str,
    ) -> Result<()> {
        let context = self.verified_patch_context(target).await?;
        let current = &context.current;
        let reference = crossplane_spec_pointer(current, "compositionRevisionRef")
            .context("the resource has no compositionRevisionRef")?;
        let live = |field: &str| {
            crossplane_spec_pointer(current, field)
                .and_then(|pointer| current.data.pointer(&pointer))
        };
        if live("compositionUpdatePolicy").and_then(Value::as_str) != Some("Manual") {
            bail!("the resource no longer uses the Manual update policy; it was left unchanged");
        }
        if live("compositionRef")
            .and_then(|value| value.get("name"))
            .and_then(Value::as_str)
            != Some(composition)
        {
            bail!("the resource now uses a different Composition; review it again");
        }
        let name_path = format!("{reference}/name");
        if current.data.pointer(&name_path).and_then(Value::as_str) != Some(from) {
            bail!("the revision reference changed since it was reviewed; review it again");
        }
        let revision = self
            .revision_api()
            .await?
            .get(to)
            .await
            .with_context(|| format!("destination revision {to} no longer exists"))?;
        let info = revision_info(&revision)
            .with_context(|| format!("destination revision {to} is incomplete"))?;
        if info.composition != composition || info.composite_kind != target.identity.kind {
            bail!("destination revision {to} does not belong to this Composition and type");
        }
        let mut operations = precondition_tests(&context.uid, &context.resource_version).to_vec();
        operations.push(json!({"op": "test", "path": name_path, "value": from}));
        operations.push(json!({"op": "replace", "path": name_path, "value": to}));
        patch(&context.api, &target.identity.name, operations).await?;
        Ok(())
    }

    pub async fn inspect(&self, target: &Target) -> Result<Inspection> {
        let object = self.get_current(target).await?;
        let inspectable = inspect::classify(&object.data).context("not a composite or claim")?;
        let composite = match inspectable {
            Inspectable::Composite => object,
            Inspectable::Claim => {
                self.bound_composite(&object, target.identity.namespace.as_deref())
                    .await?
            }
        };
        let (composition, definition) = futures_util::future::join(
            async { section(self.composition_view(&composite.data).await) },
            async {
                section(
                    self.definition_view(
                        &target.identity.group,
                        &target.identity.kind,
                        inspectable,
                    )
                    .await,
                )
            },
        )
        .await;
        Ok(Inspection {
            composition,
            definition,
        })
    }

    async fn bound_composite(
        &self,
        claim: &DynamicObject,
        namespace: Option<&str>,
    ) -> Result<DynamicObject> {
        let field = |name: &str| {
            claim
                .data
                .pointer(&format!("/spec/resourceRef/{name}"))
                .and_then(Value::as_str)
                .with_context(|| format!("the claim's resourceRef has no {name}"))
        };
        let (api_version, kind, name) = (field("apiVersion")?, field("kind")?, field("name")?);
        let (group, version) = api_version.split_once('/').unwrap_or(("", api_version));
        let gvk = GroupVersionKind::gvk(group, version, kind);
        let (resource, capabilities) = self.resolve_any(&[gvk], kind).await?;
        let api = dynamic_api(self.client.clone(), &resource, &capabilities, namespace)?;
        Ok(api.get(name).await?)
    }

    async fn cluster_api(
        &self,
        group: &str,
        versions: &[&str],
        kind: &str,
    ) -> Result<Api<DynamicObject>> {
        let candidates: Vec<_> = versions
            .iter()
            .map(|version| GroupVersionKind::gvk(group, version, kind))
            .collect();
        let (resource, _) = self.resolve_any(&candidates, kind).await?;
        Ok(Api::all_with(self.client.clone(), &resource))
    }

    async fn composition_view(&self, composite: &Value) -> Result<CompositionView> {
        let name = inspect::spec_name(composite, "compositionRef")
            .context("the resource has no compositionRef")?;
        let pinned_name = inspect::spec_name(composite, "compositionRevisionRef");
        let source = match pinned_name {
            Some(pinned) => self.revision_api().await?.get(pinned).await?,
            None => {
                self.cluster_api("apiextensions.crossplane.io", &["v1"], "Composition")
                    .await?
                    .get(name)
                    .await?
            }
        };
        let source = serde_json::to_value(&source).context("failed to read the composition")?;
        let (latest_number, health) = futures_util::future::join(
            self.try_latest_revision_number(name),
            self.function_healths(&inspect::function_names(&source)),
        )
        .await;
        Ok(inspect::composition_view(
            name,
            &source,
            pinned_name,
            latest_number,
            |function| {
                health
                    .get(function)
                    .cloned()
                    .unwrap_or_else(|| Section::Unavailable("not found".into()))
            },
        ))
    }

    async fn try_latest_revision_number(&self, composition: &str) -> Option<i64> {
        let api = self.revision_api().await.ok()?;
        let params = ListParams::default()
            .labels(&format!("{COMPOSITION_LABEL}={composition}"))
            .limit(500);
        list_all(&api, params)
            .await
            .ok()?
            .iter()
            .filter_map(|revision| revision.data.pointer("/spec/revision")?.as_i64())
            .max()
    }

    async fn function_healths(
        &self,
        names: &[String],
    ) -> std::collections::HashMap<String, Section<FunctionHealth>> {
        let fetches = names.iter().map(|name| async move {
            let health = section(self.function(name).await);
            (name.clone(), health)
        });
        futures_util::future::join_all(fetches)
            .await
            .into_iter()
            .collect()
    }

    async fn function(&self, name: &str) -> Result<FunctionHealth> {
        let api = self
            .cluster_api("pkg.crossplane.io", &["v1", "v1beta1"], "Function")
            .await?;
        Ok(inspect::function_health(&api.get(name).await?.data))
    }

    async fn definition_view(
        &self,
        group: &str,
        kind: &str,
        inspectable: Inspectable,
    ) -> Result<DefinitionView> {
        let api = self
            .cluster_api(
                "apiextensions.crossplane.io",
                &["v2", "v1"],
                "CompositeResourceDefinition",
            )
            .await?;
        let definitions: Vec<Value> = list_all(&api, ListParams::default().limit(500))
            .await?
            .into_iter()
            .map(|definition| definition.data)
            .collect();
        inspect::find_definition(&definitions, group, kind, inspectable)
            .ok_or_else(|| anyhow!("no CompositeResourceDefinition defines {kind} in {group}"))
    }

    async fn get_current(&self, target: &Target) -> Result<DynamicObject> {
        let (_, object) = self.api_and_current(target).await?;
        Ok(object)
    }

    async fn api_and_current(
        &self,
        target: &Target,
    ) -> Result<(Api<DynamicObject>, DynamicObject)> {
        let (resource, capabilities) = self.resolve(&target.identity).await?;
        let api = dynamic_api(
            self.client.clone(),
            &resource,
            &capabilities,
            target.identity.namespace.as_deref(),
        )?;
        let current = api
            .get(&target.identity.name)
            .await
            .with_context(|| format!("failed to fetch {}", target.identity))?;
        Ok((api, current))
    }

    async fn resolve(&self, identity: &Identity) -> Result<(ApiResource, ApiCapabilities)> {
        let gvk = GroupVersionKind::gvk(&identity.group, &identity.version, &identity.kind);
        self.resolve_any(&[gvk], identity).await
    }

    /// Resolves the first served candidate, refreshing discovery at most once per
    /// throttle window (single-flight) when none is listed in the cached snapshot.
    async fn resolve_any(
        &self,
        candidates: &[GroupVersionKind],
        what: impl Display,
    ) -> Result<(ApiResource, ApiCapabilities)> {
        let find =
            |discovery: &Discovery| first_resolved(candidates, |gvk| discovery.resolve_gvk(gvk));
        if let Some(resolved) = find(&*self.discovery.read().await) {
            return Ok(resolved);
        }
        let mut last_refresh = self.last_refresh.lock().await;
        if let Some(resolved) = find(&*self.discovery.read().await) {
            return Ok(resolved);
        }
        if last_refresh.is_some_and(|at| at.elapsed() < MIN_DISCOVERY_REFRESH_INTERVAL) {
            bail!(
                "Kubernetes API discovery was refreshed recently and does not list {what}; retry shortly"
            );
        }
        *last_refresh = Some(Instant::now());
        let refreshed = discover(&self.client).await?;
        let resolved = find(&refreshed);
        *self.discovery.write().await = refreshed;
        resolved.ok_or_else(|| anyhow!("Kubernetes API does not serve {what}"))
    }
}

async fn list_all(api: &Api<DynamicObject>, mut params: ListParams) -> Result<Vec<DynamicObject>> {
    let mut items = Vec::new();
    loop {
        let list = api.list(&params).await?;
        items.extend(list.items);
        match list.metadata.continue_.filter(|token| !token.is_empty()) {
            Some(token) => params = params.continue_token(&token),
            None => return Ok(items),
        }
    }
}

fn api_status_code(error: &anyhow::Error) -> Option<u16> {
    error
        .chain()
        .find_map(|cause| match cause.downcast_ref::<kube::Error>() {
            Some(kube::Error::Api(status)) => Some(status.code),
            _ => None,
        })
}

fn section<T>(result: Result<T>) -> Section<T> {
    match result {
        Ok(value) => Section::Loaded(value),
        Err(error) => Section::Unavailable(inspect::unavailable_reason(
            api_status_code(&error),
            &format_error(&error),
        )),
    }
}

fn first_resolved<T>(
    candidates: &[GroupVersionKind],
    resolve: impl Fn(&GroupVersionKind) -> Option<T>,
) -> Option<T> {
    candidates.iter().find_map(resolve)
}

fn event_message(event: &Value) -> &str {
    event
        .get("note")
        .or_else(|| event.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn event_count(event: &Value) -> u64 {
    event
        .pointer("/series/count")
        .or_else(|| event.get("deprecatedCount"))
        .or_else(|| event.get("count"))
        .and_then(Value::as_u64)
        .unwrap_or(1)
}

async fn discover(client: &Client) -> Result<Discovery> {
    match Discovery::new(client.clone()).run_aggregated().await {
        Ok(discovery) => Ok(discovery),
        Err(aggregated_error) => Discovery::new(client.clone()).run().await.with_context(|| {
            format!(
                "aggregated discovery failed ({aggregated_error}); legacy discovery also failed"
            )
        }),
    }
}

fn dynamic_api(
    client: Client,
    resource: &ApiResource,
    capabilities: &ApiCapabilities,
    namespace: Option<&str>,
) -> Result<Api<DynamicObject>> {
    match capabilities.scope {
        Scope::Cluster => Ok(Api::all_with(client, resource)),
        Scope::Namespaced => namespace
            .filter(|namespace| !namespace.is_empty())
            .map(|namespace| Api::namespaced_with(client, namespace, resource))
            .ok_or_else(|| anyhow!("namespaced resource {} has no namespace", resource.kind)),
    }
}

/// UTC RFC 3339 with milliseconds, so two requests in the same second still differ.
fn reconcile_timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn reconcile_patch_operations(
    uid: &str,
    resource_version: &str,
    has_annotations: bool,
    timestamp: &str,
) -> Vec<Value> {
    let mut operations = precondition_tests(uid, resource_version).to_vec();
    if !has_annotations {
        operations.push(json!({"op": "add", "path": "/metadata/annotations", "value": {}}));
    }
    operations.push(json!({
        "op": "add",
        "path": "/metadata/annotations/crossplane.io~1reconcile-requested-at",
        "value": timestamp,
    }));
    operations
}

async fn patch(api: &Api<DynamicObject>, name: &str, operations: Vec<Value>) -> Result<()> {
    let patch: JsonPatch = serde_json::from_value(Value::Array(operations))?;
    api.patch(name, &PatchParams::default(), &Patch::<()>::Json(patch))
        .await?;
    Ok(())
}

/// Renders an error chain without repeating the Kubernetes API status, which kube's `Display` and `source` both include.
pub fn format_error(error: &anyhow::Error) -> String {
    for cause in error.chain() {
        if let Some(kube::Error::Api(status)) = cause.downcast_ref::<kube::Error>() {
            return format!(
                "{} ({}, HTTP {})",
                status.message, status.reason, status.code
            );
        }
    }
    format!("{error:#}")
}

fn ensure_uid(expected_uid: &str, live_uid: &str, identity: &Identity) -> Result<()> {
    if expected_uid != live_uid {
        bail!(
            "{} was recreated since the trace was captured; refresh before retrying",
            identity
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_context_is_the_requested_one_else_the_kubeconfig_current_context() {
        let kubeconfig = Kubeconfig {
            current_context: Some("from-file".into()),
            ..Kubeconfig::default()
        };
        assert_eq!(
            resolved_context(Some("asked"), Some(&kubeconfig)).as_deref(),
            Some("asked")
        );
        assert_eq!(
            resolved_context(None, Some(&kubeconfig)).as_deref(),
            Some("from-file")
        );
        assert_eq!(resolved_context(None, Some(&Kubeconfig::default())), None);
        assert_eq!(resolved_context(None, None), None);
    }

    #[test]
    fn reconcile_patch_sets_the_documented_annotation_atomically() {
        let operations = reconcile_patch_operations("u", "7", false, "2026-10-13T09:30:00.123Z");
        assert_eq!(operations[0]["path"], "/metadata/uid");
        assert_eq!(operations[1]["value"], "7");
        assert_eq!(operations[2]["path"], "/metadata/annotations");
        assert_eq!(
            operations[3]["path"],
            "/metadata/annotations/crossplane.io~1reconcile-requested-at"
        );
        assert_eq!(operations[3]["value"], "2026-10-13T09:30:00.123Z");
        // Existing annotations are never replaced wholesale.
        assert_eq!(reconcile_patch_operations("u", "7", true, "t").len(), 3);
    }

    #[test]
    fn reconcile_timestamp_is_utc_rfc3339_with_milliseconds() {
        let timestamp = reconcile_timestamp();
        assert!(timestamp.ends_with('Z'), "{timestamp}");
        assert!(chrono::DateTime::parse_from_rfc3339(&timestamp).is_ok());
        let (_, fraction) = timestamp.split_once('.').unwrap();
        assert_eq!(fraction.len(), 4);
    }

    #[test]
    fn propagation_cycles_from_safe_default() {
        assert_eq!(
            DeletePropagation::Foreground.next(),
            DeletePropagation::Background
        );
        assert_eq!(
            DeletePropagation::Background.next(),
            DeletePropagation::Orphan
        );
        assert_eq!(
            DeletePropagation::Orphan.next(),
            DeletePropagation::Foreground
        );
    }

    #[test]
    fn first_resolved_prefers_candidate_order_and_skips_unserved() {
        let candidates = [
            GroupVersionKind::gvk("events.k8s.io", "v1", "Event"),
            GroupVersionKind::gvk("", "v1", "Event"),
        ];
        let served = |gvk: &GroupVersionKind| (gvk.group.is_empty()).then(|| gvk.version.clone());
        assert_eq!(first_resolved(&candidates, served), Some("v1".to_owned()));
        let both = |gvk: &GroupVersionKind| Some(gvk.group.clone());
        assert_eq!(
            first_resolved(&candidates, both),
            Some("events.k8s.io".to_owned())
        );
        assert_eq!(first_resolved(&candidates, |_| None::<()>), None);
    }

    #[test]
    fn section_maps_api_status_codes_to_short_reasons() {
        let failure = |code: u16| -> Result<()> {
            let status = kube::core::Status::failure("denied", "Reason").with_code(code);
            Err(anyhow::Error::new(kube::Error::Api(Box::new(status))).context("fetching"))
        };
        assert_eq!(
            section(failure(403)),
            Section::Unavailable("forbidden".into())
        );
        assert_eq!(
            section(failure(404)),
            Section::Unavailable("not found".into())
        );
        assert!(
            matches!(section(failure(500)), Section::Unavailable(message) if message.contains("denied"))
        );
        assert_eq!(section(Ok(1)), Section::Loaded(1));
    }

    #[test]
    fn the_context_name_comes_from_the_flag_else_the_kubeconfig_without_connecting() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config");
        std::fs::write(
            &path,
            "apiVersion: v1\nkind: Config\ncurrent-context: prod\nclusters: []\nusers: []\ncontexts: []\n",
        )
        .unwrap();
        assert_eq!(
            resolve_context_name(Some(&path), None).as_deref(),
            Some("prod")
        );
        assert_eq!(
            resolve_context_name(Some(&path), Some("flag")).as_deref(),
            Some("flag")
        );
        assert_eq!(
            resolve_context_name(Some(&directory.path().join("missing")), None),
            None
        );
    }

    #[test]
    fn event_fields_support_modern_and_legacy_shapes() {
        let modern = json!({"note": "modern", "series": {"count": 7}});
        let legacy = json!({"message": "legacy", "count": 3});
        assert_eq!(event_message(&modern), "modern");
        assert_eq!(event_count(&modern), 7);
        assert_eq!(event_message(&legacy), "legacy");
        assert_eq!(event_count(&legacy), 3);
    }

    fn far_deadline() -> tokio::time::Instant {
        tokio::time::Instant::now() + Duration::from_secs(600)
    }

    fn rss_kb() -> u64 {
        std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .ok()
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0)
    }

    /// (group, kind, name) of every object, ignoring namespaces.
    fn object_names(objects: &[Value]) -> std::collections::BTreeSet<(String, String, String)> {
        objects
            .iter()
            .map(|object| {
                (
                    object["apiVersion"]
                        .as_str()
                        .unwrap_or_default()
                        .split('/')
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    object["kind"].as_str().unwrap_or_default().to_owned(),
                    object
                        .pointer("/metadata/name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                )
            })
            .collect()
    }

    #[tokio::test]
    #[ignore = "reads a live cluster named by XPDELVE_LIVE_CONTEXT"]
    async fn live_overview_discovery() {
        let context = std::env::var("XPDELVE_LIVE_CONTEXT").expect("XPDELVE_LIVE_CONTEXT");
        let kubernetes = Kubernetes::connect(None, Some(&context)).await.unwrap();
        let rss_start = rss_kb();

        let started = Instant::now();
        let discovery = kubernetes.discover().await.unwrap();
        let discovery_time = started.elapsed();

        let started = Instant::now();
        let xrs = kubernetes
            .list_xrs(&discovery.xr_types, far_deadline())
            .await;
        let xr_time = started.elapsed();
        let (kinds, unresolved) =
            overview::managed_kinds(&xrs.objects, &discovery.xr_types, &discovery.catalog);

        let mut wanted = std::collections::BTreeSet::new();
        for xr in &xrs.objects {
            for reference in xr
                .pointer("/spec/crossplane/resourceRefs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let api_version = reference["apiVersion"].as_str().unwrap_or_default();
                let group = api_version.split('/').next().unwrap_or_default().to_owned();
                let kind = reference["kind"].as_str().unwrap_or_default().to_owned();
                if kinds.iter().any(|ty| ty.group == group && ty.kind == kind) {
                    wanted.insert((
                        group,
                        kind,
                        reference["name"].as_str().unwrap_or_default().to_owned(),
                    ));
                }
            }
        }

        let started = Instant::now();
        let all = kubernetes.list_managed(&kinds, None, far_deadline()).await;
        let managed_time = started.elapsed();
        let started = Instant::now();
        let selected = kubernetes
            .list_managed(&kinds, Some("crossplane.io/composite"), far_deadline())
            .await;
        let selected_time = started.elapsed();
        let have_all = object_names(&all.objects);
        let have_selected = object_names(&selected.objects);
        let missed_all: Vec<_> = wanted.difference(&have_all).collect();
        let missed_selected: Vec<_> = wanted.difference(&have_selected).collect();
        let rss_held = rss_kb();

        let xr_count = xrs.objects.len();
        let mut skipped = xrs.skipped.clone();
        skipped.extend(unresolved.clone());
        skipped.extend(all.skipped.clone());
        let managed_listed = all.objects.len();
        let started = Instant::now();
        let forest = overview::build_forest(xrs.objects, all.objects, &overview::Scope::default());
        let build_time = started.elapsed();
        let roots = forest.roots.len();
        let (total, managed) = (forest.total, forest.managed);
        let snapshot = crate::model::Snapshot::project_forest(forest.roots).unwrap();
        let headers = snapshot
            .nodes
            .iter()
            .filter(|node| node.role == crate::model::NodeRole::Header)
            .count();
        let rss_snapshot = rss_kb();
        println!(
            "xr_types={} catalog={} mr_kinds={} skipped={} xrs={xr_count} roots={roots} total={total}",
            discovery.xr_types.len(),
            discovery.catalog.len(),
            kinds.len(),
            skipped.len(),
        );
        println!(
            "managed_listed={managed_listed} (selector: {}) placed={managed} referenced={} unresolved_all={} unresolved_selector={} nodes={} headers={headers}",
            selected.objects.len(),
            wanted.len(),
            missed_all.len(),
            missed_selected.len(),
            snapshot.nodes.len(),
        );
        println!(
            "time discovery={discovery_time:?} xr_list={xr_time:?} managed_list={managed_time:?} managed_list_selector={selected_time:?} build={build_time:?}"
        );
        println!("rss_kb start={rss_start} holding_lists={rss_held} snapshot_only={rss_snapshot}");
        for skipped in &skipped {
            println!(
                "skipped {}.{}: {}",
                skipped.kind, skipped.group, skipped.reason
            );
        }
        for missed in missed_selected.iter().take(10) {
            println!("selector misses {missed:?}");
        }
        for missed in missed_all.iter().take(10) {
            println!("unresolved even without selector {missed:?}");
        }
        assert_eq!(snapshot.nodes.len(), total + managed + headers);
    }
}

#[cfg(test)]
mod format_error_tests {
    use super::*;

    #[test]
    fn api_errors_show_only_the_server_message() {
        let status =
            kube::core::Status::failure("secrets \"x\" is forbidden", "Forbidden").with_code(403);
        let error = anyhow::Error::new(kube::Error::Api(Box::new(status)))
            .context("failed to fetch Secret/x");
        assert_eq!(
            format_error(&error),
            "secrets \"x\" is forbidden (Forbidden, HTTP 403)"
        );
    }

    #[test]
    fn other_errors_keep_their_context_chain() {
        let error = anyhow!("inner").context("outer");
        assert_eq!(format_error(&error), "outer: inner");
    }
}
