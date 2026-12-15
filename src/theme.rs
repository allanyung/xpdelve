// Portions adapted from Sofka's src/theme.rs.
// Copyright 2026 Nikola Milojević. Licensed under Apache-2.0.
// Translated and modified for xpdelve in 2026.
// See NOTICE for full provenance.

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Result, bail};
use ratatui::style::{Color, Modifier, Style};
use terminal_colorsaurus::ThemeMode;

use crate::config::{ColorMode, SkinConfig};
use crate::model::Health;

pub const BUILTIN_NAMES: &[&str] = &[
    "catppuccin-mocha",
    "catppuccin-latte",
    "catppuccin-frappe",
    "catppuccin-macchiato",
    "gruvbox-dark",
    "gruvbox-light",
    "nord",
    "dracula",
    "solarized-dark",
    "solarized-light",
    "tokyo-night",
    "one-dark",
    "rose-pine",
    "rose-pine-dawn",
    "monokai",
    "flexoki-dark",
    "flexoki-light",
];

/// Share of the accent colour mixed into the background for a changed diff row.
const DIFF_ROW_TINT: f32 = 0.15;
/// The same for the changed words inside a row, strong enough to stand out from the row.
const DIFF_EMPHASIS_TINT: f32 = 0.30;

/// `foreground` mixed over `background` at `alpha`. Skin colours are always RGB; anything
/// else cannot be mixed and gives `background`.
fn blend(foreground: Color, background: Color, alpha: f32) -> Color {
    let (Color::Rgb(fr, fg, fb), Color::Rgb(br, bg, bb)) = (foreground, background) else {
        return background;
    };
    let mix = |from: u8, to: u8| {
        (f32::from(from) + (f32::from(to) - f32::from(from)) * alpha).round() as u8
    };
    Color::Rgb(mix(br, fr), mix(bg, fg), mix(bb, fb))
}

macro_rules! swatches {
    ($($name:ident),+ $(,)?) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy)]
        enum Swatch {
            $($name),+
        }

        const SWATCH_NAMES: &[&str] = &[$(stringify!($name)),+];
        const SWATCH_COUNT: usize = SWATCH_NAMES.len();

        impl Palette {
            $(
                pub fn $name(&self) -> Color {
                    self.0[Swatch::$name as usize]
                }
            )+
        }
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Palette([Color; SWATCH_COUNT]);

swatches!(
    rosewater, flamingo, pink, mauve, red, maroon, peach, yellow, green, teal, sky, sapphire, blue,
    lavender, text, subtext1, subtext0, overlay1, overlay0, surface2, surface1, surface0, base,
    mantle, crust,
);

impl Palette {
    fn from_hexes(values: &[&str; SWATCH_COUNT]) -> Self {
        Self(values.map(|value| parse_hex(value).expect("built-in colors are valid")))
    }

    #[cfg(test)]
    pub(crate) fn set(&mut self, name: &str, color: Color) {
        self.0[swatch_index(name).expect("known swatch")] = color;
    }
}

fn swatch_index(name: &str) -> Option<usize> {
    SWATCH_NAMES.iter().position(|swatch| *swatch == name)
}

/// What the terminal reported about its own colours. The background colour is `None` when
/// only the light or dark mode is known.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalColors {
    pub mode: ThemeMode,
    pub background: Option<Color>,
}

impl From<ThemeMode> for TerminalColors {
    fn from(mode: ThemeMode) -> Self {
        Self {
            mode,
            background: None,
        }
    }
}

/// Asks the terminal for its colours the first time, then reuses the answer. A skin preview
/// or `:reload` therefore never writes a query while input is being read.
fn terminal_colors() -> Option<TerminalColors> {
    static ANSWER: OnceLock<Option<TerminalColors>> = OnceLock::new();
    *ANSWER.get_or_init(query_terminal)
}

#[cfg(not(test))]
fn query_terminal() -> Option<TerminalColors> {
    use std::time::Duration;

    use terminal_colorsaurus::QueryOptions;

    // Terminals that cannot answer usually say so sooner, so this only bounds a slow link.
    const TIMEOUT: Duration = Duration::from_millis(250);
    let mut options = QueryOptions::default();
    options.timeout = TIMEOUT;
    let palette = terminal_colorsaurus::color_palette(options).ok()?;
    let (red, green, blue) = palette.background.scale_to_8bit();
    Some(TerminalColors {
        mode: palette.theme_mode(),
        background: Some(Color::Rgb(red, green, blue)),
    })
}

#[cfg(test)]
fn query_terminal() -> Option<TerminalColors> {
    None
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub palette: Palette,
    pub resolved_name: String,
    pub colors_enabled: bool,
    /// Whether the main screen and full-screen views paint the skin background.
    pub background: bool,
    /// The colour behind unpainted text, which diff tints blend into. It is the skin's base
    /// colour when that is painted or the terminal did not report its own.
    tint_base: Color,
}

impl Theme {
    pub fn resolve(skin: &SkinConfig, mode: ColorMode) -> Result<Self> {
        let no_color = std::env::var_os("NO_COLOR").is_some();
        let tints = colors_enabled(mode, no_color) && !skin.background;
        let terminal = (skin.name.is_none() || tints)
            .then(terminal_colors)
            .flatten();
        Self::resolve_for_mode(skin, mode, no_color, terminal)
    }

