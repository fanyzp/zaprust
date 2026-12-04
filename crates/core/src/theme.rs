//! Theme system: every color the UI uses comes from a semantic
//! [`Tokens`] entry, never a literal, so recoloring the app never
//! means branching UI code.
//!
//! The built-in Dark and Light schemes are fixed palettes: the
//! native tables in [`Tokens::native_dark`] and
//! [`Tokens::native_light`]. The dark table is pixel-measured
//! from the native WhatsApp Windows app; the light table is
//! the WDS light block of WhatsApp Web's served stylesheet,
//! corroborated by the owner's native light screenshots.
//! There are no other token
//! sources: the named presets and the custom-theme JSON format
//! were retired with the theme simplification, and a stored
//! settings document naming one of them degrades to the built-in
//! scheme (see [`ThemeId::parse`]).

use std::fmt;

use serde::{Deserialize, Serialize};

/// An RGB color (alpha is always opaque for theme tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Parses `#RRGGBB`.
    ///
    /// # Errors
    /// Returns [`ThemeError`] when the string is not `#` + 6 hex digits.
    pub fn from_hex(s: &str) -> Result<Self, ThemeError> {
        let hex = s.strip_prefix('#').ok_or_else(|| ThemeError::BadHex(s.to_owned()))?;
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(ThemeError::BadHex(s.to_owned()));
        }
        let v = u32::from_str_radix(hex, 16).map_err(|_| ThemeError::BadHex(s.to_owned()))?;
        Ok(Self(((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8))
    }

    /// Formats as `#RRGGBB`.
    #[must_use]
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}

/// Errors a theme file can produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeError {
    /// A color was not in `#RRGGBB` form.
    BadHex(String),
    /// The theme JSON could not be parsed.
    Json(String),
    /// A required token is missing.
    MissingToken(String),
    /// The token set fails the surface-ladder or contrast
    /// floors the built-in themes are generated under.
    InvalidLadder(String),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadHex(s) => write!(f, "invalid color {s:?}, expected #RRGGBB"),
            Self::Json(s) => write!(f, "invalid theme JSON: {s}"),
            Self::MissingToken(s) => write!(f, "theme is missing required token {s}"),
            Self::InvalidLadder(s) => write!(f, "theme fails the design floors: {s}"),
        }
    }
}

impl std::error::Error for ThemeError {}

/// Which color scheme (or rule) is active. The concrete colors are
/// the fixed native tables, see [`Tokens::native_dark`] and
/// [`Tokens::native_light`]; this enum only picks the scheme family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum ThemeId {
    /// Dark scheme.
    #[default]
    Dark,
    /// Light scheme.
    Light,
    /// Follow the operating system (resolves to Dark or Light).
    Auto,
}

/// Deserialization is manual, not derived, for settings-file
/// compatibility: older versions stored one of the retired built-in
/// palette names ("Nord", "Monokai", "Catppuccin", "TokyoNight",
/// "Gruvbox") and those files must keep loading. Every retired or
/// unrecognized name lands on Dark instead of failing the load.
impl<'de> Deserialize<'de> for ThemeId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ThemeIdVisitor;

        impl serde::de::Visitor<'_> for ThemeIdVisitor {
            type Value = ThemeId;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a theme name")
            }

            fn visit_str<E>(self, v: &str) -> Result<ThemeId, E>
            where
                E: serde::de::Error,
            {
                Ok(match v {
                    "Light" => ThemeId::Light,
                    "Auto" => ThemeId::Auto,
                    _ => ThemeId::Dark,
                })
            }
        }

        deserializer.deserialize_str(ThemeIdVisitor)
    }
}

impl ThemeId {
    /// All selectable themes, in settings order.
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::Auto];

    /// Display label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Auto => "System / Auto",
        }
    }

    /// Parses a CLI / config value (`dark`, `light`, `auto`,
    /// `system`) as a scheme. The retired palette names (`nord`,
    /// `monokai`, `catppuccin`, `tokyo-night`, `gruvbox`) are
    /// accepted and degrade gracefully to Dark as a scheme.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            "auto" | "system" => Some(Self::Auto),
            "nord" | "monokai" | "catppuccin" | "catppuccin-mocha" | "tokyo-night"
            | "tokyonight" | "tokyo" | "gruvbox" => Some(Self::Dark),
            _ => None,
        }
    }

    /// Resolves `Auto` using the OS-reported dark-mode preference.
    #[must_use]
    pub fn resolve(self, os_dark: bool) -> Self {
        match self {
            Self::Auto => {
                if os_dark {
                    Self::Dark
                } else {
                    Self::Light
                }
            }
            other => other,
        }
    }

    /// Token set for a resolved (non-Auto) theme: the fixed
    /// native table for the scheme. `Auto` falls back to Dark
    /// here; the app resolves it with [`Self::resolve`] first.
    #[must_use]
    pub fn tokens(self) -> Tokens {
        match self {
            Self::Light => Tokens::native_light(),
            Self::Dark | Self::Auto => Tokens::native_dark(),
        }
    }
}

/// How warm the generated neutrals run: a surface-hue choice the
/// theme carries, not a user color pick. The
/// built-in dark scheme is `Cool` (the warm dark ladder
/// read as brown), the built-in light scheme is `Warm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Warmth {
    /// Surfaces carry a fixed indigo-slate hue (about 234
    /// degrees, the WhatsHeaven dark family), seed-independent.
    Cool,
    /// Surfaces are true neutrals (zero saturation).
    Neutral,
    /// Surfaces carry a warm neutral hue (about 35 degrees) at
    /// the same clamped saturation.
    #[default]
    Warm,
}

/// The emboss strength steps. `Light` is the shipped default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EmbossStrength {
    /// The retired flat standard: no hairline, no resting shadow.
    Off,
    /// Hairline 0.06, shadow blur 4, shadow alpha 0.12 (dark).
    Subtle,
    /// Hairline 0.09, shadow blur 6, shadow alpha 0.20 (dark).
    #[default]
    Light,
    /// Hairline 0.12, shadow blur 10, shadow alpha 0.28 (dark).
    Medium,
}

/// The surface-vitality treatment stamped over every token set:
/// the emboss parameters (a top-edge hairline
/// and a soft under-shadow for raised surfaces), the ladder
/// separation the generated surfaces were widened by, and the
/// neutral warmth the generated surfaces carry. Not a color and
/// not part of the 18-token custom-theme format, on the
/// [`Tokens::glow`] precedent: themes carry the treatment by
/// construction because resolution stamps it. Alphas and mixes
/// are stored as 0-255 steps so the type stays `Eq` like the
/// token set it rides on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Treatment {
    /// Top-edge hairline strength: on dark schemes the mix
    /// toward the light anchor (23 is the Light step, 0.09);
    /// on light schemes the [`raised_edge`] white-mix
    /// proportion (122 is today's 0.48 derivation).
    pub highlight_alpha: u8,
    /// Under-shadow vertical offset in points (the `[0, n]`
    /// half of the shadow offset).
    pub shadow_offset_y: i8,
    /// Under-shadow blur radius.
    pub shadow_blur: u8,
    /// Under-shadow alpha (51 is the Light step on dark
    /// schemes, 0.20; 26 on light schemes, 0.10).
    pub shadow_alpha: u8,
    /// Ladder separation multiplier, times 100 (200 is the
    /// shipped 2.0 widening of the inter-surface deltas).
    pub ladder_separation_x100: u16,
    /// Neutral warmth the generated surfaces carry.
    pub warmth: Warmth,
}

