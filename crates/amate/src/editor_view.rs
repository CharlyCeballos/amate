//! The text on screen. Only the visible lines are laid out, and of very long lines only the
//! visible part, so the cost of a frame does not depend on the size of the file.

use std::ops::Range;
use std::sync::Arc;

use amate_core::document::{Document, LONG_LINE_CHARS, TAB_WIDTH};
use amate_core::selection::{Selection, Selections};
use eframe::egui;
use egui::emath::TSTransform;
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{
    Align2, Color32, EventFilter, FontId, Galley, Id, PointerButton, Pos2, Rect, Response, Sense,
    Stroke, Vec2, pos2, vec2,
};

use crate::open_file::OpenFile;

const FONT_SIZE: f32 = 14.0;
const GUTTER_PADDING: f32 = 16.0;
const TEXT_MARGIN: f32 = 6.0;
const CARET_WIDTH: f32 = 2.0;
const MIN_GUTTER_DIGITS: usize = 3;
const SCROLLBAR_SIZE: f32 = 12.0;
const MIN_THUMB_SIZE: f64 = 24.0;
/// Characters kept visible beside the caret when it scrolls into view.
const REVEAL_MARGIN_CHARS: f64 = 4.0;
/// Up to these sizes a screen reader gets the whole text; above them, only the visible lines.
const A11Y_FULL_TEXT_MAX_LINES: usize = 1000;
const A11Y_FULL_TEXT_MAX_CHARS: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// Scrolls just enough to show the caret.
    Nearest,
    Center,
}

/// `f64`, because pixels in `f32` lose precision after some 800 000 lines.
#[derive(Debug, Default)]
pub struct Scroll {
    /// First visible line; the fraction is the part of it already scrolled away.
    top: f64,
    /// Points scrolled to the right.
    left: f64,
    /// Widest line drawn so far. Wide characters need more than one column per character.
    widest: f64,
    pending: Option<Reveal>,
}

impl Scroll {
    /// Shows the caret on the next frame.
    pub fn reveal(&mut self, reveal: Reveal) {
        if self.pending != Some(Reveal::Center) {
            self.pending = Some(reveal);
        }
    }

    pub fn by_lines(&mut self, lines: f64) {
        self.top += lines;
    }
}

struct Metrics {
    font_id: FontId,
    line_height: f64,
    char_width: f64,
    text_color: Color32,
}

/// Draws the editor in all the space left and handles the mouse. The keyboard belongs to the app.
pub fn show(ui: &mut egui::Ui, id: Id, label: &str, file: &mut OpenFile) -> Response {
    let font_id = FontId::monospace(FONT_SIZE);
    let (line_height, char_width) =
        ui.fonts_mut(|fonts| (fonts.row_height(&font_id), fonts.glyph_width(&font_id, '0')));
    let metrics = Metrics {
        font_id,
        // Both are 0 on a system without fonts, and everything here divides by them.
        line_height: line_height.max(1.0).into(),
        char_width: char_width.max(1.0).into(),
        text_color: ui.visuals().widgets.inactive.text_color(),
    };

    let area = ui.available_rect_before_wrap();
    ui.allocate_space(area.size());
    let response = ui.interact(area, id, Sense::click_and_drag());
    keep_editing_keys(ui, &response);
    if !response.has_focus() {
        // The input method ends the composition somewhere else, and one left here blocks typing.
        file.preedit.clear();
    }

    let digits = file.document.line_count().to_string().len();
    let gutter_width = digits.max(MIN_GUTTER_DIGITS) as f32 * char_width + GUTTER_PADDING;
    let text_rect = Rect::from_min_max(
        area.min + vec2(gutter_width, 0.0),
        (area.max - Vec2::splat(SCROLLBAR_SIZE)).max(area.min + vec2(gutter_width, 0.0)),
    );
    let visible_lines = f64::from(text_rect.height()) / metrics.line_height;
    file.document
        .set_page_lines(file.view, visible_lines as usize);

    scroll_with_wheel(ui, &response, file, &metrics);
    select_with_mouse(ui, &response, file, &metrics, text_rect);
    reveal_caret(ui, file, &metrics, text_rect);
    clamp_scroll(file, &metrics, text_rect);

    let first = file.scroll.top as usize;
    let end = ((file.scroll.top + visible_lines).ceil() as usize).min(file.document.line_count());
    ui.painter()
        .rect_filled(area, 0.0, ui.visuals().extreme_bg_color);
    let caret = paint_text(
        ui,
        file,
        &metrics,
        text_rect,
        first..end,
        response.has_focus(),
    );
    let gutter = Rect::from_min_max(area.min, pos2(text_rect.min.x, text_rect.max.y));
    paint_gutter(ui, file, &metrics, gutter, first..end);
    show_scrollbars(ui, id, file, &metrics, text_rect);

    if let Some(caret) = caret.filter(|_| response.has_focus()) {
        set_ime_area(ui, text_rect, caret);
    }
    update_accessibility(ui, id, label, file, &metrics, text_rect, first..end);
    response.on_hover_cursor(egui::CursorIcon::Text)
}

