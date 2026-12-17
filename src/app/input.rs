use super::inspector::inspector_key_tab;
use super::overview_render::{context_picker_viewport, scope_picker_viewport};
use super::render::*;
use super::screen::OVERVIEW_UNAVAILABLE;
use super::selection::*;
use super::state::{Change, chosen_finalizers, finalizer_removals};
use super::*;

fn vertical_wheel_delta(mouse: MouseEvent, count: usize) -> Option<isize> {
    if mouse.modifiers.contains(KeyModifiers::SHIFT) {
        return None;
    }
    let distance = count.saturating_mul(3).try_into().unwrap_or(isize::MAX);
    match mouse.kind {
        MouseEventKind::ScrollUp => Some(-distance),
        MouseEventKind::ScrollDown => Some(distance),
        _ => None,
    }
}

fn scroll_vertical(scroll: u16, delta: isize, max_scroll: u16) -> u16 {
    Scroller::with_offset(usize::from(scroll), usize::from(max_scroll))
        .scroll_by(delta)
        .offset_u16()
}

impl App {
    pub(super) fn clear_tree_interaction(&mut self) {
        self.tree_selection = None;
        self.last_tree_click = None;
    }

    pub(super) fn clamp_tree_horizontal_scroll(&mut self, terminal_area: Rect) {
        let Some(tree_area) = self.tree_area(terminal_area) else {
            self.clear_tree_interaction();
            return;
        };
        let offset = if self.resource_horizontal_scroll == 0 {
            0
        } else {
            tree_table_plan(self, tree_area, &self.visible_shared()).map_or(0, |plan| {
                plan.horizontal_layout(self.resource_horizontal_scroll)
                    .offset
            })
        };
        if offset != self.resource_horizontal_scroll
            || self
                .tree_selection
                .as_ref()
                .is_some_and(|selection| selection.area != tree_area)
        {
            self.clear_tree_interaction();
        }
        self.resource_horizontal_scroll = offset;
    }

    fn scroll_tree_horizontal(&mut self, terminal_area: Rect, right: bool, count: usize) {
        if self.tree_area(terminal_area).is_none() {
            return;
        }
        self.clamp_tree_horizontal_scroll(terminal_area);
        self.resource_horizontal_scroll = if right {
            self.resource_horizontal_scroll
                .saturating_add(count.saturating_mul(4))
        } else {
            self.resource_horizontal_scroll
                .saturating_sub(count.saturating_mul(4))
        };
        self.clamp_tree_horizontal_scroll(terminal_area);
        self.clear_tree_interaction();
    }

    pub(super) fn handle_mouse(
        &mut self,
        mouse: MouseEvent,
        terminal_area: Rect,
    ) -> Option<UiAction> {
        self.handle_mouse_events(mouse, 1, terminal_area)
    }

    pub(super) fn handle_mouse_events(
        &mut self,
        mouse: MouseEvent,
        count: usize,
        terminal_area: Rect,
    ) -> Option<UiAction> {
        if matches!(mouse.kind, MouseEventKind::Down(_) | MouseEventKind::Up(_)) {
            self.text_drag = None;
        }
        if self.help.is_some() {
            self.handle_help_mouse(mouse, count, terminal_area);
            return None;
        }
        if self.modal.is_none() {
            let action = self.handle_tree_mouse(mouse, count, terminal_area);
            self.apply_deferred_snapshot();
            return action;
        }
        if matches!(self.modal, Some(Modal::ContextMenu { .. })) {
            return self.handle_context_menu_mouse(mouse, terminal_area);
        }
        self.handle_text_modal_mouse(mouse, count, terminal_area)
    }

    fn handle_help_mouse(&mut self, mouse: MouseEvent, count: usize, terminal_area: Rect) {
        let area = self.help_area(terminal_area);
        let body = ContentLayout::new(area, ContentKind::Help, 0).body;
        if area.contains((mouse.column, mouse.row).into())
            && let Some(delta) = vertical_wheel_delta(mouse, count)
            && let Some(help) = &mut self.help
        {
            let (max_scroll, _) =
                help.content
                    .scroll_bounds(body.width, body.height, help.state.wrapped);
            help.state.vertical_scroll =
                scroll_vertical(help.state.vertical_scroll, delta, max_scroll);
        }
    }

