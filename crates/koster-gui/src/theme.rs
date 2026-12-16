use std::f32::consts::FRAC_PI_4;

use iced::gradient;
use iced::theme::Palette;
use iced::widget::overlay::menu;
use iced::widget::{
    button, container, markdown, pick_list, progress_bar, rule, slider, text_input,
};
use iced::{Background, Border, Color, Font, Gradient, Padding, Shadow, Theme, Vector, color};

// ---------------------------------------------------------------------------
// Typography Hierarchy (real bold / semibold / medium weights across all views)
// ---------------------------------------------------------------------------

pub const FONT_REGULAR: Font = Font::DEFAULT;
pub const FONT_MEDIUM: Font = Font {
    weight: iced::font::Weight::Medium,
    ..Font::DEFAULT
};
pub const FONT_SEMIBOLD: Font = Font {
    weight: iced::font::Weight::Semibold,
    ..Font::DEFAULT
};
pub const FONT_BOLD: Font = Font {
    weight: iced::font::Weight::Bold,
    ..Font::DEFAULT
};

// ---------------------------------------------------------------------------
// Obsidian-Graphite Gaming Surface Hierarchy (Pechka + Modrinth App inspired)
// ---------------------------------------------------------------------------

/// Deep obsidian canvas (`#0E1015`).
pub const BG_BASE: Color = color!(0x0E1015);
/// Left navigation rail (`#13161D`).
pub const BG_SIDEBAR: Color = color!(0x13161D);
/// Primary card surface (`#181C24`).
pub const BG_SURFACE: Color = color!(0x181C24);
/// Elevated card / modal / active pill (`#202531`).
pub const BG_ELEVATED: Color = color!(0x202531);
/// Interactive hover surface (`#282E3D`).
pub const BG_HOVER: Color = color!(0x282E3D);
/// Recessed input / segmented track (`#11141B`).
pub const BG_INPUT: Color = color!(0x11141B);
/// Deep terminal output surface (`#090B0F`).
pub const BG_CONSOLE: Color = color!(0x090B0F);

// Ultra-subtle cool-neutral hairlines
pub const BORDER_SUBTLE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.06,
};
pub const BORDER_MEDIUM: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.12,
};
pub const BORDER_STRONG: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.20,
};

// Crisp High-Contrast Typography Colors
/// Crisp primary text (`#F3F4F6`).
pub const TEXT_PRIMARY: Color = color!(0xF3F4F6);
/// Secondary readable gray (`#B4BCC8`).
pub const TEXT_SECONDARY: Color = color!(0xB4BCC8);
/// Muted metadata / placeholder (`#768092`).
pub const TEXT_MUTED: Color = color!(0x768092);
/// Dark ink on bright campfire orange buttons (`#140C05`).
pub const TEXT_ON_ACCENT: Color = color!(0x140C05);
/// Bold deep forest ink on vibrant emerald Play button (`#062412`).
pub const TEXT_ON_PLAY: Color = color!(0x062412);

// Brand & Semantic Gaming Accents
/// Signature campfire orange (`#F97316`).
pub const ACCENT: Color = color!(0xF97316);
/// Bright hover amber-orange (`#FB923C`).
pub const ACCENT_HOVER: Color = color!(0xFB923C);
/// Pressed deep ember (`#EA580C`).
pub const ACCENT_PRESSED: Color = color!(0xEA580C);
/// Soft translucent orange pill fill.
pub const ACCENT_SOFT: Color = Color {
    r: 0.976,
    g: 0.451,
    b: 0.086,
    a: 0.15,
};

/// Emerald Play gradient start (`#1BD96A`).
pub const PLAY_START: Color = color!(0x1BD96A);
/// Emerald Play gradient end (`#16A34A`).
pub const PLAY_END: Color = color!(0x16A34A);
/// Emerald Play hover start (`#22E574`).
pub const PLAY_HOVER_START: Color = color!(0x22E574);

/// Success emerald (`#1BD96A`).
pub const SUCCESS: Color = color!(0x1BD96A);
pub const SUCCESS_SOFT: Color = Color {
    r: 0.106,
    g: 0.851,
    b: 0.416,
    a: 0.14,
};

