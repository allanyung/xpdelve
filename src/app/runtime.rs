use std::collections::BTreeSet;

use super::contexts::ConnectionEvent;
use super::events::{FRAME_INTERVAL, InputView, SPINNER_INTERVAL, WheelBatch, WheelInput};
use super::render::render;
use super::state::ACTION_IN_PROGRESS;
use super::terminal::TerminalGuard;
use super::*;
use crate::overview::{
    OVERVIEW_LOAD_DEADLINE, OVERVIEW_REFRESH_INTERVAL, OVERVIEW_SETTLE_DELAYS, Retained, Scope,
    build_forest,
};

const KUBERNETES_UNAVAILABLE: &str = "Kubernetes client is unavailable";

/// Fails with the install hint when the Crossplane CLI cannot be started.
pub(super) fn ensure_trace_executable(program: &str) -> Result<()> {
    if trace::executable_available(program).unwrap_or(false) {
        Ok(())
    } else {
        Err(anyhow!(
            "trace executable {program:?} was not found in PATH; install the Crossplane CLI or configure trace.program"
        ))
    }
}

pub async fn run(cli: &Cli, mode: Mode, config: Config, config_path: PathBuf) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(anyhow!("xpdelve requires an interactive terminal"));
    }
    if matches!(mode, Mode::Trace(_)) {
        ensure_trace_executable(&config.trace.program)?;
    }

    let theme = Theme::resolve(&config.skin, config.ui.color)?;
    let mut terminal = TerminalGuard::enter()?;
    let (sender, mut receiver) = mpsc::channel(EVENT_BUFFER);
    let mut events = EventStream::new();
    let mut refresh =
        time::interval_at(time::Instant::now() + config.interval(), config.interval());
    refresh.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    let mut overview_refresh = time::interval_at(
        time::Instant::now() + OVERVIEW_REFRESH_INTERVAL,
        OVERVIEW_REFRESH_INTERVAL,
    );
    overview_refresh.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    let mut app = match &mode {
        Mode::Trace(resource) => App::new(resource.clone(), config, config_path, cli, theme),
        Mode::Overview => App::new_overview(config, config_path, cli, theme),
    };
    let mut active = None;
    let mut wheel_input = WheelInput::default();
    let mut input_view = InputView::of(&app);
    let mut next_frame = time::Instant::now();
    let mut next_spinner = Instant::now();
    let mut dirty = true;
    connect_kubernetes(cli, 0, connect_policy(&mode), &sender);
    app.latest_release = crate::update::cached(&crate::update::cache_path());
    if app.config.update_check {
        start_update_check(&sender);
    }
    request_active_refresh(&mut app, cli, &sender, &mut active, true);

    while !app.quit {
        // The context can change while running, so take the CLI from the app each pass.
        let cli = &app.cli.clone();
        update_refresh_interval(&mut refresh, app.config.interval());
        app.apply_deferred_snapshot();
        let current_view = InputView::of(&app);
        if current_view != input_view {
            wheel_input.view_changed(Instant::now());
            input_view = current_view;
        }
        terminal.set_mouse_capture(app.captures_mouse())?;
        let toast_active = app.toast.is_some();
        let toast_delay = app
            .toast
            .as_ref()
            .map_or(Duration::from_secs(86_400), |toast| {
                toast.expires_at.saturating_duration_since(Instant::now())
            });
        tokio::select! {
            _ = time::sleep_until(next_frame) => {
                let started = Instant::now();
                if let Some(batch) = wheel_input.take() {
                    apply_wheel_batch(&mut app, &mut terminal, batch)?;
                    dirty = true;
                }
                if app.text_drag.is_some() {
                    let area = terminal.terminal.size()?;
                    dirty |= app.scroll_text_drag(area.into(), started);
                }
                if app.loading && started >= next_spinner {
                    app.spinner_frame = app.spinner_frame.wrapping_add(1);
                    next_spinner = started + SPINNER_INTERVAL;
                    dirty = true;
                }
                if dirty {
                    terminal.terminal.draw(|frame| {
                        app.clamp_tree_horizontal_scroll(frame.area());
                        render(frame, &app);
                    })?;
                    dirty = false;
                }
                wheel_input.exclude_draw_time(started, Instant::now());
                // Always leave time to consume input after a slow draw. An
                // overdue repeating timer could otherwise monopolize the loop.
                next_frame = time::Instant::now() + FRAME_INTERVAL;
            }
            event = events.next() => {
                let Some(event) = event else { break };
                let event = event.context("failed to read terminal event")?;
                let (batch, event) = wheel_input.push(event, Instant::now());
                if let Some(batch) = batch {
                    apply_wheel_batch(&mut app, &mut terminal, batch)?;
                    dirty = true;
                }
                let Some(event) = event else { continue };
                dirty = true;
                match event {
                    TerminalEvent::Key(key) => {
                        let area = terminal.terminal.size()?;
                        let action = app.handle_key(key, area.into());
                        handle_ui_action(&mut app, &mut terminal, cli, &sender, &mut active, action)
                            .await;
                    }
                    TerminalEvent::Mouse(mouse) => {
                        let area = terminal.terminal.size()?;
                        let action = app
                            .handle_mouse(mouse, area.into())
                            .unwrap_or(UiAction::None);
                        handle_ui_action(&mut app, &mut terminal, cli, &sender, &mut active, action)
                            .await;
                    }
                    TerminalEvent::Resize(_, _) | TerminalEvent::FocusLost => {
                        app.text_drag = None;
                    }
                    _ => {}
                }
            }
            Some(event) = receiver.recv() => {
                dirty = true;
                match event {
                    AppEvent::TraceFinished { generation, result } if generation == app.generation => {
                        active = None;
                        let refresh_pending = std::mem::take(&mut app.refresh_pending);
                        match result {
                            TraceResult::Snapshot(snapshot) => app.apply_snapshot(snapshot),
                            TraceResult::ResourceNotFound => app.apply_resource_not_found(),
                            TraceResult::Failed(error) => {
                                app.loading = false;
                                app.status = error;
                                if !refresh_pending {
                                    app.trace_failed = true;
                                }
                                if !refresh_pending && app.auto_refresh_enabled() {
                                    schedule_retry(&app, &sender);
                                    app.retry_delay = (app.retry_delay * 2).min(app.retry_backoff_max());
                                }
                            }
                        }
                        if refresh_pending && !app.resource_missing {
                            request_refresh(&mut app, cli, &sender, &mut active, false);
                        }
                    }
                    AppEvent::TraceFinished { .. } => {}
                    AppEvent::OverviewSettle { epoch } => {
                        if app.overview_settle_allowed(epoch) {
                            request_overview_refresh(&mut app, &sender, OverviewRefresh::Settle);
                        }
                    }
                    AppEvent::OverviewLoaded { generation, result } => {
                        app.apply_overview(generation, result);
                        if app.overview_refresh_due() {
                            request_overview_refresh(&mut app, &sender, OverviewRefresh::Regular);
                        }
                    }
                    AppEvent::RevisionsLoaded { generation, result } => {
                        app.apply_revisions(generation, result);
                    }
                    AppEvent::InspectorLoaded {
                        generation,
                        content,
                        result,
                    } => {
                        if content == app.connection.content {
                            app.apply_inspection(generation, result);
                        }
                    }
                    AppEvent::RevisionDiffLoaded {
                        generation,
                        content,
                        result,
                    } => {
                        if content == app.connection.content {
                            app.apply_revision_diff(generation, result);
                        }
                    }
                    AppEvent::ContextResolved { epoch, name } => {
                        app.apply_context_resolved(epoch, name);
                    }
                    AppEvent::KubernetesReady { epoch, result } => {
                        match app.connection.classify(epoch, result.is_ok()) {
                            ConnectionEvent::Stale => {}
                            ConnectionEvent::Initial => match result {
                                Ok(kubernetes) => {
                                    if let Some(context) = kubernetes.context_name() {
                                        app.kube_context = context;
                                    }
                                    app.kubernetes = Some(kubernetes);
                                    app.kubernetes_status = "Kubernetes client ready".into();
                                    if app.upgrade_view {
                                        start_revision_discovery(&mut app, &sender);
                                    }
                                    if app.overview_refresh_due() {
                                        request_overview_refresh(&mut app, &sender, OverviewRefresh::Regular);
                                    }
                                }
                                Err(error) => {
                                    app.kubernetes_status = format!("Kubernetes actions unavailable: {error}");
                                    app.apply_connect_failure(&error);
                                }
                            },
                            ConnectionEvent::Switched => {
                                if let Ok(kubernetes) = result
                                    && app.commit_context_switch()
                                {
                                    app.kubernetes = Some(kubernetes);
                                    request_overview_refresh(&mut app, &sender, OverviewRefresh::Regular);
                                }
                            }
                            ConnectionEvent::SwitchFailed(context) => {
                                app.fail_context_switch(&context, &result.err().unwrap_or_default());
                            }
                        }
                    }
                    AppEvent::ActionFinished { kind, identities, failed, result, refresh, content } => {
                        if !app.accepts_action_result(&kind, content) {
                            continue;
                        }
                        let batch = identities.len() > 1;
                        let succeeded = if batch {
                            app.finish_batch(&kind, &identities, &failed, result)
                        } else {
                            app.finish_action(&kind, identities.into_iter().next(), result)
                        };
                        if succeeded && app.upgrade_view && matches!(kind, ActionKind::UpgradeRevision) {
                            start_revision_discovery(&mut app, &sender);
                        }
                        if refresh && (succeeded || batch) {
                            request_active_refresh(&mut app, cli, &sender, &mut active, false);
                            if let Some(epoch) = app.begin_overview_settle() {
                                schedule_overview_settle(epoch, &sender);
                            }
                        }
                    }
                    AppEvent::Retry { generation }
                        if generation == app.generation
                            && !app.loading
                            && app.auto_refresh_enabled() => {
                        request_refresh(&mut app, cli, &sender, &mut active, false);
                    }
                    AppEvent::Retry { .. } => {}
                    // A failed check is not worth interrupting the user; the
                    // cached release, if any, stays in the header.
                    AppEvent::SelfUpdated(result) => app.finish_self_update(result),
                    AppEvent::UpdateChecked(result) => {
                        if let Ok(release) = result {
                            app.latest_release = Some(release);
                        }
                    }
                }
            }
            _ = refresh.tick(), if !app.loading && app.auto_refresh_enabled() => {
                request_refresh(&mut app, cli, &sender, &mut active, false);
                dirty = true;
            }
            _ = overview_refresh.tick(), if app.overview_auto_refresh_enabled() => {
                request_overview_refresh(&mut app, &sender, OverviewRefresh::Regular);
                dirty = true;
            }
            _ = time::sleep(toast_delay), if toast_active => {
                app.toast = None;
                dirty = true;
            }
        }
    }
    if let Some(token) = active {
        token.cancel();
        time::sleep(Duration::from_millis(800)).await;
    }
    Ok(())
}