/// Without this, egui would use Tab and the arrows to move the focus to another widget.
fn keep_editing_keys(ui: &egui::Ui, response: &Response) {
    if response.has_focus() {
        let filter = EventFilter {
            tab: true,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: true,
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    }
}

// --- Laying out one line -----------------------------------------------------------------------

/// A line, or the visible part of a very long one, as it is drawn.
struct Line {
    galley: Arc<Galley>,
    /// Where each character of the part starts in the galley, plus its end. `None` when every
    /// character is drawn as exactly one, which is any line without tabs.
    starts: Option<Vec<usize>>,
    /// The part of the line that was laid out, in characters.
    chars: Range<usize>,
    /// Where the part starts, in points from the start of the line.
    offset: f64,
    char_width: f64,
}

impl Line {
    fn x_of(&self, char_index: usize) -> f64 {
        if !(self.chars.start..=self.chars.end).contains(&char_index) {
            return char_index as f64 * self.char_width; // Off screen in a very long line.
        }
        let index = char_index - self.chars.start;
        let drawn = self.starts.as_ref().map_or(index, |starts| starts[index]);
        self.offset + f64::from(self.galley.pos_from_cursor(CCursor::new(drawn)).min.x)
    }

    fn char_at(&self, x: f64) -> usize {
        let middle = self.galley.size().y / 2.0;
        let cursor = self
            .galley
            .cursor_from_pos(vec2((x - self.offset) as f32, middle));
        let index = match &self.starts {
            // The nearest edge of a tab.
            Some(starts) => {
                let next = starts.partition_point(|start| *start <= cursor.index.0);
                let to_next = starts.get(next).map(|start| start - cursor.index.0);
                let to_previous = cursor.index.0 - starts[next - 1];
                if to_next.is_some_and(|distance| distance < to_previous) {
                    next
                } else {
                    next - 1
                }
            }
            None => cursor.index.0,
        };
        (self.chars.start + index).min(self.chars.end)
    }
}

/// What a line looks like: tabs reach the next tab stop, and control characters are visible.
fn drawn_text(part: &str) -> (String, Option<Vec<usize>>) {
    let mut drawn = String::with_capacity(part.len());
    let mut starts = Vec::new();
    let mut column = 0;
    for character in part.chars() {
        starts.push(column);
        if character == '\t' {
            let width = TAB_WIDTH - column % TAB_WIDTH;
            drawn.extend(std::iter::repeat_n(' ', width));
            column += width;
        } else {
            drawn.push(visible_character(character));
            column += 1;
        }
    }
    starts.push(column);
    (drawn, part.contains('\t').then_some(starts))
}

fn visible_character(character: char) -> char {
    const CONTROL_PICTURES: u32 = 0x2400;
    const DELETE_PICTURE: char = '\u{2421}';
    match character {
        '\0'..='\u{1F}' => char::from_u32(CONTROL_PICTURES + u32::from(character))
            .unwrap_or(char::REPLACEMENT_CHARACTER),
        '\u{7F}' => DELETE_PICTURE,
        '\u{80}'..='\u{9F}' | '\u{2028}' | '\u{2029}' => char::REPLACEMENT_CHARACTER,
        _ => character,
    }
}

/// `preedit` is drawn underlined at a character of the line, without being part of it.
fn layout_line(
    ui: &egui::Ui,
    document: &Document,
    index: usize,
    left: f64,
    metrics: &Metrics,
    preedit: Option<(usize, &str)>,
) -> Line {
    let line = document.line(index);
    let len = line.len_chars();
    let chars = if len > LONG_LINE_CHARS {
        // shortcut: assumes one column per character; wide characters drift in such long lines.
        let first = ((left / metrics.char_width) as usize).min(len);
        let visible = (f64::from(ui.max_rect().width()) / metrics.char_width) as usize + 2;
        first..(first + visible).min(len)
    } else {
        0..len
    };
    let offset = chars.start as f64 * metrics.char_width;
    let part = line.slice(chars.clone()).to_string();
    let (drawn, starts) = drawn_text(&part);

    let plain = TextFormat::simple(metrics.font_id.clone(), metrics.text_color);
    let mut job = LayoutJob {
        break_on_newline: false,
        ..LayoutJob::default()
    };
    match preedit.filter(|(at, _)| chars.contains(at) || *at == chars.end) {
        Some((at, composition)) => {
            let at = at - chars.start;
            let at = starts.as_ref().map_or(at, |starts| starts[at]);
            let split = drawn
                .char_indices()
                .nth(at)
                .map_or(drawn.len(), |(byte, _)| byte);
            let composing = TextFormat {
                underline: Stroke::new(1.0, metrics.text_color),
                ..plain.clone()
            };
            job.append(&drawn[..split], 0.0, plain.clone());
            job.append(composition, 0.0, composing);
            job.append(&drawn[split..], 0.0, plain);
        }
        None => job.append(&drawn, 0.0, plain),
    }
    Line {
        galley: ui.painter().layout_job(job),
        starts,
        chars,
        offset,
        char_width: metrics.char_width,
    }
}

// --- Scrolling ---------------------------------------------------------------------------------

fn scroll_with_wheel(ui: &egui::Ui, response: &Response, file: &mut OpenFile, metrics: &Metrics) {
    if response.hovered() {
        let delta = ui.input(|input| input.smooth_scroll_delta);
        file.scroll.top -= f64::from(delta.y) / metrics.line_height;
        file.scroll.left -= f64::from(delta.x);
    }
}

fn reveal_caret(ui: &egui::Ui, file: &mut OpenFile, metrics: &Metrics, text_rect: Rect) {
    let Some(reveal) = file.scroll.pending.take() else {
        return;
    };
    let head = file.document.selections(file.view).primary().head;
    let index = file.document.line_of(head);
    let visible = f64::from(text_rect.height()) / metrics.line_height;
    let scroll = &mut file.scroll;
    let line = index as f64;
    if reveal == Reveal::Center {
        scroll.top = line - visible / 2.0;
    } else {
        scroll.top = scroll.top.min(line).max(line + 1.0 - visible);
    }

    let laid_out = layout_line(ui, &file.document, index, scroll.left, metrics, None);
    let x = laid_out.x_of(head - file.document.line_start(index));
    let margin = REVEAL_MARGIN_CHARS * metrics.char_width;
    let width = f64::from(text_rect.width() - TEXT_MARGIN);
    scroll.widest = scroll.widest.max(x);
    scroll.left = scroll.left.min(x - margin).max(x + margin - width);
}

/// Total width of the text, with some air after the longest line.
fn content_width(file: &OpenFile, metrics: &Metrics) -> f64 {
    let columns = file.document.max_line_chars() as f64 + REVEAL_MARGIN_CHARS;
    (columns * metrics.char_width)
        .max(file.scroll.widest + REVEAL_MARGIN_CHARS * metrics.char_width)
}

fn clamp_scroll(file: &mut OpenFile, metrics: &Metrics, text_rect: Rect) {
    let lines = file.document.line_count() as f64;
    let visible = f64::from(text_rect.height()) / metrics.line_height;
    let width = f64::from(text_rect.width() - TEXT_MARGIN);
    let max_left = (content_width(file, metrics) - width).max(0.0);
    file.scroll.top = file.scroll.top.clamp(0.0, (lines - visible).max(0.0));
    file.scroll.left = file.scroll.left.clamp(0.0, max_left);
}

fn show_scrollbars(ui: &egui::Ui, id: Id, file: &mut OpenFile, metrics: &Metrics, text_rect: Rect) {
    let vertical = Rect::from_min_size(
        text_rect.right_top(),
        vec2(SCROLLBAR_SIZE, text_rect.height()),
    );
    let lines = file.document.line_count() as f64;
    let visible = f64::from(text_rect.height()) / metrics.line_height;
    if let Some(top) = scrollbar(
        ui,
        id.with("vertical"),
        vertical,
        file.scroll.top,
        visible,
        lines,
    ) {
        file.scroll.top = top;
        ui.ctx().request_repaint();
    }
    let horizontal = Rect::from_min_size(
        text_rect.left_bottom(),
        vec2(text_rect.width(), SCROLLBAR_SIZE),
    );
    let (width, total) = (f64::from(text_rect.width()), content_width(file, metrics));
    if let Some(left) = scrollbar(
        ui,
        id.with("horizontal"),
        horizontal,
        file.scroll.left,
        width,
        total,
    ) {
        file.scroll.left = left;
        ui.ctx().request_repaint();
    }
}

/// Returns the new position while the user drags the bar or presses its track.
fn scrollbar(
    ui: &egui::Ui,
    id: Id,
    track: Rect,
    position: f64,
    visible: f64,
    total: f64,
) -> Option<f64> {
    if total <= visible {
        return None;
    }
    let is_vertical = track.height() > track.width();
    let along = |at: Pos2| {
        f64::from(if is_vertical {
            at.y - track.min.y
        } else {
            at.x - track.min.x
        })
    };
    let length = f64::from(if is_vertical {
        track.height()
    } else {
        track.width()
    });
    let thumb = (length * visible / total).max(MIN_THUMB_SIZE).min(length);
    let travel = (length - thumb).max(1.0);
    let range = total - visible;
    let start = (position / range).clamp(0.0, 1.0) * travel;

    let response = ui.interact(track, id, Sense::click_and_drag());
    let thumb_rect = if is_vertical {
        Rect::from_min_size(
            track.min + vec2(0.0, start as f32),
            vec2(track.width(), thumb as f32),
        )
    } else {
        Rect::from_min_size(
            track.min + vec2(start as f32, 0.0),
            vec2(thumb as f32, track.height()),
        )
    };
    let visuals = ui.style().interact(&response);
    ui.painter().rect_filled(
        thumb_rect.shrink(2.0),
        4.0,
        visuals.fg_stroke.color.gamma_multiply(0.5),
    );

    let pointer = response.interact_pointer_pos()?;
    let delta = response.drag_delta();
    let moved = f64::from(if is_vertical { delta.y } else { delta.x });
    if response.dragged() && moved != 0.0 {
        return Some(((start + moved) / travel).clamp(0.0, 1.0) * range);
    }
    let pressed_track =
        ui.input(|input| input.pointer.primary_pressed()) && !thumb_rect.contains(pointer);
    pressed_track.then(|| ((along(pointer) - thumb / 2.0) / travel).clamp(0.0, 1.0) * range)
}

// --- Mouse -------------------------------------------------------------------------------------

fn select_with_mouse(
    ui: &egui::Ui,
    response: &Response,
    file: &mut OpenFile,
    metrics: &Metrics,
    text_rect: Rect,
) {
    let Some(pointer) = response.interact_pointer_pos() else {
        return;
    };
    let (pressed, shift) =
        ui.input(|input| (input.pointer.primary_pressed(), input.modifiers.shift));
    let pressed = pressed && response.is_pointer_button_down_on();
    let selection = if response.triple_clicked() || response.double_clicked() {
        let position = position_at(ui, pointer, file, metrics, text_rect);
        let range = if response.triple_clicked() {
            file.document.line_range(file.document.line_of(position))
        } else {
            file.document.word_around(position)
        };
        Selection {
            anchor: range.start,
            head: range.end,
        }
    } else if pressed || response.dragged_by(PointerButton::Primary) {
        let head = position_at(ui, pointer, file, metrics, text_rect);
        let extends = shift || !pressed;
        let anchor = file.document.selections(file.view).primary().anchor;
        Selection {
            anchor: if extends { anchor } else { head },
            head,
        }
    } else {
        return;
    };
    response.request_focus();
    file.preedit.clear();
    if file.document.selections(file.view).primary() != selection {
        file.document
            .set_selections(file.view, Selections::single(selection));
    }
    // Dragging past an edge keeps scrolling.
    if !pressed && !text_rect.contains(pointer) {
        file.scroll.reveal(Reveal::Nearest);
        ui.ctx().request_repaint();
    }
}

fn position_at(
    ui: &egui::Ui,
    pointer: Pos2,
    file: &OpenFile,
    metrics: &Metrics,
    text_rect: Rect,
) -> usize {
    let line = file.scroll.top + f64::from(pointer.y - text_rect.min.y) / metrics.line_height;
    let index = (line.max(0.0) as usize).min(file.document.line_count() - 1);
    let laid_out = layout_line(ui, &file.document, index, file.scroll.left, metrics, None);
    let x = f64::from(pointer.x - text_rect.min.x - TEXT_MARGIN) + file.scroll.left;
    let position = file.document.line_start(index) + laid_out.char_at(x);
    file.document.snap(position)
}

// --- Painting ----------------------------------------------------------------------------------

/// Paints the visible lines and returns where the main caret is, if it is on screen.
fn paint_text(
    ui: &egui::Ui,
    file: &mut OpenFile,
    metrics: &Metrics,
    text_rect: Rect,
    visible: Range<usize>,
    has_focus: bool,
) -> Option<Rect> {
    let painter = ui.painter().with_clip_rect(text_rect);
    let left = f64::from(text_rect.min.x + TEXT_MARGIN) - file.scroll.left;
    let selections = file.document.selections(file.view).clone();
    let primary = selections.primary();
    let caret_line = file.document.line_of(primary.head);
    let mut primary_caret = None;

    for index in visible {
        let top = line_top(text_rect, file.scroll.top, index, metrics);
        let row = |from: f64, to: f64| {
            Rect::from_min_max(
                pos2((left + from) as f32, top),
                pos2((left + to) as f32, top + metrics.line_height as f32),
            )
        };
        if index == caret_line && selections.all_empty() {
            let band = Rect::from_x_y_ranges(text_rect.x_range(), row(0.0, 0.0).y_range());
            painter.rect_filled(band, 0.0, ui.visuals().faint_bg_color);
        }
        let start = file.document.line_start(index);
        let preedit = (index == caret_line && !file.preedit.is_empty())
            .then(|| (primary.head - start, file.preedit.as_str()));
        let line = layout_line(
            ui,
            &file.document,
            index,
            file.scroll.left,
            metrics,
            preedit,
        );
        file.scroll.widest = file
            .scroll
            .widest
            .max(line.offset + f64::from(line.galley.size().x));

        let end = start + file.document.line(index).len_chars();
        for selection in selections.iter().filter(|selection| !selection.is_empty()) {
            if selection.start() > end || selection.end() < start {
                continue;
            }
            let from = line.x_of(selection.start().max(start) - start);
            // A selected line break shows as half a character after the text.
            let line_break = if selection.end() > end {
                metrics.char_width / 2.0
            } else {
                0.0
            };
            let to = line.x_of(selection.end().min(end) - start) + line_break;
            painter.rect_filled(row(from, to), 0.0, ui.visuals().selection.bg_fill);
        }

        let origin = pos2((left + line.offset) as f32, top);
        for caret in selections
            .iter()
            .filter(|s| (start..=end).contains(&s.head))
        {
            let mut x = line.x_of(caret.head - start);
            if caret == primary && !file.preedit.is_empty() {
                x += f64::from(preedit_width(ui, &file.preedit, metrics));
            }
            let rect =
                Rect::from_min_size(row(x, x).min, vec2(CARET_WIDTH, metrics.line_height as f32));
            if has_focus {
                painter.rect_filled(rect, 0.0, ui.visuals().strong_text_color());
            }
            if caret == primary {
                primary_caret = Some(rect);
            }
        }
        painter.galley(origin, line.galley, metrics.text_color);
    }
    primary_caret
}

fn preedit_width(ui: &egui::Ui, preedit: &str, metrics: &Metrics) -> f32 {
    let job = LayoutJob::simple_singleline(
        preedit.to_owned(),
        metrics.font_id.clone(),
        metrics.text_color,
    );
    ui.painter().layout_job(job).size().x
}

fn line_top(text_rect: Rect, scroll_top: f64, index: usize, metrics: &Metrics) -> f32 {
    text_rect.min.y + ((index as f64 - scroll_top) * metrics.line_height) as f32
}

fn paint_gutter(
    ui: &egui::Ui,
    file: &OpenFile,
    metrics: &Metrics,
    gutter: Rect,
    visible: Range<usize>,
) {
    let painter = ui.painter().with_clip_rect(gutter);
    painter.rect_filled(gutter, 0.0, ui.visuals().panel_fill);
    let head = file.document.selections(file.view).primary().head;
    let caret_line = file.document.line_of(head);
    for index in visible {
        let color = if index == caret_line {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        let top = line_top(gutter, file.scroll.top, index, metrics);
        painter.text(
            pos2(gutter.max.x - GUTTER_PADDING / 2.0, top),
            Align2::RIGHT_TOP,
            (index + 1).to_string(),
            metrics.font_id.clone(),
            color,
        );
    }
}

// --- System integration ------------------------------------------------------------------------

/// Tells the input method where the caret is, so its candidate window opens next to it.
fn set_ime_area(ui: &egui::Ui, text_rect: Rect, caret: Rect) {
    let to_global = ui
        .ctx()
        .layer_transform_to_global(ui.layer_id())
        .unwrap_or_default();
    ui.output_mut(|output| {
        output.ime = Some(egui::output::IMEOutput {
            purpose: egui::IMEPurpose::Normal,
            rect: to_global * text_rect,
            cursor_rect: to_global * caret,
            should_interrupt_composition: false,
        });
    });
}

/// Exposes the editor to screen readers as a text field with its text, selection and caret.
fn update_accessibility(
    ui: &egui::Ui,
    id: Id,
    label: &str,
    file: &OpenFile,
    metrics: &Metrics,
    text_rect: Rect,
    visible: Range<usize>,
) {
    let context = ui.ctx();
    let has_reader = context
        .accesskit_node_builder(id, |node| {
            node.set_role(egui::accesskit::Role::MultilineTextInput);
            node.set_label(label);
            node.set_bounds(egui::accesskit::Rect {
                x0: text_rect.min.x.into(),
                y0: text_rect.min.y.into(),
                x1: text_rect.max.x.into(),
                y1: text_rect.max.y.into(),
            });
        })
        .is_some();
    if !has_reader {
        return;
    }
    let document = &file.document;
    let is_small = document.line_count() <= A11Y_FULL_TEXT_MAX_LINES
        && document.len_chars() <= A11Y_FULL_TEXT_MAX_CHARS;
    let lines = if is_small {
        0..document.line_count()
    } else {
        visible
    };

    let selection = document.selections(file.view).primary();
    let (mut text, mut drawn_chars) = (String::new(), 0);
    let (mut anchor, mut head) = (0, 0);
    for index in lines.clone() {
        let start = document.line_start(index);
        let line = document.line(index);
        let shown = line.len_chars().min(LONG_LINE_CHARS);
        let (drawn, starts) = drawn_text(&line.slice(..shown).to_string());
        for (position, target) in [(selection.anchor, &mut anchor), (selection.head, &mut head)] {
            if position >= start {
                let char_index = (position - start).min(shown);
                let in_line = starts
                    .as_ref()
                    .map_or(char_index, |starts| starts[char_index]);
                *target = drawn_chars + in_line;
            }
        }
        drawn_chars += drawn.chars().count() + 1;
        text.push_str(&drawn);
        text.push('\n');
    }
    text.pop();

    context.accesskit_node_builder(id, |node| node.set_value(text.clone()));
    let galley = ui.painter().layout_job(LayoutJob::simple(
        text,
        metrics.font_id.clone(),
        metrics.text_color,
        f32::INFINITY,
    ));
    let origin = vec2(
        (f64::from(text_rect.min.x + TEXT_MARGIN) - file.scroll.left) as f32,
        line_top(text_rect, file.scroll.top, lines.start, metrics),
    );
    egui::text_selection::accesskit_text::update_accesskit_for_text_widget(
        context,
        id,
        Some(CCursorRange {
            primary: CCursor::new(head),
            secondary: CCursor::new(anchor),
            h_pos: None,
        }),
        TSTransform::from_translation(origin),
        &galley,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_reach_the_next_stop_and_control_characters_are_visible() {
        let (drawn, starts) = drawn_text("a\tb\0");
        assert_eq!(drawn, "a   b␀");
        assert_eq!(starts, Some(vec![0, 1, 4, 5, 6]));
        assert_eq!(drawn_text("año"), ("año".to_owned(), None));
    }
}