/// Error crimson (`#EF4444`).
pub const ERROR: Color = color!(0xEF4444);
pub const ERROR_SOFT: Color = Color {
    r: 0.937,
    g: 0.267,
    b: 0.267,
    a: 0.16,
};
/// Soft red for stderr console lines (`#F87171`).
pub const LOG_ERROR: Color = color!(0xF87171);

/// Sky info blue (`#38BDF8`) — NeoForge / client-side badges.
pub const INFO: Color = color!(0x38BDF8);
pub const INFO_SOFT: Color = Color {
    r: 0.220,
    g: 0.741,
    b: 0.973,
    a: 0.15,
};

/// Vibrant purple (`#A855F7`) — Fabric / optimizer badges.
pub const PURPLE: Color = color!(0xA855F7);
pub const PURPLE_SOFT: Color = Color {
    r: 0.659,
    g: 0.333,
    b: 0.969,
    a: 0.15,
};

/// Modal dimmed backdrop.
pub const MODAL_BACKDROP: Color = Color {
    r: 0.02,
    g: 0.025,
    b: 0.04,
    a: 0.80,
};

/// Builds the custom "Koster" obsidian-graphite iced theme.
pub fn koster_theme() -> Theme {
    Theme::custom(
        "Koster",
        Palette {
            background: BG_BASE,
            text: TEXT_PRIMARY,
            primary: ACCENT,
            success: SUCCESS,
            warning: color!(0xF59E0B),
            danger: ERROR,
        },
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerTone {
    Info,
    Success,
    Error,
}

fn blend_color(base: Color, tint: Color, alpha: f32) -> Color {
    Color {
        r: base.r * (1.0 - alpha) + tint.r * alpha,
        g: base.g * (1.0 - alpha) + tint.g * alpha,
        b: base.b * (1.0 - alpha) + tint.b * alpha,
        a: 1.0,
    }
}

// ---------------------------------------------------------------------------
// Containers & Surfaces
// ---------------------------------------------------------------------------

pub fn sidebar_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_SIDEBAR)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 0.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

/// Glowing rounded container backing the pixel-art Minecraft campfire in the sidebar.
pub fn campfire_badge(_theme: &Theme) -> container::Style {
    let grad = gradient::Linear::new(FRAC_PI_4 * 3.0)
        .add_stop(0.0, Color::from_rgb(0.18, 0.12, 0.10))
        .add_stop(1.0, BG_ELEVATED);
    container::Style {
        background: Some(Background::Gradient(Gradient::Linear(grad))),
        border: Border {
            color: Color { a: 0.34, ..ACCENT },
            width: 1.0,
            radius: 11.0.into(),
        },
        shadow: Shadow {
            color: Color { a: 0.22, ..ACCENT },
            offset: Vector::new(0.0, 2.0),
            blur_radius: 12.0,
        },
        ..Default::default()
    }
}

pub fn surface_card(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_SURFACE)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 14.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn elevated_card(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_ELEVATED)),
        border: Border {
            color: BORDER_MEDIUM,
            width: 1.0,
            radius: 14.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.42),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 26.0,
        },
        ..Default::default()
    }
}

/// Pechka/Modrinth-inspired diagonal gradient hero banner for an open instance.
pub fn hero_card(tint: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| {
        let top_left = blend_color(BG_ELEVATED, tint, 0.16);
        let mid = blend_color(BG_SURFACE, ACCENT, 0.05);
        let grad = gradient::Linear::new(FRAC_PI_4 * 3.0)
            .add_stop(0.0, top_left)
            .add_stop(0.45, mid)
            .add_stop(1.0, BG_SURFACE);

        container::Style {
            background: Some(Background::Gradient(Gradient::Linear(grad))),
            border: Border {
                color: BORDER_MEDIUM,
                width: 1.0,
                radius: 16.0.into(),
            },
            text_color: Some(TEXT_PRIMARY),
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.32),
                offset: Vector::new(0.0, 6.0),
                blur_radius: 22.0,
            },
            ..Default::default()
        }
    }
}

