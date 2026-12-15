use std::ops::{Range, RangeInclusive};

use crate::domain::ThemeColors;
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag};
use rune::{Color, LineFill, Span};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageEmbed {
    pub line_end: usize,
    pub range: Range<usize>,
    pub alt: String,
    pub src: String,
}

#[derive(Clone, Debug, Default)]
pub struct LiveDecorations {
    pub spans: Vec<Span>,
    pub strikes: Vec<(usize, usize, Option<Color>)>,
    pub conceal: Vec<Range<usize>>,
    pub replacements: Vec<(Range<usize>, String)>,
    pub line_fills: Vec<LineFill>,
    pub links: Vec<rune::Link>,
    pub images: Vec<ImageEmbed>,
}

fn rgb(c: [u8; 3]) -> Color {
    Color::srgb(u32::from_be_bytes([0, c[0], c[1], c[2]]))
}

pub fn compute_raw_spans(text: &str, colors: &ThemeColors) -> Vec<Span> {
    decorate(text, None, colors).spans
}

pub fn compute_live_decorations(
    text: &str,
    active_lines: RangeInclusive<usize>,
    colors: &ThemeColors,
) -> LiveDecorations {
    decorate(text, Some(active_lines), colors)
}

fn events(text: &str) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
    Parser::new_ext(text, options).into_offset_iter()
}

fn is_fence(event: &Event<'_>) -> bool {
    matches!(
        event,
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_)))
    )
}

pub(crate) const TASK_CHECKBOX_SIZE: f32 = 20.0;
const UNCHECKED_CHECKBOX_ALPHA: f32 = 0.55;

/// Unchecked task checkboxes use a faded tone of the theme's muted text color,
/// shared by Live Preview markers and Read mode checkbox outlines.
pub(crate) fn unchecked_checkbox_color(colors: &ThemeColors) -> Color {
    rgb(colors.text_muted).alpha(UNCHECKED_CHECKBOX_ALPHA)
}

struct TaskMarker {
    bracket: usize,
    len: usize,
    checked: bool,
}

fn task_marker(src: &str) -> Option<TaskMarker> {
    let rest = src.strip_prefix(['-', '+', '*'])?;
    let task = rest.trim_start_matches([' ', '\t']);
    if task.len() == rest.len() {
        return None;
    }
    let checked = match task.get(..3)? {
        "[x]" | "[X]" => true,
        "[ ]" | "[~]" => false,
        _ => return None,
    };
    let tail = &task[3..];
    if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
        return None;
    }
    let bracket = src.len() - task.len();
    Some(TaskMarker {
        bracket,
        len: bracket + 3 + usize::from(tail.starts_with(' ')),
        checked,
    })
}