async fn handle_ui_action(
    app: &mut App,
    terminal: &mut TerminalGuard,
    cli: &Cli,
    sender: &mpsc::Sender<AppEvent>,
    active: &mut Option<CancellationToken>,
    action: UiAction,
) {
    match action {
        UiAction::None => {}
        UiAction::Refresh => {
            request_active_refresh(app, cli, sender, active, true);
            if app.upgrade_view {
                start_revision_discovery(app, sender);
            }
        }
        UiAction::LeaveTrace => {
            if let Some(token) = active.take() {
                token.cancel();
            }
            request_overview_refresh(app, sender, OverviewRefresh::Regular);
        }
        UiAction::CopyWithStatus(value) => {
            app.status = copy_osc52(&value).map_or_else(
                |error| format!("Copy failed: {error}"),
                |()| format!("Copied {value}"),
            );
        }
        UiAction::CopyWithToast(value) => match copy_osc52(&value) {
            Ok(()) => app.show_toast("● Copied to clipboard"),
            Err(error) => app.status = format!("Copy failed: {error}"),
        },
        UiAction::Edit(target) => {
            if run_edit(terminal, app, cli, target).await {
                request_active_refresh(app, cli, sender, active, false);
            }
        }
        UiAction::SelfUpdate(release) => start_self_update(release, sender),
        UiAction::Inspect(target) => start_inspection(app, target, sender),
        UiAction::DiffRevisions(pair) => start_revision_diff(app, pair, sender),
        UiAction::ConnectContext { epoch, context } => connect_context(cli, epoch, context, sender),
        UiAction::Reconnect { epoch, context } => {
            let mut cli = cli.clone();
            if context.is_some() {
                cli.context = context;
            }
            connect_kubernetes(&cli, epoch, Some(crate::overview::CONNECT_TIMEOUT), sender);
        }
        action => start_action(app, action, sender, cli),
    }
}

