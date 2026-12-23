//! Menus, tab bar and status bar. They only show state and collect actions; `app` runs them.

use amate_core::command::Command;
use amate_core::encoding::Encoding;
use amate_core::line_ending::{LineEnding, LineEndings};
use eframe::egui;

use crate::action::Action;
use crate::app::{App, TabState};
use crate::open_file::{OpenFile, file_name};
use crate::shortcuts;

const LINE_ENDINGS: [LineEnding; 3] = [LineEnding::CrLf, LineEnding::Lf, LineEnding::Cr];
/// Reopening keeps whatever BOM the file has, so the variants with BOM would be duplicates.
const READ_AS: [Encoding; 5] = [
    Encoding::Utf8,
    Encoding::Utf16Le,
    Encoding::Utf16Be,
    Encoding::Windows1252,
    Encoding::Iso8859_1,
];
/// UTF-16 without a BOM is not offered: no program could tell what it is.
const WRITE_AS: [Encoding; 6] = [
    Encoding::Utf8,
    Encoding::Utf8Bom,
    Encoding::Utf16LeBom,
    Encoding::Utf16BeBom,
    Encoding::Windows1252,
    Encoding::Iso8859_1,
];

/// What the user did with the tab bar.
pub enum TabClick {
    Activate(usize),
    Close(usize),
}