impl Default for Treatment {
    fn default() -> Self {
        Self::for_scheme(true)
    }
}

impl Treatment {
    /// The shipped treatment for a scheme: the Light emboss
    /// step, ladder separation 2.0, and the scheme's warmth
    /// (cool neutrals on dark, warm on light). The light
    /// scheme scales its shadow alpha down (0.10) and keeps
    /// the raised-edge derivation for its hairline.
    #[must_use]
    pub fn for_scheme(dark: bool) -> Self {
        Self::from_strength(EmbossStrength::Light, dark)
    }

    /// A treatment at one emboss strength for a scheme, with
    /// the default separation and warmth. Dark-scheme numbers
    /// are fixed per step; the light scheme scales its
    /// shadow alpha per the same ranges and expresses its
    /// hairline as the raised-edge white mix.
    #[must_use]
    pub fn from_strength(strength: EmbossStrength, dark: bool) -> Self {
        let (highlight_alpha, shadow_offset_y, shadow_blur, shadow_alpha) = match (strength, dark) {
            (EmbossStrength::Off, _) => (0, 0, 0, 0),
            (EmbossStrength::Subtle, true) => (15, 1, 4, 31),
            (EmbossStrength::Light, true) => (23, 1, 6, 51),
            (EmbossStrength::Medium, true) => (31, 2, 10, 71),
            (EmbossStrength::Subtle, false) => (64, 1, 4, 15),
            (EmbossStrength::Light, false) => (122, 1, 6, 26),
            (EmbossStrength::Medium, false) => (166, 2, 10, 41),
        };
        Self {
            highlight_alpha,
            shadow_offset_y,
            shadow_blur,
            shadow_alpha,
            ladder_separation_x100: 200,
            warmth: if dark { Warmth::Cool } else { Warmth::Warm },
        }
    }

    /// This treatment with its emboss fields replaced by one
    /// strength step for the scheme (separation and warmth
    /// kept): the QA `--emboss` override.
    #[must_use]
    pub fn with_strength(self, strength: EmbossStrength, dark: bool) -> Self {
        let s = Self::from_strength(strength, dark);
        Self {
            highlight_alpha: s.highlight_alpha,
            shadow_offset_y: s.shadow_offset_y,
            shadow_blur: s.shadow_blur,
            shadow_alpha: s.shadow_alpha,
            ..self
        }
    }
}

/// The serde default for [`Tokens::treatment`] in theme
/// documents written before the field existed.
fn default_treatment() -> Treatment {
    Treatment::default()
}

/// Semantic color tokens. UI code may only use these, never literals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    /// The rail and empty-right-side rung, also the fill of
    /// the full-window shells (connect, lock, settings). It is
    /// not the Web spec's app wash (#0A1014): no surface
    /// paints that value.
    pub bg_app: Rgb,
    /// Side panels (list, settings).
    pub bg_panel: Rgb,
    /// Alternate panel surface (cards, composer).
    pub bg_panel_alt: Rgb,
    /// The top panel-side rung: the search pill, the circular
    /// action buttons and the selected list row. Screenshot-
    /// measured only on the native dark scheme (#2E2F2F): no
    /// WDS or classic spec token backs this rung. The light
    /// value is the family app-sheet tone, UNVERIFIED: no spec
    /// token backs the rung and the native light references
    /// do not cover the list panel.
    pub bg_search: Rgb,
    /// The empty-state tile rung (the Calls tiles), measured
    /// on the native dark scheme (#262828, owner's Calls
    /// screenshot); the light value is the family app-sheet
    /// tone, UNVERIFIED like `bg_search`. Documents written
    /// before this token existed fall back to the measured
    /// dark value (see `default_bg_tile`).
    #[serde(default = "default_bg_tile")]
    pub bg_tile: Rgb,
    /// The second Calls tile rung: tiles two and three rest
    /// one step above `bg_tile` (#343636 on the same native
    /// screenshot, pass-3 critique). Light follows `bg_tile`.
    #[serde(default = "default_bg_tile_alt")]
    pub bg_tile_alt: Rgb,
    /// The selected filter chip's resting fill. Measured on
    /// the native dark scheme (#103529, the WDS accent
    /// deemphasized and selected filter surface); the light
    /// value is the same tokens' light step (#D9FDD3).
    pub chip_active: Rgb,
    /// The phone bottom bar's fill: the mobile client's own
    /// surface, not the rail's rung. The dark value is
    /// pixel-sampled from the owner's native mobile reference
    /// (the bar zone's dominant tone #0B1014, a near-black
    /// step below the panel ground); the light value is the
    /// mobile light bar's white (the family's surface-default).
    /// Documents written before this token existed fall back
    /// to the measured dark value (see `default_bg_nav_bar`).
    #[serde(default = "default_bg_nav_bar")]
    pub bg_nav_bar: Rgb,
    /// The selected tab's glyph tone on the phone bottom bar,
    /// resting on the `chip_active` pill. The dark value is
    /// the pale green sampled from the same mobile reference
    /// (#D9FDD3, the tone the light scheme's chip wears as
    /// its fill); the light value pins the on-tint tone the
    /// selected glyph computes from the family table (the
    /// accent mixed 0.3 toward the ink), so light rendering
    /// does not move. Documents written before this token
    /// existed fall back to the measured dark value (see
    /// `default_nav_selected_glyph`).
    #[serde(default = "default_nav_selected_glyph")]
    pub nav_selected_glyph: Rgb,
    /// Chat area background (flat).
    pub bg_chat: Rgb,
    /// Primary text.
    pub text_primary: Rgb,
    /// Secondary text (previews, subtitles).
    pub text_secondary: Rgb,
    /// Faint text (timestamps). Provisional: a home ramp
    /// step, not pixel-measured and backed by no spec token.
    pub text_faint: Rgb,
    /// Brand accent (buttons, links).
    pub accent: Rgb,
    /// Incoming bubble.
    pub bubble_in: Rgb,
    /// Outgoing bubble.
    pub bubble_out: Rgb,
    /// Unread badge background.
    pub badge_bg: Rgb,
    /// Unread badge text.
    pub badge_text: Rgb,
    /// Subtle borders and separators.
    pub border: Rgb,
    /// Surface of the end-to-end encryption notice card
    /// inside the chat: the WDS system-bubble e2e surface
    /// (`--WDS-systems-bubble-surface-e2e`, #1D1F1F on the
    /// dark scheme, #FFF0D4 on the light scheme).
    pub system_chip: Rgb,
    /// Legacy doodle line color. Kept because the serialized
    /// custom-theme format carries it, but nothing paints it: the
    /// chat background is flat now.
    pub doodle: Rgb,
    /// Danger / destructive.
    pub danger: Rgb,
    /// Read-tick color (the blue ticks familiar from `WhatsApp`).
    pub tick_read: Rgb,
    /// Text color of system chips (encryption notices): the
    /// WDS e2e content tone (`--WDS-systems-bubble-content-e2e`,
    /// #FFD279 on the dark scheme; on the light scheme WDS
    /// draws the content as black at 60%, and the token
    /// carries the scheme's opaque ink, the standing light
    /// precedent for notice text).
    pub system_text: Rgb,
    /// Surface of the business-platform notice card (the
    /// "uses a secure service from Meta" family): the WDS
    /// system-bubble business surface
    /// (`--WDS-systems-bubble-surface-business`, #1D1F1F on
    /// the dark scheme, #D5FDED on the light scheme). Not
    /// part of the 18-token custom-theme format: documents
    /// written before this token existed fall back to the
    /// measured dark value (see `default_notice_business`).
    #[serde(default = "default_notice_business")]
    pub notice_business: Rgb,
    /// Text color of the business-platform notice card: the
    /// WDS business content tone
    /// (`--WDS-systems-bubble-content-business`, #06CF9C on
    /// the dark scheme; the light scheme follows the
    /// `system_text` ink precedent).
    #[serde(default = "default_notice_business_text")]
    pub notice_business_text: Rgb,
    /// Surface of the generic official notice card (the
    /// Meta AI disclosure family): the WDS system-bubble
    /// system surface (`--WDS-systems-bubble-surface-system`,
    /// #1D1F1F on the dark scheme; on the light scheme WDS
    /// draws white at 90% over the chat ground, and the
    /// token carries opaque white).
    #[serde(default = "default_notice_system")]
    pub notice_system: Rgb,
    /// Text color of the generic official notice card: the
    /// WDS deemphasized content tone (white at 60% on the
    /// dark scheme, carried here as its composite over the
    /// dark system surface; the light scheme follows the
    /// `system_text` ink precedent).
    #[serde(default = "default_notice_system_text")]
    pub notice_system_text: Rgb,
    /// Whether the glow treatment (Liquid Glass: translucent
    /// seed-tinted fills, the specular top edge, the deeper
    /// floating shadow) applies to floating surfaces. Not a
    /// color and not part of the 18-token custom-theme format:
    /// generated and parsed themes default it on, and the app
    /// stamps the user's Appearance setting (default off) over
    /// every token set it builds.
    #[serde(default = "default_glow")]
    pub glow: bool,
    /// The surface-vitality treatment (emboss, ladder
    /// separation, neutral warmth) stamped at resolution time;
    /// see [`Treatment`]. Not a color and not part of the
    /// 18-token custom-theme format.
    #[serde(default = "default_treatment")]
    pub treatment: Treatment,
}

