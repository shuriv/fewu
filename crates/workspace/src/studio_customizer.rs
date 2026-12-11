//! Live 1-click customization studio (`fewu Studio`) for themes, accent colors,
//! UI density, editor font size, activity bar side, and LSP governor.

use fs::Fs;
use gpui::{
    App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, Hsla, IntoElement,
    ParentElement, Render, Styled, Window, div, rgb,
};
use i18n::t;
use project::project_settings::ProjectSettings;
use settings::{
    ActivityBarPosition, FontSize, LspActivationMode, PlayerColorContent, Settings as _,
    ThemeAppearanceMode, ThemeColor, ThemeStyleContent, UiDensity, update_settings_file,
};
use theme::{ActiveTheme, Appearance, SystemAppearance};
use theme_settings::ThemeSettings;
use ui::{
    Button, ButtonStyle, Color, Divider, DividerColor, Icon, IconName, IconSize, Label, LabelSize,
    TintColor, Tooltip, prelude::*,
};

use crate::workspace_settings::ActivityBarSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccentPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub dark_hex: &'static str,
    pub light_hex: &'static str,
    pub selection_dark_hex: &'static str,
    pub selection_light_hex: &'static str,
    pub preview_rgb: u32,
}

pub const ACCENT_PRESETS: [AccentPreset; 6] = [
    AccentPreset {
        id: "lime",
        label: "Acid Lime",
        dark_hex: "#C1E96D",
        light_hex: "#52780E",
        selection_dark_hex: "#C1E96D33",
        selection_light_hex: "#52780E28",
        preview_rgb: 0xC1E96D,
    },
    AccentPreset {
        id: "cyan",
        label: "Electric Cyan",
        dark_hex: "#5CE1E6",
        light_hex: "#087F8C",
        selection_dark_hex: "#5CE1E633",
        selection_light_hex: "#087F8C28",
        preview_rgb: 0x5CE1E6,
    },
    AccentPreset {
        id: "ember",
        label: "Ember Orange",
        dark_hex: "#FF7A45",
        light_hex: "#C84B14",
        selection_dark_hex: "#FF7A4533",
        selection_light_hex: "#C84B1428",
        preview_rgb: 0xFF7A45,
    },
    AccentPreset {
        id: "violet",
        label: "Ultraviolet",
        dark_hex: "#B983FF",
        light_hex: "#6D28D9",
        selection_dark_hex: "#B983FF33",
        selection_light_hex: "#6D28D928",
        preview_rgb: 0xB983FF,
    },
    AccentPreset {
        id: "rose",
        label: "Rose Coral",
        dark_hex: "#FF6B8B",
        light_hex: "#BE185D",
        selection_dark_hex: "#FF6B8B33",
        selection_light_hex: "#BE185D28",
        preview_rgb: 0xFF6B8B,
    },
    AccentPreset {
        id: "gold",
        label: "Solar Gold",
        dark_hex: "#F5C451",
        light_hex: "#A16207",
        selection_dark_hex: "#F5C45133",
        selection_light_hex: "#A1620728",
        preview_rgb: 0xF5C451,
    },
];

pub const FEWU_THEMES: [(&str, &str, ThemeAppearanceMode, u32, u32); 3] = [
    ("Fewu Dark", "Dark", ThemeAppearanceMode::Dark, 0x131413, 0xF6F3EC),
    ("Fewu Ink", "Ink", ThemeAppearanceMode::Dark, 0x0B0C0C, 0xE8E5DC),
    ("Fewu Light", "Light", ThemeAppearanceMode::Light, 0xF6F3EC, 0x191A18),
];

pub fn current_accent_preset_id(cx: &App) -> Option<&'static str> {
    let overrides = ThemeSettings::get_global(cx)
        .experimental_theme_overrides
        .as_ref()?;
    let active_hex = overrides.colors.text_accent.as_deref()?;
    ACCENT_PRESETS
        .iter()
        .find(|preset| {
            preset.dark_hex.eq_ignore_ascii_case(active_hex)
                || preset.light_hex.eq_ignore_ascii_case(active_hex)
        })
        .map(|preset| preset.id)
}

fn build_accent_override(preset: AccentPreset, is_dark: bool) -> ThemeStyleContent {
    let hex = if is_dark {
        preset.dark_hex
    } else {
        preset.light_hex
    };
    let selection = if is_dark {
        preset.selection_dark_hex
    } else {
        preset.selection_light_hex
    };
    let mut style = ThemeStyleContent::default();
    style.colors.text_accent = Some(ThemeColor::from(hex));
    style.colors.icon_accent = Some(ThemeColor::from(hex));
    style.colors.border_focused = Some(ThemeColor::from(hex));
    style.colors.border_selected = Some(ThemeColor::from(hex));
    style.players = vec![PlayerColorContent {
        cursor: Some(ThemeColor::from(hex)),
        background: Some(ThemeColor::from(hex)),
        selection: Some(ThemeColor::from(selection)),
    }];
    style
}