    pub fn resolve_for_mode(
        skin: &SkinConfig,
        mode: ColorMode,
        no_color: bool,
        terminal: Option<TerminalColors>,
    ) -> Result<Self> {
        let resolved_name = match skin.name.as_deref() {
            Some(name) => canonical_name(name)?,
            None => default_skin_name(terminal.map(|terminal| terminal.mode)),
        };
        let mut palette = builtin(resolved_name)
            .ok_or_else(|| anyhow::anyhow!("unknown skin {resolved_name:?}"))?;
        apply_overrides(&mut palette, &skin.colors)?;
        let tint_base = match terminal.and_then(|terminal| terminal.background) {
            Some(terminal_background) if !skin.background => terminal_background,
            _ => palette.base(),
        };
        Ok(Self {
            palette,
            resolved_name: resolved_name.to_owned(),
            colors_enabled: colors_enabled(mode, no_color),
            background: skin.background,
            tint_base,
        })
    }

    pub fn title(&self) -> Style {
        self.fg(self.palette.teal()).bold()
    }

    /// Namespace value in the header; mauve contrasts with the lavender border.
    pub fn namespace(&self) -> Style {
        self.fg(self.palette.mauve())
    }

    /// Root `Kind/name` in the header: default foreground, so only the badges carry accents.
    pub fn resource_title(&self) -> Style {
        Style::default().bold()
    }

    pub fn syntax_key(&self) -> Style {
        self.fg(self.palette.sky())
    }

    /// The `+` in front of an added diff line.
    pub fn diff_added_sign(&self) -> Style {
        self.fg(self.palette.green()).bold()
    }

    /// The `-` in front of a removed diff line.
    pub fn diff_removed_sign(&self) -> Style {
        self.fg(self.palette.red()).bold()
    }

    /// Row background of an added diff line, a faint green over the colour behind the text.
    /// It sits behind the YAML syntax colours, which stay as they are.
    pub fn diff_added_row(&self) -> Style {
        self.diff_tint(self.palette.green(), DIFF_ROW_TINT)
    }

    pub fn diff_removed_row(&self) -> Style {
        self.diff_tint(self.palette.red(), DIFF_ROW_TINT)
    }

    /// Background of the words that changed within an added line.
    pub fn diff_added_emphasis(&self) -> Style {
        self.diff_emphasis(self.palette.green())
    }

    pub fn diff_removed_emphasis(&self) -> Style {
        self.diff_emphasis(self.palette.red())
    }

    fn diff_tint(&self, accent: Color, alpha: f32) -> Style {
        if self.colors_enabled {
            Style::default().bg(blend(accent, self.tint_base, alpha))
        } else {
            Style::default()
        }
    }

    fn diff_emphasis(&self, accent: Color) -> Style {
        if self.colors_enabled {
            self.diff_tint(accent, DIFF_EMPHASIS_TINT)
        } else {
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        }
    }

    pub fn diff_hunk(&self) -> Style {
        self.fg(self.palette.sapphire())
    }

    pub fn syntax_heading(&self) -> Style {
        self.fg(self.palette.mauve()).bold()
    }

    pub fn border(&self) -> Style {
        self.fg(self.palette.lavender())
    }

    /// Overview group header rows, so they read apart from resource rows. Mauve is in every
    /// palette; without colours the row is bold only.
    pub fn group_row(&self) -> Style {
        self.fg(self.palette.mauve()).bold()
    }

    /// Border of the revision upgrade view, to show it is a different mode.
    pub fn upgrade_border(&self) -> Style {
        self.fg(self.palette.peach())
    }

    /// Background for the main screen and full-screen views. Only painted when
    /// `skin.background` is set, so transparent terminals keep their own
    /// background by default.
    pub fn canvas(&self) -> Style {
        if self.colors_enabled && self.background {
            Style::default()
                .fg(self.palette.text())
                .bg(self.palette.base())
        } else {
            Style::default()
        }
    }

    /// Background for popups, menus, and modals, so they stand apart from the tree.
    pub fn overlay(&self) -> Style {
        if self.colors_enabled {
            Style::default()
                .fg(self.palette.text())
                .bg(self.palette.mantle())
        } else {
            Style::default()
        }
    }

    pub fn selected_row(&self) -> Style {
        if self.colors_enabled {
            Style::default()
                .fg(self.palette.base())
                .bg(self.palette.lavender())
                .bold()
        } else {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        }
    }

    pub fn text_selection(&self, base: Style) -> Style {
        if self.colors_enabled {
            Style::default()
                .fg(self.palette.text())
                .bg(self.palette.surface2())
                .bold()
        } else if base.add_modifier.contains(Modifier::REVERSED) {
            Style::default()
                .remove_modifier(Modifier::REVERSED)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        }
    }

    pub fn danger(&self) -> Style {
        self.fg(self.palette.red()).bold()
    }

    pub fn header_row(&self) -> Style {
        if self.colors_enabled {
            Style::default().fg(self.palette.yellow())
        } else {
            Style::default().add_modifier(Modifier::BOLD)
        }
    }

    pub fn counter(&self) -> Style {
        self.fg(self.palette.yellow())
            .remove_modifier(Modifier::BOLD)
    }

    pub fn subtle(&self) -> Style {
        if self.colors_enabled {
            Style::default().fg(self.palette.overlay1())
        } else {
            Style::default().add_modifier(Modifier::DIM)
        }
    }

    pub fn warning(&self) -> Style {
        self.fg(self.palette.yellow())
    }

