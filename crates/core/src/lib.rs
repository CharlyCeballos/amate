//! Amate's document model. It never touches the screen or the disk, so all of it is testable in
//! memory. Positions are `char` offsets into the text, the native unit of `ropey`.

pub mod command;
pub mod document;
pub mod encoding;
mod history;
pub mod line_ending;
mod movement;
pub mod selection;