fn apply_wheel_batch(app: &mut App, terminal: &mut TerminalGuard, batch: WheelBatch) -> Result<()> {
    let area = terminal.terminal.size()?;
    let action = app.handle_mouse_events(batch.mouse, batch.count, area.into());
    debug_assert!(
        action.is_none(),
        "wheel events must not dispatch resource actions"
    );
    Ok(())
}

pub(super) fn update_refresh_interval(refresh: &mut time::Interval, interval: Duration) {
    if refresh.period() != interval {
        *refresh = time::interval_at(time::Instant::now() + interval, interval);
        refresh.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    }
}

/// How long a connect may take. Only the overview bounds it: a direct trace waits as long as
/// the credential plugin needs.
pub(super) fn connect_policy(mode: &Mode) -> Option<Duration> {
    match mode {
        Mode::Overview => Some(crate::overview::CONNECT_TIMEOUT),
        Mode::Trace(_) => None,
    }
}

fn connect_kubernetes(
    cli: &Cli,
    epoch: u64,
    limit: Option<Duration>,
    sender: &mpsc::Sender<AppEvent>,
) {
    let kubeconfig = cli.kubeconfig.clone();
    let context = cli.context.clone();
    let sender = sender.clone();
    tokio::spawn(async move {
        let named = {
            let (kubeconfig, context) = (kubeconfig.clone(), context.clone());
            tokio::task::spawn_blocking(move || {
                crate::kubernetes::resolve_context_name(kubeconfig.as_deref(), context.as_deref())
            })
            .await
            .ok()
            .flatten()
        };
        let _ = sender
            .send(AppEvent::ContextResolved { epoch, name: named })
            .await;
        let result = crate::overview::connect_within(
            limit,
            Kubernetes::connect(kubeconfig.as_deref(), context.as_deref()),
        )
        .await
        .map_err(|error| error.to_string());
        let _ = sender
            .send(AppEvent::KubernetesReady { epoch, result })
            .await;
    });
}

