//! Theme system: every color the UI uses comes from a semantic
//! [`Tokens`] entry, never a literal, so recoloring the app never
//! means branching UI code.
//!
//! The built-in Dark and Light schemes are fixed palettes: the
//! native tables in [`Tokens::native_dark`] and
//! [`Tokens::native_light`], measured from the native WhatsApp
//! Windows app (dark) and the family's published light palette.
//! The seed generator ([`Tokens::dynamic`]) remains as machinery
//! for the QA treatment overrides and the generator tests; it no
//! longer drives the shipped schemes. Custom themes remain
//! data: a JSON document in the [`Tokens::from_json`] /
//! [`CustomTheme`] format can still pin or override tokens.
//!
//! Named presets ([`THEME_PRESETS`]) are the second
//! sanctioned token source: each is an embedded [`CustomTheme`]
//! JSON document (data, not a code path) resolved through the same
//! machinery, and the core contrast tests pin every preset to the
//! same WCAG AA floors as the generated schemes.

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
    /// `system`) as a scheme. The built-in palette names that are
    /// now real presets (`nord`, `monokai`; see
    /// [`ThemePreset::by_id`]) and the retired ones (`catppuccin`,
    /// `tokyo-night`, `gruvbox`) are accepted and degrade
    /// gracefully to Dark as a scheme; callers that can activate a
    /// preset check [`ThemePreset::by_id`] first.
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

/// Seed colors the generator is pinned against in tests. One seed
/// plus a dark or light scheme generates the entire token set; the
/// names are plain color names of our own. There is no
/// user-selectable seed and the shipped schemes are the fixed
/// native tables, so this table is a test fixture for the
/// generator, not a settings surface.
pub const SEED_PRESETS: [(&str, Rgb); 7] = [
    ("Blue", Rgb(0x0B, 0x57, 0xD0)),
    ("Green", Rgb(0x00, 0xA8, 0x84)),
    ("Purple", Rgb(0x7C, 0x6B, 0xD9)),
    ("Rose", Rgb(0xD9, 0x6B, 0xA0)),
    ("Amber", Rgb(0xD9, 0x93, 0x3B)),
    ("Teal", Rgb(0x2A, 0xA1, 0x98)),
    ("Indigo", Rgb(0x4F, 0x46, 0xE5)),
];

/// The canonical seed for the generator machinery
/// ([`Tokens::dynamic`]): the Green preset, the WhatsApp green
/// (#00A884). The shipped schemes no longer generate from it;
/// they are the fixed native tables ([`Tokens::native_dark`],
/// [`Tokens::native_light`]). The seed stays as the generator's
/// test and QA-treatment fixture.
pub const DEFAULT_SEED: Rgb = Rgb(0x00, 0xA8, 0x84);