pub fn apply_accent_preset(preset: Option<AccentPreset>, cx: &mut App) {
    let is_dark = cx.theme().appearance() == Appearance::Dark;
    let fs = <dyn Fs>::global(cx);
    update_settings_file(fs, cx, move |settings, _| {
        settings.theme.experimental_theme_overrides =
            preset.map(|preset| build_accent_override(preset, is_dark));
    });
}

pub fn apply_fewu_theme(theme_name: &'static str, mode: ThemeAppearanceMode, cx: &mut App) {
    let active_preset = current_accent_preset_id(cx)
        .and_then(|id| ACCENT_PRESETS.iter().copied().find(|p| p.id == id));
    let target_dark = mode != ThemeAppearanceMode::Light;
    let target_appearance = if target_dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let system_appearance = *SystemAppearance::global(cx);
    let fs = <dyn Fs>::global(cx);
    update_settings_file(fs, cx, move |settings, _| {
        theme_settings::set_mode(settings, mode);
        theme_settings::set_theme(settings, theme_name, target_appearance, system_appearance);
        if let Some(preset) = active_preset {
            settings.theme.experimental_theme_overrides =
                Some(build_accent_override(preset, target_dark));
        }
    });
}

pub fn apply_ui_density(density: UiDensity, cx: &mut App) {
    let fs = <dyn Fs>::global(cx);
    update_settings_file(fs, cx, move |settings, _| {
        settings.theme.ui_density = Some(density);
    });
}

pub fn adjust_buffer_font_size(delta: f32, cx: &mut App) {
    let current = f32::from(ThemeSettings::get_global(cx).buffer_font_size(cx));
    let next = (current + delta).round().clamp(11.0, 22.0);
    let fs = <dyn Fs>::global(cx);
    update_settings_file(fs, cx, move |settings, _| {
        settings.theme.buffer_font_size = Some(FontSize(next));
    });
}

pub fn apply_activity_bar_position(position: ActivityBarPosition, cx: &mut App) {
    let fs = <dyn Fs>::global(cx);
    update_settings_file(fs, cx, move |settings, _| {
        settings
            .activity_bar
            .get_or_insert_default()
            .position = Some(position);
    });
}

pub fn apply_lsp_activation(mode: LspActivationMode, cx: &mut App) {
    let fs = <dyn Fs>::global(cx);
    update_settings_file(fs, cx, move |settings, _| {
        settings
            .global_lsp_settings
            .get_or_insert_default()
            .lsp_activation = Some(mode);
    });
}

fn density_matches(current: theme::UiDensity, candidate: UiDensity) -> bool {
    matches!(
        (current, candidate),
        (theme::UiDensity::Compact, UiDensity::Compact)
            | (theme::UiDensity::Default, UiDensity::Default)
            | (theme::UiDensity::Comfortable, UiDensity::Comfortable)
    )
}