fn connect_context(cli: &Cli, epoch: u64, context: String, sender: &mpsc::Sender<AppEvent>) {
    let kubeconfig = cli.kubeconfig.clone();
    let sender = sender.clone();
    tokio::spawn(async move {
        let result = crate::overview::connect_within(
            Some(crate::overview::CONNECT_TIMEOUT),
            Kubernetes::connect(kubeconfig.as_deref(), Some(&context)),
        )
        .await
        .map_err(|error| crate::kubernetes::format_error(&error));
        let _ = sender
            .send(AppEvent::KubernetesReady { epoch, result })
            .await;
    });
}

fn start_update_check(sender: &mpsc::Sender<AppEvent>) {
    let sender = sender.clone();
    tokio::spawn(async move {
        let _ = sender
            .send(AppEvent::UpdateChecked(
                crate::update::check()
                    .await
                    .map_err(|error| format!("{error:#}")),
            ))
            .await;
    });
}

fn start_self_update(release: crate::update::Release, sender: &mpsc::Sender<AppEvent>) {
    let sender = sender.clone();
    tokio::spawn(async move {
        let result = crate::install::self_update(&release)
            .await
            .map(|_| release.version)
            .map_err(|error| format!("{error:#}"));
        let _ = sender.send(AppEvent::SelfUpdated(result)).await;
    });
}

pub(super) fn start_revision_discovery(app: &mut App, sender: &mpsc::Sender<AppEvent>) {
    // One discovery at a time; its result refreshes the cache.
    if app.revisions.is_refreshing() {
        return;
    }
    let generation = app.revisions.begin_refresh();
    let Some(kubernetes) = app.kubernetes.clone() else {
        let status = app.kubernetes_status.clone();
        app.apply_revisions(generation, Err(status));
        return;
    };
    let sender = sender.clone();
    let task = tokio::spawn(async move {
        let result = crate::overview::revisions_within(kubernetes.composition_revisions())
            .await
            .map_err(|error| crate::kubernetes::format_error(&error));
        let _ = sender
            .send(AppEvent::RevisionsLoaded { generation, result })
            .await;
    });
    app.revision_task = Some(task.abort_handle());
}

fn start_inspection(app: &mut App, target: Target, sender: &mpsc::Sender<AppEvent>) {
    let generation = app.inspector_generation;
    let Some(kubernetes) = app.kubernetes.clone() else {
        let status = app.kubernetes_status.clone();
        app.apply_inspection(generation, Err(status));
        return;
    };
    let sender = sender.clone();
    let content = app.connection.content;
    tokio::spawn(async move {
        let result = kubernetes
            .inspect(&target)
            .await
            .map_err(|error| crate::kubernetes::format_error(&error));
        let _ = sender
            .send(AppEvent::InspectorLoaded {
                generation,
                content,
                result,
            })
            .await;
    });
}

fn start_revision_diff(
    app: &mut App,
    pair: crate::inspect::RevisionPair,
    sender: &mpsc::Sender<AppEvent>,
) {
    let generation = app.inspector_generation;
    let Some(kubernetes) = app.kubernetes.clone() else {
        let status = app.kubernetes_status.clone();
        app.apply_revision_diff(generation, Err(status));
        return;
    };
    let sender = sender.clone();
    let content = app.connection.content;
    tokio::spawn(async move {
        let result = kubernetes
            .revision_diff(&pair.from, &pair.to)
            .await
            .map_err(|error| crate::kubernetes::format_error(&error));
        let _ = sender
            .send(AppEvent::RevisionDiffLoaded {
                generation,
                content,
                result,
            })
            .await;
    });
}

