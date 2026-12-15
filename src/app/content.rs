use std::cell::{OnceCell, RefCell};
use std::ops::{Deref, Range};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::render::{case_insensitive_regex, diff_line, styled_content_line};
use super::selection::{
    Viewport, VisualRow, body_offset, paint_row, point_in_row, visual_rows, visual_rows_from,
};
use super::*;

static NEXT_DOCUMENT_ID: AtomicU64 = AtomicU64::new(0);

// Text is immutable for the lifetime of a view, so scrolling never invalidates
// its layout or syntax cache. Opening another document creates a fresh cache.
#[derive(Clone, Debug)]
pub(super) struct TextContent {
    id: u64,
    text: String,
    /// Byte ranges to stress in each line of a diff body, indexed like the lines.
    marks: Option<Arc<[Vec<Range<usize>>]>>,
    line_ranges: OnceCell<Vec<Range<usize>>>,
    cache: RefCell<TextCache>,
}

#[derive(Clone, Debug, Default)]
struct TextCache {
    layout: Option<TextLayout>,
    alt_layout: Option<TextLayout>,
    matches: Option<TextMatches>,
    styling: Option<TextStyling>,
}

#[derive(Clone, Debug)]
struct TextMatches {
    query: String,
    width: u16,
    wrapped: bool,
    rows: Arc<[usize]>,
}

#[derive(Clone, Debug)]
struct TextLayout {
    width: u16,
    wrapped: bool,
    starts: Vec<usize>,
    rows: usize,
    max_line_width: usize,
}

#[derive(Clone, Debug)]
struct TextStyling {
    kind: ContentKind,
    query: String,
    palette: crate::theme::Palette,
    colors_enabled: bool,
    lines: Vec<Option<Line<'static>>>,
}

impl TextLayout {
    fn is_for(&self, width: u16, wrapped: bool) -> bool {
        self.width == width && self.wrapped == wrapped
    }

    fn line_at(&self, visual_row: usize) -> Option<usize> {
        self.starts
            .partition_point(|start| *start <= visual_row)
            .checked_sub(1)
    }
}

impl TextCache {
    // Two slots: toggling wrap flips between them instead of rebuilding.
    fn layout(&mut self, text: &str, width: u16, wrapped: bool) -> &TextLayout {
        if self
            .layout
            .as_ref()
            .is_none_or(|layout| !layout.is_for(width, wrapped))
        {
            if self
                .alt_layout
                .as_ref()
                .is_some_and(|layout| layout.is_for(width, wrapped))
            {
                std::mem::swap(&mut self.layout, &mut self.alt_layout);
                return self.layout.as_ref().unwrap();
            }
            let mut starts = Vec::new();
            let mut rows = 0;
            let mut max_line_width = 0;
            for line in text.lines() {
                starts.push(rows);
                max_line_width = max_line_width.max(line.width());
                rows += if wrapped {
                    visual_rows(line, width, true).len().max(1)
                } else {
                    1
                };
            }
            self.alt_layout = self.layout.take();
            self.layout = Some(TextLayout {
                width,
                wrapped,
                starts,
                rows,
                max_line_width,
            });
        }
        self.layout.as_ref().unwrap()
    }

    fn style(&mut self, line_count: usize, kind: ContentKind, query: &str, theme: &Theme) {
        if self.styling.as_ref().is_none_or(|styling| {
            styling.kind != kind
                || styling.query != query
                || styling.palette != theme.palette
                || styling.colors_enabled != theme.colors_enabled
        }) {
            self.styling = Some(TextStyling {
                kind,
                query: query.into(),
                palette: theme.palette,
                colors_enabled: theme.colors_enabled,
                lines: vec![None; line_count],
            });
        }
    }
}

impl TextContent {
    pub(super) fn id(&self) -> u64 {
        self.id
    }

    fn line_ranges(&self) -> &[Range<usize>] {
        self.line_ranges.get_or_init(|| {
            self.text
                .lines()
                .map(|line| {
                    let start = line.as_ptr() as usize - self.text.as_ptr() as usize;
                    start..start + line.len()
                })
                .collect()
        })
    }

    pub(super) fn scroll_bounds(&self, width: u16, height: u16, wrapped: bool) -> (u16, u16) {
        let mut cache = self.cache.borrow_mut();
        let layout = cache.layout(&self.text, width, wrapped);
        let vertical = layout.rows.saturating_sub(usize::from(height));
        let horizontal = if wrapped {
            0
        } else {
            layout.max_line_width.saturating_sub(usize::from(width))
        };
        (
            vertical.try_into().unwrap_or(u16::MAX),
            horizontal.try_into().unwrap_or(u16::MAX),
        )
    }

