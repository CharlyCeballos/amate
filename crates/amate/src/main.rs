// No console window behind the editor in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod action;
mod app;
mod args;
mod chrome;
mod editor_view;
mod i18n;
mod open_file;
mod prompts;
mod session;
mod shortcuts;
#[cfg(test)]
mod tests;
mod window;

use std::env;

use eframe::egui;

use amate_io::instance::{Claim, Instance, Request};
use app::{APP_NAME, App};
use args::Args;
use i18n::Texts;
use prompts::explain_io;

const INITIAL_WINDOW_SIZE: [f32; 2] = [960.0, 640.0];

fn main() -> eframe::Result {
    let request = Request {
        // Without a current directory, the paths as given still say what to open.
        directory: env::current_dir().unwrap_or_default(),
        arguments: env::args_os().skip(1).collect(),
    };
    let texts = Texts::for_system();
    let instance = match session::default_directory().map(|path| Instance::claim(&path, &request)) {
        Some(Ok(Claim::Owner(instance))) => Some(Ok(instance)),
        Some(Ok(Claim::Delivered)) => return Ok(()),
        Some(Ok(Claim::Undelivered(error))) => {
            let detail = explain_io(&error, &texts);
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(APP_NAME)
                .set_description(texts.format("error-already-open", &[("detail", &detail)]))
                .show();
            return Ok(());
        }
        Some(Err(error)) => Some(Err(error)),
        None => None,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size(INITIAL_WINDOW_SIZE)
            .with_drag_and_drop(true),
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            // winit's default menu quits on Cmd+Q without asking, losing unsaved text.
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(false);
        })),
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|creation| {
            let context = &creation.egui_ctx;
            let app = App::new(context, Args::from_request(&request), texts, instance);
            if let (Some(window), Some(placement)) =
                (creation.winit_window(), app.window.placement())
            {
                window::restore(context, window, placement);
            }
            Ok(Box::new(app))
        }),
    )
}