/// The serde default for [`Tokens::glow`] in theme documents
/// written before the field existed: the historical look.
fn default_glow() -> bool {
    true
}

/// The serde default for [`Tokens::bg_tile`]: the measured
/// native dark tile rung.
fn default_bg_tile() -> Rgb {
    Rgb(0x26, 0x28, 0x28)
}

/// The serde default for [`Tokens::bg_tile_alt`]: the
/// measured native dark second tile rung.
fn default_bg_tile_alt() -> Rgb {
    Rgb(0x34, 0x36, 0x36)
}

/// The serde default for [`Tokens::bg_nav_bar`]: the
/// measured mobile dark bar tone.
fn default_bg_nav_bar() -> Rgb {
    Rgb(0x0B, 0x10, 0x14)
}

/// The serde default for [`Tokens::nav_selected_glyph`]:
/// the pale green sampled from the owner's mobile reference.
fn default_nav_selected_glyph() -> Rgb {
    Rgb(0xD9, 0xFD, 0xD3)
}

/// The serde default for [`Tokens::notice_business`]: the
/// measured native dark business-notice surface.
fn default_notice_business() -> Rgb {
    Rgb(0x1D, 0x1F, 0x1F)
}

/// The serde default for [`Tokens::notice_business_text`]:
/// the measured native dark business-notice content tone.
fn default_notice_business_text() -> Rgb {
    Rgb(0x06, 0xCF, 0x9C)
}

/// The serde default for [`Tokens::notice_system`]: the
/// measured native dark system-notice surface.
fn default_notice_system() -> Rgb {
    Rgb(0x1D, 0x1F, 0x1F)
}

/// The serde default for [`Tokens::notice_system_text`]:
/// the native dark deemphasized content tone, composited
/// over the dark system surface.
fn default_notice_system_text() -> Rgb {
    Rgb(0xA5, 0xA5, 0xA5)
}

impl Tokens {
    /// Blends this token set toward `other` by `p` (0 = self,
    /// 1 = other), field by field: the theme crossfade's
    /// interpolation. The one non-color field switches at the
    /// midpoint.
    #[must_use]
    pub fn blend(&self, other: &Self, p: f32) -> Self {
        let m = |a: Rgb, b: Rgb| mix(a, b, p);
        Self {
            bg_app: m(self.bg_app, other.bg_app),
            bg_panel: m(self.bg_panel, other.bg_panel),
            bg_panel_alt: m(self.bg_panel_alt, other.bg_panel_alt),
            bg_search: m(self.bg_search, other.bg_search),
            bg_tile: m(self.bg_tile, other.bg_tile),
            bg_tile_alt: m(self.bg_tile_alt, other.bg_tile_alt),
            chip_active: m(self.chip_active, other.chip_active),
            bg_nav_bar: m(self.bg_nav_bar, other.bg_nav_bar),
            nav_selected_glyph: m(self.nav_selected_glyph, other.nav_selected_glyph),
            bg_chat: m(self.bg_chat, other.bg_chat),
            text_primary: m(self.text_primary, other.text_primary),
            text_secondary: m(self.text_secondary, other.text_secondary),
            text_faint: m(self.text_faint, other.text_faint),
            accent: m(self.accent, other.accent),
            bubble_in: m(self.bubble_in, other.bubble_in),
            bubble_out: m(self.bubble_out, other.bubble_out),
            badge_bg: m(self.badge_bg, other.badge_bg),
            badge_text: m(self.badge_text, other.badge_text),
            border: m(self.border, other.border),
            system_chip: m(self.system_chip, other.system_chip),
            doodle: m(self.doodle, other.doodle),
            danger: m(self.danger, other.danger),
            tick_read: m(self.tick_read, other.tick_read),
            system_text: m(self.system_text, other.system_text),
            notice_business: m(self.notice_business, other.notice_business),
            notice_business_text: m(self.notice_business_text, other.notice_business_text),
            notice_system: m(self.notice_system, other.notice_system),
            notice_system_text: m(self.notice_system_text, other.notice_system_text),
            glow: if p < 0.5 { self.glow } else { other.glow },
            treatment: if p < 0.5 { self.treatment } else { other.treatment },
        }
    }

    /// The built-in dark scheme: the fixed native table,
    /// [`Tokens::native_dark`].
    #[must_use]
    pub fn dark() -> Self {
        Self::native_dark()
    }

    /// The built-in light scheme: the fixed native table,
    /// [`Tokens::native_light`].
    #[must_use]
    pub fn light() -> Self {
        Self::native_light()
    }

