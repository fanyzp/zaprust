//! WhatsHeaven UI kit: the pure-drawing layer of the app.
//!
//! Everything in this crate draws from data: functions take a
//! painter or `egui::Ui`, the theme [`core::theme::Tokens`], and
//! plain view data, and return actions or geometry. The crate
//! depends on `core` and `egui` only (plus `unicode-segmentation`
//! for the grapheme-safe text cuts); it knows nothing about the
//! app's state, session, or backend, and the module fences in
//! `scripts/check_modules.py` keep it that way.
//!
//! Modules: [`widgets`] (the component library), [`icons`] (the
//! icon registry and glyph drawing), [`doodle`] (the chat
//! wallpaper pattern), [`emoji_font`] (device color-emoji
//! registration), [`anim`] and [`motion`] (animation primitives
//! and the motion setting), and [`theme`] (the egui-facing theme
//! helpers and font registration over the core tokens).

pub mod anim;
pub mod doodle;
pub mod emoji_font;
pub mod icons;
pub mod motion;
pub mod theme;
pub mod widgets;