/// Renders a compact inline studio customization bar (theme pills + accent swatches + density)
/// suitable for embedding directly on the Welcome / Project Home canvas.
pub fn render_studio_strip(cx: &App) -> impl IntoElement {
    let colors = cx.theme().colors();
    let active_theme_name = cx.theme().name.clone();
    let active_accent_id = current_accent_preset_id(cx);
    let active_density = ThemeSettings::get_global(cx).ui_density;

    h_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_4()
        .flex_wrap()
        .justify_between()
        .items_center()
        .rounded_lg()
        .bg(colors.surface_background)
        .border_1()
        .border_color(colors.border_variant)
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .child(
                    Label::new(t!("Theme"))
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                )
                .children(FEWU_THEMES.iter().enumerate().map(
                    |(index, &(full_name, short_label, mode, bg_rgb, fg_rgb))| {
                        let selected = active_theme_name.as_ref() == full_name;
                        h_flex()
                            .id(("welcome-theme", index))
                            .px_2()
                            .py_0p5()
                            .gap_1p5()
                            .items_center()
                            .rounded_md()
                            .cursor_pointer()
                            .border_1()
                            .border_color(if selected {
                                colors.text_accent
                            } else {
                                colors.border_variant
                            })
                            .bg(if selected {
                                colors.elevated_surface_background
                            } else {
                                colors.surface_background
                            })
                            .hover(|style| style.bg(colors.element_hover))
                            .child(
                                div()
                                    .size(px(10.))
                                    .rounded_full()
                                    .bg(rgb(bg_rgb))
                                    .border_1()
                                    .border_color(Hsla::from(rgb(fg_rgb)).opacity(0.45)),
                            )
                            .child(
                                Label::new(short_label)
                                    .size(LabelSize::XSmall)
                                    .color(if selected {
                                        Color::Default
                                    } else {
                                        Color::Muted
                                    }),
                            )
                            .on_click(move |_, _, cx| {
                                apply_fewu_theme(full_name, mode, cx);
                            })
                    },
                )),
        )
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .child(
                    Label::new(t!("Accent"))
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                )
                .children(ACCENT_PRESETS.iter().copied().enumerate().map(|(index, preset)| {
                    let selected = active_accent_id == Some(preset.id)
                        || (active_accent_id.is_none() && preset.id == "lime");
                    div()
                        .id(("welcome-accent", index))
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .border_1()
                        .border_color(if selected {
                            colors.text
                        } else {
                            colors.border_transparent
                        })
                        .tooltip(Tooltip::text(preset.label))
                        .child(div().size(px(12.)).rounded_full().bg(rgb(preset.preview_rgb)))
                        .on_click(move |_, _, cx| {
                            apply_accent_preset(Some(preset), cx);
                        })
                })),
        )
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(
                    Label::new(t!("Density"))
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                )
                .children(
                    [
                        (UiDensity::Compact, "S"),
                        (UiDensity::Default, "M"),
                        (UiDensity::Comfortable, "L"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (density, short))| {
                        let selected = density_matches(active_density, density);
                        Button::new(("welcome-density", index), short)
                            .label_size(LabelSize::XSmall)
                            .style(if selected {
                                ButtonStyle::Tinted(TintColor::Accent)
                            } else {
                                ButtonStyle::Subtle
                            })
                            .on_click(move |_, _, cx| {
                                apply_ui_density(density, cx);
                            })
                    }),
                ),
        )
}

/// Interactive floating popover for 1-click live customization from the Title Bar.
pub struct StudioCustomizerView {
    focus_handle: FocusHandle,
}

impl StudioCustomizerView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<DismissEvent> for StudioCustomizerView {}