/// How warm the generated neutrals run: a surface-hue choice the
/// theme carries, not a user color pick. The
/// built-in dark scheme is `Cool` (the warm dark ladder
/// read as brown), the built-in light scheme is `Warm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Warmth {
    /// Surfaces carry a fixed indigo-slate hue (about 234
    /// degrees, the WhatsHaven dark family), seed-independent.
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

    /// The ladder separation multiplier this treatment carries.
    #[must_use]
    pub fn ladder_separation(&self) -> f32 {
        f32::from(self.ladder_separation_x100) / 100.0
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
    /// Outermost window background.
    pub bg_app: Rgb,
    /// Side panels (list, settings).
    pub bg_panel: Rgb,
    /// Alternate panel surface (cards, composer).
    pub bg_panel_alt: Rgb,
    /// Chat area background (flat).
    pub bg_chat: Rgb,
    /// Primary text.
    pub text_primary: Rgb,
    /// Secondary text (previews, subtitles).
    pub text_secondary: Rgb,
    /// Faint text (timestamps).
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
    /// System chip inside the chat (notices).
    pub system_chip: Rgb,
    /// Legacy doodle line color. Kept because the serialized
    /// custom-theme format carries it, but nothing paints it: the
    /// chat background is flat now.
    pub doodle: Rgb,
    /// Danger / destructive.
    pub danger: Rgb,
    /// Read-tick color (the blue ticks familiar from `WhatsApp`).
    pub tick_read: Rgb,
    /// Text color of system chips (encryption notices).
    pub system_text: Rgb,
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
            glow: if p < 0.5 { self.glow } else { other.glow },
            treatment: if p < 0.5 { self.treatment } else { other.treatment },
        }
    }

    /// Parses a full theme from its JSON document:
    /// `{ "name": "…", "tokens": { "bg_app": "#0B141A", … } }` with all
    /// 18 tokens present. This is the canonical file format for
    /// custom themes; the built-in schemes are fixed tables
    /// instead (see [`Tokens::native_dark`]).
    ///
    /// # Errors
    /// Returns [`ThemeError`] on malformed JSON, a bad color, or a
    /// missing token.
    pub fn from_json(s: &str) -> Result<Self, ThemeError> {
        #[derive(Deserialize)]
        struct ThemeFile {
            #[serde(default)]
            name: String,
            tokens: std::collections::BTreeMap<String, String>,
        }
        let file: ThemeFile =
            serde_json::from_str(s).map_err(|e| ThemeError::Json(e.to_string()))?;
        let _ = file.name;
        let get = |key: &str| -> Result<Rgb, ThemeError> {
            let raw =
                file.tokens.get(key).ok_or_else(|| ThemeError::MissingToken(key.to_owned()))?;
            Rgb::from_hex(raw)
        };
        let tokens = Self {
            bg_app: get("bg_app")?,
            bg_panel: get("bg_panel")?,
            bg_panel_alt: get("bg_panel_alt")?,
            bg_chat: get("bg_chat")?,
            text_primary: get("text_primary")?,
            text_secondary: get("text_secondary")?,
            text_faint: get("text_faint")?,
            accent: get("accent")?,
            bubble_in: get("bubble_in")?,
            bubble_out: get("bubble_out")?,
            badge_bg: get("badge_bg")?,
            badge_text: get("badge_text")?,
            border: get("border")?,
            system_chip: get("system_chip")?,
            doodle: get("doodle")?,
            danger: get("danger")?,
            tick_read: get("tick_read")?,
            system_text: get("system_text")?,
            glow: true,
            treatment: Treatment::default(),
        };
        // The treatment is stamped per scheme, like every
        // resolved token set: a parsed theme
        // carries the shipped treatment for its own scheme.
        let mut tokens = tokens;
        tokens.treatment = Treatment::for_scheme(!tokens.is_light());
        tokens.validate_ladder()?;
        Ok(tokens)
    }

    /// The design floors a token set must satisfy, built-in or
    /// custom: the surface ladder must be monotonic in
    /// luminance (app background, panel, panel alt, chat
    /// background in one consistent direction), primary text
    /// must reach 4.5:1 on the panel and app backgrounds, and
    /// secondary text 3:1. A custom theme that fails is
    /// rejected whole; the app keeps the current theme.
    fn validate_ladder(&self) -> Result<(), ThemeError> {
        let ladder = [
            relative_luminance(self.bg_app),
            relative_luminance(self.bg_panel),
            relative_luminance(self.bg_panel_alt),
            relative_luminance(self.bg_chat),
        ];
        let ascending = ladder.windows(2).all(|w| w[0] <= w[1] + 0.02);
        let descending = ladder.windows(2).all(|w| w[0] + 0.02 >= w[1]);
        if !ascending && !descending {
            return Err(ThemeError::InvalidLadder("surface ladder is not monotonic".to_owned()));
        }
        if contrast_ratio(self.text_primary, self.bg_panel) < 4.5
            || contrast_ratio(self.text_primary, self.bg_app) < 4.5
        {
            return Err(ThemeError::InvalidLadder("primary text contrast below 4.5:1".to_owned()));
        }
        if contrast_ratio(self.text_secondary, self.bg_panel) < 3.0 {
            return Err(ThemeError::InvalidLadder("secondary text contrast below 3:1".to_owned()));
        }
        Ok(())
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
    /// one more (#242626), tiles land on the same rung, and the
    /// search pill and circular action buttons top the ladder
    /// (#2E2F2F, reached through the panel-alt derivations).
    /// The accent is the native bright green (#21C063), the
    /// outgoing bubble its deep green (#144D37), and the unread
    /// badge wears the accent with the on-color the shared rule
    /// computes for it. Text is neutral: the native surfaces
    /// carry almost no hue, so the ink ramp is grey, not the
    /// blue-green tint of the retired generated ladder.
    /// `bubble_in` and `system_chip` sit on the pill rung: the
    /// incoming bubble and the notice chip read as the same
    /// step the composer uses. `system_text` keeps the family's
    /// warm notice tone (#FFD279) and `danger` the family's
    /// red (#EA5A5A); both are documented family values, not
    /// pixel measurements.
    #[must_use]
    pub fn native_dark() -> Self {
        let accent = Rgb(0x21, 0xC0, 0x63);
        Self {
            bg_app: Rgb(0x1D, 0x1F, 0x1F),
            bg_panel: Rgb(0x16, 0x17, 0x17),
            bg_panel_alt: Rgb(0x24, 0x26, 0x26),
            bg_chat: Rgb(0x16, 0x17, 0x17),
            text_primary: Rgb(0xED, 0xED, 0xED),
            text_secondary: Rgb(0xA3, 0xA3, 0xA3),
            text_faint: Rgb(0x70, 0x70, 0x70),
            accent,
            bubble_in: Rgb(0x24, 0x26, 0x26),
            bubble_out: Rgb(0x14, 0x4D, 0x37),
            badge_bg: accent,
            badge_text: on_color(accent),
            border: Rgb(0x1D, 0x1F, 0x1F),
            system_chip: Rgb(0x24, 0x26, 0x26),
            doodle: Rgb(0x1D, 0x1F, 0x1F),
            danger: Rgb(0xEA, 0x5A, 0x5A),
            tick_read: Rgb(0x53, 0xBD, 0xEB),
            system_text: Rgb(0xFF, 0xD2, 0x79),
            glow: true,
            treatment: Treatment::for_scheme(true),
        }
    }

    /// The native light scheme, pinned: the WhatsApp family's
    /// published light palette (white panels over the #F0F2F5
    /// app sheet, the #EFEAE2 chat ground, the #D9FDD3 outgoing
    /// bubble, the #00A884 accent, the #25D366 badge). Unlike
    /// the dark table these values are not pixel-measured from
    /// the Windows app; they are the family's known light values
    /// and stay marked as such until a light screenshot of the
    /// native app measures them. Two values are derived one
    /// step off the family tones to clear the same WCAG AA
    /// floors the generated schemes are held to: text_secondary
    /// darkens #667781 to #5F6B72 (the family tone falls under
    /// 4.5:1 on the app sheet) and text_faint darkens #8696A3
    /// to #7A8891 (under 3:1 on the app sheet).
    #[must_use]
    pub fn native_light() -> Self {
        let badge = Rgb(0x25, 0xD3, 0x66);
        Self {
            bg_app: Rgb(0xF0, 0xF2, 0xF5),
            bg_panel: Rgb(0xFF, 0xFF, 0xFF),
            bg_panel_alt: Rgb(0xF0, 0xF2, 0xF5),
            bg_chat: Rgb(0xEF, 0xEA, 0xE2),
            text_primary: Rgb(0x11, 0x1B, 0x21),
            text_secondary: Rgb(0x5F, 0x6B, 0x72),
            text_faint: Rgb(0x7A, 0x88, 0x91),
            accent: Rgb(0x00, 0xA8, 0x84),
            bubble_in: Rgb(0xFF, 0xFF, 0xFF),
            bubble_out: Rgb(0xD9, 0xFD, 0xD3),
            badge_bg: badge,
            badge_text: on_color(badge),
            border: Rgb(0xE9, 0xED, 0xEF),
            system_chip: Rgb(0xFE, 0xEE, 0xCD),
            doodle: Rgb(0xDC, 0xD4, 0xC6),
            danger: Rgb(0xEA, 0x5A, 0x5A),
            tick_read: Rgb(0x53, 0xBD, 0xEB),
            system_text: Rgb(0x11, 0x1B, 0x21),
            glow: true,
            treatment: Treatment::for_scheme(false),
        }
    }

    /// Generates a complete token set from one seed color.
    ///
    /// The seed contributes its hue (and, for the accent family, its
    /// saturation); every token is then derived on fixed lightness
    /// ladders in HSL space, so the relationships between surfaces,
    /// text and accent hold for any seed:
    ///
    /// - Surfaces are near-neutral: a whisper of saturation (a
    ///   tenth of the seed's own, capped at 6%) at the
    ///   treatment's warmth hue (the scheme's shipped warmth,
    ///   see [`Tokens::dynamic_treated`]), so backgrounds and
    ///   panels read as calm tinted greys and the seed speaks
    ///   through the accent family instead of washing every
    ///   surface. Cool surfaces carry a fixed 20% tint instead:
    ///   the dark ladder stands on the WhatsHaven dark values,
    ///   which are tinted, not grey. The
    ///   surface lightness steps are wide enough that adjacent
    ///   layers separate at a glance (the value ladder the eye
    ///   reads first): dark surfaces step 7% to 28% lightness
    ///   (chat at the floor, then app, panel, panel alt, on
    ///   stops widened from the WhatsHaven dark ladder), light
    ///   surfaces step 74% to 99%. One step above panel alt, the
    ///   elevated-card step is a derivation, not a token: see
    ///   [`elevated_step`].
    /// - Text sits at the opposite end of the ladder (84% / 70% /
    ///   57% dark, 10% / 32% / 47% light), which is what keeps body
    ///   text at WCAG AA on every surface, bubbles included.
    /// - The accent keeps the seed hue with its saturation floored
    ///   at 45%: in the dark scheme it is the seed at full
    ///   strength (the brand indigo ships as itself, #4F46E5),
    ///   stepped up only when its own lightness cannot clear
    ///   the panel contrast floor; in the light scheme it starts
    ///   at the seed's own lightness (capped at 0.45) and steps
    ///   down when a naturally bright hue (greens, ambers) needs
    ///   the help to stay legible on light panels. `bubble_out`
    ///   is a deep tint of the accent (dark) or a pale tint
    ///   (light). `tick_read` ignores the seed: it is a fixed
    ///   blue (hue 199) in both schemes, the read-tick color
    ///   users recognize.
    /// - `danger` keeps its own semantic hue (red family) at a
    ///   scheme-appropriate lightness. The unread badge follows
    ///   the seed hue at a fixed saturation and lightness, so it
    ///   wears the user's chosen accent like every other
    ///   accent-driven element; the badge text is whichever of
    ///   black or white contrasts better, the same rule as
    ///   [`Tokens::on_accent`].
    ///
    /// Pure and deterministic: the same seed and scheme always
    /// produce the same tokens.
    #[must_use]
    pub fn dynamic(seed: Rgb, dark: bool) -> Tokens {
        Self::dynamic_treated(seed, dark, Treatment::for_scheme(dark))
    }

    /// Generates a complete token set from one seed color under
    /// an explicit [`Treatment`]: the treatment's
    /// warmth picks the surface hue (the shipped dark scheme
    /// runs cool, a fixed indigo-slate hue at the WhatsHaven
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
        /// Fixed hue for read ticks (blue family, 199 degrees),
        /// in HSL turns. Seed-independent on purpose: blue ticks
        /// mean "read" whatever color the user picked.
        const READ_HUE: f32 = 199.0 / 360.0;
        /// Fixed hue for cool surfaces (indigo-slate family,
        /// about 234 degrees, the WhatsHaven dark range), in HSL
        /// turns. Seed-independent like the warm hue: every
        /// generated cool scheme shares the same surface hue.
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
        // the WhatsHaven dark ladder (a fixed 20% saturation at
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
        // ladder's floor is the WhatsHaven chat surface value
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
            // widened ladder lands on the WhatsHaven dark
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
                doodle: surf(widen_dark(0.054)),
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
    /// colors do not move: the treatment's generation inputs
    /// (separation, warmth) only take effect when a scheme is
    /// generated through [`Tokens::dynamic_treated`].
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

fn rgb_to_hsl(c: Rgb) -> (f32, f32, f32) {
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

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Rgb {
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

/// A custom (community) theme file: JSON with a partial `tokens` map.
/// Missing tokens fall back to the `extends` built-in theme, handled by
/// [`CustomTheme::resolve`]. Same key names as the built-in files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomTheme {
    /// Theme display name.
    pub name: String,
    /// Base theme for fallback tokens: "dark" | "light". Retired
    /// built-in names are accepted too and fall back to "dark",
    /// like everywhere else (see [`ThemeId::parse`]).
    #[serde(default = "default_extends")]
    pub extends: String,
    /// Token overrides as `#RRGGBB`, keyed by token name
    /// (e.g. `bg_app`, `accent`, `bubble_out`).
    #[serde(default)]
    pub tokens: std::collections::BTreeMap<String, String>,
}

fn default_extends() -> String {
    "dark".to_owned()
}

impl CustomTheme {
    /// Parses a theme JSON document.
    ///
    /// # Errors
    /// Returns [`ThemeError`] on malformed JSON or a bad color value.
    pub fn from_json(s: &str) -> Result<Self, ThemeError> {
        let theme: Self = serde_json::from_str(s).map_err(|e| ThemeError::Json(e.to_string()))?;
        for value in theme.tokens.values() {
            Rgb::from_hex(value)?;
        }
        Ok(theme)
    }

    /// Resolves to a full token set: overrides applied over the base theme.
    ///
    /// # Errors
    /// Returns [`ThemeError`] for an unknown token name or bad color.
    pub fn resolve(&self) -> Result<Tokens, ThemeError> {
        let mut tokens = ThemeId::parse(&self.extends).unwrap_or_default().tokens();
        for (key, value) in &self.tokens {
            let rgb = Rgb::from_hex(value)?;
            match key.as_str() {
                "bg_app" => tokens.bg_app = rgb,
                "bg_panel" => tokens.bg_panel = rgb,
                "bg_panel_alt" => tokens.bg_panel_alt = rgb,
                "bg_chat" => tokens.bg_chat = rgb,
                "text_primary" => tokens.text_primary = rgb,
                "text_secondary" => tokens.text_secondary = rgb,
                "text_faint" => tokens.text_faint = rgb,
                "accent" => tokens.accent = rgb,
                "bubble_in" => tokens.bubble_in = rgb,
                "bubble_out" => tokens.bubble_out = rgb,
                "badge_bg" => tokens.badge_bg = rgb,
                "badge_text" => tokens.badge_text = rgb,
                "border" => tokens.border = rgb,
                "system_chip" => tokens.system_chip = rgb,
                "doodle" => tokens.doodle = rgb,
                "danger" => tokens.danger = rgb,
                "tick_read" => tokens.tick_read = rgb,
                "system_text" => tokens.system_text = rgb,
                other => return Err(ThemeError::MissingToken(other.to_owned())),
            }
        }
        Ok(tokens)
    }
}

/// A named theme preset: an embedded [`CustomTheme`] JSON document
/// (all 18 tokens pinned) resolved through the existing custom-theme
/// machinery. Presets exist because a named palette has its own
/// surface hues and ladder, which the seed generator cannot express
/// (a true neutral Gray is the proof: the generator floors the
/// accent saturation at 0.45 and the surface saturation at 0.02).
/// Presets are data, not code paths: adding one is adding a
/// document, and the core tests pin every shipped preset to the
/// same WCAG AA floors as the generated schemes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePreset {
    id: &'static str,
    name: &'static str,
    dark: bool,
    document: &'static str,
}

impl ThemePreset {
    /// Stable identifier persisted in settings (`nord`, ...).
    #[must_use]
    pub fn id(self) -> &'static str {
        self.id
    }

    /// Display name. Preset proper names stay untranslated.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.name
    }

    /// Whether the preset is a dark scheme.
    #[must_use]
    pub fn is_dark(self) -> bool {
        self.dark
    }

    /// The embedded CustomTheme JSON document for this preset.
    #[must_use]
    pub fn document(self) -> &'static str {
        self.document
    }

    /// Resolves the preset to a full token set through
    /// [`CustomTheme::resolve`]. The embedded documents are pinned
    /// by the core tests, so resolution cannot fail for a shipped
    /// preset; a failure falls back to the scheme the preset is
    /// based on rather than panicking in UI code.
    #[must_use]
    pub fn resolve(self) -> Tokens {
        CustomTheme::from_json(self.document)
            .and_then(|theme| theme.resolve())
            .unwrap_or_else(|_| ThemeId::Dark.tokens())
    }

    /// Looks a preset up by id or display name, case-insensitively.
    /// Unknown or stale names return None, so a settings file
    /// naming a preset this build does not ship degrades to
    /// no-preset instead of failing to load.
    #[must_use]
    pub fn by_id(id: &str) -> Option<Self> {
        THEME_PRESETS
            .iter()
            .copied()
            .find(|p| p.id.eq_ignore_ascii_case(id) || p.name.eq_ignore_ascii_case(id))
    }
}