    /// The native dark scheme, pinned: the WhatsApp Windows
    /// app's measured dark palette. The surface ladder is the
    /// measured one: the list panel and the chat ground share
    /// the darkest tone (#161717), the rail and the right side
    /// sit one step up (#1D1F1F), the composer pill and cards
    /// one more (#242626), the Calls tiles rest on their own
    /// measured rungs (#262828, then #343636: `bg_tile` and
    /// `bg_tile_alt`), and the search pill, the circular
    /// action buttons and the selected list row top the ladder
    /// at #2E2F2F, pinned as their own token (`bg_search`).
    /// The accent is the native bright green (#21C063), the
    /// outgoing bubble its deep green (#144D37), and the unread
    /// badge wears the accent with the on-color the shared rule
    /// computes for it. Text is neutral: the native surfaces
    /// carry almost no hue, so the ink ramp is grey, not the
    /// blue-green tint of the retired generated ladder.
    /// The notice-card surfaces are the WDS system-bubble
    /// surfaces: e2e, business and system cards all rest on
    /// #1D1F1F on this scheme and differ by their content
    /// tones (`system_text` #FFD279, `notice_business_text`
    /// #06CF9C, `notice_system_text` the deemphasized white).
    /// `danger` keeps the family's red (#EA5A5A) and the text
    /// ramp its documented family values: UNVERIFIED against
    /// the native app until a reference measures them.
    #[must_use]
    pub fn native_dark() -> Self {
        let accent = Rgb(0x21, 0xC0, 0x63);
        Self {
            bg_app: Rgb(0x1D, 0x1F, 0x1F),
            bg_panel: Rgb(0x16, 0x17, 0x17),
            bg_panel_alt: Rgb(0x24, 0x26, 0x26),
            bg_search: Rgb(0x2E, 0x2F, 0x2F),
            bg_tile: Rgb(0x26, 0x28, 0x28),
            bg_tile_alt: Rgb(0x34, 0x36, 0x36),
            chip_active: Rgb(0x10, 0x35, 0x29),
            bg_nav_bar: Rgb(0x0B, 0x10, 0x14),
            nav_selected_glyph: Rgb(0xD9, 0xFD, 0xD3),
            bg_chat: Rgb(0x16, 0x17, 0x17),
            text_primary: Rgb(0xED, 0xED, 0xED),
            text_secondary: Rgb(0xA3, 0xA3, 0xA3),
            text_faint: Rgb(0x70, 0x70, 0x70),
            accent,
            bubble_in: Rgb(0x24, 0x26, 0x26),
            bubble_out: Rgb(0x14, 0x4D, 0x37),
            badge_bg: accent,
            badge_text: on_color(accent),
            // The divider rung is the measured tile tone, one
            // step above the app ground: the column hairlines
            // must read as deliberate lines against the panel
            // floor, not blend into it.
            border: Rgb(0x26, 0x28, 0x28),
            system_chip: Rgb(0x1D, 0x1F, 0x1F),
            doodle: Rgb(0x1D, 0x1F, 0x1F),
            danger: Rgb(0xEA, 0x5A, 0x5A),
            tick_read: Rgb(0x53, 0xBD, 0xEB),
            system_text: Rgb(0xFF, 0xD2, 0x79),
            notice_business: Rgb(0x1D, 0x1F, 0x1F),
            notice_business_text: Rgb(0x06, 0xCF, 0x9C),
            notice_system: Rgb(0x1D, 0x1F, 0x1F),
            notice_system_text: Rgb(0xA5, 0xA5, 0xA5),
            glow: true,
            treatment: Treatment::for_scheme(true),
        }
    }

    /// The native light scheme, pinned: the WDS light block
    /// (`.x15xz1xp`) of the same served WhatsApp Web stylesheet
    /// the dark table's spec values come from, corroborated by
    /// pixel samples from the owner's native light conversation
    /// screenshot (chat ground #F5F1EB, incoming bubble and
    /// composer pill #FFFFFF, primary text #0A0A0A, composer
    /// placeholder #666666). The mapping follows the dark
    /// table's token identities: `bg_app` is the nav-bar rung
    /// (#F7F5F3, shared with the chat tray), `bg_panel` the
    /// white default surface, `bg_panel_alt` the composer
    /// rung (#FFFFFF), `bg_chat` the chat wallpaper (#F5F1EB),
    /// `chip_active` the selected filter surface (#D9FDD3),
    /// `accent` the WDS light accent (#1DAA61) and `tick_read`
    /// the read-content color (#007BFC). Two entries are
    /// documented composites of alpha spec values: the
    /// deemphasized content color (black at 60 percent) stands
    /// as `text_secondary` #666666, its pixel-confirmed value
    /// on the white composer pill, and the divider line (black
    /// at 10 percent over the white panel) stands as `border`
    /// #E6E6E6. `bg_search`, `bg_tile`, `bg_tile_alt` and
    /// `text_faint` have no WDS counterpart and no native
    /// light measurement: they keep the family values and
    /// stay UNVERIFIED.
    #[must_use]
    pub fn native_light() -> Self {
        let badge = Rgb(0x25, 0xD3, 0x66);
        Self {
            bg_app: Rgb(0xF7, 0xF5, 0xF3),
            bg_panel: Rgb(0xFF, 0xFF, 0xFF),
            bg_panel_alt: Rgb(0xFF, 0xFF, 0xFF),
            bg_search: Rgb(0xF0, 0xF2, 0xF5),
            bg_tile: Rgb(0xF0, 0xF2, 0xF5),
            bg_tile_alt: Rgb(0xF0, 0xF2, 0xF5),
            chip_active: Rgb(0xD9, 0xFD, 0xD3),
            bg_nav_bar: Rgb(0xFF, 0xFF, 0xFF),
            nav_selected_glyph: Rgb(0x05, 0x7E, 0x66),
            bg_chat: Rgb(0xF5, 0xF1, 0xEB),
            text_primary: Rgb(0x0A, 0x0A, 0x0A),
            text_secondary: Rgb(0x66, 0x66, 0x66),
            text_faint: Rgb(0x7A, 0x88, 0x91),
            accent: Rgb(0x1D, 0xAA, 0x61),
            bubble_in: Rgb(0xFF, 0xFF, 0xFF),
            bubble_out: Rgb(0xD9, 0xFD, 0xD3),
            badge_bg: badge,
            badge_text: on_color(badge),
            border: Rgb(0xE6, 0xE6, 0xE6),
            system_chip: Rgb(0xFF, 0xF0, 0xD4),
            doodle: Rgb(0xDC, 0xD4, 0xC6),
            danger: Rgb(0xEA, 0x5A, 0x5A),
            tick_read: Rgb(0x00, 0x7B, 0xFC),
            system_text: Rgb(0x11, 0x1B, 0x21),
            notice_business: Rgb(0xD5, 0xFD, 0xED),
            notice_business_text: Rgb(0x11, 0x1B, 0x21),
            notice_system: Rgb(0xFF, 0xFF, 0xFF),
            notice_system_text: Rgb(0x11, 0x1B, 0x21),
            glow: true,
            treatment: Treatment::for_scheme(false),
        }
    }

    /// Applies the user's Saturation / Contrast appearance controls
    /// to a token set. Pure and deterministic.
    ///
    /// - **Saturation** (`saturation`, clamped to `0.0..=1.5`): each
    ///   color is converted to HSL and its saturation is multiplied,
    ///   keeping hue and lightness, greys stay grey, palette identity
    ///   survives.
    /// - **Contrast** (`contrast`, clamped to `0.8..=1.2`): each
    ///   channel is scaled away from (or toward) the theme's anchor,
    ///   the relative luminance of `bg_app`, in RGB space:
    ///   `c' = clamp(anchor + (c - anchor) * contrast)`.
    ///
    /// Saturation is applied first, then contrast. At the defaults
    /// (`1.0`, `1.0`) the transform is the identity. All tokens are
    /// opaque RGB, so there is no alpha to preserve.
    #[must_use]
    pub fn adjust(self, saturation: f32, contrast: f32) -> Tokens {
        if (saturation - 1.0).abs() < f32::EPSILON && (contrast - 1.0).abs() < f32::EPSILON {
            return self;
        }
        let saturation = saturation.clamp(0.0, 1.5);
        let contrast = contrast.clamp(0.8, 1.2);
        // Contrast pivots around the background color itself: the
        // background maps to itself, and every other color's
        // per-channel distance from it is scaled, so raising
        // contrast can never wash the background out or dim text
        // toward it.
        let anchor = self.bg_app;
        let map = |c: Rgb| adjust_color(c, saturation, contrast, anchor);
        Tokens {
            bg_app: map(self.bg_app),
            bg_panel: map(self.bg_panel),
            bg_panel_alt: map(self.bg_panel_alt),
            bg_search: map(self.bg_search),
            bg_tile: map(self.bg_tile),
            bg_tile_alt: map(self.bg_tile_alt),
            chip_active: map(self.chip_active),
            bg_nav_bar: map(self.bg_nav_bar),
            nav_selected_glyph: map(self.nav_selected_glyph),
            bg_chat: map(self.bg_chat),
            text_primary: map(self.text_primary),
            text_secondary: map(self.text_secondary),
            text_faint: map(self.text_faint),
            accent: map(self.accent),
            bubble_in: map(self.bubble_in),
            bubble_out: map(self.bubble_out),
            badge_bg: map(self.badge_bg),
            badge_text: map(self.badge_text),
            border: map(self.border),
            system_chip: map(self.system_chip),
            doodle: map(self.doodle),
            danger: map(self.danger),
            tick_read: map(self.tick_read),
            system_text: map(self.system_text),
            notice_business: map(self.notice_business),
            notice_business_text: map(self.notice_business_text),
            notice_system: map(self.notice_system),
            notice_system_text: map(self.notice_system_text),
            glow: self.glow,
            treatment: self.treatment,
        }
    }