impl App {
    pub(crate) fn menu_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let focus_first = std::mem::take(&mut self.focus_menu);
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                let file_menu = ui.menu_button(self.texts.text("menu-file"), |ui| {
                    let has_file = self.active_file().is_some();
                    self.item(ui, actions, Action::New, true);
                    self.item(ui, actions, Action::Open, true);
                    ui.separator();
                    self.item(ui, actions, Action::Save, has_file);
                    self.item(ui, actions, Action::SaveAs, has_file);
                    self.item(ui, actions, Action::SaveAll, has_file);
                    ui.separator();
                    self.item(ui, actions, Action::Close, true);
                    self.item(ui, actions, Action::Quit, true);
                });
                if focus_first {
                    file_menu.response.request_focus();
                }
                ui.menu_button(self.texts.text("menu-edit"), |ui| {
                    self.edit_menu(ui, actions)
                });
                ui.menu_button(self.texts.text("menu-encoding"), |ui| {
                    self.encoding_menu(ui, actions);
                });
            });
        });
    }

    fn edit_menu(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let file = self.active_file();
        let can_undo = file.is_some_and(|file| file.document.can_undo());
        let can_redo = file.is_some_and(|file| file.document.can_redo());
        self.item(ui, actions, Action::Document(Command::Undo), can_undo);
        self.item(ui, actions, Action::Document(Command::Redo), can_redo);
        ui.separator();
        self.item(ui, actions, Action::Cut, file.is_some());
        self.item(ui, actions, Action::Copy, file.is_some());
        self.item(ui, actions, Action::Paste, file.is_some());
        ui.separator();
        self.item(
            ui,
            actions,
            Action::Document(Command::SelectAll),
            file.is_some(),
        );
        ui.separator();
        ui.menu_button(self.texts.text("menu-line-endings"), |ui| {
            self.line_ending_menu(ui, actions);
        });
    }

    fn line_ending_menu(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let current = self.active_file().map(|file| file.document.line_endings());
        for line_ending in LINE_ENDINGS {
            let action = Action::Document(Command::ConvertLineEndings(line_ending));
            let is_current = current == Some(LineEndings::Uniform(line_ending));
            self.choice(ui, actions, action, is_current);
        }
    }

    fn encoding_menu(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(file) = self.active_file() else {
            return;
        };
        let current = file.document.encoding();
        let can_reopen = file.path.is_some() && !file.is_unsaved();
        ui.add_enabled_ui(can_reopen, |ui| {
            ui.menu_button(self.texts.text("menu-reopen-as"), |ui| {
                for encoding in READ_AS {
                    self.choice(ui, actions, Action::ReopenAs(encoding), encoding == current);
                }
            });
        })
        .response
        .on_disabled_hover_text(self.texts.text("menu-reopen-unavailable"));
        ui.menu_button(self.texts.text("menu-convert-to"), |ui| {
            for encoding in WRITE_AS {
                self.choice(
                    ui,
                    actions,
                    Action::ConvertTo(encoding),
                    encoding == current,
                );
            }
        });
    }

    fn item(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>, action: Action, enabled: bool) {
        let id = action.id();
        let mut button = egui::Button::new(self.texts.text(&id).to_owned());
        if let Some(shortcut) = shortcuts::shortcut_of(&action) {
            button = button.shortcut_text(ui.ctx().format_shortcut(&shortcut));
        }
        if ui.add_enabled(enabled, button).clicked() {
            actions.push(action);
            // egui closes menus on its own only for the mouse, not for Enter or a screen reader.
            ui.close();
        }
    }

    /// One of several options, marked when it is the current one.
    fn choice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>, action: Action, current: bool) {
        let id = action.id();
        if ui.radio(current, self.texts.text(&id).to_owned()).clicked() {
            actions.push(action);
            ui.close();
        }
    }

    pub(crate) fn tab_bar(&mut self, ui: &mut egui::Ui) -> Option<TabClick> {
        let mut click = None;
        let reveal_active = std::mem::take(&mut self.reveal_tab);
        egui::Panel::top("tabs").show(ui, |ui| {
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (index, tab) in self.tabs.iter().enumerate() {
                        let (name, title, path) = match &tab.state {
                            TabState::Loading { path, .. } => {
                                let name = file_name(path);
                                (name.clone(), format!("{name}…"), Some(path))
                            }
                            TabState::Open(file) => {
                                let name = file.name(&self.texts);
                                let title = if file.is_unsaved() {
                                    format!("● {name}")
                                } else {
                                    name.clone()
                                };
                                (name, title, file.path.as_ref())
                            }
                        };
                        let is_active = index == self.active;
                        let mut label = ui.selectable_label(is_active, title.as_str());
                        if title.starts_with('●') {
                            // Screen readers should say what the dot means.
                            let spoken = self.texts.format("tab-modified", &[("name", &name)]);
                            label.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::Button,
                                    true,
                                    is_active,
                                    &spoken,
                                )
                            });
                        }
                        if let Some(path) = path {
                            label = label.on_hover_text(path.display().to_string());
                        }
                        if is_active && reveal_active {
                            label.scroll_to_me(None);
                        }
                        let close_label = self.texts.format("tab-close", &[("name", &name)]);
                        let close = ui.small_button("×").on_hover_text(&close_label);
                        close.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &close_label)
                        });
                        if close.clicked() || label.middle_clicked() {
                            click = Some(TabClick::Close(index));
                        } else if label.clicked() {
                            click = Some(TabClick::Activate(index));
                        }
                        ui.separator();
                    }
                });
            });
        });
        click
    }

    pub(crate) fn status_bar(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                let Some(file) = self.active_file() else {
                    ui.label("");
                    return;
                };
                ui.label(self.position_text(file));
                ui.separator();
                let line_endings = match file.document.line_endings() {
                    LineEndings::Mixed => self.texts.text("line-ending-mixed").to_owned(),
                    LineEndings::Uniform(line_ending) => {
                        let id = Command::ConvertLineEndings(line_ending).id();
                        self.texts.text(&id).to_owned()
                    }
                };
                ui.menu_button(line_endings, |ui| self.line_ending_menu(ui, actions));
                ui.separator();
                ui.menu_button(file.document.encoding().name(), |ui| {
                    self.encoding_menu(ui, actions);
                });
            });
        });
    }

    fn position_text(&self, file: &OpenFile) -> String {
        let selection = file.document.selections(file.view).primary();
        let line = file.document.line_of(selection.head) + 1;
        let column = file.document.visual_column(selection.head) + 1;
        let (line, column) = (line.to_string(), column.to_string());
        let mut text = self
            .texts
            .format("status-position", &[("line", &line), ("column", &column)]);
        if !selection.is_empty() {
            let count = selection.range().len().to_string();
            text.push_str(" · ");
            text.push_str(&self.texts.format("status-selected", &[("count", &count)]));
        }
        text
    }
}
