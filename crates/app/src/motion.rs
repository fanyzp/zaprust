//! App-side facade for the motion primitives, which live in the
//! `ui-kit` crate (modularization step 4). The one piece that
//! cannot move is the `App` method below: it reads the app's own
//! settings and shell state, so it stays here, on top of the
//! re-exported ui-kit types.

pub(crate) use ui_kit::motion::*;

impl crate::state::App {
    /// Starts a fresh animation for a surface, honoring the Motion
    /// setting (Off produces an instantly-complete animation).
    pub(crate) fn fresh_anim(&mut self, base_ms: f64, ctx: &eframe::egui::Context) -> Anim {
        self.shell.anim.started += 1;
        let now = ctx.input(|i| i.time);
        Anim::start(now, self.settings.motion.duration(base_ms))
    }
}