/// The shipped presets, in Appearance list order. Token tables are
/// derived from each family's published palette; values that had
/// to move off the published color to clear the contrast floors or
/// the surface ladder are noted per preset and are derived values,
/// not palette claims.
pub const THEME_PRESETS: &[ThemePreset] = &[
    // Nord (nordtheme.com palette, nord0-nord15): surfaces are
    // nord0-nord3 in ladder order, text is nord6 / nord4, the
    // accent is nord8. Derived values: bg_chat darkens nord0 one
    // step (the chat step below the app sheet), text_faint darkens
    // nord4, bubble_out darkens nord14 to the bubble rung,
    // border and system_chip lighten nord3 to their rungs (the
    // chip stops where system_text still clears AA), and danger
    // lightens nord11 so its on-color clears AA.
    ThemePreset {
        id: "nord",
        name: "Nord",
        dark: true,
        document: r##"{
            "name": "Nord", "extends": "dark",
            "tokens": {
                "bg_app": "#2E3440", "bg_panel": "#3B4252",
                "bg_panel_alt": "#4C566A", "bg_chat": "#242933",
                "text_primary": "#ECEFF4", "text_secondary": "#D8DEE9",
                "text_faint": "#A7B0BE", "accent": "#88C0D0",
                "bubble_in": "#434C5E", "bubble_out": "#3D5A45",
                "badge_bg": "#88C0D0", "badge_text": "#2E3440",
                "border": "#5B657A", "system_chip": "#5C687D",
                "doodle": "#4C566A", "danger": "#E58A97",
                "tick_read": "#53BDEB", "system_text": "#ECEFF4"
            }
        }"##,
    },
    // Monokai (the classic palette): the panel steps up from the
    // classic background #272822 through its highlight tones,
    // text is the classic foreground, the accent and badge wear
    // the string green #A6E22E, and system_text is the Monokai
    // yellow #FFD866. Derived values: bg_chat and bg_app darken
    // the classic background into ladder steps, text_secondary
    // and text_faint darken the foreground, bubble_out darkens
    // the green to the bubble rung, border and system_chip
    // lighten the #49483E line tone to their rungs, and danger
    // uses the lightened pink-red #FF6188 (the classic #F92672
    // family) so its on-color clears AA.
    ThemePreset {
        id: "monokai",
        name: "Monokai",
        dark: true,
        document: r##"{
            "name": "Monokai", "extends": "dark",
            "tokens": {
                "bg_app": "#1E1F1C", "bg_panel": "#2D2E2A",
                "bg_panel_alt": "#3E3D32", "bg_chat": "#141512",
                "text_primary": "#F8F8F2", "text_secondary": "#CFCFC2",
                "text_faint": "#A6A69A", "accent": "#A6E22E",
                "bubble_in": "#3E3D32", "bubble_out": "#35482A",
                "badge_bg": "#A6E22E", "badge_text": "#272822",
                "border": "#5A594E", "system_chip": "#5C5B4F",
                "doodle": "#49483E", "danger": "#FF6188",
                "tick_read": "#53BDEB", "system_text": "#FFD866"
            }
        }"##,
    },
    // Gray: a true neutral theme the seed generator cannot
    // express. Every surface and the accent have exactly zero
    // saturation (equal RGB channels) by construction. The only
    // colored tokens are the two closed semantic exceptions the
    // generated schemes also keep: danger (red family) and
    // tick_read (the fixed blue).
    ThemePreset {
        id: "gray",
        name: "Gray",
        dark: true,
        document: r##"{
            "name": "Gray", "extends": "dark",
            "tokens": {
                "bg_app": "#121212", "bg_panel": "#1E1E1E",
                "bg_panel_alt": "#2A2A2A", "bg_chat": "#0A0A0A",
                "text_primary": "#EDEDED", "text_secondary": "#BDBDBD",
                "text_faint": "#9E9E9E", "accent": "#D4D4D4",
                "bubble_in": "#2A2A2A", "bubble_out": "#333333",
                "badge_bg": "#757575", "badge_text": "#FFFFFF",
                "border": "#3A3A3A", "system_chip": "#383838",
                "doodle": "#2A2A2A", "danger": "#E58A8A",
                "tick_read": "#53BDEB", "system_text": "#EDEDED"
            }
        }"##,
    },
    // Classic dark: deep blue-green surfaces (#0B141A chat
    // ground, #111B21 app, #202C33 panel, #2A3942 panel alt,
    // #005C4B outgoing bubble, #00A884 accent and badge green).
    // Derived values: bubble_in steps the panel tone to #1F2C34
    // so incoming bubbles separate from the panel, text_secondary
    // lightens the family's #8696A3 (kept as text_faint) so it
    // clears AA on the panel, and system_chip uses the family's
    // #374954 surface so the chip sits on its ladder rung above
    // panel alt.
    ThemePreset {
        id: "classic",
        name: "Classic",
        dark: true,
        document: r##"{
            "name": "Classic", "extends": "dark",
            "tokens": {
                "bg_app": "#111B21", "bg_panel": "#202C33",
                "bg_panel_alt": "#2A3942", "bg_chat": "#0B141A",
                "text_primary": "#E9EDEF", "text_secondary": "#AEBAC1",
                "text_faint": "#8696A3", "accent": "#00A884",
                "bubble_in": "#1F2C34", "bubble_out": "#005C4B",
                "badge_bg": "#00A884", "badge_text": "#111B21",
                "border": "#2A3942", "system_chip": "#374954",
                "doodle": "#222D34", "danger": "#EA5A5A",
                "tick_read": "#53BDEB", "system_text": "#FFD279"
            }
        }"##,
    },
];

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
    fn dynamic_schemes_report_light_correctly() {
        assert!(Tokens::light().is_light());
        assert!(!Tokens::dark().is_light());
        for (_, seed) in SEED_PRESETS {
            assert!(Tokens::dynamic(seed, false).is_light());
            assert!(!Tokens::dynamic(seed, true).is_light());
        }
    }

    #[test]
    fn schemes_and_seeds_have_distinct_backgrounds() {
        assert_ne!(Tokens::dark().bg_app, Tokens::light().bg_app);
        // Surfaces do not follow the seed: their hue is the
        // treatment's warmth, a theme-level
        // property, so two seeds generate the same surfaces and
        // differ only through the accent family.
        let blue = Tokens::dynamic(SEED_PRESETS[0].1, true);
        let violet = Tokens::dynamic(SEED_PRESETS[2].1, true);
        assert_eq!(blue.bg_app, violet.bg_app);
        assert_ne!(blue.accent, violet.accent);
        // Read ticks are the fixed blue in every seed and scheme:
        // they must not follow the accent.
        for (_, seed) in SEED_PRESETS {
            assert_eq!(Tokens::dynamic(seed, true).tick_read, blue.tick_read);
            assert_eq!(
                Tokens::dynamic(seed, false).tick_read,
                Tokens::dynamic(SEED_PRESETS[0].1, false).tick_read
            );
        }
        assert_ne!(blue.tick_read, blue.accent);
    }

    #[test]
    fn badge_follows_the_seed_hue() {
        // The unread badge wears the user's accent: its hue is
        // the seed's hue in both schemes (a blue seed must
        // produce blue badges, not a fixed green).
        for (_, seed) in SEED_PRESETS {
            let (seed_hue, _, _) = rgb_to_hsl(seed);
            for dark in [true, false] {
                let tokens = Tokens::dynamic(seed, dark);
                let (badge_hue, _, _) = rgb_to_hsl(tokens.badge_bg);
                let delta = (badge_hue - seed_hue).abs();
                assert!(
                    delta < 0.01 || delta > 0.99,
                    "badge hue {badge_hue} must track seed hue {seed_hue}"
                );
            }
        }
        // The shipped schemes pin the native badge greens
        // instead of a generated one: the dark scheme's badge is
        // the native accent itself, the light scheme's is the
        // family's bright badge green.
        assert_eq!(Tokens::dark().badge_bg, Rgb(0x21, 0xC0, 0x63));
        assert_eq!(Tokens::light().badge_bg, Rgb(0x25, 0xD3, 0x66));
    }

    #[test]
    fn custom_theme_overrides_and_falls_back() {
        let theme = CustomTheme::from_json(
            r##"{ "name": "Test", "extends": "dark", "tokens": { "accent": "#FF0000" } }"##,
        )
        .unwrap();
        let tokens = theme.resolve().unwrap();
        assert_eq!(tokens.accent, Rgb(0xFF, 0, 0));
        assert_eq!(tokens.bg_app, Tokens::dark().bg_app, "unset tokens fall back to base");
    }

    #[test]
    fn custom_theme_rejects_unknown_token() {
        let theme = CustomTheme::from_json(
            r##"{ "name": "Test", "tokens": { "bogus_token": "#FF0000" } }"##,
        )
        .unwrap();
        assert!(theme.resolve().is_err());
    }

    #[test]
    fn builtin_schemes_are_the_native_tables() {
        assert_eq!(Tokens::dark(), Tokens::native_dark());
        assert_eq!(Tokens::light(), Tokens::native_light());
        assert_eq!(ThemeId::Dark.tokens(), Tokens::dark());
        assert_eq!(ThemeId::Light.tokens(), Tokens::light());
        assert_eq!(ThemeId::Auto.tokens(), Tokens::dark(), "Auto falls back to Dark");
        // The generator's canonical seed is still the Green
        // preset, the WhatsApp green: it drives the generator
        // machinery and its tests, not the shipped schemes.
        assert_eq!(DEFAULT_SEED, SEED_PRESETS[1].1);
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
        assert_eq!(t.system_chip, t.bg_panel_alt);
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

    /// The native light table: the family's published light
    /// palette, pinned the same way (see the constructor's note
    /// on the two derived text tones).
    #[test]
    fn native_light_table_is_the_family_palette() {
        let t = Tokens::native_light();
        assert_eq!(t.bg_panel, Rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(t.bg_app, Rgb(0xF0, 0xF2, 0xF5));
        assert_eq!(t.bg_panel_alt, t.bg_app);
        assert_eq!(t.bg_chat, Rgb(0xEF, 0xEA, 0xE2));
        assert_eq!(t.accent, Rgb(0x00, 0xA8, 0x84));
        assert_eq!(t.bubble_out, Rgb(0xD9, 0xFD, 0xD3));
        assert_eq!(t.bubble_in, t.bg_panel);
    }

    #[test]
    fn from_json_still_parses_a_full_theme_file() {
        // The JSON format stays canonical for custom themes even
        // though the built-ins are generated now.
        let tokens = Tokens::from_json(
            r##"{
                "name": "Full",
                "tokens": {
                    "bg_app": "#0B141A", "bg_panel": "#111B21",
                    "bg_panel_alt": "#202C33", "bg_chat": "#070D12",
                    "text_primary": "#E9EDEF", "text_secondary": "#8696A3",
                    "text_faint": "#5F6D77", "accent": "#00A884",
                    "bubble_in": "#1F2C34", "bubble_out": "#005C4B",
                    "badge_bg": "#00A884", "badge_text": "#111B21",
                    "border": "#222D34", "system_chip": "#18232B",
                    "doodle": "#D8DEE9", "danger": "#EA5A5A",
                    "tick_read": "#53BDEB", "system_text": "#FFD279"
                }
            }"##,
        )
        .unwrap();
        assert_eq!(tokens.accent, Rgb(0x00, 0xA8, 0x84));
        assert_eq!(tokens.bg_chat, Rgb(0x07, 0x0D, 0x12));
        // A missing token is still an error.
        assert!(Tokens::from_json(r#"{ "name": "X", "tokens": {} }"#).is_err());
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

    /// Every generated token set the generator invariant tests
    /// run against: all seed presets in both schemes, plus every
    /// shipped preset (held to the same floors as the generated
    /// schemes by every test that consumes this list: a preset
    /// that fails does not ship). The built-in schemes are not
    /// generated anymore; they are the fixed native tables, live
    /// in [`all_shipped_tokens`] only, and carry their own ladder
    /// contract (see `native_dark_table_is_the_measured_one`).
    fn all_generated_tokens() -> Vec<(String, Tokens)> {
        let mut out = Vec::new();
        for (name, seed) in SEED_PRESETS {
            out.push((format!("{name} dark"), Tokens::dynamic(seed, true)));
            out.push((format!("{name} light"), Tokens::dynamic(seed, false)));
        }
        for preset in THEME_PRESETS {
            out.push((format!("Preset {}", preset.name()), preset.resolve()));
        }
        out
    }

    /// Every token set the app can actually ship with: the
    /// generated sets plus the two built-in native schemes. The
    /// contrast and state-step invariants run against this list;
    /// the ladder-shape invariants stay on the generated list,
    /// whose ladder the generator owns.
    fn all_shipped_tokens() -> Vec<(String, Tokens)> {
        let mut out = all_generated_tokens();
        out.push(("Native dark".to_owned(), ThemeId::Dark.tokens()));
        out.push(("Native light".to_owned(), ThemeId::Light.tokens()));
        out
    }

    #[test]
    fn presets_resolve_through_the_custom_theme_machinery() {
        assert_eq!(THEME_PRESETS.len(), 4);
        for preset in THEME_PRESETS {
            // The document parses as a CustomTheme and pins tokens
            // over its base: resolution is the preset route, not a
            // generated scheme.
            let theme = CustomTheme::from_json(preset.document()).unwrap();
            assert_eq!(theme.resolve().unwrap(), preset.resolve());
            assert!(preset.is_dark(), "{} ships as a dark preset", preset.name());
            assert!(!preset.resolve().is_light());
        }
        // Presets differ from each other and from the generated
        // dark scheme in their surfaces, not only their accents:
        // that difference is the reason tables exist at all.
        let nord = ThemePreset::by_id("nord").unwrap().resolve();
        let gray = ThemePreset::by_id("gray").unwrap().resolve();
        assert_ne!(nord.bg_panel, gray.bg_panel);
        assert_ne!(nord.bg_panel, Tokens::dark().bg_panel);
        assert_ne!(
            ThemePreset::by_id("monokai").unwrap().resolve().bg_panel,
            ThemePreset::by_id("classic").unwrap().resolve().bg_panel
        );
    }

    #[test]
    fn preset_lookup_is_case_insensitive_and_unknown_names_degrade() {
        assert_eq!(ThemePreset::by_id("NORD").unwrap().id(), "nord");
        assert_eq!(ThemePreset::by_id("Classic").unwrap().id(), "classic");
        assert_eq!(ThemePreset::by_id("gray").unwrap().name(), "Gray");
        // A stale or unknown name is no preset, never an error:
        // the settings load falls back to the seed system.
        assert_eq!(ThemePreset::by_id("catppuccin"), None);
        assert_eq!(ThemePreset::by_id(""), None);
        let mut ids: Vec<&str> = THEME_PRESETS.iter().map(|p| p.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), THEME_PRESETS.len(), "preset ids are unique");
    }

    #[test]
    fn gray_preset_is_truly_neutral() {
        // The property the seed generator cannot express: zero
        // saturation in every surface and in the accent. Danger
        // and the read ticks are the closed semantic exceptions.
        let t = ThemePreset::by_id("gray").unwrap().resolve();
        for c in [
            t.bg_app,
            t.bg_panel,
            t.bg_panel_alt,
            t.bg_chat,
            t.text_primary,
            t.text_secondary,
            t.text_faint,
            t.accent,
            t.bubble_in,
            t.bubble_out,
            t.badge_bg,
            t.badge_text,
            t.border,
            t.system_chip,
        ] {
            assert_eq!(c.0, c.1, "gray token must be neutral: {c:?}");
            assert_eq!(c.1, c.2, "gray token must be neutral: {c:?}");
        }
    }

    /// Button pairs: the computed on-accent / on-danger text must
    /// reach AA (4.5:1) on every generated theme, and the value
    /// steps behind the surfaces must layer monotonically (dark
    /// schemes rise bg_app < bg_panel < bg_panel_alt; light schemes
    /// invert). Hover/pressed steps must actually move.
    #[test]
    fn button_pairs_and_value_layering_hold_for_all_generated() {
        for (name, t) in all_generated_tokens() {
            let name = &name;
            let t = &t;
            let on_acc = contrast_ratio(t.on_accent(), t.accent);
            assert!(on_acc >= 4.5, "{name}: on_accent on accent is {on_acc:.2}:1");
            let on_dan = contrast_ratio(t.on_danger(), t.danger);
            assert!(on_dan >= 4.5, "{name}: on_danger on danger is {on_dan:.2}:1");
            let (app, panel, alt) = (
                relative_luminance(t.bg_app),
                relative_luminance(t.bg_panel),
                relative_luminance(t.bg_panel_alt),
            );
            if relative_luminance(t.text_primary) > relative_luminance(t.bg_app) {
                assert!(
                    app < panel && panel <= alt + 0.001 && app != alt,
                    "{name}: dark layering broken: {app:.3} {panel:.3} {alt:.3}"
                );
            } else {
                assert!(
                    app > panel || panel > alt,
                    "{name}: light layering broken: {app:.3} {panel:.3} {alt:.3}"
                );
            }
            // The conversation surface and incoming bubbles must
            // sit on their own steps too: bg_chat must differ
            // from bg_app and bg_panel, and bubble_in from bg_panel,
            // or the chat surface flattens.
            assert_ne!(t.bg_chat, t.bg_app, "{name}: bg_chat must differ from bg_app");
            assert_ne!(t.bg_chat, t.bg_panel, "{name}: bg_chat must differ from bg_panel");
            assert_ne!(t.bubble_in, t.bg_chat, "{name}: bubble_in must differ from bg_chat");
            if relative_luminance(t.text_primary) > relative_luminance(t.bg_app) {
                assert_ne!(t.bubble_in, t.bg_panel, "{name}: bubble_in must differ from bg_panel");
                assert!(
                    relative_luminance(t.bg_chat) < relative_luminance(t.bg_app),
                    "{name}: a dark theme's chat surface is its darkest step"
                );
            }
            assert_ne!(hover_step(t.accent), t.accent, "{name}: hover step must move");
            assert_ne!(pressed_step(t.accent), t.accent, "{name}: pressed step must move");
            assert_ne!(hover_step(t.accent), pressed_step(t.accent), "{name}: steps must differ");
        }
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

    /// WCAG AA contract for every generated theme: body text
    /// ≥ 4.5:1 on app/panel/bubble surfaces, secondary text
    /// ≥ 4.5:1, faint text ≥ 3:1 (large/secondary use), badge and
    /// system-chip text ≥ 4.5:1, accent ≥ 3:1 as a UI color.
    #[test]
    fn generated_themes_meet_wcag_aa() {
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
                ("accent on bg_panel", t.accent, t.bg_panel, 3.0),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(ratio >= min, "{name}: {label} is {ratio:.2}:1, needs {min}:1");
            }
        }
    }

    /// Label tag pairs: for every palette color on every
    /// generated theme, the stepped tag text/dot color from
    /// [`label_tag_color`] must reach the same 4.5:1 floor as
    /// the token pairs above, measured against the tag fill
    /// (the palette color mixed 0.22 over the panel). This is
    /// the pin that keeps a raw palette color from painting
    /// label text at whatever contrast it happens to have.
    #[test]
    fn label_tag_pairs_meet_wcag_aa_for_all_generated() {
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

    /// The dark accent must stay in the seed's color family at
    /// the seed's own strength: the same hue (within rounding),
    /// at the seed's own lightness whenever that clears the UI
    /// contrast floor on the panel, stepped up only as far as
    /// legibility requires. This is the regression pin for the
    /// brand rule (the shipped indigo is #4F46E5 itself on
    /// dark, not a pale tint of it).
    #[test]
    fn dark_accent_stays_in_the_seed_family() {
        let hue_gap = |a: f32, b: f32| {
            let d = (a - b).abs();
            d.min(1.0 - d)
        };
        for (name, seed) in SEED_PRESETS {
            let (seed_h, _, seed_l) = rgb_to_hsl(seed);
            let t = Tokens::dynamic(seed, true);
            let (h, _, l) = rgb_to_hsl(t.accent);
            assert!(
                hue_gap(h, seed_h) <= 0.03,
                "{name}: dark accent hue {h:.3} drifted from seed hue {seed_h:.3}"
            );
            assert!(
                contrast_ratio(t.accent, t.bg_panel) >= 3.2,
                "{name}: dark accent must clear the panel contrast floor"
            );
            assert!(
                l >= seed_l - 0.02,
                "{name}: dark accent lightness {l:.2} fell below the seed's {seed_l:.2}"
            );
            // A seed that already clears the floor at its own
            // lightness ships unstepped: the accent is the seed.
            if contrast_ratio(seed, t.bg_panel) >= 3.2 {
                assert!(
                    (l - seed_l).abs() <= 0.04,
                    "{name}: dark accent lightness {l:.2} drifted from the seed's {seed_l:.2}"
                );
            }
        }
        // And the light accent keeps the seed hue too.
        for (name, seed) in SEED_PRESETS {
            let (seed_h, _, _) = rgb_to_hsl(seed);
            let (h, _, _) = rgb_to_hsl(Tokens::dynamic(seed, false).accent);
            assert!(
                hue_gap(h, seed_h) <= 0.03,
                "{name}: light accent hue {h:.3} drifted from seed hue {seed_h:.3}"
            );
        }
    }

    /// The surface value ladder must separate at a glance: in
    /// dark schemes each resting surface is at least 1.4x the
    /// luminance of the one below it, in light schemes each step
    /// drops at least 0.035 luminance, and the elevated-card
    /// derivation lands strictly above the panel it sits on.
    /// (A flat ladder is what made whole screens read as one
    /// undifferentiated mass; this test is the regression pin.)
    #[test]
    fn surface_ladder_steps_are_clearly_separated() {
        for (name, t) in all_generated_tokens() {
            let dark = relative_luminance(t.text_primary) > relative_luminance(t.bg_app);
            // The ladder in ascending-value order per scheme:
            // dark surfaces rise chat < app < panel < panel alt <
            // chip; light surfaces fall panel > app > chat >
            // panel alt > chip (white panels over the app sheet,
            // the WhatsApp light layering).
            let ladder = if dark {
                [
                    relative_luminance(t.bg_chat),
                    relative_luminance(t.bg_app),
                    relative_luminance(t.bg_panel),
                    relative_luminance(t.bg_panel_alt),
                    relative_luminance(t.system_chip),
                ]
            } else {
                [
                    relative_luminance(t.system_chip),
                    relative_luminance(t.bg_panel_alt),
                    relative_luminance(t.bg_chat),
                    relative_luminance(t.bg_app),
                    relative_luminance(t.bg_panel),
                ]
            };
            for pair in ladder.windows(2) {
                let (lo, hi) = (pair[0], pair[1]);
                if dark {
                    assert!(
                        hi >= lo * 1.4,
                        "{name}: dark ladder step too flat: {lo:.4} -> {hi:.4}"
                    );
                } else {
                    assert!(
                        hi >= lo + 0.035,
                        "{name}: light ladder step too flat: {lo:.4} -> {hi:.4}"
                    );
                }
            }
            let elevated = relative_luminance(elevated_step(t.bg_panel));
            assert!(
                elevated > relative_luminance(t.bg_panel),
                "{name}: elevated card must sit above the panel"
            );
            assert_ne!(elevated_step(t.bg_panel), t.bg_panel, "{name}: elevated step must move");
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
        let base = Tokens::dynamic(SEED_PRESETS[2].1, true);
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

    #[test]
    fn parsed_theme_defaults_glow_on() {
        let json = r##"{"name":"T","tokens":{
            "bg_app":"#0B141A","bg_panel":"#111B21","bg_panel_alt":"#1F2C34",
            "bg_chat":"#0B141A","text_primary":"#E9EDEF","text_secondary":"#8696A0",
            "text_faint":"#667781","accent":"#00A884","bubble_in":"#1F2C34",
            "bubble_out":"#005C4B","badge_bg":"#25D366","badge_text":"#111B21",
            "border":"#222D34","system_chip":"#182229","doodle":"#182229",
            "danger":"#EA0038","tick_read":"#53BDEB","system_text":"#FFD279"}}"##;
        let t = Tokens::from_json(json).expect("valid theme");
        assert!(t.glow);
    }

    /// Every resolved token set carries the
    /// stamped treatment: dynamic schemes in both schemes and
    /// every preset. The Light emboss step is the shipped
    /// default, with the scheme-scaled shadow alphas.
    #[test]
    fn emboss_treatment_is_stamped_on_dynamic_and_preset_tokens() {
        for dark in [true, false] {
            let t = Tokens::dynamic(DEFAULT_SEED, dark);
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
        for preset in THEME_PRESETS {
            let t = preset.resolve();
            assert_eq!(
                t.treatment,
                Treatment::for_scheme(true),
                "{} preset must carry the dark scheme treatment",
                preset.name()
            );
        }
        // Off is the retired flat standard: every emboss field zero.
        let off = Treatment::from_strength(EmbossStrength::Off, true);
        assert_eq!(off.highlight_alpha, 0);
        assert_eq!(off.shadow_alpha, 0);
        assert_eq!(off.shadow_blur, 0);
        assert_eq!(off.shadow_offset_y, 0);
    }

    /// Ladder separation widens the inter-surface
    /// deltas without inverting the ladder, at the shipped 2.0
    /// and at the retired 1.5.
    #[test]
    fn ladder_separation_widens_without_inverting() {
        for separation_x100 in [150_u16, 200] {
            let mut treatment = Treatment::for_scheme(true);
            treatment.ladder_separation_x100 = separation_x100;
            let dark = Tokens::dynamic_treated(DEFAULT_SEED, true, treatment);
            let lum = |c: Rgb| relative_luminance(c);
            assert!(
                lum(dark.bg_chat) < lum(dark.bg_app)
                    && lum(dark.bg_app) < lum(dark.bg_panel)
                    && lum(dark.bg_panel) < lum(dark.bg_panel_alt)
                    && lum(dark.bg_panel_alt) < lum(dark.system_chip),
                "dark ladder inverted at separation {separation_x100}: {:?}",
                (dark.bg_chat, dark.bg_app, dark.bg_panel, dark.bg_panel_alt, dark.system_chip)
            );
            let mut light_treatment = Treatment::for_scheme(false);
            light_treatment.ladder_separation_x100 = separation_x100;
            let light = Tokens::dynamic_treated(DEFAULT_SEED, false, light_treatment);
            // The light order is the WhatsApp light ladder:
            // white panels over the app sheet, then the chat,
            // the raised step and the chip.
            assert!(
                lum(light.bg_panel) > lum(light.bg_app)
                    && lum(light.bg_app) > lum(light.bg_chat)
                    && lum(light.bg_chat) > lum(light.bg_panel_alt)
                    && lum(light.bg_panel_alt) > lum(light.system_chip),
                "light ladder inverted at separation {separation_x100}"
            );
            // The incoming bubble separates from the chat
            // background by more than the un-widened ladder did.
            let base = Tokens::dynamic_treated(
                DEFAULT_SEED,
                false,
                Treatment { ladder_separation_x100: 100, ..light_treatment },
            );
            assert!(
                (lum(light.bg_chat) - lum(light.bubble_in)).abs()
                    > (lum(base.bg_chat) - lum(base.bubble_in)).abs(),
                "bubble_in must separate further from bg_chat at separation {separation_x100}"
            );
        }
    }

    /// The widened schemes still meet
    /// the design floors: primary text 4.5:1 and secondary 3:1
    /// on the panel and app surfaces (the validate_ladder
    /// floors), at the shipped separation and at 1.5.
    #[test]
    fn treated_schemes_keep_contrast_floors() {
        for separation_x100 in [150_u16, 200] {
            for dark in [true, false] {
                let mut treatment = Treatment::for_scheme(dark);
                treatment.ladder_separation_x100 = separation_x100;
                let t = Tokens::dynamic_treated(DEFAULT_SEED, dark, treatment);
                for bg in [t.bg_panel, t.bg_app] {
                    assert!(
                        contrast_ratio(t.text_primary, bg) >= 4.5,
                        "primary floor failed at separation {separation_x100} dark={dark}"
                    );
                    assert!(
                        contrast_ratio(t.text_secondary, bg) >= 3.0,
                        "secondary floor failed at separation {separation_x100} dark={dark}"
                    );
                }
                assert!(
                    contrast_ratio(t.text_primary, t.bubble_in) >= 4.5,
                    "bubble floor failed at separation {separation_x100} dark={dark}"
                );
            }
        }
        // Warmth moves hue, not lightness: the generated dark
        // surfaces sit at the fixed cool hue, an explicit warm
        // treatment at the warm hue, at the same lightness
        // ladder. (The built-in schemes are the fixed native
        // tables now; this property belongs to the generator.)
        let cool = Tokens::dynamic(DEFAULT_SEED, true);
        let (cool_h, _, _) = rgb_to_hsl(cool.bg_panel);
        assert!(
            (cool_h - 205.0 / 360.0).abs() < 0.03,
            "generated dark surfaces must be cool, hue {cool_h}"
        );
        let warm = Tokens::dynamic_treated(
            DEFAULT_SEED,
            true,
            Treatment { warmth: Warmth::Warm, ..Treatment::for_scheme(true) },
        );
        let (warm_h, _, _) = rgb_to_hsl(warm.bg_panel);
        assert!(
            (warm_h - 35.0 / 360.0).abs() < 0.03,
            "warm surfaces keep the warm hue, hue {warm_h}"
        );
        let (_, _, warm_l) = rgb_to_hsl(warm.bg_panel);
        let (_, _, cool_l) = rgb_to_hsl(cool.bg_panel);
        assert!((warm_l - cool_l).abs() < 0.01, "warmth moves hue, not lightness");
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

    /// The generated dark ladder is cool, not warm (the warm
    /// ladder read as brown). Every surface
    /// step orders blue above green above red, the panel step
    /// carries the dusk tint delta, and the lightness
    /// ladder is the shipped one (the same steps an explicit
    /// warm treatment produces). The generated light scheme
    /// keeps its warm hue family, measured on its app sheet:
    /// at the panel's 0.99 lightness (white) the tint is under
    /// one quantization step and its hue is not measurable.
    /// (The built-in schemes are the fixed native tables now,
    /// whose near-neutral steps this generator property does
    /// not describe; the native tables are pinned directly by
    /// the native table tests.)
    #[test]
    fn dark_ladder_is_cool_gray() {
        let t = Tokens::dynamic(DEFAULT_SEED, true);
        for c in [t.bg_chat, t.bg_app, t.bg_panel, t.bg_panel_alt] {
            assert!(c.2 > c.1 && c.1 > c.0, "dark surfaces must order B > G > R, got {c:?}");
        }
        let panel_delta = i32::from(t.bg_panel.2) - i32::from(t.bg_panel.0);
        assert!(
            (12..=22).contains(&panel_delta),
            "panel B-R delta must read as the dusk dark tint: {panel_delta}"
        );
        let warm = Tokens::dynamic_treated(
            DEFAULT_SEED,
            true,
            Treatment { warmth: Warmth::Warm, ..Treatment::for_scheme(true) },
        );
        for (cool_c, warm_c) in [
            (t.bg_chat, warm.bg_chat),
            (t.bg_app, warm.bg_app),
            (t.bg_panel, warm.bg_panel),
            (t.bg_panel_alt, warm.bg_panel_alt),
        ] {
            let (_, _, cool_l) = rgb_to_hsl(cool_c);
            let (_, _, warm_l) = rgb_to_hsl(warm_c);
            assert!(
                (cool_l - warm_l).abs() < 0.01,
                "the cool shift must keep the lightness ladder"
            );
        }
        // The family check reads the app sheet, not the
        // panel: at the panel's 0.99 lightness the tint is
        // under one quantization step and its hue is not
        // measurable in u8 space.
        let (app_h, _, _) = rgb_to_hsl(Tokens::dynamic(DEFAULT_SEED, false).bg_app);
        assert!((app_h - 35.0 / 360.0).abs() < 0.03, "light surfaces must stay warm, hue {app_h}");
        let panel = Tokens::light().bg_panel;
        let spread = panel.0.max(panel.1).max(panel.2) - panel.0.min(panel.1).min(panel.2);
        assert!(spread <= 2, "the light panel reads as white, channel spread {spread}: {panel:?}");
    }
}