/// Green confirmation panel shown when an instance is already up-to-date optimized.
pub fn optimized_status_card(_theme: &Theme) -> container::Style {
    let grad = gradient::Linear::new(FRAC_PI_4 * 3.0)
        .add_stop(0.0, blend_color(BG_SURFACE, SUCCESS, 0.12))
        .add_stop(1.0, BG_SURFACE);

    container::Style {
        background: Some(Background::Gradient(Gradient::Linear(grad))),
        border: Border {
            color: Color { a: 0.30, ..SUCCESS },
            width: 1.0,
            radius: 14.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

/// Softly tinted square loader badge tile (`48x48` on cards, `60x60` in hero).
pub fn loader_tile(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(Color { a: 0.14, ..accent })),
        border: Border {
            color: Color { a: 0.28, ..accent },
            width: 1.0,
            radius: 12.0.into(),
        },
        text_color: Some(accent),
        ..Default::default()
    }
}

pub fn subtle_panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_INPUT)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 10.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn modal_backdrop(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(MODAL_BACKDROP)),
        ..Default::default()
    }
}

pub fn console_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_CONSOLE)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 14.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn gallery_frame(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_CONSOLE)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 14.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn icon_tile_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_ELEVATED)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 12.0.into(),
        },
        text_color: Some(ACCENT),
        ..Default::default()
    }
}

pub fn nav_accent_indicator(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ACCENT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn avatar_circle(bg: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        text_color: Some(TEXT_ON_ACCENT),
        ..Default::default()
    }
}

pub fn segmented_track(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_INPUT)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// Borderless Translucent Pill Badges (radius: 999.0)
// ---------------------------------------------------------------------------

pub fn pill_accent(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ACCENT_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        text_color: Some(ACCENT),
        ..Default::default()
    }
}

pub fn pill_success(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SUCCESS_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        text_color: Some(SUCCESS),
        ..Default::default()
    }
}

pub fn pill_error(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ERROR_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        text_color: Some(ERROR),
        ..Default::default()
    }
}

pub fn pill_info(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(INFO_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        text_color: Some(INFO),
        ..Default::default()
    }
}

pub fn pill_purple(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PURPLE_SOFT)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        text_color: Some(PURPLE),
        ..Default::default()
    }
}

pub fn pill_muted(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_ELEVATED)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        text_color: Some(TEXT_SECONDARY),
        ..Default::default()
    }
}

pub fn banner_container(tone: BannerTone) -> impl Fn(&Theme) -> container::Style {
    move |_theme| {
        let (bg, border) = match tone {
            BannerTone::Info => (ACCENT_SOFT, Color { a: 0.38, ..ACCENT }),
            BannerTone::Success => (SUCCESS_SOFT, Color { a: 0.36, ..SUCCESS }),
            BannerTone::Error => (ERROR_SOFT, Color { a: 0.42, ..ERROR }),
        };
        container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: border,
                width: 1.0,
                radius: 12.0.into(),
            },
            text_color: Some(TEXT_PRIMARY),
            ..Default::default()
        }
    }
}

pub fn conflict_box(is_error: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| {
        let (bg, border) = if is_error {
            (ERROR_SOFT, Color { a: 0.42, ..ERROR })
        } else {
            (ACCENT_SOFT, Color { a: 0.38, ..ACCENT })
        };
        container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: border,
                width: 1.0,
                radius: 12.0.into(),
            },
            text_color: Some(TEXT_PRIMARY),
            ..Default::default()
        }
    }
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