fn fenced_at(text: &str, byte: usize) -> bool {
    events(text).any(|(event, range)| range.contains(&byte) && is_fence(&event))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskEnter {
    pub range: Range<usize>,
    pub insert: String,
    pub caret: usize,
}

pub fn task_enter(text: &str, start: usize, end: usize) -> Option<TaskEnter> {
    let len = text.len();
    let start = text.floor_char_boundary(start.min(len));
    let end = text.floor_char_boundary(end.clamp(start, len));
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[start..].find('\n').map_or(len, |i| start + i);
    let content_end = if line_end > line_start && text.as_bytes()[line_end - 1] == b'\r' {
        line_end - 1
    } else {
        line_end
    };
    if end > content_end {
        return None;
    }
    let src = &text[line_start..content_end];
    let indent = src.len() - src.trim_start_matches([' ', '\t']).len();
    let bullet = line_start + indent;
    let marker = task_marker(&text[bullet..content_end])?;
    let bracket = bullet + marker.bracket;
    let marker_end = bullet + marker.len;
    if start < marker_end || fenced_at(text, bracket) {
        return None;
    }
    if text[marker_end..content_end].trim().is_empty() {
        return Some(TaskEnter {
            range: line_start..content_end,
            insert: String::new(),
            caret: line_start,
        });
    }
    let before_box = &text[line_start..bracket];
    let mut prefix = String::with_capacity(before_box.len() + 5);
    prefix.push_str(before_box);
    prefix.push_str("[ ] ");
    let insert = format!("\n{prefix}");
    let caret = start + insert.len();
    Some(TaskEnter {
        range: start..end,
        insert,
        caret,
    })
}

pub fn task_checkbox_at_byte(text: &str, byte: usize) -> Option<(usize, bool)> {
    let bytes = text.as_bytes();
    bytes.get(byte)?;
    let start = bytes[..byte]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let line = text[start..].lines().next()?;
    let src = line.trim_start_matches([' ', '\t']);
    let bullet = start + line.len() - src.len();
    let marker = task_marker(src)?;
    if !(bullet..bullet + marker.len).contains(&byte) || fenced_at(text, byte) {
        return None;
    }
    Some((bullet + marker.bracket, !marker.checked))
}

pub fn toggle_task_checkbox(text: &mut String, marker_offset: usize, checked: bool) -> bool {
    if !matches!(
        text.as_bytes()
            .get(marker_offset..marker_offset.saturating_add(3)),
        Some([b'[', b' ' | b'x' | b'X' | b'~', b']'])
    ) {
        return false;
    }
    text.replace_range(
        marker_offset + 1..marker_offset + 2,
        if checked { "x" } else { " " },
    );
    true
}

pub fn link_at_byte(text: &str, byte: usize) -> Option<String> {
    events(text).find_map(|(event, range)| match event {
        Event::Start(Tag::Link { dest_url, .. }) if range.contains(&byte) => {
            Some(dest_url.into_string())
        }
        _ => None,
    })
}

pub fn image_sources(text: &str) -> Vec<String> {
    if !text.contains("![") {
        return Vec::new();
    }
    events(text)
        .filter_map(|(event, _)| match event {
            Event::Start(Tag::Image { dest_url, .. }) => Some(dest_url.into_string()),
            _ => None,
        })
        .collect()
}

/// Rewrite authored link ranges onto the display bytes `rune::TextEdit` will draw for the same
/// `conceal` and `replacements`, dropping links whose mapped range collapses.
///
/// Mirrors `rune_edit::DisplayMap::model_to_display`/`model_to_display_end` for the sorted,
/// disjoint decorations `compute_live_decorations` produces, without building a `DisplayMap` or
/// cloning the field, so Preview can map links in place every frame.
pub fn map_links_to_display(
    links: &mut Vec<rune::Link>,
    conceal: &[Range<usize>],
    replacements: &[(Range<usize>, String)],
    model_len: usize,
) {
    if links.is_empty() {
        return;
    }
    let spans = display_spans(conceal, replacements, model_len);
    links.retain_mut(|link| {
        let start = map_model_byte(&spans, model_len, link.start as usize, false);
        let end = map_model_byte(&spans, model_len, link.end as usize, true);
        if start >= end {
            return false;
        }
        link.start = start as u32;
        link.end = end as u32;
        true
    });
}

/// `(model, display)` spans laid out as `rune_edit::DisplayMap` lays them out: sorted and
/// disjoint, with adjacent zero-width conceals merged while replacements stay distinct.
fn display_spans(
    conceal: &[Range<usize>],
    replacements: &[(Range<usize>, String)],
    model_len: usize,
) -> Vec<(Range<usize>, Range<usize>)> {
    let mut sorted: Vec<(Range<usize>, usize)> =
        Vec::with_capacity(conceal.len() + replacements.len());
    for r in conceal {
        let (start, end) = (r.start.min(model_len), r.end.min(model_len));
        if start < end {
            sorted.push((start..end, 0));
        }
    }
    for (r, text) in replacements {
        let (start, end) = (r.start.min(model_len), r.end.min(model_len));
        if start < end {
            sorted.push((start..end, text.len()));
        }
    }
    // Conceals sort before replacements sharing their range, matching Rune's precedence.
    sorted.sort_unstable_by_key(|(r, len)| (r.start, r.end, *len != 0));
    let mut spans: Vec<(Range<usize>, Range<usize>)> = Vec::with_capacity(sorted.len());
    let mut model_pos = 0;
    let mut display_pos = 0;
    for (r, display_len) in sorted {
        if r.start < model_pos {
            continue;
        }
        if display_len == 0
            && let Some((model, display)) = spans.last_mut()
            && display.start == display.end
            && r.start <= model.end
        {
            model.end = model.end.max(r.end);
            model_pos = model.end;
            continue;
        }
        display_pos += r.start - model_pos;
        let start = display_pos;
        display_pos = start + display_len;
        spans.push((r.clone(), start..display_pos));
        model_pos = r.end;
    }
    spans
}

fn map_model_byte(
    spans: &[(Range<usize>, Range<usize>)],
    model_len: usize,
    model_byte: usize,
    end: bool,
) -> usize {
    let m = model_byte.min(model_len);
    if spans.is_empty() {
        return m;
    }
    let idx = if end {
        spans.partition_point(|(model, _)| model.end <= m)
    } else {
        spans.partition_point(|(model, _)| model.end < m || (model.end == m && model.start < m))
    };
    if let Some((model, display)) = spans.get(idx)
        && (m > model.start && m < model.end || m == model.start && model.start == model.end)
    {
        return if end { display.end } else { display.start };
    }
    match idx.checked_sub(1).and_then(|k| spans.get(k)) {
        Some((model, display)) => display.end + (m - model.end),
        None => m,
    }
}

struct Editor<'a> {
    text: &'a str,
    lines: Vec<Range<usize>>,
    active: Option<RangeInclusive<usize>>,
    colors: &'a ThemeColors,
    out: LiveDecorations,
}