fn start_action(app: &mut App, action: UiAction, sender: &mpsc::Sender<AppEvent>, cli: &Cli) {
    if matches!(action, UiAction::DiscoverRevisions) {
        start_revision_discovery(app, sender);
        return;
    }
    let Some(kubernetes) = app.kubernetes.clone() else {
        app.status.clone_from(&app.kubernetes_status);
        return;
    };
    let content = app.connection.content;
    let identities: Vec<Identity> = mutation_identities(&action).into_iter().cloned().collect();
    if !identities.is_empty() {
        if app.active_mutations.len() >= 4 {
            app.status = "Four mutations are already running; wait for one to finish".into();
            return;
        }
        if let Some(busy) = identities
            .iter()
            .find(|identity| app.active_mutations.contains(*identity))
        {
            app.status = format!("An action is already running for {busy}");
            return;
        }
        app.active_mutations.extend(identities.iter().cloned());
    }
    if let UiAction::UpgradeRevisions(plans) = &action {
        app.begin_upgrades(plans);
    }
    let context = cli.context.clone();
    let kubeconfig = cli.kubeconfig.clone();
    let sender = sender.clone();
    app.status = ACTION_IN_PROGRESS.into();
    tokio::spawn(async move {
        let (kind, result, failed, refresh) = match action {
            UiAction::Describe(target) => (
                ActionKind::Describe(target.identity.clone()),
                capture_kubectl_describe(
                    &kubernetes,
                    &target,
                    context.as_deref(),
                    kubeconfig.as_deref(),
                )
                .await
                .map(Some),
                Vec::new(),
                false,
            ),
            UiAction::Yaml(target) => (
                ActionKind::Yaml(target.identity.clone()),
                kubernetes.yaml(&target).await.map(Some),
                Vec::new(),
                false,
            ),
            UiAction::Events(target) => (
                ActionKind::Events(target.identity.clone()),
                kubernetes.events(&target).await.map(Some),
                Vec::new(),
                false,
            ),
            UiAction::Delete(targets, propagation) => {
                run_batch_action(
                    ActionKind::Delete(propagation),
                    &targets,
                    |target| &target.identity,
                    |target| kubernetes.delete(target, propagation),
                )
                .await
            }
            UiAction::SetPaused(targets, paused) => {
                run_batch_action(
                    ActionKind::SetPaused(paused),
                    &targets,
                    |target| &target.identity,
                    |target| kubernetes.set_paused(target, paused),
                )
                .await
            }
            UiAction::Reconcile(targets) => {
                run_batch_action(
                    ActionKind::Reconcile,
                    &targets,
                    |target| &target.identity,
                    |target| kubernetes.request_reconcile(target),
                )
                .await
            }
            UiAction::RemoveFinalizers(removals) => {
                run_batch_action(
                    ActionKind::RemoveFinalizers,
                    &removals,
                    |removal| &removal.target.identity,
                    |removal| {
                        kubernetes.remove_finalizers(
                            &removal.target,
                            &removal.expected,
                            &removal.remove,
                        )
                    },
                )
                .await
            }
            UiAction::UpgradeRevisions(plans) => {
                run_batch_action(
                    ActionKind::UpgradeRevision,
                    &plans,
                    |plan| &plan.target.identity,
                    |plan| {
                        kubernetes.upgrade_revision(
                            &plan.target,
                            &plan.composition,
                            &plan.from_name,
                            &plan.to_name,
                        )
                    },
                )
                .await
            }
            UiAction::None
            | UiAction::Refresh
            | UiAction::LeaveTrace
            | UiAction::SelfUpdate(_)
            | UiAction::ConnectContext { .. }
            | UiAction::Reconnect { .. }
            | UiAction::DiscoverRevisions
            | UiAction::Inspect(..)
            | UiAction::DiffRevisions(..)
            | UiAction::Edit(_)
            | UiAction::CopyWithStatus(_)
            | UiAction::CopyWithToast(_) => return,
        };
        let result = result.map_err(|error| crate::kubernetes::format_error(&error));
        let _ = sender
            .send(AppEvent::ActionFinished {
                kind,
                identities,
                failed,
                result,
                refresh,
                content,
            })
            .await;
    });
}

fn mutation_identities(action: &UiAction) -> Vec<&Identity> {
    match action {
        UiAction::Delete(targets, _)
        | UiAction::SetPaused(targets, _)
        | UiAction::Reconcile(targets) => targets.iter().map(|target| &target.identity).collect(),
        UiAction::UpgradeRevisions(plans) => {
            plans.iter().map(|plan| &plan.target.identity).collect()
        }
        UiAction::RemoveFinalizers(removals) => removals
            .iter()
            .map(|removal| &removal.target.identity)
            .collect(),
        _ => Vec::new(),
    }
}

type ActionOutcome = (ActionKind, Result<Option<String>>, Vec<Identity>, bool);

async fn run_batch_action<'a, T, F, Fut>(
    kind: ActionKind,
    items: &'a [T],
    identity: impl Fn(&T) -> &Identity,
    operation: F,
) -> ActionOutcome
where
    F: FnMut(&'a T) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    let (result, failed) = run_batch(items, identity, operation).await;
    (kind, result.map(|()| None), failed, true)
}

