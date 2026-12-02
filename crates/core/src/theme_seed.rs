//! Seed-generated token sets, split out of `theme.rs`:
//! [`Tokens::dynamic_treated`] lives here so the token table
//! file stays inside its fence. The function's fence entry
//! moved with it at its measured size (successor swap).

use super::theme::{
    contrast_ratio, hsl_to_rgb, mix, on_color, rgb_to_hsl, Rgb, Tokens, Treatment, Warmth,
};

impl Tokens {
    /// Generates a complete token set from one seed color under
    /// an explicit [`Treatment`]: the treatment's
    /// warmth picks the surface hue (the shipped dark scheme
    /// runs cool, a fixed indigo-slate hue at the WhatsHeaven
    /// dark tint; the shipped light scheme runs warm, about 35
    /// degrees, at the clamped 2-6% whisper), and its ladder separation
    /// widens the inter-surface lightness deltas around the
    /// ladder's extreme anchor (the chat step on dark schemes,
    /// the app sheet on light), so ordering is preserved and
    /// every step only moves away from its neighbour. The
    /// treatment is stamped onto the result, so the app paints
    /// the emboss the theme was generated with. [`Tokens::dynamic`]
    /// is this function at the shipped treatment.
    #[must_use]
    pub fn dynamic_treated(seed: Rgb, dark: bool, treatment: Treatment) -> Tokens {
        /// Semantic hue for danger (red family), in HSL turns.
        const DANGER_HUE: f32 = 0.008;
        /// Fixed hue for read ticks (blue family, 199 degrees).
        const READ_HUE: f32 = 199.0 / 360.0;
        /// Fixed hue for cool surfaces (indigo-slate family,
        /// about 234 degrees, the WhatsHeaven dark range).
        const COOL_HUE: f32 = 234.0 / 360.0;

        let (h, seed_s, seed_l) = rgb_to_hsl(seed);
        // Surface tint: only a hint of hue in the neutrals
        // (see the scheme notes above). Which hue is the
        // treatment's warmth: a fixed indigo-slate (cool), none
        // (true neutral), or the warm neutral at about 35
        // degrees the built-in light scheme ships with.
        let s_surf = (seed_s * 0.10).clamp(0.02, 0.06);
        let (surf_h, surf_s) = match treatment.warmth {
            Warmth::Cool => (COOL_HUE, s_surf),
            Warmth::Neutral => (h, 0.0),
            Warmth::Warm => (35.0 / 360.0, s_surf),
        };
        // Cool surfaces carry the full indigo-slate tint of
        // the WhatsHeaven dark ladder (a fixed 20% saturation at
        // the cool hue), not the whisper: at the ladder's
        // lightness stops that tint is what gives the surfaces
        // their dusk blue-violet read. Text keeps
        // the whisper through the `ink` ramp below, so words
        // stay near-neutral like the native text colors.
        let surf_s = match treatment.warmth {
            Warmth::Cool => 0.20,
            _ => surf_s,
        };
        let separation = treatment.ladder_separation();
        // Widening around the ladder's extreme anchor: every
        // surface stop's distance from the anchor scales by
        // the separation, so adjacent deltas widen together
        // and the ladder's order cannot invert. The dark
        // ladder's floor is the WhatsHeaven chat surface value
        // (lightness 0.073): a deep indigo-slate, not the
        // retired near-black 0.04 floor. The authored
        // stops keep their offsets above the old base,
        // re-based on the new floor.
        const DARK_FLOOR: f32 = 0.073;
        let widen_dark = |l: f32| (DARK_FLOOR + (l - 0.04) * separation).clamp(0.01, 0.99);
        let widen_light = |l: f32| (0.99 - (0.99 - l) * separation).clamp(0.01, 0.99);
        // Accent saturation: the seed's own, floored so pastel seeds
        // still produce a confident accent, capped so neon seeds
        // stay usable.
        let s_acc = seed_s.clamp(0.45, 0.90);
        let at = |s: f32, l: f32| hsl_to_rgb(h, s, l);
        let surf = |l: f32| hsl_to_rgb(surf_h, surf_s, l);
        // Text ramp: the whisper tint at the surface hue, so
        // text stays near-neutral even where the surfaces
        // carry the full cool tint.
        let ink_s = match treatment.warmth {
            Warmth::Cool | Warmth::Warm => s_surf,
            Warmth::Neutral => 0.0,
        };
        let ink = |l: f32| hsl_to_rgb(surf_h, ink_s, l);

        if dark {
            // The dark surface stops are authored so the
            // widened ladder lands on the WhatsHeaven dark
            // values: app (lightness 0.098), panel (0.163),
            // panel alt (0.212), with the chat at the floor
            // itself.
            let bg_panel = surf(widen_dark(0.085));
            let bg_panel_alt = surf(widen_dark(0.110));
            // The dark accent is the seed at full strength:
            // the brand indigo reads on dark panels exactly
            // as shipped (#4F46E5), not as a pale tint. A seed
            // whose own lightness cannot clear the UI contrast
            // floor on the panel steps up until it does, the
            // same legibility guard the light scheme runs.
            let mut accent_l = seed_l.clamp(0.30, 0.70);
            let mut accent = at(s_acc, accent_l);
            while contrast_ratio(accent, bg_panel) < 3.2 && accent_l < 0.85 {
                accent_l += 0.02;
                accent = at(s_acc, accent_l);
            }
            let badge_bg = hsl_to_rgb(h, 0.55, 0.55);
            Tokens {
                bg_app: surf(widen_dark(0.053)),
                bg_panel,
                bg_panel_alt,
                bg_search: mix(bg_panel_alt, Rgb(0xFF, 0xFF, 0xFF), 0.10),
                bg_tile: mix(bg_panel_alt, Rgb(0xFF, 0xFF, 0xFF), 0.04),
                bg_tile_alt: mix(bg_panel_alt, Rgb(0xFF, 0xFF, 0xFF), 0.10),
                chip_active: mix(accent, bg_panel, 0.78),
                bg_chat: surf(DARK_FLOOR),
                // Soft off-whites, not pure white: full-brightness
                // text on dark surfaces glares in a dim room.
                // Primary and faint sit at the canonical ink
                // steps (ink #DCD8D1, faint #929292): 0.84 / 0.57.
                // Secondary steps up to 0.70: the canonical muted
                // (#A3A3A3, 0.64) was authored against the darker
                // canonical surfaces and falls under the AA floor
                // on the lifted panel.
                text_primary: ink(0.84),
                text_secondary: ink(0.70),
                text_faint: ink(0.57),
                accent,
                bubble_in: bg_panel_alt,
                bubble_out: hsl_to_rgb(h, seed_s.clamp(0.35, 0.60), 0.15),
                badge_bg,
                badge_text: on_color(badge_bg),
                border: surf(widen_dark(0.088)),
                system_chip: surf(widen_dark(0.144)),
                // The doodle sits about 0.07 of lightness
                // above the chat floor: present enough to
                // read as a pattern at a glance, the level
                // the reference wallpaper holds (its line
                // color against its chat background), and
                // still far under any content color.
                doodle: surf(widen_dark(0.076)),
                danger: hsl_to_rgb(DANGER_HUE, 0.65, 0.60),
                tick_read: hsl_to_rgb(READ_HUE, 0.80, 0.62),
                system_text: ink(0.92),
                glow: true,
                treatment,
            }
        } else {
            // The light ladder: white panels (the 0.99 stop)
            // over a pale warm app sheet (the 0.95 stop), the
            // chat a step below it.
            let bg_panel = surf(widen_light(0.99));
            let bg_panel_alt = surf(widen_light(0.928));
            // The light accent starts at the seed's own lightness,
            // capped at 0.45, so the canonical seed reproduces its
            // canonical value (the brand indigo) instead of a
            // ladder-shifted neighbour. Legibility guard: bright
            // hues are naturally luminous, so step the lightness
            // down until the accent clears 3.2:1 on the panel (the
            // suite's AA floor for UI colors is 3:1).
            let mut accent_l = seed_l.clamp(0.30, 0.45);
            let mut accent = at(s_acc, accent_l);
            while contrast_ratio(accent, bg_panel) < 3.2 && accent_l > 0.20 {
                accent_l -= 0.02;
                accent = at(s_acc, accent_l);
            }
            let badge_bg = hsl_to_rgb(h, 0.52, 0.40);
            Tokens {
                bg_app: surf(widen_light(0.97)),
                bg_panel,
                bg_panel_alt,
                bg_search: bg_panel_alt,
                bg_tile: bg_panel_alt,
                bg_tile_alt: bg_panel_alt,
                chip_active: hsl_to_rgb(h, seed_s.clamp(0.30, 0.55), 0.87),
                bg_chat: surf(widen_light(0.943)),
                text_primary: ink(0.10),
                text_secondary: ink(0.32),
                text_faint: ink(0.47),
                accent,
                bubble_in: bg_panel_alt,
                bubble_out: hsl_to_rgb(h, seed_s.clamp(0.30, 0.55), 0.87),
                badge_bg,
                badge_text: on_color(badge_bg),
                border: surf(widen_light(0.76)),
                system_chip: surf(widen_light(0.865)),
                doodle: surf(widen_light(0.86)),
                danger: hsl_to_rgb(DANGER_HUE, 0.62, 0.44),
                tick_read: hsl_to_rgb(READ_HUE, 0.80, 0.45),
                system_text: ink(0.28),
                glow: true,
                treatment,
            }
        }
    }
}
