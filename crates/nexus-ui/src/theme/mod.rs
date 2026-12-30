use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Pixels, Window, WindowAppearance, px, rgb};
use nexus_core::ThemePreference;
use std::time::Duration;

fn color(value: u32) -> Hsla {
    rgb(value).into()
}

/// Semantic NEXUS colors. Screens consume these tokens instead of defining
/// one-off colors; GPUI Kit components receive the same semantic values.
#[derive(Clone, Copy, Debug)]
pub struct NexusPalette {
    pub background: Hsla,
    pub surface: Hsla,
    pub surface_muted: Hsla,
    pub sidebar: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
    pub border: Hsla,
    /// High-contrast boundary for selected rows, table rules and other
    /// meaningful graphical controls. Decorative borders use `border`.
    pub border_strong: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub error: Hsla,
    pub overlay: Hsla,
}

/// Return a panel color that can reveal the native window backdrop.
///
/// GPUI Kit 1.1 exposes blurred macOS and Mica Windows window backgrounds,
/// but not a separate Liquid Glass enum variant. The translucent panel is
/// the portable visual treatment; Linux keeps an opaque surface.
pub fn material_panel(color: Hsla) -> Hsla {
    #[cfg(target_os = "macos")]
    {
        color.alpha(0.82)
    }
    #[cfg(target_os = "windows")]
    {
        color.alpha(0.94)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        color
    }
}

impl NexusPalette {
    pub fn dark() -> Self {
        Self {
            background: color(0x0B1020),
            surface: color(0x121A2B),
            surface_muted: color(0x1B2538),
            sidebar: color(0x0E1626),
            text: color(0xF4F7FB),
            text_muted: color(0xA5B1C5),
            accent: color(0x7C9CFF),
            accent_foreground: color(0x09111F),
            border: color(0x2A3850),
            border_strong: color(0x6B7F9E),
            success: color(0x65D6A6),
            warning: color(0xF2C66D),
            error: color(0xFF8D98),
            overlay: color(0x05090F),
        }
    }

    pub fn light() -> Self {
        Self {
            background: color(0xF7F9FC),
            surface: color(0xFFFFFF),
            surface_muted: color(0xEEF2F7),
            sidebar: color(0xF0F4F9),
            text: color(0x172033),
            text_muted: color(0x536178),
            accent: color(0x3457D5),
            accent_foreground: color(0xFFFFFF),
            border: color(0xD7E0EB),
            border_strong: color(0x66758A),
            success: color(0x147A52),
            warning: color(0x875800),
            error: color(0xB4232F),
            overlay: color(0xDCE3ED),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NexusTypography {
    pub display: Pixels,
    pub title: Pixels,
    pub body: Pixels,
    pub small: Pixels,
    pub caption: Pixels,
}

#[derive(Clone, Copy, Debug)]
pub struct NexusSpacing {
    pub xs: Pixels,
    pub sm: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
}

#[derive(Clone, Copy, Debug)]
pub struct NexusRadii {
    pub sm: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
}

/// Centralized non-color design tokens, including restrained motion timings.
#[derive(Clone, Copy, Debug)]
pub struct NexusTokens {
    pub palette: NexusPalette,
    pub typography: NexusTypography,
    pub spacing: NexusSpacing,
    pub radii: NexusRadii,
    pub icon_size: Pixels,
    pub animation_fast: Duration,
    pub animation_normal: Duration,
}

impl NexusTokens {
    pub fn for_mode(dark: bool) -> Self {
        Self {
            palette: if dark {
                NexusPalette::dark()
            } else {
                NexusPalette::light()
            },
            typography: NexusTypography {
                display: px(28.),
                title: px(20.),
                body: px(14.),
                small: px(12.),
                caption: px(11.),
            },
            spacing: NexusSpacing {
                xs: px(4.),
                sm: px(8.),
                md: px(12.),
                lg: px(20.),
            },
            radii: NexusRadii {
                sm: px(4.),
                md: px(7.),
                lg: px(10.),
            },
            icon_size: px(16.),
            animation_fast: Duration::from_millis(120),
            animation_normal: Duration::from_millis(220),
        }
    }
}

/// Apply a preference immediately and persist it separately through the UI
/// command bridge. `system_is_dark` is supplied by the active native window.
pub fn apply_theme(
    preference: ThemePreference,
    system_is_dark: bool,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    let resolved = preference.resolve(system_is_dark);
    let mode = if resolved == ThemePreference::Dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, window, cx);
    let tokens = NexusTokens::for_mode(resolved == ThemePreference::Dark);
    let palette = tokens.palette;
    Theme::update(cx, |theme| {
        theme.background = palette.background;
        theme.foreground = palette.text;
        theme.muted = palette.surface_muted;
        theme.muted_foreground = palette.text_muted;
        theme.primary = palette.accent;
        theme.primary_foreground = palette.accent_foreground;
        theme.secondary = palette.surface_muted;
        theme.secondary_foreground = palette.text;
        theme.border = palette.border;
        theme.input = palette.border_strong;
        theme.ring = palette.accent;
        theme.sidebar = palette.sidebar;
        theme.sidebar_foreground = palette.text;
        theme.sidebar_primary = palette.accent;
        theme.sidebar_primary_foreground = palette.accent_foreground;
        theme.success = palette.success;
        theme.warning = palette.warning;
        theme.danger = palette.error;
        theme.overlay = palette.overlay;
        theme.radius = tokens.radii.md;
        theme.radius_lg = tokens.radii.lg;
        theme.font_size = tokens.typography.body;
    });
}

pub fn system_appearance_is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Hsla) -> f32 {
        fn channel(value: f32) -> f32 {
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        let color = color.to_rgb();
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    fn contrast(first: Hsla, second: Hsla) -> f32 {
        let (lighter, darker) = if luminance(first) >= luminance(second) {
            (luminance(first), luminance(second))
        } else {
            (luminance(second), luminance(first))
        };
        (lighter + 0.05) / (darker + 0.05)
    }

    #[test]
    fn semantic_text_colors_meet_readable_contrast() {
        for palette in [NexusPalette::dark(), NexusPalette::light()] {
            for background in [palette.background, palette.surface, palette.surface_muted] {
                for foreground in [
                    palette.text,
                    palette.text_muted,
                    palette.accent,
                    palette.success,
                    palette.warning,
                    palette.error,
                ] {
                    assert!(
                        contrast(foreground, background) >= 4.5,
                        "insufficient contrast: {foreground:?} on {background:?}"
                    );
                }
            }
            assert!(contrast(palette.accent, palette.accent_foreground) >= 4.5);
        }
    }

    #[test]
    fn both_palettes_have_distinct_semantic_surfaces() {
        let dark = NexusPalette::dark();
        let light = NexusPalette::light();
        assert_ne!(dark.background, light.background);
        assert_ne!(dark.text, light.text);
        assert_ne!(dark.accent, light.accent);
    }

    #[test]
    fn tokens_have_consistent_spacing_and_motion() {
        let tokens = NexusTokens::for_mode(true);
        assert!(tokens.spacing.xs < tokens.spacing.sm);
        assert!(tokens.spacing.sm < tokens.spacing.md);
        assert!(tokens.spacing.md < tokens.spacing.lg);
        assert!(tokens.animation_fast < tokens.animation_normal);
    }
}