/// Signature emerald-green gradient Play button with soft neon shadow (`#1BD96A -> #16A34A`).
pub fn play_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (background, text_color, shadow) = match status {
        button::Status::Active => {
            let grad = gradient::Linear::new(FRAC_PI_4 * 3.0)
                .add_stop(0.0, PLAY_START)
                .add_stop(1.0, PLAY_END);
            (
                Background::Gradient(Gradient::Linear(grad)),
                TEXT_ON_PLAY,
                Shadow {
                    color: Color::from_rgba(0.106, 0.851, 0.416, 0.25),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 16.0,
                },
            )
        }
        button::Status::Hovered => {
            let grad = gradient::Linear::new(FRAC_PI_4 * 3.0)
                .add_stop(0.0, PLAY_HOVER_START)
                .add_stop(1.0, PLAY_END);
            (
                Background::Gradient(Gradient::Linear(grad)),
                TEXT_ON_PLAY,
                Shadow {
                    color: Color::from_rgba(0.133, 0.898, 0.455, 0.36),
                    offset: Vector::new(0.0, 5.0),
                    blur_radius: 20.0,
                },
            )
        }
        button::Status::Pressed => {
            let grad = gradient::Linear::new(FRAC_PI_4 * 3.0)
                .add_stop(0.0, PLAY_END)
                .add_stop(1.0, color!(0x15803D));
            (
                Background::Gradient(Gradient::Linear(grad)),
                TEXT_ON_PLAY,
                Shadow::default(),
            )
        }
        button::Status::Disabled => (Background::Color(BG_ELEVATED), TEXT_MUTED, Shadow::default()),
    };

    button::Style {
        background: Some(background),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow,
        snap: true,
    }
}

pub fn nav_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (background, text_color) = if active {
            (Some(Background::Color(ACCENT_SOFT)), TEXT_PRIMARY)
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (Some(Background::Color(BG_SURFACE)), TEXT_PRIMARY)
                }
                _ => (None, TEXT_SECONDARY),
            }
        };

        button::Style {
            background,
            text_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 10.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn primary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (background, text_color, shadow) = match status {
        button::Status::Active => (
            Background::Gradient(Gradient::Linear(
                gradient::Linear::new(FRAC_PI_4 * 3.0)
                    .add_stop(0.0, color!(0xF97316))
                    .add_stop(1.0, color!(0xEA580C)),
            )),
            TEXT_PRIMARY,
            Shadow {
                color: Color { a: 0.22, ..ACCENT },
                offset: Vector::new(0.0, 3.0),
                blur_radius: 12.0,
            },
        ),
        button::Status::Hovered => (
            Background::Gradient(Gradient::Linear(
                gradient::Linear::new(FRAC_PI_4 * 3.0)
                    .add_stop(0.0, ACCENT_HOVER)
                    .add_stop(1.0, ACCENT),
            )),
            TEXT_PRIMARY,
            Shadow {
                color: Color { a: 0.30, ..ACCENT },
                offset: Vector::new(0.0, 4.0),
                blur_radius: 16.0,
            },
        ),
        button::Status::Pressed => (
            Background::Color(ACCENT_PRESSED),
            TEXT_PRIMARY,
            Shadow::default(),
        ),
        button::Status::Disabled => (Background::Color(BG_ELEVATED), TEXT_MUTED, Shadow::default()),
    };

    button::Style {
        background: Some(background),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow,
        snap: true,
    }
}