// Find the outer label even when a link wraps an image or nested brackets.
fn label_end(src: &str) -> Option<usize> {
    if src.starts_with('<') {
        return src.strip_suffix('>').map(str::len);
    }
    let mut depth = 0usize;
    let mut bytes = src.bytes().enumerate();
    while let Some((i, b)) = bytes.next() {
        match b {
            b'\\' => {
                bytes.next();
            }
            b'[' => depth += 1,
            b']' if depth == 1 => return Some(i),
            b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

fn decorate(
    text: &str,
    active: Option<RangeInclusive<usize>>,
    colors: &ThemeColors,
) -> LiveDecorations {
    if text.len() > u32::MAX as usize {
        return LiveDecorations::default();
    }
    let mut start = 0;
    let lines = text
        .split('\n')
        .map(|line| {
            let range = start..start + line.trim_end_matches('\r').len();
            start += line.len() + 1;
            range
        })
        .collect();
    let mut editor = Editor {
        text,
        lines,
        active,
        colors,
        out: LiveDecorations::default(),
    };
    let mut fences = Vec::new();
    let mut image_stack = Vec::new();
    let mut image_depth = 0usize;
    let mut links = Vec::new();
    for (event, r) in events(text) {
        match &event {
            Event::Start(Tag::Image { dest_url, .. }) => {
                editor.image(&r, dest_url);
                image_depth += 1;
                if editor.active.is_some() {
                    let line_end =
                        editor.lines[editor.line(r.end.saturating_sub(1).min(text.len()))].end;
                    image_stack.push(editor.out.images.len());
                    editor.out.images.push(ImageEmbed {
                        line_end,
                        range: r.clone(),
                        alt: String::new(),
                        src: dest_url.to_string(),
                    });
                }
                continue;
            }
            Event::End(pulldown_cmark::TagEnd::Image) => {
                image_depth = image_depth.saturating_sub(1);
                image_stack.pop();
                continue;
            }
            Event::Text(value) | Event::Code(value) if image_depth > 0 => {
                for &index in &image_stack {
                    editor.out.images[index].alt.push_str(value);
                }
                continue;
            }
            Event::Start(Tag::Link { .. }) => {}
            _ if image_depth > 0 => continue,
            _ => {}
        }
        if r.is_empty() {
            continue;
        }
        let source = &text[r.clone()];
        let src = source.trim_start_matches([' ', '\t']);
        let r = r.end - src.len()..r.end;
        if r.is_empty() {
            continue;
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let end = editor.lines[editor.line(r.start)].end;
                let hashes = src.bytes().take_while(|&b| b == b'#').count();
                let mut body = r.start;
                if hashes == level as usize {
                    body = end - text[r.start + hashes..end].trim_start().len();
                    editor.delimiter(r.start..body);
                }
                if body < end {
                    let mut span = Span::new(body, end).weight(700.).color(rgb(colors.heading));
                    if editor.active.is_some() {
                        span = span.size([26., 21., 18., 16., 15., 15.][level as usize - 1]);
                    }
                    editor.out.spans.push(span);
                }
            }
            Event::Start(Tag::Strong) => {
                editor.inline(r, 2, 2, |s| s.weight(700.).color(rgb(colors.text_strong)))
            }
            Event::Start(Tag::Emphasis) => {
                editor.inline(r, 1, 1, |s| s.italic().color(rgb(colors.italic_accent)))
            }
            Event::Start(Tag::Strikethrough) => {
                let n = if src.starts_with("~~") { 2 } else { 1 };
                if editor.active.is_some() && r.len() > 2 * n {
                    editor
                        .out
                        .strikes
                        .push((r.start + n, r.end - n, Some(rgb(colors.strike))));
                }
                editor.inline(r, n, n, |s| s.color(rgb(colors.text_muted)));
            }
            Event::Code(_) => {
                let n = src.bytes().take_while(|&b| b == b'`').count();
                editor.inline(r, n, n, |s| {
                    s.mono()
                        .color(rgb(colors.code_fg))
                        .bg(rgb(colors.code_bg), 3.)
                });
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                if let Some(at) = label_end(src) {
                    let label = r.start + 1..r.start + at;
                    if editor.active.is_some()
                        && !label.is_empty()
                        && text.get(label.clone()).is_some()
                    {
                        links.push(
                            rune::Link::new(label, format!("link:{dest_url}"))
                                .href(dest_url.as_ref()),
                        );
                    }
                    if link_type == LinkType::Inline && image_depth == 0 {
                        let accent = rgb(colors.accent);
                        editor.inline(r, 1, src.len() - at, |s| s.color(accent).underline(accent));
                    }
                }
            }
            Event::Start(Tag::BlockQuote(_)) => editor.quote(r),
            Event::Start(Tag::Item) => editor.item(r.start),
            event if is_fence(&event) => {
                if editor.active.is_some() {
                    fences.push(r.clone());
                }
                editor.fence(r);
            }
            Event::Rule => {
                let end = r.start + src.trim_end().len();
                editor.marker(
                    r.start..end,
                    Some("────────────────"),
                    rgb(colors.border_strong),
                );
            }
            _ => {}
        }
    }
    if editor.active.is_some() {
        // Match task_checkbox_at_byte even for indentation not parsed as a list.
        let mut fences = fences.iter().peekable();
        for line in &editor.lines {
            let src = text[line.clone()].trim_start_matches([' ', '\t']);
            let Some(marker) = task_marker(src) else {
                continue;
            };
            let bullet = line.end - src.len();
            while fences.next_if(|r| r.end <= bullet).is_some() {}
            let range = bullet..bullet + marker.len;
            if fences.peek().is_some_and(|r| r.contains(&bullet))
                || range.is_empty()
                || text.get(range.clone()).is_none()
            {
                continue;
            }
            editor.out.links.push(
                rune::Link::new(range, format!("task:{}", bullet + marker.bracket))
                    .role("checkbox")
                    .label("Toggle checkbox"),
            );
        }
        let tasks = &editor.out.links;
        links.retain(|link| {
            let next = tasks.partition_point(|task| task.end <= link.start);
            tasks.get(next).is_none_or(|task| task.start >= link.end)
        });
        editor.out.links.extend(links);
        editor.out.links.sort_by_key(|link| link.start);
        let mut last = 0;
        editor.out.links.retain(|link| {
            if link.start < last {
                return false;
            }
            last = link.end;
            true
        });
        editor.out.images.dedup_by(|a, b| a.range == b.range);
    }
    let mut out = editor.out;
    out.replacements.sort_by_key(|(r, _)| r.start);
    let mut end = 0;
    out.replacements.retain(|(r, _)| {
        if r.start < end {
            return false;
        }
        end = r.end;
        true
    });
    out.conceal.sort_by_key(|r| r.start);
    end = 0;
    let mut replacements = out.replacements.iter().peekable();
    out.conceal.retain(|r| {
        while replacements.next_if(|(m, _)| m.end <= r.start).is_some() {}
        if r.start < end || replacements.peek().is_some_and(|(m, _)| m.start < r.end) {
            return false;
        }
        end = r.end;
        true
    });
    out
}

impl Editor<'_> {
    fn line(&self, byte: usize) -> usize {
        self.lines.partition_point(|r| r.start <= byte) - 1
    }

    fn inactive(&self, r: &Range<usize>) -> bool {
        self.active.as_ref().is_some_and(|active| {
            active.is_empty()
                || self.line(r.start) > *active.end()
                || self.line(r.end - 1) < *active.start()
        })
    }

    fn delimiter(&mut self, r: Range<usize>) {
        if r.is_empty() {
            return;
        }
        if self.inactive(&r) {
            self.out.conceal.push(r);
        } else {
            self.out
                .spans
                .push(Span::new(r.start, r.end).color(rgb(self.colors.text_muted)));
        }
    }

    fn inline(
        &mut self,
        r: Range<usize>,
        left: usize,
        right: usize,
        style: impl FnOnce(Span) -> Span,
    ) {
        if r.len() < left + right {
            return;
        }
        let inner = r.start + left..r.end - right;
        if self.text.get(inner.clone()).is_none() {
            return;
        }
        self.delimiter(r.start..inner.start);
        if !inner.is_empty() {
            self.out
                .spans
                .push(style(Span::new(inner.start, inner.end)));
        }
        self.delimiter(inner.end..r.end);
    }

    fn marker(&mut self, r: Range<usize>, replacement: Option<&str>, color: Color) {
        self.marker_with_size(r, replacement, color, None);
    }

    fn marker_with_size(
        &mut self,
        r: Range<usize>,
        replacement: Option<&str>,
        color: Color,
        size: Option<f32>,
    ) {
        if r.is_empty() {
            return;
        }
        let mut span = Span::new(r.start, r.end).color(color);
        if let Some(size) = size {
            span = span.size(size);
        }
        self.out.spans.push(span);
        if let Some(s) = replacement
            && self.inactive(&r)
        {
            self.out.replacements.push((r, s.into()));
        }
    }

    fn image(&mut self, r: &Range<usize>, dest: &str) {
        self.marker(r.clone(), None, rgb(self.colors.text_muted));
        if self.inactive(r) || dest.is_empty() {
            return;
        }
        let source = &self.text[r.clone()];
        if let Some(end) = label_end(source)
            && let Some(tail) = source[end..].strip_prefix("](")
        {
            let tail = tail.trim_start();
            let tail = tail.strip_prefix('<').unwrap_or(tail);
            let start = r.end - tail.len();
            if tail.starts_with(dest) {
                self.marker(start..start + dest.len(), None, rgb(self.colors.accent));
            }
        }
    }

    fn item(&mut self, start: usize) {
        let src = &self.text[start..self.lines[self.line(start)].end];
        let mut color = rgb(self.colors.list_marker);
        let mut size = None;
        let (len, replacement) = if src.starts_with(['-', '+', '*']) {
            if let Some(task) = task_marker(src) {
                if self.inactive(&(start..start + task.len)) {
                    color = if task.checked {
                        rgb(self.colors.accent)
                    } else {
                        unchecked_checkbox_color(self.colors)
                    };
                    size = Some(TASK_CHECKBOX_SIZE);
                }
                (task.len, Some(if task.checked { "☑ " } else { "☐ " }))
            } else {
                (src.len() - src[1..].trim_start().len(), Some("• "))
            }
        } else {
            let digits = src.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 || !src[digits..].starts_with(['.', ')']) {
                return;
            }
            (src.len() - src[digits + 1..].trim_start().len(), None)
        };
        self.marker_with_size(start..start + len, replacement, color, size);
    }

    fn quote(&mut self, r: Range<usize>) {
        let color = rgb(self.colors.quote_rule);
        let first = self.line(r.start);
        let last = self.line(r.end - 1);
        if self.active.is_some() {
            self.out
                .line_fills
                .push(LineFill::new(r.start, r.end).bg(color.alpha(0.08)));
        }
        let column = r.start - self.lines[first].start;
        for i in first..=last {
            let line = &self.lines[i];
            let pos = line.start + column;
            if let Some(src) = self.text.get(pos..line.end)
                && src.starts_with('>')
            {
                self.marker(
                    pos..pos + 1 + usize::from(src.starts_with("> ")),
                    Some("│ "),
                    color,
                );
            }
        }
    }

    fn fence(&mut self, r: Range<usize>) {
        let first = self.line(r.start);
        let last = self.line(r.end - 1);
        let ch = self.text.as_bytes()[r.start] as char;
        let width = self.text[r.clone()]
            .chars()
            .take_while(|&c| c == ch)
            .count();
        if self.active.is_some() {
            self.out
                .line_fills
                .push(LineFill::new(r.start, r.end).bg(rgb(self.colors.code_bg)));
        }
        for i in first..=last {
            let line = self.lines[i].clone();
            if line.is_empty() {
                continue;
            }
            let src = self.text[line.clone()].trim();
            let fence =
                i == first || (i == last && src.len() >= width && src.trim_matches(ch).is_empty());
            let color = if fence {
                self.colors.text_muted
            } else {
                self.colors.code_fg
            };
            self.out
                .spans
                .push(Span::new(line.start, line.end).mono().color(rgb(color)));
        }
    }
}

#[cfg(test)]
mod tests;