/// Runs the operation for each item in order, so a batch occupies one request at a time.
/// A failure never stops the remaining items; every failure is reported, and the failed
/// identities are returned so only those stay marked.
async fn run_batch<'a, T, F, Fut>(
    items: &'a [T],
    identity: impl Fn(&T) -> &Identity,
    mut operation: F,
) -> (Result<()>, Vec<Identity>)
where
    F: FnMut(&'a T) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    if let [item] = items {
        return match operation(item).await {
            Ok(()) => (Ok(()), Vec::new()),
            Err(error) => (Err(error), vec![identity(item).clone()]),
        };
    }
    let mut failures = Vec::new();
    let mut failed = Vec::new();
    for item in items {
        if let Err(error) = operation(item).await {
            failures.push(format!(
                "Resource: {}\n{}",
                identity(item),
                crate::kubernetes::format_error(&error)
            ));
            failed.push(identity(item).clone());
        }
    }
    if failures.is_empty() {
        return (Ok(()), failed);
    }
    (
        Err(anyhow!(
            "{} of {} resources failed; the others succeeded.\n\n{}",
            failures.len(),
            items.len(),
            failures.join("\n\n")
        )),
        failed,
    )
}

fn copy_osc52(value: &str) -> Result<()> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(value);
    let mut stdout = io::stdout();
    write!(stdout, "\x1b]52;c;{encoded}\x07")?;
    stdout.flush()?;
    Ok(())
}

/// Returns whether the edit succeeded; failures are shown in a modal.
async fn run_edit(terminal: &mut TerminalGuard, app: &mut App, cli: &Cli, target: Target) -> bool {
    let identity = target.identity.clone();
    let result = match app.kubernetes.clone() {
        Some(kubernetes) => match kubernetes.check_readable(&target).await {
            Ok(()) => run_kubectl(terminal, app, cli, target, "edit").await,
            Err(error) => Err(error),
        },
        None => Err(anyhow!(KUBERNETES_UNAVAILABLE)),
    };
    match result {
        Ok(()) => {
            app.status = "Edit completed".into();
            true
        }
        Err(error) => {
            app.show_error(
                "Edit failed".into(),
                &format!(
                    "Resource: {identity}\n\n{}\n",
                    crate::kubernetes::format_error(&error)
                ),
            );
            false
        }
    }
}

async fn run_kubectl(
    terminal: &mut TerminalGuard,
    app: &App,
    cli: &Cli,
    target: Target,
    operation: &str,
) -> Result<()> {
    let kubernetes = app.kubernetes.as_ref().context(KUBERNETES_UNAVAILABLE)?;
    let resource = kubernetes.kubectl_resource(&target).await?;
    terminal.suspend()?;
    let mut command = kubectl_command(
        operation,
        &resource,
        target.identity.namespace.as_deref(),
        cli.context.as_deref(),
        cli.kubeconfig.as_deref(),
    );
    let result = command
        .status()
        .await
        .with_context(|| format!("failed to start kubectl {operation}"));
    terminal.resume()?;
    let status = result?;
    if !status.success() {
        return Err(anyhow!("kubectl {operation} exited with {status}"));
    }
    Ok(())
}

async fn capture_kubectl_describe(
    kubernetes: &Kubernetes,
    target: &Target,
    context: Option<&str>,
    kubeconfig: Option<&std::path::Path>,
) -> Result<String> {
    let resource = kubernetes.kubectl_resource(target).await?;
    let mut command = kubectl_command(
        "describe",
        &resource,
        target.identity.namespace.as_deref(),
        context,
        kubeconfig,
    );
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .context("failed to start kubectl describe")?;
    let stdout = child
        .stdout
        .take()
        .context("kubectl stdout was not captured")?;
    let stderr = child
        .stderr
        .take()
        .context("kubectl stderr was not captured")?;
    let stdout = tokio::spawn(read_limited(stdout, DESCRIBE_OUTPUT_LIMIT, "stdout"));
    let stderr = tokio::spawn(read_limited(stderr, DESCRIBE_ERROR_LIMIT, "stderr"));
    let status = time::timeout(DESCRIBE_TIMEOUT, child.wait())
        .await
        .map_err(|_| anyhow!("kubectl describe timed out after 60 seconds"))?
        .context("failed while waiting for kubectl describe")?;
    let stdout = stdout.await.context("kubectl stdout reader stopped")??;
    let stderr = stderr.await.context("kubectl stderr reader stopped")??;
    if !status.success() {
        let diagnostic = String::from_utf8_lossy(&stderr);
        return Err(anyhow!(
            "kubectl describe exited with {}: {}",
            status,
            diagnostic.trim()
        ));
    }
    String::from_utf8(stdout)
        .map(|output| text::sanitize(&output))
        .context("kubectl describe returned non-UTF-8 output")
}