impl Focusable for StudioCustomizerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for StudioCustomizerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors();
        let active_theme_name = cx.theme().name.clone();
        let active_accent_id = current_accent_preset_id(cx);
        let theme_settings = ThemeSettings::get_global(cx);
        let active_density = theme_settings.ui_density;
        let buffer_font_px = f32::from(theme_settings.buffer_font_size(cx)).round() as i32;
        let activity_bar_pos = ActivityBarSettings::get_global(cx).position;
        let lsp_mode = ProjectSettings::get_global(cx)
            .global_lsp_settings
            .lsp_activation;

        v_flex()
            .id("fewu-studio-customizer")
            .track_focus(&self.focus_handle)
            .w(px(304.))
            .p_3()
            .gap_3()
            .rounded_lg()
            .elevation_3(cx)
            .bg(colors.elevated_surface_background)
            .border_1()
            .border_color(colors.border)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(colors.text_accent),
                            )
                            .child(Label::new("fewu Studio").size(LabelSize::Small)),
                    )
                    .child(
                        Button::new("studio-reset-accent", t!("Reset"))
                            .label_size(LabelSize::XSmall)
                            .style(ButtonStyle::Subtle)
                            .on_click(|_, _, cx| {
                                apply_accent_preset(None, cx);
                            }),
                    ),
            )
            .child(Divider::horizontal().color(DividerColor::BorderVariant))
            // Theme selector
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Label::new(t!("Theme"))
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1p5()
                            .children(FEWU_THEMES.iter().enumerate().map(
                                |(index, &(full_name, short_label, mode, bg_rgb, fg_rgb))| {
                                    let selected = active_theme_name.as_ref() == full_name;
                                    h_flex()
                                        .id(("studio-theme", index))
                                        .flex_1()
                                        .py_1()
                                        .px_2()
                                        .gap_1p5()
                                        .justify_center()
                                        .items_center()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .border_1()
                                        .border_color(if selected {
                                            colors.text_accent
                                        } else {
                                            colors.border_variant
                                        })
                                        .bg(if selected {
                                            colors.element_selected
                                        } else {
                                            colors.surface_background
                                        })
                                        .hover(|style| style.bg(colors.element_hover))
                                        .child(
                                            div()
                                                .size(px(10.))
                                                .rounded_full()
                                                .bg(rgb(bg_rgb))
                                                .border_1()
                                                .border_color(Hsla::from(rgb(fg_rgb)).opacity(0.45)),
                                        )
                                        .child(
                                            Label::new(short_label)
                                                .size(LabelSize::XSmall)
                                                .color(if selected {
                                                    Color::Default
                                                } else {
                                                    Color::Muted
                                                }),
                                        )
                                        .on_click(move |_, _, cx| {
                                            apply_fewu_theme(full_name, mode, cx);
                                        })
                                },
                            )),
                    ),
            )
            // Accent color swatches
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Label::new(t!("Accent Color"))
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .children(ACCENT_PRESETS.iter().copied().enumerate().map(
                                |(index, preset)| {
                                    let selected = active_accent_id == Some(preset.id)
                                        || (active_accent_id.is_none() && preset.id == "lime");
                                    div()
                                        .id(("studio-accent", index))
                                        .size(px(28.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .cursor_pointer()
                                        .border_2()
                                        .border_color(if selected {
                                            colors.text
                                        } else {
                                            colors.border_transparent
                                        })
                                        .hover(|style| style.bg(colors.element_hover))
                                        .tooltip(Tooltip::text(preset.label))
                                        .child(
                                            div()
                                                .size(px(18.))
                                                .rounded_full()
                                                .bg(rgb(preset.preview_rgb)),
                                        )
                                        .on_click(move |_, _, cx| {
                                            apply_accent_preset(Some(preset), cx);
                                        })
                                },
                            )),
                    ),
            )
            // Density + Font Size
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                Label::new(t!("UI Density"))
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                            )
                            .child(
                                h_flex()
                                    .gap_0p5()
                                    .children(
                                        [
                                            (UiDensity::Compact, "Compact"),
                                            (UiDensity::Default, "Default"),
                                            (UiDensity::Comfortable, "Airy"),
                                        ]
                                        .into_iter()
                                        .enumerate()
                                        .map(|(index, (density, label))| {
                                            Button::new(("studio-density", index), label)
                                                .label_size(LabelSize::XSmall)
                                                .style(if density_matches(active_density, density) {
                                                    ButtonStyle::Tinted(TintColor::Accent)
                                                } else {
                                                    ButtonStyle::Subtle
                                                })
                                                .on_click(move |_, _, cx| {
                                                    apply_ui_density(density, cx);
                                                })
                                        }),
                                    ),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        Label::new(t!("Code Font Size"))
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                Button::new("studio-font-dec", "-")
                                    .label_size(LabelSize::Small)
                                    .style(ButtonStyle::Outlined)
                                    .on_click(|_, _, cx| adjust_buffer_font_size(-1.0, cx)),
                            )
                            .child(
                                Label::new(format!("{buffer_font_px}px"))
                                    .size(LabelSize::XSmall)
                                    .color(Color::Default),
                            )
                            .child(
                                Button::new("studio-font-inc", "+")
                                    .label_size(LabelSize::Small)
                                    .style(ButtonStyle::Outlined)
                                    .on_click(|_, _, cx| adjust_buffer_font_size(1.0, cx)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        Label::new(t!("Activity Bar"))
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("studio-bar-left", t!("Left"))
                                    .label_size(LabelSize::XSmall)
                                    .style(if activity_bar_pos == ActivityBarPosition::Left {
                                        ButtonStyle::Tinted(TintColor::Accent)
                                    } else {
                                        ButtonStyle::Subtle
                                    })
                                    .on_click(|_, _, cx| {
                                        apply_activity_bar_position(ActivityBarPosition::Left, cx);
                                    }),
                            )
                            .child(
                                Button::new("studio-bar-right", t!("Right"))
                                    .label_size(LabelSize::XSmall)
                                    .style(if activity_bar_pos == ActivityBarPosition::Right {
                                        ButtonStyle::Tinted(TintColor::Accent)
                                    } else {
                                        ButtonStyle::Subtle
                                    })
                                    .on_click(|_, _, cx| {
                                        apply_activity_bar_position(ActivityBarPosition::Right, cx);
                                    }),
                            ),
                    ),
            )
            .child(Divider::horizontal().color(DividerColor::BorderVariant))
            // LSP Governor quick toggle
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                Icon::new(IconName::BoltOutlined)
                                    .size(IconSize::XSmall)
                                    .color(Color::Muted),
                            )
                            .child(
                                Label::new(t!("LSP Governor"))
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1()
                            .children(
                                [
                                    (LspActivationMode::OnDemand, t!("On Demand")),
                                    (LspActivationMode::LazyOnSave, t!("On Save")),
                                    (LspActivationMode::AlwaysActive, t!("Always")),
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(index, (mode, label))| {
                                    Button::new(("studio-lsp", index), label)
                                        .label_size(LabelSize::XSmall)
                                        .style(if lsp_mode == mode {
                                            ButtonStyle::Tinted(TintColor::Accent)
                                        } else {
                                            ButtonStyle::Subtle
                                        })
                                        .on_click(move |_, _, cx| {
                                            apply_lsp_activation(mode, cx);
                                        })
                                }),
                            ),
                    ),
            )
    }
}
