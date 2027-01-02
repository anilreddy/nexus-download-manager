use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Pixels, Window, WindowAppearance, px, rgb};
use nexus_core::ThemePreference;
use std::time::Duration;

fn color(value: u32) -> Hsla {
    rgb(value).into()
}

/// Semantic BloodFlow colors. Screens consume these tokens instead of defining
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
            background: color(0x101014),
            surface: color(0x19191F),
            surface_muted: color(0x222229),
            sidebar: color(0x101014),
            text: color(0xF5F5F7),
            text_muted: color(0xA3A3B0),
            accent: color(0xF04452),
            accent_foreground: color(0x101014),
            border: color(0x2C2C35),
            border_strong: color(0x3E3E4A),
            success: color(0x3DD69A),
            warning: color(0xF5B44C),
            error: color(0xFF8B93),
            overlay: color(0x050507),
        }
    }

    pub fn light() -> Self {
        Self {
            background: color(0xF8F8FA),
            surface: color(0xFFFFFF),
            surface_muted: color(0xF4F4F8),
            sidebar: color(0xF4F4F8),
            text: color(0x19191F),
            text_muted: color(0x5C5C68),
            accent: color(0xD92D3E),
            accent_foreground: color(0xFFFFFF),
            border: color(0xE6E6EE),
            border_strong: color(0xD3D3DE),
            success: color(0x137448),
            warning: color(0x9C5C13),
            error: color(0xA80E28),
            overlay: color(0xE6E6EE),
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
        }
    }

    /// `accent` is a fill, an icon and an emphasis rule in the Blood palette, so it is held to the
    /// 3:1 mark floor against every surface it is drawn on; the only text it carries is the label,
    /// which keeps the 4.5:1 floor. The two measurements it is *not* asked to meet are the ones it
    /// cannot: a red bright enough to read as text on a near-black surface is not a red dark enough
    /// to sit on a white one.
    #[test]
    fn the_accent_is_a_fill_and_the_label_on_it_stays_readable() {
        for palette in [NexusPalette::dark(), NexusPalette::light()] {
            for background in [palette.background, palette.surface, palette.surface_muted] {
                assert!(
                    contrast(palette.accent, background) >= 3.0,
                    "accent mark too faint: {background:?}"
                );
            }
            assert!(
                contrast(palette.accent_foreground, palette.accent) >= 4.5,
                "accent label unreadable on {:?}",
                palette.accent
            );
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