async fn read_limited(
    mut reader: impl tokio::io::AsyncRead + Unpin,
    limit: usize,
    stream: &'static str,
) -> Result<Vec<u8>> {
    let mut output = Vec::with_capacity(limit.min(64 * 1024));
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        if output.len().saturating_add(read) > limit {
            bail!("kubectl describe {stream} exceeded its {limit} byte limit");
        }
        output.extend_from_slice(&buffer[..read]);
    }
    Ok(output)
}

fn kubectl_command(
    operation: &str,
    resource: &str,
    namespace: Option<&str>,
    context: Option<&str>,
    kubeconfig: Option<&std::path::Path>,
) -> tokio::process::Command {
    let mut command = tokio::process::Command::new("kubectl");
    command.args(kubectl_args(
        operation, resource, namespace, context, kubeconfig,
    ));
    command
}

pub(super) fn kubectl_args(
    operation: &str,
    resource: &str,
    namespace: Option<&str>,
    context: Option<&str>,
    kubeconfig: Option<&std::path::Path>,
) -> Vec<std::ffi::OsString> {
    let mut args = vec![operation.into(), resource.into()];
    if let Some(namespace) = namespace {
        args.extend(["--namespace".into(), namespace.into()]);
    }
    if let Some(context) = context {
        args.extend(["--context".into(), context.into()]);
    }
    if let Some(kubeconfig) = kubeconfig {
        args.push("--kubeconfig".into());
        args.push(kubeconfig.as_os_str().to_owned());
    }
    args
}

fn request_active_refresh(
    app: &mut App,
    cli: &Cli,
    sender: &mpsc::Sender<AppEvent>,
    active: &mut Option<CancellationToken>,
    cancel_active: bool,
) {
    match app.screen {
        Screen::Trace => request_refresh(app, cli, sender, active, cancel_active),
        Screen::Overview => request_overview_refresh(app, sender, OverviewRefresh::Regular),
    }
}

/// Why an overview load starts. Only a settle refresh, the quick follow-ups after an action,
/// skips the CompositionRevision discovery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OverviewRefresh {
    Regular,
    Settle,
}

impl OverviewRefresh {
    pub(super) const fn discovers_revisions(self) -> bool {
        matches!(self, Self::Regular)
    }
}

pub(super) fn request_overview_refresh(
    app: &mut App,
    sender: &mpsc::Sender<AppEvent>,
    cause: OverviewRefresh,
) {
    let Some((generation, kubernetes)) = app.begin_overview_refresh() else {
        return;
    };
    if cause.discovers_revisions() {
        start_revision_discovery(app, sender);
    }
    let (scope, retained) = app
        .overview
        .as_ref()
        .map(|overview| (overview.scope.clone(), overview.retained.clone()))
        .unwrap_or_default();
    let sender = sender.clone();
    let task = tokio::spawn(async move {
        let result = load_overview(&kubernetes, scope, retained).await;
        let _ = sender
            .send(AppEvent::OverviewLoaded { generation, result })
            .await;
    });
    app.attach_overview_load(task.abort_handle());
}