    fn line_rows(&self, line: usize, width: u16, wrapped: bool) -> Vec<VisualRow> {
        let ranges = self.line_ranges();
        let start = ranges[line].start;
        let end = ranges
            .get(line + 1)
            .map_or(self.text.len(), |next| next.start);
        visual_rows_from(&self.text[start..end], start, width, wrapped)
    }

    /// Visual rows that start a line containing a case-insensitive match of
    /// `query`, in the same row space as `scroll_bounds` and `render`.
    pub(super) fn match_rows(
        &self,
        query: &str,
        width: u16,
        wrapped: bool,
    ) -> Option<Arc<[usize]>> {
        if query.is_empty() {
            return None;
        }
        let mut cache = self.cache.borrow_mut();
        if let Some(cached) = &cache.matches
            && cached.query == query
            && cached.width == width
            && cached.wrapped == wrapped
        {
            return Some(Arc::clone(&cached.rows));
        }
        let expression = case_insensitive_regex(query)?;
        let starts = &cache.layout(&self.text, width, wrapped).starts;
        let rows: Arc<[usize]> = self
            .line_ranges()
            .iter()
            .enumerate()
            .filter(|(_, range)| expression.is_match(&self.text[range.start..range.end]))
            .map(|(line, _)| starts[line])
            .collect();
        cache.matches = Some(TextMatches {
            query: query.into(),
            width,
            wrapped,
            rows: Arc::clone(&rows),
        });
        Some(rows)
    }

    pub(super) fn selection_point_at(
        &self,
        body: Rect,
        (column, row): (u16, u16),
        viewport: Viewport,
        clamp: bool,
    ) -> Option<SelectionPoint> {
        let (column_offset, row_offset) = body_offset(body, column, row, clamp)?;
        let mut cache = self.cache.borrow_mut();
        let layout = cache.layout(&self.text, body.width, viewport.wrapped);
        let visual_row = (usize::from(viewport.vertical) + usize::from(row_offset))
            .min(layout.rows.saturating_sub(1));
        let line = layout.line_at(visual_row)?;
        let rows = self.line_rows(line, body.width, viewport.wrapped);
        point_in_row(
            rows.get(visual_row - layout.starts[line])?,
            viewport.horizontal.saturating_add(column_offset),
            clamp,
        )
    }

    pub(super) fn render_selection(
        &self,
        frame: &mut ratatui::Frame<'_>,
        body: Rect,
        selection: TextSelection,
        viewport: Viewport,
        theme: &Theme,
    ) {
        if body.is_empty() {
            return;
        }
        let range = selection.range();
        let mut cache = self.cache.borrow_mut();
        let layout = cache.layout(&self.text, body.width, viewport.wrapped);
        let top = usize::from(viewport.vertical);
        let bottom = top + usize::from(body.height);
        let first = layout.line_at(top).unwrap_or(0);
        let ranges = self.line_ranges();
        for (line, &first_row) in layout.starts.iter().enumerate().skip(first) {
            if first_row >= bottom {
                break;
            }
            let source = &ranges[line];
            if source.end <= range.start || source.start >= range.end {
                continue;
            }
            let rows = self.line_rows(line, body.width, viewport.wrapped);
            for (index, row) in rows.iter().enumerate() {
                let visual_row = first_row + index;
                if visual_row < top {
                    continue;
                }
                if visual_row >= bottom {
                    break;
                }
                paint_row(
                    frame,
                    body,
                    (visual_row - top) as u16,
                    row,
                    &range,
                    viewport.horizontal,
                    theme,
                );
            }
        }
    }