    pub fn active_tab(&self) -> Style {
        if self.colors_enabled {
            Style::default()
                .fg(self.palette.base())
                .bg(self.palette.teal())
                .bold()
        } else {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        }
    }

    pub fn inactive_tab(&self) -> Style {
        self.subtle().remove_modifier(Modifier::BOLD)
    }

    pub fn selected_option(&self) -> Style {
        if self.colors_enabled {
            Style::default().fg(self.palette.yellow()).bold()
        } else {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        }
    }

    pub fn activity(&self) -> Style {
        self.fg(self.palette.sky())
    }

    pub fn health(&self, health: Health) -> Style {
        match health {
            Health::Healthy => self.fg(self.palette.green()),
            Health::Warning => self.fg(self.palette.yellow()),
            Health::Unhealthy => self.fg(self.palette.red()),
            Health::Unknown => Style::default(),
        }
    }

    pub fn fg(&self, color: Color) -> Style {
        if self.colors_enabled {
            Style::default().fg(color)
        } else {
            Style::default()
        }
    }

    pub fn search(&self, base: Style) -> Style {
        if self.colors_enabled {
            base.bg(self.palette.yellow())
                .fg(self.palette.base())
                .bold()
        } else {
            base.add_modifier(Modifier::REVERSED | Modifier::BOLD)
        }
    }
}

pub fn colors_enabled(mode: ColorMode, no_color_present: bool) -> bool {
    match mode {
        ColorMode::Always => true,
        ColorMode::Never => false,
        ColorMode::Auto => !no_color_present,
    }
}

pub fn validate_skin(skin: &SkinConfig) -> Result<()> {
    if let Some(name) = skin.name.as_deref() {
        canonical_name(name)?;
    }
    let mut palette = builtin("catppuccin-mocha").expect("mocha is built in");
    apply_overrides(&mut palette, &skin.colors)
}

fn default_skin_name(terminal_mode: Option<ThemeMode>) -> &'static str {
    match terminal_mode {
        Some(ThemeMode::Light) => "catppuccin-latte",
        _ => "catppuccin-mocha",
    }
}

const SKIN_ALIASES: &[(&str, &str)] = &[
    ("mocha", "catppuccin-mocha"),
    ("latte", "catppuccin-latte"),
    ("frappe", "catppuccin-frappe"),
    ("macchiato", "catppuccin-macchiato"),
    ("gruvbox", "gruvbox-dark"),
    ("solarized", "solarized-dark"),
    ("tokyonight", "tokyo-night"),
    ("onedark", "one-dark"),
    ("rosepine", "rose-pine"),
    ("rosepinedawn", "rose-pine-dawn"),
    ("flexoki", "flexoki-dark"),
];

fn find_skin(name: &str) -> Option<&'static str> {
    let normalized = name.trim().to_ascii_lowercase();
    SKIN_ALIASES
        .iter()
        .find(|(alias, _)| *alias == normalized)
        .map(|(_, canonical)| *canonical)
        .or_else(|| {
            BUILTIN_NAMES
                .iter()
                .copied()
                .find(|candidate| *candidate == normalized)
        })
}

fn canonical_name(name: &str) -> Result<&'static str> {
    find_skin(name).ok_or_else(|| {
        anyhow::anyhow!(
            "unknown skin {name:?}; expected one of {}",
            BUILTIN_NAMES.join(", ")
        )
    })
}

fn apply_overrides(palette: &mut Palette, colors: &HashMap<String, String>) -> Result<()> {
    for (name, value) in colors {
        let name = name.trim().to_ascii_lowercase();
        let Some(index) = swatch_index(&name) else {
            bail!("unknown skin color {name:?}");
        };
        let color = parse_hex(value)
            .ok_or_else(|| anyhow::anyhow!("invalid color {value:?} for skin.colors.{name}"))?;
        palette.0[index] = color;
    }
    Ok(())
}

fn parse_hex(value: &str) -> Option<Color> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(Color::Rgb(
        u8::from_str_radix(&value[0..2], 16).ok()?,
        u8::from_str_radix(&value[2..4], 16).ok()?,
        u8::from_str_radix(&value[4..6], 16).ok()?,
    ))
}