    fn handle_text_modal_mouse(
        &mut self,
        mouse: MouseEvent,
        count: usize,
        terminal_area: Rect,
    ) -> Option<UiAction> {
        let header_rows = self.modal.as_ref().map_or(0, Modal::header_rows);
        let (content, kind, state, modal_selection) =
            self.modal.as_mut().and_then(Modal::text_view_mut)?;
        let body = content_layout(terminal_area, kind, header_rows).body;
        if let Some(delta) = vertical_wheel_delta(mouse, count) {
            if content_modal_area(terminal_area, kind).contains((mouse.column, mouse.row).into()) {
                let (max_scroll, _) = content.scroll_bounds(body.width, body.height, state.wrapped);
                state.vertical_scroll = scroll_vertical(state.vertical_scroll, delta, max_scroll);
                if self
                    .text_drag
                    .as_ref()
                    .is_some_and(|drag| drag.document == content.id())
                {
                    if let Some(active) = modal_selection
                        && let Some(point) = content.selection_point_at(
                            body,
                            (mouse.column, mouse.row),
                            state.viewport(),
                            true,
                        )
                    {
                        active.focus = point;
                    }
                    if let Some(drag) = &mut self.text_drag {
                        drag.mouse.column = mouse.column;
                        drag.mouse.row = mouse.row;
                        drag.next_scroll = Instant::now() + SELECTION_SCROLL_INTERVAL;
                    }
                } else {
                    *modal_selection = None;
                }
            }
            return None;
        }
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                *modal_selection = content
                    .selection_point_at(body, (mouse.column, mouse.row), state.viewport(), false)
                    .map(|point| TextSelection {
                        anchor: point,
                        focus: point,
                        dragged: false,
                    });
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(active) = modal_selection
                    && let Some(point) = content.selection_point_at(
                        body,
                        (mouse.column, mouse.row),
                        state.viewport(),
                        true,
                    )
                {
                    active.focus = point;
                    active.dragged = true;
                    if let Some(drag) = &mut self.text_drag
                        && drag.document == content.id()
                    {
                        drag.mouse = mouse;
                    } else {
                        self.text_drag = Some(TextDrag {
                            document: content.id(),
                            mouse,
                            next_scroll: Instant::now() + SELECTION_SCROLL_INTERVAL,
                        });
                    }
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let mut active = modal_selection.take()?;
                if !active.dragged {
                    return None;
                }
                if let Some(point) = content.selection_point_at(
                    body,
                    (mouse.column, mouse.row),
                    state.viewport(),
                    true,
                ) {
                    active.focus = point;
                }
                let range = active.range();
                *modal_selection = Some(active);
                if !range.is_empty() {
                    return Some(UiAction::CopyWithToast(content[range].to_owned()));
                }
            }
            _ => {}
        }
        None
    }

    // Terminals need not emit more drag events while the pointer is stationary.
    // Drive edge scrolling from the frame clock instead of mouse movement.
    pub(super) fn scroll_text_drag(&mut self, terminal_area: Rect, now: Instant) -> bool {
        let Some(drag) = &mut self.text_drag else {
            return false;
        };
        let header_rows = self.modal.as_ref().map_or(0, Modal::header_rows);
        let Some((content, kind, state, Some(active))) =
            self.modal.as_mut().and_then(Modal::text_view_mut)
        else {
            self.text_drag = None;
            return false;
        };
        if drag.document != content.id() {
            self.text_drag = None;
            return false;
        }
        let body = content_layout(terminal_area, kind, header_rows).body;
        if body.is_empty() || now < drag.next_scroll {
            return false;
        }
        let delta = if drag.mouse.row <= body.y {
            -1
        } else if drag.mouse.row >= body.bottom().saturating_sub(1) {
            1
        } else {
            return false;
        };
        drag.next_scroll = now + SELECTION_SCROLL_INTERVAL;
        let (max_scroll, _) = content.scroll_bounds(body.width, body.height, state.wrapped);
        let next = scroll_vertical(state.vertical_scroll, delta, max_scroll);
        if next == state.vertical_scroll {
            return false;
        }
        state.vertical_scroll = next;
        if let Some(point) = content.selection_point_at(
            body,
            (drag.mouse.column, drag.mouse.row),
            state.viewport(),
            true,
        ) {
            active.focus = point;
        }
        true
    }

    pub(super) fn handle_context_menu_mouse(
        &mut self,
        mouse: MouseEvent,
        terminal_area: Rect,
    ) -> Option<UiAction> {
        let Some(Modal::ContextMenu {
            target,
            paused,
            items,
            column,
            row,
            pressed,
        }) = &self.modal
        else {
            return None;
        };
        let target = target.clone();
        let paused = *paused;
        let items = items.clone();
        let menu = context_menu_area_with(terminal_area, *column, *row, &items);
        let inner = Block::default().borders(Borders::ALL).inner(menu);
        let selected = (mouse.column >= inner.x
            && mouse.column < inner.x.saturating_add(inner.width)
            && mouse.row >= inner.y
            && mouse.row < inner.y.saturating_add(inner.height))
        .then(|| usize::from(mouse.row - inner.y));
        let pressed = *pressed;
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(Modal::ContextMenu { pressed, .. }) = &mut self.modal {
                    *pressed = selected;
                }
                if selected.is_none() {
                    self.modal = None;
                }
                return None;
            }
            MouseEventKind::Up(MouseButton::Left) if selected == pressed => {}
            MouseEventKind::Up(MouseButton::Left) => {
                self.modal = None;
                return None;
            }
            _ => return None,
        }
        self.modal = None;
        let (action, _) = *items.get(selected?)?;
        let changes_resource = matches!(
            action,
            ContextAction::Edit | ContextAction::Pause | ContextAction::Reconcile
        );
        if changes_resource
            && !self.ensure_writable(match action {
                ContextAction::Edit => Change::Edit,
                ContextAction::Pause => Change::Pause,
                _ => Change::Reconcile,
            })
        {
            return None;
        }
        match action {
            ContextAction::Yaml => Some(UiAction::Yaml(target)),
            ContextAction::Status => {
                self.show_status(&target.identity);
                None
            }
            ContextAction::Events => Some(UiAction::Events(target)),
            ContextAction::Describe => Some(UiAction::Describe(target)),
            ContextAction::Composition => {
                Some(self.begin_inspector(target, InspectorTab::Composition))
            }
            ContextAction::Xrd => Some(self.begin_inspector(target, InspectorTab::Xrd)),
            ContextAction::Edit if self.screen == Screen::Overview => {
                self.status = OVERVIEW_UNAVAILABLE.into();
                None
            }
            ContextAction::Edit => Some(UiAction::Edit(target)),
            ContextAction::Pause => Some(UiAction::SetPaused(vec![target], !paused)),
            ContextAction::Reconcile => Some(UiAction::Reconcile(vec![target])),
            ContextAction::Separator => None,
            ContextAction::MarkUpgrade => {
                self.mark_upgrade(&target, true);
                None
            }
            ContextAction::UnmarkUpgrade => {
                self.mark_upgrade(&target, false);
                None
            }
            ContextAction::ReviewUpgrade => {
                self.review_upgrade_for(&target);
                None
            }
        }
    }

    pub(super) fn handle_tree_mouse(
        &mut self,
        mouse: MouseEvent,
        count: usize,
        terminal_area: Rect,
    ) -> Option<UiAction> {
        if !self.captures_mouse() {
            return None;
        }
        let tree_area = self.tree_area(terminal_area)?;
        if mouse.column >= tree_area.x
            && mouse.column < tree_area.right()
            && mouse.row >= tree_area.y
            && mouse.row < tree_area.bottom()
            && self.handle_tree_wheel(mouse, count, terminal_area, tree_area)
        {
            return None;
        }
        let body = Block::default().borders(Borders::ALL).inner(tree_area);
        let rendered = rendered_tree(self, tree_area)?;

        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.press_tree(mouse, tree_area, body, rendered);
            }
            MouseEventKind::Drag(MouseButton::Left) => self.drag_tree(mouse, body),
            MouseEventKind::Up(MouseButton::Left) => {
                return self.release_tree(mouse, body, &rendered);
            }
            MouseEventKind::Down(MouseButton::Right) => {
                self.open_tree_context_menu(mouse, body, &rendered);
            }
            _ => {}
        }
        None
    }

    fn handle_tree_wheel(
        &mut self,
        mouse: MouseEvent,
        count: usize,
        terminal_area: Rect,
        tree_area: Rect,
    ) -> bool {
        let right = match mouse.kind {
            MouseEventKind::ScrollLeft => Some(false),
            MouseEventKind::ScrollRight => Some(true),
            MouseEventKind::ScrollUp if mouse.modifiers.contains(KeyModifiers::SHIFT) => {
                Some(false)
            }
            MouseEventKind::ScrollDown if mouse.modifiers.contains(KeyModifiers::SHIFT) => {
                Some(true)
            }
            _ => None,
        };
        if let Some(right) = right {
            self.scroll_tree_horizontal(terminal_area, right, count);
            return true;
        }
        if let Some(delta) = vertical_wheel_delta(mouse, count) {
            self.clear_tree_interaction();
            self.move_selection(delta);
            self.ensure_selection_visible(usize::from(tree_area.height.saturating_sub(3)));
            return true;
        }
        false
    }

    fn press_tree(
        &mut self,
        mouse: MouseEvent,
        tree_area: Rect,
        body: Rect,
        rendered: RenderedTree,
    ) {
        let content_rows = u16::try_from(rendered.row_count)
            .unwrap_or(u16::MAX)
            .saturating_add(1);
        if mouse.row < body.y || mouse.row >= body.y.saturating_add(content_rows.min(body.height)) {
            self.tree_selection = None;
            return;
        }
        // The checkbox column exists only while something is marked.
        if !self.active_marks().is_empty()
            && mouse.column >= body.x
            && mouse.column < body.x.saturating_add(3)
            && let Some(position) = clicked_tree_position(
                body,
                mouse.column,
                mouse.row,
                rendered.start,
                rendered.row_count,
            )
        {
            self.toggle_mark_at(position);
            self.clear_tree_interaction();
            return;
        }
        self.tree_selection = rendered
            .content
            .selection_point_at(body, (mouse.column, mouse.row), TREE_VIEWPORT, false)
            .map(|point| TreeSelection {
                text: TextSelection {
                    anchor: point,
                    focus: point,
                    dragged: false,
                },
                content: rendered.content,
                area: tree_area,
                selecting: true,
            });
    }

    fn drag_tree(&mut self, mouse: MouseEvent, body: Rect) {
        self.last_tree_click = None;
        if let Some(active) = &mut self.tree_selection
            && let Some(point) = active.content.selection_point_at(
                body,
                (mouse.column, mouse.row),
                TREE_VIEWPORT,
                true,
            )
        {
            active.text.focus = point;
            active.text.dragged = true;
        }
    }

    fn release_tree(
        &mut self,
        mouse: MouseEvent,
        body: Rect,
        rendered: &RenderedTree,
    ) -> Option<UiAction> {
        let mut active = self.tree_selection.take()?;
        active.selecting = false;
        if !active.text.dragged {
            if let Some(position) = clicked_tree_position(
                body,
                mouse.column,
                mouse.row,
                rendered.start,
                rendered.row_count,
            ) {
                self.set_selection(position);
                let identity = self.selection.identity.clone()?;
                let now = Instant::now();
                let double_click = self.last_tree_click.as_ref().is_some_and(|click| {
                    click.identity == identity
                        && now.duration_since(click.at) <= DOUBLE_CLICK_INTERVAL
                });
                if double_click {
                    self.last_tree_click = None;
                    return self.selected_target().map(UiAction::Yaml);
                }
                self.last_tree_click = Some(TreeClick { identity, at: now });
            }
            return None;
        }
        if let Some(point) =
            active
                .content
                .selection_point_at(body, (mouse.column, mouse.row), TREE_VIEWPORT, true)
        {
            active.text.focus = point;
        }
        let range = active.text.range();
        let value =
            (!range.is_empty()).then(|| UiAction::CopyWithToast(active.content[range].to_owned()));
        self.tree_selection = Some(active);
        value
    }

    fn open_tree_context_menu(&mut self, mouse: MouseEvent, body: Rect, rendered: &RenderedTree) {
        let Some(position) = clicked_tree_position(
            body,
            mouse.column,
            mouse.row,
            rendered.start,
            rendered.row_count,
        ) else {
            return;
        };
        self.set_selection(position);
        self.clear_tree_interaction();
        let Some(target) = self.selected_target() else {
            return;
        };
        let paused = self.selected_node().is_some_and(|node| node.paused);
        let items = if self.upgrade_view {
            let available = self
                .selected_index()
                .and_then(|index| self.upgrade_info_at(index))
                .is_some_and(|info| info.plan.is_some());
            upgrade_context_menu_items(
                available,
                self.upgrade_marked.contains_key(&target.identity),
                self.config.read_only,
            )
        } else {
            let inspectable = self
                .selected_node()
                .is_some_and(|node| crate::inspect::classify(&node.object).is_some());
            context_menu_items(paused, inspectable)
        };
        self.modal = Some(Modal::ContextMenu {
            target,
            paused,
            items,
            column: mouse.column,
            row: mouse.row,
            pressed: None,
        });
    }

    pub(super) fn captures_mouse(&self) -> bool {
        if self.help.is_some() {
            return true;
        }
        match &self.modal {
            Some(Modal::Text { .. } | Modal::Inspector { .. }) => true,
            Some(Modal::ContextMenu { .. }) => true,
            Some(
                Modal::Delete { .. }
                | Modal::PauseChoice { .. }
                | Modal::HiddenMarks { .. }
                | Modal::SelfUpdate { .. }
                | Modal::UpgradeReview { .. }
                | Modal::Finalizers { .. }
                | Modal::FinalizerReview { .. }
                | Modal::SkinPicker { .. }
                | Modal::HealthPicker { .. }
                | Modal::ExcludePicker { .. }
                | Modal::ContextPicker { .. }
                | Modal::ScopePicker { .. },
            ) => false,
            None => {
                self.mode != InputMode::Command && self.snapshot.is_some() && !self.resource_missing
            }
        }
    }

    pub(super) fn handle_key(&mut self, key: KeyEvent, terminal_area: Rect) -> UiAction {
        if key.kind != KeyEventKind::Press {
            return UiAction::None;
        }
        self.text_drag = None;
        if self.modal.is_none() {
            self.clear_tree_interaction();
        }
        if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
            self.quit = true;
            return UiAction::None;
        }
        if self.help.is_some() {
            return self.handle_help_key(key, terminal_area);
        }
        if self.modal.is_some() {
            return self.handle_modal_key(key, terminal_area);
        }
        if self.resource_missing {
            return self.handle_missing_resource_key(key);
        }
        match self.mode {
            InputMode::Command => self.handle_command_key(key),
            InputMode::Filter | InputMode::Find => self.handle_prompt_key(key, terminal_area),
            InputMode::Normal => self.handle_normal_key(key, terminal_area),
        }
    }

    fn handle_text_view_key(&mut self, key: KeyEvent, terminal_area: Rect) -> UiAction {
        if key.code == KeyCode::Char('?') && self.can_open_help() {
            self.open_help();
            return UiAction::None;
        }
        if let Some(Modal::Inspector { tab, state, .. }) = &self.modal
            && state.search_input.is_none()
            && let Some(next) = inspector_key_tab(key, *tab)
        {
            self.switch_inspector_tab(next);
            return UiAction::None;
        }
        if matches!(self.modal, Some(Modal::Inspector { .. }))
            && key.code == KeyCode::Char('d')
            && key.modifiers == KeyModifiers::NONE
            && !matches!(&self.modal, Some(Modal::Inspector { state, .. }) if state.search_input.is_some())
        {
            return self.toggle_inspector_diff();
        }
        let header_rows = self.modal.as_ref().map_or(0, Modal::header_rows);
        let Some((content, kind, state, _)) = self.modal.as_mut().and_then(Modal::text_view_mut)
        else {
            return UiAction::None;
        };
        let body = content_layout(terminal_area, kind, header_rows).body;
        match state.handle_key(key, content, kind, (body.width, body.height)) {
            TextModalAction::Close => self.modal = None,
            find @ (TextModalAction::FindFirst
            | TextModalAction::FindNext
            | TextModalAction::FindPrevious) => {
                let direction = match find {
                    TextModalAction::FindFirst => (false, true),
                    TextModalAction::FindNext => (false, false),
                    _ => (true, false),
                };
                move_modal_match(
                    content,
                    &state.query,
                    &mut state.vertical_scroll,
                    direction,
                    body.width,
                    state.wrapped,
                );
            }
            TextModalAction::Copy => {
                let text: &str = content;
                return UiAction::CopyWithToast(text.to_owned());
            }
            TextModalAction::None => {}
        }
        UiAction::None
    }

    fn handle_modal_key(&mut self, key: KeyEvent, terminal_area: Rect) -> UiAction {
        let page_size = terminal_area.height.saturating_sub(6) as usize;
        let Some(modal) = &mut self.modal else {
            return UiAction::None;
        };

        match modal {
            Modal::Text { .. } | Modal::Inspector { .. } => {
                return self.handle_text_view_key(key, terminal_area);
            }
            Modal::Delete {
                targets,
                propagation,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
                KeyCode::Char('c') if key.modifiers == KeyModifiers::NONE => {
                    *propagation = propagation.next();
                }
                KeyCode::Enter => {
                    let action = UiAction::Delete(targets.clone(), *propagation);
                    self.modal = None;
                    return action;
                }
                _ => {}
            },
            Modal::UpgradeReview { plans, .. } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
                KeyCode::Enter => {
                    let action = UiAction::UpgradeRevisions(plans.clone());
                    self.modal = None;
                    return action;
                }
                _ => {}
            },
            Modal::SelfUpdate { release } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
                KeyCode::Enter => {
                    let release = release.clone();
                    self.modal = None;
                    self.begin_self_update(&release);
                    return UiAction::SelfUpdate(release);
                }
                _ => {}
            },
            Modal::HiddenMarks { bulk, .. } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
                KeyCode::Enter => {
                    let bulk = bulk.clone();
                    self.modal = None;
                    return self.apply_bulk(bulk);
                }
                _ => {}
            },
            Modal::PauseChoice { targets, pause, .. } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
                KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k') => *pause = !*pause,
                KeyCode::Enter => {
                    let action = UiAction::SetPaused(targets.clone(), *pause);
                    self.modal = None;
                    return action;
                }
                _ => {}
            },
            Modal::Finalizers {
                targets,
                names,
                selected,
                cursor,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
                KeyCode::Down | KeyCode::Char('j') => {
                    *cursor = cursor.saturating_add(1).min(names.len().saturating_sub(1));
                }
                KeyCode::Up | KeyCode::Char('k') => *cursor = cursor.saturating_sub(1),
                KeyCode::Char(' ') => {
                    if !selected.remove(cursor) {
                        selected.insert(*cursor);
                    }
                }
                KeyCode::Enter if !selected.is_empty() => {
                    self.modal = Some(Modal::FinalizerReview {
                        targets: std::mem::take(targets),
                        names: std::mem::take(names),
                        selected: std::mem::take(selected),
                        cursor: *cursor,
                        scroll: 0,
                    });
                }
                _ => {}
            },
            Modal::FinalizerReview {
                targets,
                names,
                selected,
                cursor,
                scroll,
            } => {
                let chosen = chosen_finalizers(names, selected);
                let last = finalizer_review_lines(targets, &chosen)
                    .len()
                    .saturating_sub(1);
                let page = page_size.max(1);
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
                    KeyCode::Backspace | KeyCode::Left => {
                        self.modal = Some(Modal::Finalizers {
                            targets: std::mem::take(targets),
                            names: std::mem::take(names),
                            selected: std::mem::take(selected),
                            cursor: *cursor,
                        });
                    }
                    KeyCode::Enter => {
                        let action =
                            UiAction::RemoveFinalizers(finalizer_removals(targets, &chosen));
                        self.modal = None;
                        return action;
                    }
                    _ => {
                        if let Some(step) = nav::nav_key(key) {
                            let max = u16::try_from(last).unwrap_or(u16::MAX);
                            *scroll = nav::apply_scroll(*scroll, step, page, max);
                        }
                    }
                }
            }
            Modal::ContextMenu { .. } => {
                if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
                    self.modal = None;
                }
            }
            Modal::SkinPicker { selected, original } => {
                let mut picker =
                    ListPicker::with_cursor(*selected, crate::theme::BUILTIN_NAMES.len());
                match picker.handle_key(key, 10) {
                    ListPickerAction::Close => {
                        self.theme = original.clone();
                        self.modal = None;
                    }
                    ListPickerAction::Select(index) => {
                        let name = crate::theme::BUILTIN_NAMES[index].to_owned();
                        // Restore first so a failed save leaves the previous skin.
                        self.theme = original.clone();
                        self.modal = None;
                        self.apply_skin(&name);
                    }
                    ListPickerAction::None => {
                        let cursor = picker.cursor();
                        if cursor != *selected {
                            *selected = cursor;
                            let name = crate::theme::BUILTIN_NAMES[cursor];
                            self.preview_skin(name);
                        }
                    }
                }
            }
            Modal::ScopePicker {
                groups,
                loaded: _,
                selection,
                filter,
                cursor,
                scroll,
            } => {
                let rows = scope_picker::rows(groups, selection, filter);
                let viewport = scope_picker_viewport(terminal_area, rows.len());
                let last = rows.len().saturating_sub(1);
                match (key.code, key.modifiers) {
                    (KeyCode::Esc, _) => {
                        self.modal = None;
                        return UiAction::None;
                    }
                    (KeyCode::Enter, _) => {
                        let applied = selection.applied(rows.get(*cursor), groups);
                        self.modal = None;
                        return match applied {
                            Ok(scope) => self.apply_scope(scope),
                            Err(error) => {
                                self.status = text::sanitize(&format!("Invalid scope: {error}"));
                                UiAction::None
                            }
                        };
                    }
                    (KeyCode::Up, _) | (KeyCode::Char('k'), KeyModifiers::CONTROL) => {
                        *cursor = cursor.saturating_sub(1);
                    }
                    (KeyCode::Down, _) | (KeyCode::Char('j'), KeyModifiers::CONTROL) => {
                        *cursor = (*cursor + 1).min(last);
                    }
                    (KeyCode::PageUp, _) => *cursor = cursor.saturating_sub(viewport),
                    (KeyCode::PageDown, _) => *cursor = (*cursor + viewport).min(last),
                    (KeyCode::Char(' '), KeyModifiers::NONE) => {
                        if let Some(row) = rows.get(*cursor).cloned() {
                            selection.toggle(&row, groups);
                        }
                    }
                    (KeyCode::Backspace, _) => {
                        filter.pop();
                        *cursor = 0;
                    }
                    (KeyCode::Char(character), modifiers)
                        if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                    {
                        filter.push(character);
                        *cursor = 0;
                    }
                    _ => {}
                }
                let shown = scope_picker::rows(groups, selection, filter).len();
                *cursor = (*cursor).min(shown.saturating_sub(1));
                *scroll = Scroller::with_offset(*scroll, shown.saturating_sub(viewport))
                    .ensure_visible(*cursor, viewport)
                    .offset();
            }
            Modal::ContextPicker {
                entries,
                current,
                filter,
                cursor,
                scroll,
            } => {
                let rows = contexts::matching(entries, filter);
                let viewport = context_picker_viewport(terminal_area, entries.len());
                let last = rows.len().saturating_sub(1);
                match (key.code, key.modifiers) {
                    (KeyCode::Esc, _) => {
                        self.modal = None;
                        return UiAction::None;
                    }
                    (KeyCode::Enter, _) => {
                        let chosen = rows.get(*cursor).map(|index| entries[*index].name.clone());
                        let current = current.clone();
                        self.modal = None;
                        return match chosen {
                            Some(name) => self.begin_context_switch(&name, current.as_deref()),
                            None => UiAction::None,
                        };
                    }
                    (KeyCode::Up, _) | (KeyCode::Char('k'), KeyModifiers::CONTROL) => {
                        *cursor = cursor.saturating_sub(1);
                    }
                    (KeyCode::Down, _) | (KeyCode::Char('j'), KeyModifiers::CONTROL) => {
                        *cursor = (*cursor + 1).min(last);
                    }
                    (KeyCode::PageUp, _) => *cursor = cursor.saturating_sub(viewport),
                    (KeyCode::PageDown, _) => *cursor = (*cursor + viewport).min(last),
                    (KeyCode::Backspace, _) => {
                        filter.pop();
                        *cursor = 0;
                    }
                    (KeyCode::Char(character), modifiers)
                        if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                    {
                        filter.push(character);
                        *cursor = 0;
                    }
                    _ => {}
                }
                let shown = contexts::matching(entries, filter).len();
                *cursor = (*cursor).min(shown.saturating_sub(1));
                *scroll = Scroller::with_offset(*scroll, shown.saturating_sub(viewport))
                    .ensure_visible(*cursor, viewport)
                    .offset();
            }
            Modal::HealthPicker { selected } => {
                let mut picker = ListPicker::with_cursor(*selected, HEALTH_FILTERS.len());
                match picker.handle_key(key, 3) {
                    ListPickerAction::Close => self.modal = None,
                    ListPickerAction::Select(index) => {
                        self.modal = None;
                        self.apply_health_filter(HEALTH_FILTERS[index]);
                    }
                    ListPickerAction::None => *selected = picker.cursor(),
                }
            }
            Modal::ExcludePicker {
                kinds,
                excluded,
                cursor,
                scroll,
            } => {
                let viewport = usize::from(
                    exclude_picker_area(terminal_area, kinds.len())
                        .height
                        .saturating_sub(3),
                )
                .max(1);
                let mut picker = ListPicker::with_cursor(*cursor, kinds.len());
                match picker.handle_key(key, viewport) {
                    ListPickerAction::Close => {
                        self.modal = None;
                        return UiAction::None;
                    }
                    ListPickerAction::Select(_) => {
                        self.excluded_kinds.clone_from(excluded);
                        let count = self.excluded_kinds.len();
                        self.status = if count == 0 {
                            "All resource kinds shown".into()
                        } else {
                            format!("{} excluded", crate::text::counted(count, "resource kind"))
                        };
                        self.modal = None;
                        self.set_selection(self.selection.visible_index);
                        return UiAction::None;
                    }
                    ListPickerAction::None => {
                        match key.code {
                            KeyCode::Char(' ') => {
                                if let Some(kind) = kinds.get(picker.cursor())
                                    && !excluded.remove(kind)
                                {
                                    excluded.insert(kind.clone());
                                }
                            }
                            KeyCode::Char('a') => excluded.clear(),
                            KeyCode::Char('x') => {
                                excluded.extend(kinds.iter().cloned());
                            }
                            KeyCode::Char('o') => {
                                if let Some(visible) = kinds.get(picker.cursor()).cloned() {
                                    excluded.extend(kinds.iter().cloned());
                                    excluded.remove(&visible);
                                }
                            }
                            _ => {}
                        }
                        *cursor = picker.cursor();
                        let max_scroll = kinds.len().saturating_sub(viewport);
                        *scroll = Scroller::with_offset(*scroll, max_scroll)
                            .ensure_visible(*cursor, viewport)
                            .offset();
                    }
                }
            }
        }
        UiAction::None
    }

    fn handle_missing_resource_key(&mut self, key: KeyEvent) -> UiAction {
        match key.code {
            KeyCode::Char('q') => {
                self.quit = true;
                UiAction::None
            }
            KeyCode::Char('r') => UiAction::Refresh,
            KeyCode::Char('?') => {
                self.open_help();
                UiAction::None
            }
            KeyCode::Esc if self.trace_from_overview() => self.return_to_overview(),
            _ => UiAction::None,
        }
    }

    fn handle_help_key(&mut self, key: KeyEvent, terminal_area: Rect) -> UiAction {
        let area = self.help_area(terminal_area);
        let body = ContentLayout::new(area, ContentKind::Help, 0).body;
        let Some(help) = &mut self.help else {
            return UiAction::None;
        };
        let action = if key.code == KeyCode::Char('?') && help.state.search_input.is_none() {
            TextModalAction::Close
        } else {
            help.state.handle_key(
                key,
                &help.content,
                ContentKind::Help,
                (body.width, body.height),
            )
        };
        match action {
            TextModalAction::Close => self.help = None,
            find @ (TextModalAction::FindFirst
            | TextModalAction::FindNext
            | TextModalAction::FindPrevious) => {
                let direction = match find {
                    TextModalAction::FindFirst => (false, true),
                    TextModalAction::FindNext => (false, false),
                    _ => (true, false),
                };
                move_modal_match(
                    &help.content,
                    &help.state.query,
                    &mut help.state.vertical_scroll,
                    direction,
                    body.width,
                    help.state.wrapped,
                );
            }
            TextModalAction::Copy | TextModalAction::None => {}
        }
        UiAction::None
    }

    fn handle_command_key(&mut self, key: KeyEvent) -> UiAction {
        let entries = self.palette_entries();
        let mut follow_up = UiAction::None;
        match key.code {
            KeyCode::Esc => self.leave_prompt(),
            KeyCode::Enter => {
                let selected = self.palette_selected.min(entries.len().saturating_sub(1));
                if let Some(entry) = entries.get(selected) {
                    follow_up = self.execute_palette_action(entry.action.clone());
                }
            }
            KeyCode::Down | KeyCode::Up => {
                if !entries.is_empty() {
                    self.palette_selected = nav::wrap_step(
                        self.palette_selected,
                        key.code == KeyCode::Down,
                        entries.len(),
                    );
                }
            }
            KeyCode::Backspace => {
                self.input.pop();
                self.palette_selected = 0;
            }
            KeyCode::Char(character) => {
                self.input.push(character);
                self.palette_selected = 0;
            }
            _ => {}
        }
        follow_up
    }

    fn handle_prompt_key(&mut self, key: KeyEvent, terminal_area: Rect) -> UiAction {
        let page_size = self.tree_viewport(terminal_area);
        match key.code {
            KeyCode::Esc => {
                self.restore_prompt_value();
                self.leave_prompt();
            }
            KeyCode::Enter => self.submit_input(),
            KeyCode::Backspace => {
                self.input.pop();
                self.apply_prompt_value();
            }
            KeyCode::Char(character) => {
                self.input.push(character);
                self.apply_prompt_value();
            }
            _ => {}
        }
        self.ensure_selection_visible(page_size);
        UiAction::None
    }

    fn handle_normal_key(&mut self, key: KeyEvent, terminal_area: Rect) -> UiAction {
        let page_size = self.tree_viewport(terminal_area);
        if self.upgrade_view && self.handle_upgrade_key(key) {
            self.ensure_selection_visible(page_size);
            return UiAction::None;
        }
        match (key.code, key.modifiers) {
            (KeyCode::Char('q'), _) => {
                self.quit = true;
            }
            (KeyCode::Char('d' | 'x'), KeyModifiers::CONTROL) | (KeyCode::Char('e'), _)
                if self.screen == Screen::Overview =>
            {
                self.status = OVERVIEW_UNAVAILABLE.into();
            }
            (KeyCode::Char('d'), KeyModifiers::CONTROL) => self.request_delete(),
            (KeyCode::Char(' '), KeyModifiers::NONE) => self.toggle_mark(),
            (KeyCode::Char('x'), KeyModifiers::CONTROL) => self.request_finalizers(),
            (KeyCode::Char('t'), KeyModifiers::NONE) if self.screen == Screen::Overview => {
                return self.open_selected_trace();
            }
            (KeyCode::Enter, _) => self.show_resource_details(),
            (KeyCode::Char('a'), KeyModifiers::NONE) if self.screen == Screen::Overview => {
                self.mark_available_upgrades();
            }
            (KeyCode::Char('u'), KeyModifiers::NONE) if self.screen == Screen::Overview => {
                self.request_upgrade_review();
            }
            (KeyCode::Right, KeyModifiers::SHIFT) | (KeyCode::Char('l'), KeyModifiers::NONE) => {
                self.scroll_tree_horizontal(terminal_area, true, 1);
            }
            (KeyCode::Left, KeyModifiers::SHIFT) | (KeyCode::Char('h'), KeyModifiers::NONE) => {
                self.scroll_tree_horizontal(terminal_area, false, 1);
            }
            (KeyCode::Char('L'), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                self.show_logical_name = !self.show_logical_name;
                self.clamp_tree_horizontal_scroll(terminal_area);
            }
            (KeyCode::Char('X'), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                self.show_external_name = !self.show_external_name;
                self.clamp_tree_horizontal_scroll(terminal_area);
            }
            (KeyCode::Char('M'), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                self.show_management_policies = !self.show_management_policies;
                self.clamp_tree_horizontal_scroll(terminal_area);
            }
            (KeyCode::Char('H'), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                self.cycle_health_filter();
            }
            (KeyCode::Right, _) => self.expand_or_child(),
            (KeyCode::Left, _) => self.collapse_or_parent(),
            (KeyCode::Char(']'), _) => self.expand_all(),
            (KeyCode::Char('['), _) => self.collapse_all(),
            (KeyCode::Char('/'), _) => {
                self.begin_prompt(InputMode::Filter, self.filter.clone());
            }
            (KeyCode::Char('v'), KeyModifiers::NONE) if self.screen == Screen::Overview => {
                self.toggle_upgradable_only();
            }
            (KeyCode::Char(':'), _) => self.open_palette(),
            (KeyCode::Char('f'), KeyModifiers::CONTROL) => {
                self.begin_prompt(InputMode::Find, self.find.clone());
            }
            (KeyCode::Char('n'), _) => self.find_next(false),
            (KeyCode::Char('N'), _) => self.find_next(true),
            (KeyCode::Esc, _) if !self.marked.is_empty() => self.marked.clear(),
            (KeyCode::Esc, _) if self.trace_from_overview() && !self.has_view_filters() => {
                return self.return_to_overview();
            }
            (KeyCode::Esc, _) => {
                self.filter.clear();
                self.find.clear();
                self.kind_filter = None;
                self.health_filter = HealthFilter::All;
                if std::mem::take(&mut self.upgradable_only) {
                    self.status = "Showing all resources".into();
                }
                self.set_selection(self.selection.visible_index);
            }
            (KeyCode::Char('?'), _) => self.open_help(),
            (KeyCode::Char('P'), _) => {
                self.paused = !self.paused;
                self.status = if self.paused {
                    "Automatic refresh paused".into()
                } else {
                    "Automatic refresh resumed".into()
                };
            }
            (KeyCode::Char('d'), _) => {
                if let Some(target) = self.selected_target() {
                    return UiAction::Describe(target);
                }
            }
            (KeyCode::Char('y'), _) => {
                if let Some(target) = self.selected_target() {
                    return UiAction::Yaml(target);
                }
            }
            (KeyCode::Char('s'), _) => {
                if let Some(identity) = self.selection.identity.clone() {
                    self.show_status(&identity);
                }
            }
            (KeyCode::Char('E'), _) => {
                if let Some(target) = self.selected_target() {
                    return UiAction::Events(target);
                }
            }
            (KeyCode::Char('e'), _) => {
                if self.ensure_writable(Change::Edit)
                    && let Some(target) = self.selected_target()
                {
                    return UiAction::Edit(target);
                }
            }
            (KeyCode::Char('i'), KeyModifiers::NONE) => {
                return self.request_inspector(InspectorTab::Composition);
            }
            (KeyCode::Char('I'), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                return self.request_inspector(InspectorTab::Xrd);
            }
            (KeyCode::Char('c'), _) => {
                if let Some(target) = self.selected_target() {
                    return UiAction::CopyWithStatus(target.identity.to_string());
                }
            }
            (KeyCode::Char('p'), _) => return self.request_pause_toggle(),
            (KeyCode::Char('f'), KeyModifiers::NONE) => return self.request_reconcile(),
            (KeyCode::Char('r'), _) => return self.refresh_or_reconnect(),
            _ => match nav::nav_key(key) {
                Some(nav::Nav::Line(step)) => self.move_selection(step),
                Some(nav::Nav::Page(step)) => self.move_selection(step * page_size.cast_signed()),
                Some(nav::Nav::Top) => self.set_selection(0),
                Some(nav::Nav::Bottom) => {
                    self.set_selection(self.visible_shared().len().saturating_sub(1));
                }
                None => {}
            },
        }
        self.ensure_selection_visible(page_size);
        UiAction::None
    }
}