    /// Returns the token set with the glow treatment switched
    /// on or off (see [`Tokens::glow`]). Pure.
    #[must_use]
    pub fn with_glow(mut self, glow: bool) -> Self {
        self.glow = glow;
        self
    }

    /// Returns the token set with a different stamped
    /// [`Treatment`] (see [`Tokens::treatment`]). Pure. The
    /// colors do not move: only the stamp changes, and the
    /// derivations that read the treatment (the emboss hairline)
    /// follow the new stamp.
    #[must_use]
    pub fn with_treatment(mut self, treatment: Treatment) -> Self {
        self.treatment = treatment;
        self
    }
}

/// WCAG relative luminance of an sRGB color (0.0 black – 1.0 white).
#[must_use]
pub(crate) fn relative_luminance(c: Rgb) -> f32 {
    let f = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c.0) + 0.7152 * f(c.1) + 0.0722 * f(c.2)
}

/// WCAG contrast ratio between two colors (1.0 – 21.0).
#[must_use]
pub(crate) fn contrast_ratio(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Linear mix of two colors: `t = 0` is `a`, `t = 1` is `b`.
#[must_use]
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Rgb(ch(a.0, b.0), ch(a.1, b.1), ch(a.2, b.2))
}

const BLACK: Rgb = Rgb(0, 0, 0);
const WHITE: Rgb = Rgb(255, 255, 255);

/// The hover step for a filled control: 12% toward white when the
/// fill is dark, 12% toward black when it is light. One documented
/// derivation for every theme, built in or custom.
#[must_use]
pub fn hover_step(fill: Rgb) -> Rgb {
    if relative_luminance(fill) < 0.35 {
        mix(fill, WHITE, 0.12)
    } else {
        mix(fill, BLACK, 0.12)
    }
}

/// The pressed step: the opposite direction from [`hover_step`],
/// same 12% distance.
#[must_use]
pub fn pressed_step(fill: Rgb) -> Rgb {
    if relative_luminance(fill) < 0.35 {
        mix(fill, BLACK, 0.12)
    } else {
        mix(fill, WHITE, 0.12)
    }
}

/// The raised top edge for a solid raised surface (a bubble, the
/// composer, a selected row): the fill stepped a small way toward
/// the scheme's text color on dark fills, toward white on light
/// fills, painted as a 1 px line along the surface's top. It is
/// what gives solid surfaces the lifted read the glass treatment
/// gives floating ones, in the glow-off path too. A derivation
/// like [`hover_step`], not a token, so custom themes get it from
/// their own colors.
#[must_use]
pub fn raised_edge(fill: Rgb, text: Rgb) -> Rgb {
    if relative_luminance(text) > relative_luminance(fill) {
        // Dark scheme: the text color is the light anchor.
        raised_edge_mix(fill, text, 0.128)
    } else {
        // Light scheme: white is the light anchor.
        raised_edge_mix(fill, text, 0.48)
    }
}

/// [`raised_edge`] at an explicit mix proportion: the emboss
/// hairline the app paints from the stamped treatment's
/// highlight strength, so a strength sweep
/// moves the painted edge and the derivation together. The
/// anchor choice matches `raised_edge`: the text color on
/// dark fills, white on light fills.
#[must_use]
pub fn raised_edge_mix(fill: Rgb, text: Rgb, m: f32) -> Rgb {
    if relative_luminance(text) > relative_luminance(fill) {
        mix(fill, text, m)
    } else {
        mix(fill, WHITE, m)
    }
}

/// The elevated-card step: the resting fill for a card that sits
/// on a panel (grouped sections in the info dock, the solid base
/// under floating glass). One value step above the panel fill it
/// sits on, in the ladder's own terms: a small mix toward white
/// on dark fills (where a few RGB points double the luminance),
/// a long mix toward white on light fills (where the card reads
/// as the near-white sheet on the grey panel, the mainstream
/// light-theme card). A derivation like [`hover_step`], not a
/// token, so custom themes get it from their own panel colors.
#[must_use]
pub fn elevated_step(fill: Rgb) -> Rgb {
    if relative_luminance(fill) < 0.35 {
        mix(fill, WHITE, 0.07)
    } else {
        mix(fill, WHITE, 0.45)
    }
}

/// The text color for content sitting on a filled surface:
/// whichever of black or white computes to the higher WCAG
/// contrast against the fill. (For any fill, the better of the two
/// always clears AA: the maximum of the two ratios is at least
/// the square root of the full 21:1 range.)
#[must_use]
pub fn on_color(fill: Rgb) -> Rgb {
    if contrast_ratio(BLACK, fill) >= contrast_ratio(WHITE, fill) {
        BLACK
    } else {
        WHITE
    }
}

/// The label palette: the wire's label color index mapped
/// through one fixed table, in the protocol's own order. It
/// lives in core, next to the pair logic, so the contrast
/// tests can pin every palette color as a tag pair (see
/// [`label_tag_color`]); the app maps an index through this
/// table and nothing else.
pub const LABEL_PALETTE: [Rgb; 20] = [
    Rgb(0x8d, 0x6e, 0x63),
    Rgb(0xff, 0x70, 0x43),
    Rgb(0xef, 0x53, 0x50),
    Rgb(0xec, 0x40, 0x7a),
    Rgb(0xab, 0x47, 0xbc),
    Rgb(0x7e, 0x57, 0xc2),
    Rgb(0x5c, 0x6b, 0xc0),
    Rgb(0x42, 0xa5, 0xf5),
    Rgb(0x29, 0xb6, 0xf6),
    Rgb(0x26, 0xc6, 0xda),
    Rgb(0x26, 0xa6, 0x9a),
    Rgb(0x66, 0xbb, 0x6a),
    Rgb(0x9c, 0xcc, 0x65),
    Rgb(0xd4, 0xe1, 0x57),
    Rgb(0xff, 0xee, 0x58),
    Rgb(0xff, 0xca, 0x28),
    Rgb(0xff, 0xa7, 0x26),
    Rgb(0x78, 0x90, 0x9c),
    Rgb(0xbd, 0xbd, 0xbd),
    Rgb(0x4d, 0xb3, 0x6f),
];