pub fn secondary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, border, text) = match status {
        button::Status::Active => (BG_ELEVATED, BORDER_SUBTLE, TEXT_PRIMARY),
        button::Status::Hovered => (BG_HOVER, BORDER_MEDIUM, TEXT_PRIMARY),
        button::Status::Pressed => (BG_SURFACE, BORDER_SUBTLE, TEXT_PRIMARY),
        button::Status::Disabled => (BG_SURFACE, BORDER_SUBTLE, TEXT_MUTED),
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color: text,
        border: Border {
            color: border,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn danger_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, text) = match status {
        button::Status::Active => (ERROR_SOFT, ERROR),
        button::Status::Hovered => (ERROR, TEXT_PRIMARY),
        button::Status::Pressed => (color!(0xDC2626), TEXT_PRIMARY),
        button::Status::Disabled => (BG_SURFACE, TEXT_MUTED),
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color: text,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn ghost_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, text) = match status {
        button::Status::Hovered | button::Status::Pressed => {
            (Some(Background::Color(BG_HOVER)), TEXT_PRIMARY)
        }
        _ => (None, TEXT_SECONDARY),
    };

    button::Style {
        background: bg,
        text_color: text,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn segmented_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (bg, text) = if active {
            (Some(Background::Color(BG_ELEVATED)), TEXT_PRIMARY)
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (Some(Background::Color(BG_SURFACE)), TEXT_PRIMARY)
                }
                _ => (None, TEXT_MUTED),
            }
        };

        button::Style {
            background: bg,
            text_color: text,
            border: Border {
                color: if active {
                    BORDER_SUBTLE
                } else {
                    Color::TRANSPARENT
                },
                width: if active { 1.0 } else { 0.0 },
                radius: 8.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn chip_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (bg, text) = if selected {
            (ACCENT_SOFT, ACCENT)
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => (BG_HOVER, TEXT_PRIMARY),
                _ => (BG_SURFACE, TEXT_SECONDARY),
            }
        };

        button::Style {
            background: Some(Background::Color(bg)),
            text_color: text,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn catalog_card_body_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => Some(Background::Color(BG_ELEVATED)),
        _ => None,
    };

    button::Style {
        background: bg,
        text_color: TEXT_PRIMARY,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 11.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn dep_link_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, text) = match status {
        button::Status::Hovered | button::Status::Pressed => (ACCENT_SOFT, ACCENT),
        _ => (BG_ELEVATED, TEXT_SECONDARY),
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color: text,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

// ---------------------------------------------------------------------------
// Inputs, Pick Lists, Sliders, Progress, Dividers, Markdown
// ---------------------------------------------------------------------------

pub fn input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => ACCENT,
        text_input::Status::Hovered => BORDER_STRONG,
        text_input::Status::Active | text_input::Status::Disabled => BORDER_SUBTLE,
    };

    text_input::Style {
        background: Background::Color(BG_INPUT),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 10.0.into(),
        },
        icon: TEXT_MUTED,
        placeholder: TEXT_MUTED,
        value: TEXT_PRIMARY,
        selection: ACCENT_SOFT,
    }
}

pub fn slider_style(_theme: &Theme, status: slider::Status) -> slider::Style {
    let handle_bg = match status {
        slider::Status::Dragged => ACCENT_PRESSED,
        slider::Status::Hovered => ACCENT_HOVER,
        slider::Status::Active => ACCENT,
    };

    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                Background::Color(ACCENT),
                Background::Color(BG_HOVER),
            ),
            width: 5.0,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 8.0 },
            background: Background::Color(handle_bg),
            border_width: 2.0,
            border_color: BG_SURFACE,
        },
    }
}

pub fn divider_style(_theme: &Theme) -> rule::Style {
    rule::Style {
        color: BORDER_SUBTLE,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn progress_bar_style(_theme: &Theme) -> progress_bar::Style {
    progress_bar::Style {
        background: Background::Color(BG_INPUT),
        bar: Background::Color(ACCENT),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
    }
}

pub fn pick_list_style(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let border_color = match status {
        pick_list::Status::Opened { .. } => ACCENT,
        pick_list::Status::Hovered => BORDER_STRONG,
        pick_list::Status::Active => BORDER_SUBTLE,
    };

    pick_list::Style {
        text_color: TEXT_PRIMARY,
        placeholder_color: TEXT_MUTED,
        handle_color: TEXT_MUTED,
        background: Background::Color(BG_INPUT),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 10.0.into(),
        },
    }
}

pub fn menu_style(_theme: &Theme) -> menu::Style {
    menu::Style {
        background: Background::Color(BG_ELEVATED),
        border: Border {
            color: BORDER_MEDIUM,
            width: 1.0,
            radius: 10.0.into(),
        },
        text_color: TEXT_PRIMARY,
        selected_text_color: ACCENT,
        selected_background: Background::Color(ACCENT_SOFT),
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.50),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 20.0,
        },
    }
}

pub fn markdown_style() -> markdown::Style {
    markdown::Style {
        font: FONT_REGULAR,
        inline_code_highlight: markdown::Highlight {
            background: Background::Color(BG_ELEVATED),
            border: Border {
                color: BORDER_SUBTLE,
                width: 1.0,
                radius: 5.0.into(),
            },
        },
        inline_code_padding: Padding {
            top: 1.0,
            right: 5.0,
            bottom: 1.0,
            left: 5.0,
        },
        inline_code_color: ACCENT,
        inline_code_font: Font::MONOSPACE,
        code_block_font: Font::MONOSPACE,
        link_color: ACCENT,
    }
}