pub fn builtin(name: &str) -> Option<Palette> {
    let values = match find_skin(name)? {
        "catppuccin-mocha" => [
            "#f5e0dc", "#f2cdcd", "#f5c2e7", "#cba6f7", "#f38ba8", "#eba0ac", "#fab387", "#f9e2af",
            "#a6e3a1", "#94e2d5", "#89dceb", "#74c7ec", "#89b4fa", "#b4befe", "#cdd6f4", "#bac2de",
            "#a6adc8", "#7f849c", "#6c7086", "#585b70", "#45475a", "#313244", "#1e1e2e", "#181825",
            "#11111b",
        ],
        "catppuccin-latte" => [
            "#dc8a78", "#dd7878", "#ea76cb", "#8839ef", "#d20f39", "#e64553", "#fe640b", "#df8e1d",
            "#40a02b", "#179299", "#04a5e5", "#209fb5", "#1e66f5", "#7287fd", "#4c4f69", "#5c5f77",
            "#6c6f85", "#8c8fa1", "#9ca0b0", "#acb0be", "#bcc0cc", "#ccd0da", "#eff1f5", "#e6e9ef",
            "#dce0e8",
        ],
        "catppuccin-frappe" => [
            "#f2d5cf", "#eebebe", "#f4b8e4", "#ca9ee6", "#e78284", "#ea999c", "#ef9f76", "#e5c890",
            "#a6d189", "#81c8be", "#99d1db", "#85c1dc", "#8caaee", "#babbf1", "#c6d0f5", "#b5bfe2",
            "#a5adce", "#949cbb", "#838ba7", "#626880", "#51576d", "#414559", "#303446", "#292c3c",
            "#232634",
        ],
        "catppuccin-macchiato" => [
            "#f4dbd6", "#f0c6c6", "#f5bde6", "#c6a0f6", "#ed8796", "#ee99a0", "#f5a97f", "#eed49f",
            "#a6da95", "#8bd5ca", "#91d7e3", "#7dc4e4", "#8aadf4", "#b7bdf8", "#cad3f5", "#b8c0e0",
            "#a5adcb", "#8087a2", "#6e738d", "#5b6078", "#494d64", "#363a4f", "#24273a", "#1e2030",
            "#181926",
        ],
        "gruvbox-dark" => [
            "#ebdbb2", "#d5c4a1", "#d3869b", "#d3869b", "#fb4934", "#cc241d", "#fe8019", "#fabd2f",
            "#b8bb26", "#8ec07c", "#83a598", "#458588", "#83a598", "#d3869b", "#ebdbb2", "#d5c4a1",
            "#bdae93", "#a89984", "#928374", "#665c54", "#504945", "#3c3836", "#282828", "#1d2021",
            "#1d2021",
        ],
        "gruvbox-light" => [
            "#ebdbb2", "#d5c4a1", "#b16286", "#b16286", "#cc241d", "#9d0006", "#d65d0e", "#d79921",
            "#98971a", "#689d6a", "#458588", "#076678", "#458588", "#b16286", "#282828", "#3c3836",
            "#504945", "#665c54", "#7c6f64", "#928374", "#a89984", "#bdae93", "#fbf1c7", "#ebdbb2",
            "#d5c4a1",
        ],
        "nord" => [
            "#d8dee9", "#e5e9f0", "#b48ead", "#b48ead", "#bf616a", "#bf616a", "#d08770", "#ebcb8b",
            "#a3be8c", "#8fbcbb", "#88c0d0", "#81a1c1", "#5e81ac", "#b48ead", "#eceff4", "#e5e9f0",
            "#d8dee9", "#616e88", "#4c566a", "#434c5e", "#3b4252", "#333a47", "#2e3440", "#2b303b",
            "#242933",
        ],
        "dracula" => [
            "#f8f8f2", "#ffb86c", "#ff79c6", "#bd93f9", "#ff5555", "#ff5555", "#ffb86c", "#f1fa8c",
            "#50fa7b", "#8be9fd", "#8be9fd", "#62d6e8", "#6272a4", "#bd93f9", "#f8f8f2", "#d8d8d2",
            "#b8b8b2", "#6272a4", "#565761", "#44475a", "#3a3c4e", "#343746", "#282a36", "#21222c",
            "#191a21",
        ],
        "solarized-dark" => [
            "#d33682", "#d33682", "#d33682", "#6c71c4", "#dc322f", "#dc322f", "#cb4b16", "#b58900",
            "#859900", "#2aa198", "#2aa198", "#268bd2", "#268bd2", "#6c71c4", "#93a1a1", "#839496",
            "#657b83", "#586e75", "#586e75", "#586e75", "#073642", "#073642", "#002b36", "#002b36",
            "#001e26",
        ],
        "solarized-light" => [
            "#d33682", "#d33682", "#d33682", "#6c71c4", "#dc322f", "#dc322f", "#cb4b16", "#b58900",
            "#859900", "#2aa198", "#2aa198", "#268bd2", "#268bd2", "#6c71c4", "#002b36", "#073642",
            "#586e75", "#657b83", "#839496", "#93a1a1", "#eee8d5", "#eee8d5", "#fdf6e3", "#eee8d5",
            "#eee8d5",
        ],
        "tokyo-night" => [
            "#f7768e", "#f7768e", "#bb9af7", "#9d7cd8", "#f7768e", "#db4b4b", "#ff9e64", "#e0af68",
            "#9ece6a", "#73daca", "#7dcfff", "#0db9d7", "#7aa2f7", "#9d7cd8", "#c0caf5", "#a9b1d6",
            "#545c7e", "#545c7e", "#3b4261", "#3b4261", "#292e42", "#292e42", "#1a1b26", "#16161e",
            "#13131a",
        ],
        "one-dark" => [
            "#e06c75", "#e06c75", "#c678dd", "#c678dd", "#e06c75", "#be5046", "#d19a66", "#e5c07b",
            "#98c379", "#56b6c2", "#56b6c2", "#61afef", "#61afef", "#c678dd", "#abb2bf", "#828997",
            "#5c6370", "#5c6370", "#4b5263", "#4b5263", "#3b4048", "#323842", "#282c34", "#21252b",
            "#1b1d23",
        ],
        "rose-pine" => [
            "#ebbcba", "#ebbcba", "#ebbcba", "#c4a7e7", "#eb6f92", "#eb6f92", "#f6c177", "#f6c177",
            "#31748f", "#31748f", "#9ccfd8", "#9ccfd8", "#9ccfd8", "#c4a7e7", "#e0def4", "#908caa",
            "#6e6a86", "#6e6a86", "#524f67", "#524f67", "#403d52", "#26233a", "#191724", "#191724",
            "#14121d",
        ],
        "rose-pine-dawn" => [
            "#d7827e", "#d7827e", "#d7827e", "#907aa9", "#b4637a", "#b4637a", "#ea9d34", "#ea9d34",
            "#286983", "#286983", "#56949f", "#56949f", "#56949f", "#907aa9", "#575279", "#797593",
            "#9893a5", "#9893a5", "#cecacd", "#cecacd", "#dfdad9", "#f2e9e1", "#faf4ed", "#faf4ed",
            "#f4ede8",
        ],
        "monokai" => [
            "#f92672", "#f92672", "#f92672", "#ae81ff", "#f92672", "#f92672", "#fd971f", "#e6db74",
            "#a6e22e", "#66d9ef", "#66d9ef", "#66d9ef", "#66d9ef", "#ae81ff", "#f8f8f2", "#cfcfc2",
            "#75715e", "#75715e", "#49483e", "#49483e", "#3e3d32", "#3e3d32", "#272822", "#23241f",
            "#1e1f1c",
        ],
        "flexoki-dark" => [
            "#E47DA8", "#CE5D97", "#CE5D97", "#8B7EC8", "#D14D41", "#AF3029", "#DA702C", "#D0A215",
            "#879A39", "#3AA99F", "#5ABDAC", "#66A0C8", "#4385BE", "#A699D0", "#CECDC3", "#B7B5AC",
            "#878580", "#6F6E69", "#575653", "#403E3C", "#343331", "#282726", "#100F0F", "#1C1B1A",
            "#100F0F",
        ],
        "flexoki-light" => [
            "#CE5D97", "#A02F6F", "#A02F6F", "#5E409D", "#AF3029", "#C03E35", "#BC5215", "#AD8301",
            "#66800B", "#24837B", "#2F968D", "#3171B2", "#205EA6", "#735EB5", "#100F0F", "#575653",
            "#6F6E69", "#878580", "#9F9D96", "#B7B5AC", "#CECDC3", "#DAD8CE", "#FFFCF0", "#F2F0E5",
            "#E6E4D9",
        ],
        _ => return None,
    };
    Some(Palette::from_hexes(&values))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtin_skins_resolve() {
        for name in BUILTIN_NAMES {
            assert!(builtin(name).is_some(), "missing {name}");
        }
    }

    #[test]
    fn auto_mode_selects_light_or_dark_palette() {
        let skin = SkinConfig::default();
        let light =
            Theme::resolve_for_mode(&skin, ColorMode::Auto, false, Some(ThemeMode::Light.into()))
                .unwrap();
        let dark =
            Theme::resolve_for_mode(&skin, ColorMode::Auto, false, Some(ThemeMode::Dark.into()))
                .unwrap();
        assert_eq!(light.resolved_name, "catppuccin-latte");
        assert_eq!(dark.resolved_name, "catppuccin-mocha");
    }

    #[test]
    fn strict_overrides_reject_bad_input() {
        let mut skin = SkinConfig::default();
        skin.colors.insert("unknown".into(), "#ffffff".into());
        assert!(validate_skin(&skin).is_err());
        skin.colors.clear();
        skin.colors.insert("red".into(), "not-a-color".into());
        assert!(validate_skin(&skin).is_err());
    }

    #[test]
    fn no_color_policy_is_preserved() {
        assert!(!colors_enabled(ColorMode::Auto, true));
        assert!(colors_enabled(ColorMode::Always, true));
        assert!(!colors_enabled(ColorMode::Never, false));
    }

    #[test]
    fn mocha_keeps_the_established_xpdelve_roles() {
        let theme = Theme::resolve_for_mode(
            &SkinConfig {
                name: Some("catppuccin-mocha".into()),
                colors: HashMap::new(),
                background: false,
            },
            ColorMode::Always,
            false,
            None,
        )
        .unwrap();
        assert_eq!(theme.palette.lavender(), Color::Rgb(180, 190, 254));
        assert_eq!(theme.palette.teal(), Color::Rgb(148, 226, 213));
        assert_eq!(theme.palette.red(), Color::Rgb(243, 139, 168));
        assert_eq!(theme.palette.overlay1(), Color::Rgb(127, 132, 156));
        assert_eq!(theme.palette.yellow(), Color::Rgb(249, 226, 175));
        assert_eq!(theme.palette.base(), Color::Rgb(30, 30, 46));
    }

    #[test]
    fn apply_overrides_sets_palette_slots() {
        let mut palette = builtin("catppuccin-mocha").unwrap();
        let mut colors = HashMap::new();
        colors.insert(" Red ".into(), "#010203".into());
        apply_overrides(&mut palette, &colors).unwrap();
        assert_eq!(palette.red(), Color::Rgb(1, 2, 3));
        assert_eq!(
            palette.green(),
            builtin("catppuccin-mocha").unwrap().green()
        );
    }

    #[test]
    fn overrides_change_semantic_styles() {
        let mut colors = HashMap::new();
        colors.insert("lavender".into(), "#123456".into());
        let theme = Theme::resolve_for_mode(
            &SkinConfig {
                name: Some("catppuccin-mocha".into()),
                colors,
                background: false,
            },
            ColorMode::Always,
            false,
            None,
        )
        .unwrap();
        assert_eq!(theme.border().fg, Some(Color::Rgb(0x12, 0x34, 0x56)));
        assert_eq!(theme.selected_row().bg, Some(Color::Rgb(0x12, 0x34, 0x56)));
    }

    const PALETTE_SNAPSHOT: [(&str, &str); 17] = [
        (
            "catppuccin-mocha",
            "f5e0dc f2cdcd f5c2e7 cba6f7 f38ba8 eba0ac fab387 f9e2af a6e3a1 94e2d5 89dceb 74c7ec 89b4fa b4befe cdd6f4 bac2de a6adc8 7f849c 6c7086 585b70 45475a 313244 1e1e2e 181825 11111b",
        ),
        (
            "catppuccin-latte",
            "dc8a78 dd7878 ea76cb 8839ef d20f39 e64553 fe640b df8e1d 40a02b 179299 04a5e5 209fb5 1e66f5 7287fd 4c4f69 5c5f77 6c6f85 8c8fa1 9ca0b0 acb0be bcc0cc ccd0da eff1f5 e6e9ef dce0e8",
        ),
        (
            "catppuccin-frappe",
            "f2d5cf eebebe f4b8e4 ca9ee6 e78284 ea999c ef9f76 e5c890 a6d189 81c8be 99d1db 85c1dc 8caaee babbf1 c6d0f5 b5bfe2 a5adce 949cbb 838ba7 626880 51576d 414559 303446 292c3c 232634",
        ),
        (
            "catppuccin-macchiato",
            "f4dbd6 f0c6c6 f5bde6 c6a0f6 ed8796 ee99a0 f5a97f eed49f a6da95 8bd5ca 91d7e3 7dc4e4 8aadf4 b7bdf8 cad3f5 b8c0e0 a5adcb 8087a2 6e738d 5b6078 494d64 363a4f 24273a 1e2030 181926",
        ),
        (
            "gruvbox-dark",
            "ebdbb2 d5c4a1 d3869b d3869b fb4934 cc241d fe8019 fabd2f b8bb26 8ec07c 83a598 458588 83a598 d3869b ebdbb2 d5c4a1 bdae93 a89984 928374 665c54 504945 3c3836 282828 1d2021 1d2021",
        ),
        (
            "gruvbox-light",
            "ebdbb2 d5c4a1 b16286 b16286 cc241d 9d0006 d65d0e d79921 98971a 689d6a 458588 076678 458588 b16286 282828 3c3836 504945 665c54 7c6f64 928374 a89984 bdae93 fbf1c7 ebdbb2 d5c4a1",
        ),
        (
            "nord",
            "d8dee9 e5e9f0 b48ead b48ead bf616a bf616a d08770 ebcb8b a3be8c 8fbcbb 88c0d0 81a1c1 5e81ac b48ead eceff4 e5e9f0 d8dee9 616e88 4c566a 434c5e 3b4252 333a47 2e3440 2b303b 242933",
        ),
        (
            "dracula",
            "f8f8f2 ffb86c ff79c6 bd93f9 ff5555 ff5555 ffb86c f1fa8c 50fa7b 8be9fd 8be9fd 62d6e8 6272a4 bd93f9 f8f8f2 d8d8d2 b8b8b2 6272a4 565761 44475a 3a3c4e 343746 282a36 21222c 191a21",
        ),
        (
            "solarized-dark",
            "d33682 d33682 d33682 6c71c4 dc322f dc322f cb4b16 b58900 859900 2aa198 2aa198 268bd2 268bd2 6c71c4 93a1a1 839496 657b83 586e75 586e75 586e75 073642 073642 002b36 002b36 001e26",
        ),
        (
            "solarized-light",
            "d33682 d33682 d33682 6c71c4 dc322f dc322f cb4b16 b58900 859900 2aa198 2aa198 268bd2 268bd2 6c71c4 002b36 073642 586e75 657b83 839496 93a1a1 eee8d5 eee8d5 fdf6e3 eee8d5 eee8d5",
        ),
        (
            "tokyo-night",
            "f7768e f7768e bb9af7 9d7cd8 f7768e db4b4b ff9e64 e0af68 9ece6a 73daca 7dcfff 0db9d7 7aa2f7 9d7cd8 c0caf5 a9b1d6 545c7e 545c7e 3b4261 3b4261 292e42 292e42 1a1b26 16161e 13131a",
        ),
        (
            "one-dark",
            "e06c75 e06c75 c678dd c678dd e06c75 be5046 d19a66 e5c07b 98c379 56b6c2 56b6c2 61afef 61afef c678dd abb2bf 828997 5c6370 5c6370 4b5263 4b5263 3b4048 323842 282c34 21252b 1b1d23",
        ),
        (
            "rose-pine",
            "ebbcba ebbcba ebbcba c4a7e7 eb6f92 eb6f92 f6c177 f6c177 31748f 31748f 9ccfd8 9ccfd8 9ccfd8 c4a7e7 e0def4 908caa 6e6a86 6e6a86 524f67 524f67 403d52 26233a 191724 191724 14121d",
        ),
        (
            "rose-pine-dawn",
            "d7827e d7827e d7827e 907aa9 b4637a b4637a ea9d34 ea9d34 286983 286983 56949f 56949f 56949f 907aa9 575279 797593 9893a5 9893a5 cecacd cecacd dfdad9 f2e9e1 faf4ed faf4ed f4ede8",
        ),
        (
            "monokai",
            "f92672 f92672 f92672 ae81ff f92672 f92672 fd971f e6db74 a6e22e 66d9ef 66d9ef 66d9ef 66d9ef ae81ff f8f8f2 cfcfc2 75715e 75715e 49483e 49483e 3e3d32 3e3d32 272822 23241f 1e1f1c",
        ),
        (
            "flexoki-dark",
            "e47da8 ce5d97 ce5d97 8b7ec8 d14d41 af3029 da702c d0a215 879a39 3aa99f 5abdac 66a0c8 4385be a699d0 cecdc3 b7b5ac 878580 6f6e69 575653 403e3c 343331 282726 100f0f 1c1b1a 100f0f",
        ),
        (
            "flexoki-light",
            "ce5d97 a02f6f a02f6f 5e409d af3029 c03e35 bc5215 ad8301 66800b 24837b 2f968d 3171b2 205ea6 735eb5 100f0f 575653 6f6e69 878580 9f9d96 b7b5ac cecdc3 dad8ce fffcf0 f2f0e5 e6e4d9",
        ),
    ];

    fn hex(color: Color) -> String {
        let Color::Rgb(r, g, b) = color else {
            panic!("built-in palettes are RGB");
        };
        format!("{r:02x}{g:02x}{b:02x}")
    }

    #[test]
    fn every_builtin_skin_keeps_its_exact_palette() {
        assert_eq!(PALETTE_SNAPSHOT.len(), BUILTIN_NAMES.len());
        for (name, expected) in PALETTE_SNAPSHOT {
            let palette = builtin(name).unwrap_or_else(|| panic!("missing {name}"));
            let actual = palette.0.map(hex).join(" ");
            assert_eq!(actual, expected, "{name}");
        }
    }

    #[test]
    fn swatch_accessors_follow_swatch_names() {
        let palette = builtin("catppuccin-mocha").unwrap();
        assert_eq!(SWATCH_NAMES.len(), 25);
        assert_eq!(SWATCH_NAMES[Swatch::red as usize], "red");
        assert_eq!(palette.red(), palette.0[4]);
        assert_eq!(palette.crust(), palette.0[24]);
    }

    #[test]
    fn aliases_resolve_to_the_same_palette_as_their_canonical_name() {
        for (alias, canonical) in SKIN_ALIASES {
            assert!(BUILTIN_NAMES.contains(canonical), "{canonical}");
            assert_eq!(canonical_name(alias).unwrap(), *canonical);
            assert_eq!(
                canonical_name(&format!(" {} ", alias.to_uppercase())).unwrap(),
                *canonical
            );
            assert_eq!(builtin(alias), builtin(canonical), "{alias}");
        }
        assert!(builtin("nope").is_none());
        assert!(canonical_name("nope").is_err());
    }

    fn skin(name: &str, mode: ColorMode) -> Theme {
        Theme::resolve_for_mode(
            &SkinConfig {
                name: Some(name.into()),
                colors: HashMap::new(),
                background: false,
            },
            mode,
            false,
            None,
        )
        .unwrap()
    }

    fn channel(value: u8) -> f64 {
        let value = f64::from(value) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(color: Color) -> f64 {
        let Color::Rgb(r, g, b) = color else {
            panic!("skin colors are RGB");
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }

    fn contrast(a: Color, b: Color) -> f64 {
        let (high, low) = (
            luminance(a).max(luminance(b)),
            luminance(a).min(luminance(b)),
        );
        (high + 0.05) / (low + 0.05)
    }

    /// The colors the YAML highlighter puts on a diff row: plain text, keys, strings,
    /// numbers and headings, and booleans.
    fn syntax_colors(theme: &Theme) -> [Color; 5] {
        let palette = &theme.palette;
        [
            palette.text(),
            palette.sky(),
            palette.green(),
            palette.mauve(),
            palette.yellow(),
        ]
    }

    fn worst_contrast(colors: &[Color], background: Color) -> f64 {
        colors
            .iter()
            .map(|color| contrast(*color, background))
            .fold(f64::INFINITY, f64::min)
    }

    fn background_of(style: Style) -> Color {
        style.bg.expect("a tinted background")
    }

    #[test]
    fn blending_mixes_the_accent_into_the_base() {
        let theme = skin("catppuccin-mocha", ColorMode::Always);
        assert_eq!(
            background_of(theme.diff_added_row()),
            Color::Rgb(50, 60, 63)
        );
        assert_eq!(
            blend(Color::Rgb(255, 0, 0), Color::Rgb(0, 0, 0), 0.0),
            Color::Rgb(0, 0, 0)
        );
        assert_eq!(
            blend(Color::Rgb(255, 0, 0), Color::Rgb(0, 0, 0), 1.0),
            Color::Rgb(255, 0, 0)
        );
        assert_eq!(
            blend(Color::Red, Color::Rgb(1, 2, 3), 0.5),
            Color::Rgb(1, 2, 3)
        );
    }

    #[test]
    fn emphasis_is_stronger_than_the_row_and_both_are_hue_specific() {
        let theme = skin("catppuccin-mocha", ColorMode::Always);
        let base = theme.palette.base();
        let distance = |style: Style| {
            let (Color::Rgb(r, g, b), Color::Rgb(br, bg, bb)) = (background_of(style), base) else {
                unreachable!()
            };
            i32::from(r).abs_diff(i32::from(br))
                + i32::from(g).abs_diff(i32::from(bg))
                + i32::from(b).abs_diff(i32::from(bb))
        };
        assert!(distance(theme.diff_added_emphasis()) > distance(theme.diff_added_row()));
        assert!(distance(theme.diff_removed_emphasis()) > distance(theme.diff_removed_row()));
        assert_ne!(theme.diff_added_row().bg, theme.diff_removed_row().bg);
    }

    #[test]
    fn without_colors_rows_are_untinted_and_emphasis_is_bold_and_underlined() {
        let theme = skin("catppuccin-mocha", ColorMode::Never);
        assert_eq!(theme.diff_added_row(), Style::default());
        assert_eq!(theme.diff_removed_row(), Style::default());
        for emphasis in [theme.diff_added_emphasis(), theme.diff_removed_emphasis()] {
            assert_eq!(emphasis.bg, None);
            assert!(
                emphasis
                    .add_modifier
                    .contains(Modifier::BOLD | Modifier::UNDERLINED)
            );
        }
        assert_eq!(theme.diff_added_sign().fg, None);
    }

    #[test]
    fn diff_tints_keep_the_syntax_colors_readable_on_every_builtin_skin() {
        for name in BUILTIN_NAMES {
            let theme = skin(name, ColorMode::Always);
            let colors = syntax_colors(&theme);
            let plain = worst_contrast(&colors, theme.palette.base());
            for (tint, floor) in [
                (theme.diff_added_row(), 0.65),
                (theme.diff_removed_row(), 0.65),
                (theme.diff_added_emphasis(), 0.45),
                (theme.diff_removed_emphasis(), 0.45),
            ] {
                let tinted = worst_contrast(&colors, background_of(tint));
                assert!(
                    tinted >= plain * floor,
                    "{name}: {tinted:.2} on the tint against {plain:.2} on the base"
                );
            }
        }
    }

    const DARK_TERMINAL: Color = Color::Rgb(30, 30, 46);
    const LIGHT_TERMINAL: Color = Color::Rgb(239, 241, 245);

    fn skin_on(name: &str, terminal: Option<Color>, background: bool) -> Theme {
        Theme::resolve_for_mode(
            &SkinConfig {
                name: Some(name.into()),
                colors: HashMap::new(),
                background,
            },
            ColorMode::Always,
            false,
            terminal.map(|background| TerminalColors {
                mode: ThemeMode::Dark,
                background: Some(background),
            }),
        )
        .unwrap()
    }

    #[test]
    fn tints_blend_into_the_terminal_background_not_the_skin_base() {
        let theme = skin_on("solarized-light", Some(DARK_TERMINAL), false);
        let expected = blend(theme.palette.green(), DARK_TERMINAL, DIFF_ROW_TINT);
        assert_eq!(background_of(theme.diff_added_row()), expected);
        assert!(luminance(expected) < 0.2, "a dark row on a dark terminal");
        let expected = blend(theme.palette.red(), DARK_TERMINAL, DIFF_EMPHASIS_TINT);
        assert_eq!(background_of(theme.diff_removed_emphasis()), expected);
    }

    #[test]
    fn a_dark_skin_on_a_light_terminal_gets_light_tints() {
        let theme = skin_on("dracula", Some(LIGHT_TERMINAL), false);
        assert!(luminance(background_of(theme.diff_added_row())) > 0.6);
    }

    #[test]
    fn a_painted_skin_background_is_the_base_whatever_the_terminal_says() {
        let theme = skin_on("solarized-light", Some(DARK_TERMINAL), true);
        let expected = blend(theme.palette.green(), theme.palette.base(), DIFF_ROW_TINT);
        assert_eq!(background_of(theme.diff_added_row()), expected);
    }

    #[test]
    fn without_a_terminal_answer_tints_follow_the_skin_base() {
        let unknown = skin_on("solarized-light", None, false);
        let mode_only = Theme::resolve_for_mode(
            &SkinConfig {
                name: Some("solarized-light".into()),
                colors: HashMap::new(),
                background: false,
            },
            ColorMode::Always,
            false,
            Some(ThemeMode::Dark.into()),
        )
        .unwrap();
        let expected = blend(
            unknown.palette.green(),
            unknown.palette.base(),
            DIFF_ROW_TINT,
        );
        assert_eq!(background_of(unknown.diff_added_row()), expected);
        assert_eq!(background_of(mode_only.diff_added_row()), expected);
    }

    /// A skin does not have to match its terminal. The strict per-skin guard above covers a
    /// skin on its own base; here a tint may cost more of a very high contrast as long as the
    /// text stays at 3:1, the usual minimum for large text.
    #[test]
    fn tints_keep_the_syntax_colors_readable_whatever_the_terminal_background() {
        let terminals = [
            Color::Rgb(0, 0, 0),
            DARK_TERMINAL,
            LIGHT_TERMINAL,
            Color::Rgb(255, 255, 255),
        ];
        for name in BUILTIN_NAMES {
            for terminal in terminals {
                let theme = skin_on(name, Some(terminal), false);
                let colors = syntax_colors(&theme);
                let plain = worst_contrast(&colors, terminal);
                for (tint, floor) in [
                    (theme.diff_added_row(), 0.65),
                    (theme.diff_removed_row(), 0.65),
                    (theme.diff_added_emphasis(), 0.45),
                    (theme.diff_removed_emphasis(), 0.45),
                ] {
                    let tinted = worst_contrast(&colors, background_of(tint));
                    let required = (plain * floor).min(3.0);
                    assert!(
                        tinted >= required,
                        "{name} on {terminal:?}: {tinted:.2} on the tint, needs {required:.2} (plain {plain:.2})"
                    );
                }
            }
        }
    }
}