/// The text and dot color for a label tag: the palette color
/// stepped toward the scheme's primary text token until it
/// clears the same 4.5:1 AA floor the token pairs are pinned
/// to, measured against the tag's own fill (the palette color
/// mixed 0.22 over the panel, the fill the tag actually
/// paints). The raw palette color is returned unchanged when
/// it already clears the floor, so a label keeps its identity
/// color wherever that color is legible; the stepped result
/// stays in the palette color's family because every step is
/// a mix toward the text token along one line. When even the
/// text token cannot clear the floor against the fill (a
/// mid-luminance fill under a light palette color), the walk
/// continues past the token toward the pole on the token's
/// side of the fill, white in dark schemes and black in
/// light, instead of returning a color known to fail.
#[must_use]
pub fn label_tag_color(color: Rgb, panel: Rgb, text: Rgb) -> Rgb {
    let fill = mix(panel, color, 0.22);
    for step in 0..=20 {
        let candidate = mix(color, text, step as f32 / 20.0);
        if contrast_ratio(candidate, fill) >= 4.5 {
            return candidate;
        }
    }
    // The fill sits in the luminance dead zone for this pair:
    // keep stepping from the token toward its pole.
    let pole = if relative_luminance(text) > relative_luminance(fill) { WHITE } else { BLACK };
    for step in 1..=20 {
        let candidate = mix(text, pole, step as f32 / 20.0);
        if contrast_ratio(candidate, fill) >= 4.5 {
            return candidate;
        }
    }
    pole
}

impl Tokens {
    /// Text color for content sitting on the accent fill (the
    /// Primary button); see [`on_color`].
    #[must_use]
    pub fn on_accent(&self) -> Rgb {
        on_color(self.accent)
    }

    /// Text color for content on the danger fill; same rule as
    /// [`Tokens::on_accent`].
    #[must_use]
    pub fn on_danger(&self) -> Rgb {
        on_color(self.danger)
    }
}