pub(super) async fn load_overview(
    kubernetes: &Kubernetes,
    scope: Scope,
    retained: Retained,
) -> Result<OverviewLoad, String> {
    let deadline = tokio::time::Instant::now() + OVERVIEW_LOAD_DEADLINE;
    let discovery = crate::overview::discover_within(
        async {
            kubernetes
                .discover()
                .await
                .map_err(|error| crate::kubernetes::format_error(&error))
        },
        deadline,
    )
    .await?;
    let type_count = discovery.xr_types.len();
    let scope_types = discovery
        .xr_types
        .iter()
        .filter(|xr_type| scope.includes(&xr_type.group))
        .count();
    let scoped =
        crate::overview::fetch_scoped_xrs(&discovery.xr_types, &scope, |types| async move {
            kubernetes.list_xrs(&types, deadline).await
        })
        .await;
    let attempted_types = scoped.attempted.len();
    let attempted = scoped.attempted;
    let mut xrs = crate::overview::xr_fetch_or_timeout(scoped.fetch)?;
    let mut stale = crate::overview::reuse_stale(&mut xrs.skipped, &mut xrs.objects, &retained);
    let groups = crate::overview::group_summaries(
        &discovery.xr_types,
        &crate::overview::listed_types(&attempted, &xrs.skipped),
        &xrs.objects,
    );
    let (kinds, mut unresolved) =
        crate::overview::managed_kinds(&xrs.objects, &discovery.xr_types, &discovery.catalog);
    let mut managed = kubernetes
        .list_managed(&kinds, crate::overview::MANAGED_LABEL_SELECTOR, deadline)
        .await;
    stale.extend(crate::overview::reuse_stale(
        &mut managed.skipped,
        &mut managed.objects,
        &retained,
    ));
    let listed = attempted_types + kinds.len() + unresolved.len();
    let referenced: BTreeSet<(String, String)> = attempted
        .into_iter()
        .chain(
            kinds
                .iter()
                .map(|kind| (kind.group.clone(), kind.kind.clone())),
        )
        .chain(
            unresolved
                .iter()
                .map(|kind| (kind.group.clone(), kind.kind.clone())),
        )
        .collect();
    stale.extend(crate::overview::reuse_stale(
        &mut unresolved,
        &mut managed.objects,
        &retained,
    ));
    let mut skipped = xrs.skipped;
    skipped.extend(unresolved);
    skipped.extend(managed.skipped);
    let keep = crate::overview::listed_types(&referenced, &skipped);
    let parents = crate::overview::fetch_parents(
        &xrs.objects,
        &discovery.catalog,
        &scope,
        Some(deadline),
        |request| async move { kubernetes.get_parent(&request).await },
    )
    .await;
    skipped.extend(parents.skipped);
    let context = parents.objects;
    tokio::task::spawn_blocking(move || {
        let forest = build_forest(xrs.objects, managed.objects, context, &scope);
        let total = forest.total;
        Snapshot::project_forest(forest.roots)
            .map(|snapshot| OverviewLoad {
                retained: crate::overview::Retained::from_snapshot(
                    &snapshot, &keep, &stale, &retained,
                ),
                snapshot,
                type_count,
                scope_types,
                groups,
                listed,
                total,
                skipped,
                stale,
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| format!("overview projection stopped unexpectedly: {error}"))?
}

fn request_refresh(
    app: &mut App,
    cli: &Cli,
    sender: &mpsc::Sender<AppEvent>,
    active: &mut Option<CancellationToken>,
    cancel_active: bool,
) {
    if let Some(token) = active.as_ref() {
        app.refresh_pending = true;
        if cancel_active {
            app.status = "Cancelling current trace...".into();
            token.cancel();
        }
        return;
    }
    app.generation = app.generation.wrapping_add(1);
    app.loading = true;
    let generation = app.generation;
    let token = CancellationToken::new();
    *active = Some(token.clone());
    let sender = sender.clone();
    let config = app.config.trace.clone();
    let request = TraceRequest {
        resource: app.resource.clone(),
        context: cli.context.clone(),
        namespace: app.trace_namespace.clone(),
        kubeconfig: cli.kubeconfig.clone(),
        timeout: app.config.timeout(),
    };
    tokio::spawn(async move {
        let result = match trace::execute(&config, &request, token.clone()).await {
            Ok(output) => {
                let parse = tokio::task::spawn_blocking(move || Snapshot::parse(&output.stdout));
                tokio::select! {
                    result = parse => result
                        .map_err(|error| format!("trace parser stopped unexpectedly: {error}"))
                        .and_then(|result| result.map_err(|error| error.to_string()))
                        .map_or_else(TraceResult::Failed, TraceResult::Snapshot),
                    () = token.cancelled() => TraceResult::Failed("trace refresh cancelled".into()),
                }
            }
            Err(trace::TraceError::ResourceNotFound { .. }) => TraceResult::ResourceNotFound,
            Err(trace::TraceError::Other(error)) => TraceResult::Failed(error.to_string()),
        };
        let _ = sender
            .send(AppEvent::TraceFinished { generation, result })
            .await;
    });
}

fn schedule_overview_settle(epoch: u64, sender: &mpsc::Sender<AppEvent>) {
    for delay in OVERVIEW_SETTLE_DELAYS {
        let sender = sender.clone();
        tokio::spawn(async move {
            time::sleep(delay).await;
            let _ = sender.send(AppEvent::OverviewSettle { epoch }).await;
        });
    }
}

fn schedule_retry(app: &App, sender: &mpsc::Sender<AppEvent>) {
    let generation = app.generation;
    let delay = app.retry_delay;
    let sender = sender.clone();
    tokio::spawn(async move {
        time::sleep(delay).await;
        let _ = sender.send(AppEvent::Retry { generation }).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_forwards_cluster_selection_to_kubectl() {
        let args = kubectl_args(
            "describe",
            "widgets.example.io/example",
            Some("apps"),
            Some("development"),
            Some(std::path::Path::new("/tmp/kube config")),
        );
        assert_eq!(
            args,
            [
                "describe",
                "widgets.example.io/example",
                "--namespace",
                "apps",
                "--context",
                "development",
                "--kubeconfig",
                "/tmp/kube config",
            ]
            .map(std::ffi::OsString::from)
        );
    }
}