    pub(super) fn render(
        &self,
        frame: &mut ratatui::Frame<'_>,
        body: Rect,
        kind: ContentKind,
        query: &str,
        viewport: Viewport,
        theme: &Theme,
    ) {
        let Viewport {
            vertical: vertical_scroll,
            horizontal: horizontal_scroll,
            wrapped,
        } = viewport;
        let mut cache = self.cache.borrow_mut();
        let layout = cache.layout(&self.text, body.width, wrapped);
        let scroll = usize::from(vertical_scroll);
        let first = layout
            .starts
            .partition_point(|start| *start <= scroll)
            .saturating_sub(1);
        let last = layout
            .starts
            .partition_point(|start| *start < scroll + usize::from(body.height));
        let offset = layout
            .starts
            .get(first)
            .map_or(0, |start| scroll.saturating_sub(*start));
        let visible = first.min(last)..last;
        let visible_starts = layout.starts[visible.clone()].to_vec();
        let end_row = layout.starts.get(last).copied().unwrap_or(layout.rows);
        let ranges = self.line_ranges();
        cache.style(ranges.len(), kind, query, theme);
        // Borrow only the visible logical lines; neither restyling nor cloning
        // the entire document is necessary to draw another scroll position.
        let styling = cache.styling.as_mut().unwrap();
        for (index, range) in ranges.iter().enumerate().take(last).skip(first.min(last)) {
            styling.lines[index].get_or_insert_with(|| {
                let line = &self.text[range.clone()];
                let styled = match &self.marks {
                    Some(marks) if kind == ContentKind::Diff => diff_line(
                        line,
                        marks.get(index).map_or(&[], Vec::as_slice),
                        query,
                        theme,
                    ),
                    _ => styled_content_line(line, kind, query, theme),
                };
                Line::from(
                    styled
                        .spans
                        .into_iter()
                        .map(|span| Span::styled(span.content.into_owned(), span.style))
                        .collect::<Vec<_>>(),
                )
                .style(styled.style)
            });
        }
        let lines = styling.lines[first.min(last)..last]
            .iter()
            .map(|line| {
                let line = line.as_ref().unwrap();
                Line::from(
                    line.spans
                        .iter()
                        .map(|span| Span::styled(span.content.as_ref(), span.style))
                        .collect::<Vec<_>>(),
                )
                .style(line.style)
            })
            .collect::<Vec<_>>();
        // A Paragraph styles only the cells it writes, so a row background (a diff row)
        // is painted across the full body width first, on every visual row of the line.
        for (position, line) in lines.iter().enumerate() {
            if line.style.bg.is_none() {
                continue;
            }
            let top = visible_starts[position];
            let bottom = visible_starts.get(position + 1).copied().unwrap_or(end_row);
            for visual in top.max(scroll)..bottom.min(scroll + usize::from(body.height)) {
                let y = body.y + u16::try_from(visual - scroll).unwrap_or(u16::MAX);
                frame
                    .buffer_mut()
                    .set_style(Rect::new(body.x, y, body.width, 1), line.style);
            }
        }
        let mut paragraph = Paragraph::new(lines)
            .scroll((offset.try_into().unwrap_or(u16::MAX), horizontal_scroll));
        if wrapped {
            paragraph = paragraph.wrap(Wrap { trim: false });
        }
        frame.render_widget(paragraph, body);
    }
}

impl Deref for TextContent {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl From<String> for TextContent {
    fn from(text: String) -> Self {
        Self {
            id: NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed),
            text,
            marks: None,
            line_ranges: OnceCell::default(),
            cache: RefCell::default(),
        }
    }
}

impl From<crate::revision_diff::DiffBody> for TextContent {
    fn from(body: crate::revision_diff::DiffBody) -> Self {
        Self {
            marks: Some(body.emphasis.into()),
            ..body.text.into()
        }
    }
}

impl From<&str> for TextContent {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl PartialEq for TextContent {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for TextContent {}

impl PartialEq<str> for TextContent {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn theme() -> Theme {
        Theme::resolve_for_mode(
            &Config::default().skin,
            crate::config::ColorMode::Always,
            false,
            Some(terminal_colorsaurus::ThemeMode::Dark.into()),
        )
        .unwrap()
    }