fn adjust_color(c: Rgb, saturation: f32, contrast: f32, anchor: Rgb) -> Rgb {
    let (h, s, l) = rgb_to_hsl(c);
    let saturated = hsl_to_rgb(h, (s * saturation).clamp(0.0, 1.0), l);
    let scale = |v: u8, pivot: u8| {
        let c01 = f32::from(v) / 255.0;
        let p01 = f32::from(pivot) / 255.0;
        let out = p01 + (c01 - p01) * contrast;
        (out.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Rgb(scale(saturated.0, anchor.0), scale(saturated.1, anchor.1), scale(saturated.2, anchor.2))
}

pub(crate) fn rgb_to_hsl(c: Rgb) -> (f32, f32, f32) {
    let (r, g, b) = (f32::from(c.0) / 255.0, f32::from(c.1) / 255.0, f32::from(c.2) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = f32::midpoint(max, min);
    if (max - min).abs() < f32::EPSILON {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if (max - r).abs() < f32::EPSILON {
        let mut h = (g - b) / d;
        if g < b {
            h += 6.0;
        }
        h
    } else if (max - g).abs() < f32::EPSILON {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

pub(crate) fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Rgb {
    if s.abs() < f32::EPSILON {
        let v = (l.clamp(0.0, 1.0) * 255.0).round() as u8;
        return Rgb(v, v, v);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let chan = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 1.0 / 2.0 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Rgb(chan(h + 1.0 / 3.0), chan(h), chan(h - 1.0 / 3.0))
}

impl Tokens {
    /// Whether this is a light theme (decided by app-background luminance).
    /// The app uses it for base visuals and card shadows.
    #[must_use]
    pub fn is_light(&self) -> bool {
        let lum = 0.2126 * f32::from(self.bg_app.0)
            + 0.7152 * f32::from(self.bg_app.1)
            + 0.0722 * f32::from(self.bg_app.2);
        lum > 150.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        for hex in ["#00A884", "#2E3440", "#FFFFFF", "#000000"] {
            assert_eq!(Rgb::from_hex(hex).unwrap().to_hex(), hex);
        }
    }

    #[test]
    fn hex_rejects_garbage() {
        assert!(Rgb::from_hex("00A884").is_err());
        assert!(Rgb::from_hex("#12345").is_err());
        assert!(Rgb::from_hex("#GGGGGG").is_err());
    }

    #[test]
    fn auto_resolves_by_os_preference() {
        assert_eq!(ThemeId::Auto.resolve(true), ThemeId::Dark);
        assert_eq!(ThemeId::Auto.resolve(false), ThemeId::Light);
        assert_eq!(ThemeId::Dark.resolve(false), ThemeId::Dark);
        assert_eq!(ThemeId::Light.resolve(true), ThemeId::Light);
    }

    #[test]
    fn parse_theme_names() {
        assert_eq!(ThemeId::parse("dark"), Some(ThemeId::Dark));
        assert_eq!(ThemeId::parse("SYSTEM"), Some(ThemeId::Auto));
        assert_eq!(ThemeId::parse("sepia"), None);
    }

    #[test]
    fn schemes_report_light_correctly() {
        assert!(Tokens::light().is_light());
        assert!(!Tokens::dark().is_light());
    }

    #[test]
    fn shipped_badge_colors_are_the_native_greens() {
        // The shipped schemes pin the native badge greens: the
        // dark scheme's badge is the native accent itself, the
        // light scheme's is the family's bright badge green.
        assert_eq!(Tokens::dark().badge_bg, Rgb(0x21, 0xC0, 0x63));
        assert_eq!(Tokens::light().badge_bg, Rgb(0x25, 0xD3, 0x66));
    }

    #[test]
    fn builtin_schemes_are_the_native_tables() {
        assert_eq!(Tokens::dark(), Tokens::native_dark());
        assert_eq!(Tokens::light(), Tokens::native_light());
        assert_eq!(ThemeId::Dark.tokens(), Tokens::dark());
        assert_eq!(ThemeId::Light.tokens(), Tokens::light());
        assert_eq!(ThemeId::Auto.tokens(), Tokens::dark(), "Auto falls back to Dark");
    }

    /// The native dark ladder is the measured one, and it is not
    /// the generated ladder's shape: the panel and the chat
    /// ground share the darkest tone, the app ground (rail and
    /// right side) sits above them, and the pill rung tops the
    /// resting surfaces. This test pins the table so a future
    /// palette edit cannot quietly re-tint it.
    #[test]
    fn native_dark_table_is_the_measured_one() {
        let t = Tokens::native_dark();
        assert_eq!(t.bg_panel, Rgb(0x16, 0x17, 0x17));
        assert_eq!(t.bg_chat, t.bg_panel, "panel and chat share the darkest tone");
        assert_eq!(t.bg_app, Rgb(0x1D, 0x1F, 0x1F));
        assert_eq!(t.bg_panel_alt, Rgb(0x24, 0x26, 0x26));
        assert_eq!(t.accent, Rgb(0x21, 0xC0, 0x63));
        assert_eq!(t.bubble_out, Rgb(0x14, 0x4D, 0x37));
        assert_eq!(t.bubble_in, t.bg_panel_alt);
        // The notice-card surfaces are the WDS system-bubble
        // surfaces: on the dark scheme all three rest on the
        // app ground (#1D1F1F) and differ by content tone.
        assert_eq!(t.system_chip, Rgb(0x1D, 0x1F, 0x1F));
        assert_eq!(t.notice_business, t.system_chip);
        assert_eq!(t.notice_system, t.system_chip);
        assert_eq!(t.system_text, Rgb(0xFF, 0xD2, 0x79));
        assert_eq!(t.notice_business_text, Rgb(0x06, 0xCF, 0x9C));
        // The top rung and the selected chip, measured from the
        // owner's native screenshots (independent critique pass
        // 1): the search pill, the selected row and the round
        // buttons rest at #2E2F2F; the active filter chip rests
        // at the fixed #103529, never a formula mix.
        assert_eq!(t.bg_search, Rgb(0x2E, 0x2F, 0x2F));
        // The Calls tile rungs, measured from the same Calls
        // screenshot: the first tile rests at #262828, one step
        // above the app ground and below the card rung, and
        // the second and third tiles rest at #343636.
        assert_eq!(t.bg_tile, Rgb(0x26, 0x28, 0x28));
        assert_eq!(t.bg_tile_alt, Rgb(0x34, 0x36, 0x36));
        assert_eq!(t.chip_active, Rgb(0x10, 0x35, 0x29));
        // The phone bar's own surface and its selected glyph,
        // sampled from the owner's native mobile reference:
        // the bar rests at #0B1014, below the panel ground,
        // and the selected glyph wears the pale green.
        assert_eq!(t.bg_nav_bar, Rgb(0x0B, 0x10, 0x14));
        assert_eq!(t.nav_selected_glyph, Rgb(0xD9, 0xFD, 0xD3));
        let (panel, app, alt) = (
            relative_luminance(t.bg_panel),
            relative_luminance(t.bg_app),
            relative_luminance(t.bg_panel_alt),
        );
        assert!(panel < app && app < alt, "native ladder order: {panel:.4} {app:.4} {alt:.4}");
        assert!(app >= panel * 1.4, "the app step must read over the panel");
        // The measured ladder is near-neutral, not the generated
        // ladder's cool tint: on every resting surface green and
        // blue sit equal, one or two steps above red.
        for c in [t.bg_chat, t.bg_app, t.bg_panel, t.bg_panel_alt] {
            assert_eq!(c.1, c.2, "native surfaces keep green and blue equal: {c:?}");
            assert!(
                (1..=2).contains(&(i32::from(c.2) - i32::from(c.0))),
                "native surface tint delta must stay within two steps: {c:?}"
            );
        }
    }

    /// The native light table: the WDS light block of the
    /// served WhatsApp Web stylesheet, pinned the same way
    /// (see the constructor's provenance note).
    #[test]
    fn native_light_table_is_the_wds_palette() {
        let t = Tokens::native_light();
        assert_eq!(t.bg_panel, Rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(t.bg_app, Rgb(0xF7, 0xF5, 0xF3));
        assert_eq!(t.bg_panel_alt, Rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(t.bg_chat, Rgb(0xF5, 0xF1, 0xEB));
        assert_eq!(t.text_primary, Rgb(0x0A, 0x0A, 0x0A));
        assert_eq!(t.text_secondary, Rgb(0x66, 0x66, 0x66));
        assert_eq!(t.accent, Rgb(0x1D, 0xAA, 0x61));
        assert_eq!(t.chip_active, Rgb(0xD9, 0xFD, 0xD3));
        assert_eq!(t.bubble_out, Rgb(0xD9, 0xFD, 0xD3));
        assert_eq!(t.bubble_in, t.bg_panel);
        assert_eq!(t.border, Rgb(0xE6, 0xE6, 0xE6));
        assert_eq!(t.system_chip, Rgb(0xFF, 0xF0, 0xD4));
        assert_eq!(t.tick_read, Rgb(0x00, 0x7B, 0xFC));
        // The phone bar in light is the family's white, and
        // its selected glyph pins today's computed on-tint
        // tone (the accent mixed 0.3 toward the ink).
        assert_eq!(t.bg_nav_bar, Rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(t.nav_selected_glyph, Rgb(0x05, 0x7E, 0x66));
        // The WDS system-bubble surfaces on the light scheme:
        // the pale yellow e2e card, the mint business card and
        // the white system card.
        assert_eq!(t.notice_business, Rgb(0xD5, 0xFD, 0xED));
        assert_eq!(t.notice_system, Rgb(0xFF, 0xFF, 0xFF));
    }

    #[test]
    fn legacy_theme_names_deserialize_to_dark() {
        // Settings files written by older versions carry the retired
        // palette names; every one must load as Dark, not error.
        for name in ["Nord", "Monokai", "Catppuccin", "TokyoNight", "Gruvbox"] {
            let stored = format!("\"{name}\"");
            assert_eq!(
                serde_json::from_str::<ThemeId>(&stored).unwrap(),
                ThemeId::Dark,
                "{name} must degrade to Dark"
            );
        }
    }

    #[test]
    fn theme_id_serialization_round_trips() {
        for (id, stored) in [
            (ThemeId::Dark, "\"Dark\""),
            (ThemeId::Light, "\"Light\""),
            (ThemeId::Auto, "\"Auto\""),
        ] {
            assert_eq!(serde_json::to_string(&id).unwrap(), stored);
            assert_eq!(serde_json::from_str::<ThemeId>(stored).unwrap(), id);
        }
    }

    /// Every token set the app can actually ship with: the two
    /// built-in native schemes. The contrast and state-step
    /// invariants run against this list; the ladder shape itself
    /// is pinned directly by the native table tests.
    fn all_shipped_tokens() -> Vec<(String, Tokens)> {
        vec![
            ("Native dark".to_owned(), ThemeId::Dark.tokens()),
            ("Native light".to_owned(), ThemeId::Light.tokens()),
        ]
    }

    #[test]
    fn retired_theme_names_degrade_to_dark() {
        for name in
            ["nord", "monokai", "Catppuccin", "tokyo-night", "tokyonight", "tokyo", "gruvbox"]
        {
            assert_eq!(ThemeId::parse(name), Some(ThemeId::Dark), "{name} must degrade");
        }
        assert_eq!(ThemeId::ALL.len(), 3);
        assert_eq!(ThemeId::ALL, [ThemeId::Dark, ThemeId::Light, ThemeId::Auto]);
    }

    /// WCAG AA contract for every shipped theme: body text
    /// ≥ 4.5:1 on app/panel/bubble surfaces, secondary text
    /// ≥ 4.5:1, faint text ≥ 3:1 (large/secondary use), badge and
    /// system-chip text ≥ 4.5:1, accent ≥ 3:1 as a UI color.
    #[test]
    fn shipped_themes_meet_wcag_aa() {
        for (name, t) in all_shipped_tokens() {
            let name = &name;
            let t = &t;
            for (label, fg, bg, min) in [
                ("text_primary on bg_app", t.text_primary, t.bg_app, 4.5),
                ("text_primary on bg_panel", t.text_primary, t.bg_panel, 4.5),
                ("text_primary on bubble_in", t.text_primary, t.bubble_in, 4.5),
                ("text_primary on bubble_out", t.text_primary, t.bubble_out, 4.5),
                ("text_secondary on bg_panel", t.text_secondary, t.bg_panel, 4.5),
                ("text_secondary on bg_app", t.text_secondary, t.bg_app, 4.5),
                ("text_faint on bg_app", t.text_faint, t.bg_app, 3.0),
                ("badge_text on badge_bg", t.badge_text, t.badge_bg, 4.5),
                ("system_text on system_chip", t.system_text, t.system_chip, 4.5),
                (
                    "notice_business_text on notice_business",
                    t.notice_business_text,
                    t.notice_business,
                    4.5,
                ),
                ("notice_system_text on notice_system", t.notice_system_text, t.notice_system, 4.5),
                ("accent on bg_panel", t.accent, t.bg_panel, 3.0),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(ratio >= min, "{name}: {label} is {ratio:.2}:1, needs {min}:1");
            }
        }
    }

    /// Label tag pairs: for every palette color on every
    /// shipped theme, the stepped tag text/dot color from
    /// [`label_tag_color`] must reach the same 4.5:1 floor as
    /// the token pairs above, measured against the tag fill
    /// (the palette color mixed 0.22 over the panel). This is
    /// the pin that keeps a raw palette color from painting
    /// label text at whatever contrast it happens to have.
    #[test]
    fn label_tag_pairs_meet_wcag_aa_for_all_shipped() {
        for (name, t) in all_shipped_tokens() {
            for (index, color) in LABEL_PALETTE.iter().enumerate() {
                let fill = mix(t.bg_panel, *color, 0.22);
                let fg = label_tag_color(*color, t.bg_panel, t.text_primary);
                let ratio = contrast_ratio(fg, fill);
                assert!(
                    ratio >= 4.5,
                    "{name}: label {index} tag text on its fill is {ratio:.2}:1, needs 4.5:1"
                );
            }
        }
    }

    /// The state steps and the raised edge must actually read:
    /// hover and pressed move every surface fill, differ from
    /// each other, and the raised edge moves a surface toward
    /// the light (up in luminance) in both schemes.
    #[test]
    fn state_steps_and_raised_edge_move_visibly() {
        for (name, t) in all_shipped_tokens() {
            for fill in [t.accent, t.bg_panel_alt, t.bubble_in, t.bubble_out] {
                assert_ne!(hover_step(fill), fill, "{name}: hover must move {fill:?}");
                if fill == WHITE {
                    // Pure white is the derivations' boundary:
                    // the pressed step moves toward white and
                    // the raised edge anchors on white, so
                    // neither can move a white fill (the native
                    // light scheme's incoming bubble is pure
                    // white). Hover, which steps toward black,
                    // still moves it, as asserted above.
                    continue;
                }
                assert_ne!(pressed_step(fill), fill, "{name}: pressed must move {fill:?}");
                assert_ne!(
                    hover_step(fill),
                    pressed_step(fill),
                    "{name}: hover and pressed must differ on {fill:?}"
                );
                let edge = raised_edge(fill, t.text_primary);
                assert_ne!(edge, fill, "{name}: raised edge must move {fill:?}");
                assert!(
                    relative_luminance(edge) > relative_luminance(fill),
                    "{name}: raised edge must lighten {fill:?}"
                );
            }
        }
    }

    #[test]
    fn adjust_is_identity_at_defaults() {
        let t = Tokens::dark();
        assert_eq!(t.adjust(1.0, 1.0), t);
    }

    #[test]
    fn adjust_saturation_zero_greys_everything() {
        let t = Tokens::dark().adjust(0.0, 1.0);
        for c in [t.accent, t.bubble_out, t.danger, t.bg_panel] {
            assert_eq!(c.0, c.1, "saturation 0 must equalise channels: {c:?}");
            assert_eq!(c.1, c.2, "saturation 0 must equalise channels: {c:?}");
        }
    }

    #[test]
    fn adjust_saturation_is_monotonic() {
        let spread = |c: Rgb| i32::from(c.0.max(c.1).max(c.2)) - i32::from(c.0.min(c.1).min(c.2));
        let base = Tokens::dark();
        let low = base.adjust(0.5, 1.0).accent;
        let mid = base.adjust(1.0, 1.0).accent;
        let high = base.adjust(1.5, 1.0).accent;
        assert!(spread(low) < spread(mid), "less saturation, less spread");
        assert!(spread(mid) <= spread(high), "more saturation, more spread");
    }

    #[test]
    fn adjust_contrast_pushes_away_from_anchor() {
        let t = Tokens::dark();
        let up = t.adjust(1.0, 1.2);
        // The near-white text gets no darker; the dark background gets
        // no lighter, contrast scales distance from the anchor.
        assert!(relative_luminance(up.text_primary) >= relative_luminance(t.text_primary) - 0.01);
        assert!(relative_luminance(up.bg_app) <= relative_luminance(t.bg_app) + 0.001);
        let down = t.adjust(1.0, 0.8);
        assert!(
            relative_luminance(down.text_primary) <= relative_luminance(t.text_primary) + 0.001
        );
    }

    #[test]
    fn adjust_clamps_out_of_range_inputs() {
        let t = Tokens::light();
        // Must not panic and must equal the clamped transform.
        assert_eq!(t.adjust(99.0, 99.0), t.adjust(1.5, 1.2));
        assert_eq!(t.adjust(-1.0, 0.0), t.adjust(0.0, 0.8));
    }

    #[test]
    fn glow_defaults_on_and_survives_adjust() {
        let t = Tokens::dark();
        assert!(t.glow);
        assert!(!t.with_glow(false).glow);
        assert!(t.adjust(1.2, 1.1).glow);
        assert!(!t.with_glow(false).adjust(1.2, 1.1).glow);
    }

    /// Every resolved token set carries the
    /// stamped treatment: the built-in native schemes in both
    /// schemes. The Light emboss step is
    /// the shipped default, with the scheme-scaled shadow
    /// alphas.
    #[test]
    fn emboss_treatment_is_stamped_on_shipped_tokens() {
        for dark in [true, false] {
            let t = if dark { Tokens::dark() } else { Tokens::light() };
            assert_eq!(t.treatment, Treatment::for_scheme(dark));
            assert_eq!(t.treatment.ladder_separation_x100, 200);
            assert_eq!(t.treatment.warmth, if dark { Warmth::Cool } else { Warmth::Warm });
            assert_eq!(t.treatment.shadow_blur, 6);
            assert_eq!(t.treatment.shadow_offset_y, 1);
        }
        assert_eq!(Tokens::dark().treatment.highlight_alpha, 23);
        assert_eq!(Tokens::dark().treatment.shadow_alpha, 51);
        assert_eq!(Tokens::light().treatment.highlight_alpha, 122);
        assert_eq!(Tokens::light().treatment.shadow_alpha, 26);
        // Off is the retired flat standard: every emboss field zero.
        let off = Treatment::from_strength(EmbossStrength::Off, true);
        assert_eq!(off.highlight_alpha, 0);
        assert_eq!(off.shadow_alpha, 0);
        assert_eq!(off.shadow_blur, 0);
        assert_eq!(off.shadow_offset_y, 0);
    }

    /// The built-in dark ladder stands on the native Windows
    /// app's floor: the chat background and the panel share
    /// #161717 (lightness 0.088), a soft neutral gray, not the
    /// retired near-black 0.04 floor and not the old WA Web
    /// #0B141A step. The app sheet and the alt step rise from
    /// the floor.
    #[test]
    fn dark_floor_is_a_soft_gray() {
        let t = Tokens::dark();
        assert_eq!(t.bg_chat, Rgb(0x16, 0x17, 0x17));
        assert_eq!(t.bg_panel, t.bg_chat);
        let (_, _, chat_l) = rgb_to_hsl(t.bg_chat);
        assert!(
            (0.08..=0.095).contains(&chat_l),
            "dark chat floor must be the native step, lightness {chat_l}"
        );
        let (_, _, app_l) = rgb_to_hsl(t.bg_app);
        let (_, _, panel_l) = rgb_to_hsl(t.bg_panel);
        let (_, _, alt_l) = rgb_to_hsl(t.bg_panel_alt);
        assert!(
            chat_l == panel_l && panel_l < app_l && app_l < alt_l,
            "dark stops must rise from the floor: {chat_l} {app_l} {panel_l} {alt_l}"
        );
        // The floor is a deliberate color, not near-black: its
        // luminance stays above the retired 0.04 floor's.
        assert!(
            relative_luminance(t.bg_chat) > 0.0031,
            "dark chat floor luminance too close to black: {}",
            relative_luminance(t.bg_chat)
        );
    }
}
