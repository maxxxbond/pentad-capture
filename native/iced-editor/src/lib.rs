//! Experimental Rust Capture frontend; the existing Qt/Cairo app stays the reference.
pub mod document;
#[cfg(feature = "platform")]
pub mod platform;
#[cfg(feature = "gui")]
pub mod ui;