    #[test]
    fn cached_viewport_matches_full_paragraph_at_every_scroll_position() {
        let content = TextContent::from(concat!(
            "# comment\r\n",
            "kind: Example\r\n",
            "\r\n",
            "value: one word another word with trailing spaces   \n",
            "unicode: 界界 e\u{301} 👩‍💻 👨‍👩‍👧‍👦\n",
            "   deeply: indented value with words\n",
            "long: abcdefghijklmnopqrstuvwxyz0123456789\n",
            "   \n",
            "flag: true\n",
        ));
        let theme = theme();
        for width in [8, 12, 32] {
            for wrapped in [false, true] {
                for query in ["", "word", "true"] {
                    let (max_scroll, _) = content.scroll_bounds(width, 3, wrapped);
                    let mut cached = Terminal::new(TestBackend::new(width, 3)).unwrap();
                    let mut reference = Terminal::new(TestBackend::new(width, 3)).unwrap();
                    for scroll in 0..=max_scroll + 3 {
                        let horizontal = if wrapped { 0 } else { 3 };
                        cached
                            .draw(|frame| {
                                content.render(
                                    frame,
                                    frame.area(),
                                    ContentKind::Yaml,
                                    query,
                                    Viewport {
                                        vertical: scroll,
                                        horizontal,
                                        wrapped,
                                    },
                                    &theme,
                                );
                            })
                            .unwrap();
                        reference
                            .draw(|frame| {
                                let lines = content
                                    .lines()
                                    .map(|line| {
                                        styled_content_line(line, ContentKind::Yaml, query, &theme)
                                    })
                                    .collect::<Vec<_>>();
                                let mut paragraph =
                                    Paragraph::new(lines).scroll((scroll, horizontal));
                                if wrapped {
                                    paragraph = paragraph.wrap(Wrap { trim: false });
                                }
                                frame.render_widget(paragraph, frame.area());
                            })
                            .unwrap();
                        assert_eq!(
                            cached.backend().buffer(),
                            reference.backend().buffer(),
                            "width={width} wrapped={wrapped} query={query} scroll={scroll}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn scrolling_reuses_layout_and_styles_only_visible_lines() {
        let content = TextContent::from("key: a value\n".repeat(1_000));
        let theme = theme();
        let mut terminal = Terminal::new(TestBackend::new(30, 4)).unwrap();
        terminal
            .draw(|frame| {
                content.render(
                    frame,
                    frame.area(),
                    ContentKind::Yaml,
                    "",
                    Viewport {
                        vertical: 0,
                        horizontal: 0,
                        wrapped: true,
                    },
                    &theme,
                );
            })
            .unwrap();
        let layout_pointer;
        let styled_pointer;
        {
            let cache = content.cache.borrow();
            layout_pointer = cache.layout.as_ref().unwrap().starts.as_ptr();
            let styling = cache.styling.as_ref().unwrap();
            assert_eq!(
                styling.lines.iter().filter(|line| line.is_some()).count(),
                4
            );
            styled_pointer = styling.lines[0].as_ref().unwrap().spans[0].content.as_ptr();
        }
        for height in 1..=10 {
            content.scroll_bounds(30, height, true);
        }
        terminal
            .draw(|frame| {
                content.render(
                    frame,
                    frame.area(),
                    ContentKind::Yaml,
                    "",
                    Viewport {
                        vertical: 1,
                        horizontal: 0,
                        wrapped: true,
                    },
                    &theme,
                );
            })
            .unwrap();
        {
            let cache = content.cache.borrow();
            assert_eq!(
                cache.layout.as_ref().unwrap().starts.as_ptr(),
                layout_pointer
            );
            let styling = cache.styling.as_ref().unwrap();
            assert_eq!(
                styling.lines.iter().filter(|line| line.is_some()).count(),
                5
            );
            assert_eq!(
                styling.lines[0].as_ref().unwrap().spans[0].content.as_ptr(),
                styled_pointer
            );
        }
        terminal
            .draw(|frame| {
                content.render(
                    frame,
                    frame.area(),
                    ContentKind::Yaml,
                    "value",
                    Viewport {
                        vertical: 1,
                        horizontal: 0,
                        wrapped: true,
                    },
                    &theme,
                );
            })
            .unwrap();
        let cache = content.cache.borrow();
        assert_eq!(
            cache.layout.as_ref().unwrap().starts.as_ptr(),
            layout_pointer
        );
        let styling = cache.styling.as_ref().unwrap();
        assert!(styling.lines[0].is_none());
        assert_eq!(
            styling.lines.iter().filter(|line| line.is_some()).count(),
            4
        );
    }

    #[test]
    fn cached_styles_invalidate_for_theme_color_mode_and_content_kind() {
        use ratatui::style::Color;

        let content = TextContent::from("key: value");
        let mut theme = theme();
        let mut terminal = Terminal::new(TestBackend::new(30, 4)).unwrap();
        for (kind, colors_enabled, sky) in [
            (ContentKind::Yaml, true, Color::Red),
            (ContentKind::Yaml, true, Color::Green),
            (ContentKind::Yaml, false, Color::Green),
            (ContentKind::Describe, true, Color::Green),
        ] {
            theme.colors_enabled = colors_enabled;
            theme.palette.set("sky", sky);
            terminal
                .draw(|frame| {
                    content.render(
                        frame,
                        frame.area(),
                        kind,
                        "",
                        Viewport {
                            vertical: 0,
                            horizontal: 0,
                            wrapped: true,
                        },
                        &theme,
                    );
                })
                .unwrap();
            let expected = if colors_enabled && kind == ContentKind::Yaml {
                sky
            } else {
                Color::Reset
            };
            assert_eq!(
                terminal.backend().buffer().cell((0, 0)).unwrap().fg,
                expected
            );
        }
    }

    #[test]
    fn cached_bounds_invalidate_for_width_and_wrap_changes() {
        let content = TextContent::from("words words words words words\n\nend\n");
        let narrow = content.scroll_bounds(8, 2, true).0;
        let wide = content.scroll_bounds(40, 2, true).0;
        assert!(narrow > wide);
        assert_eq!(content.scroll_bounds(8, 2, false), (1, 21));
        assert_eq!(content.scroll_bounds(8, 2, true).0, narrow);
    }

    #[test]
    fn modal_scroll_is_clamped_to_last_viewport() {
        let content = TextContent::from("one\ntwo\nthree\nfour");
        assert_eq!(content.scroll_bounds(80, 2, false).0, 2);
        let content = TextContent::from("0123456789");
        assert_eq!(content.scroll_bounds(5, 1, true).0, 1);
        assert_eq!(content.scroll_bounds(6, 1, false).1, 4);
    }
}
