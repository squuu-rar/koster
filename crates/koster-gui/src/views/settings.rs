use iced::widget::{
    button, checkbox, column, container, row, rule, scrollable, slider, space, text, text_input,
};
use iced::{Alignment, Element, Length, Padding};
use koster_core::classify_hardware;

use crate::app::{KosterApp, Message, ProxyModeChoice};
use crate::icons;
use crate::theme;

pub fn view(app: &KosterApp) -> Element<'_, Message> {
    let form = &app.settings_form;
    let ram_gb = f64::from(form.default_memory_mb) / 1024.0;

    let header = row![
        column![
            text("Настройки")
                .font(theme::FONT_BOLD)
                .size(26)
                .color(theme::TEXT_PRIMARY),
            text("Параметры железа, памяти, сети, API-ключей и зеркал CDN.")
                .size(13)
                .color(theme::TEXT_MUTED),
        ]
        .spacing(3)
        .width(Length::Fill),
        button(text("Сбросить").font(theme::FONT_MEDIUM).size(13))
            .padding([9, 15])
            .style(theme::secondary_button)
            .on_press(Message::ResetSettingsForm),
        button(
            row![
                icons::icon(icons::CHECK, 14.0, theme::TEXT_PRIMARY),
                text("Сохранить").font(theme::FONT_SEMIBOLD).size(13),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([9, 18])
        .style(theme::primary_button)
        .on_press(Message::SaveSettings),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let hardware_card = view_hardware_card(app);

    // 1. Memory & Downloads card
    let memory_card = container(
        column![
            text("Память и загрузки")
                .font(theme::FONT_SEMIBOLD)
                .size(15)
                .color(theme::TEXT_PRIMARY),
            column![
                row![
                    text("RAM по умолчанию для сборок")
                        .size(13)
                        .color(theme::TEXT_SECONDARY)
                        .width(Length::Fill),
                    text(format!("{} МБ ({ram_gb:.1} ГБ)", form.default_memory_mb))
                        .size(13)
                        .color(theme::ACCENT),
                ],
                row![
                    slider(
                        512..=16384,
                        form.default_memory_mb.clamp(512, 16384),
                        Message::SettingsMemorySliderChanged,
                    )
                    .step(256_u32)
                    .style(theme::slider_style)
                    .width(Length::Fill),
                    text_input("4096", &form.default_memory_input)
                        .on_input(Message::SettingsMemoryInputChanged)
                        .padding([7, 10])
                        .width(Length::Fixed(92.0))
                        .style(theme::input_style),
                    text("МБ").size(12).color(theme::TEXT_MUTED),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(8),
            rule::horizontal(1).style(theme::divider_style),
            column![
                row![
                    text("Максимум параллельных загрузок")
                        .size(13)
                        .color(theme::TEXT_SECONDARY)
                        .width(Length::Fill),
                    text(format!("{} потоков", form.max_concurrent_downloads))
                        .size(13)
                        .color(theme::TEXT_PRIMARY),
                ],
                slider(
                    1..=32,
                    form.max_concurrent_downloads,
                    Message::SettingsDownloadsChanged,
                )
                .step(1_u32)
                .style(theme::slider_style)
                .width(Length::Fill),
            ]
            .spacing(8),
        ]
        .spacing(14),
    )
    .padding(Padding::new(18.0))
    .width(Length::Fill)
    .style(theme::surface_card);

    // 2. Proxy card
    let mut proxy_modes = row![].spacing(6);
    for mode in ProxyModeChoice::ALL {
        proxy_modes = proxy_modes.push(
            button(text(mode.label()).size(12))
                .padding([7, 14])
                .style(theme::chip_button(form.proxy_mode == mode))
                .on_press(Message::SettingsProxyModeSelected(mode)),
        );
    }

    let mut proxy_col = column![
        text("Прокси")
            .font(theme::FONT_SEMIBOLD)
            .size(15)
            .color(theme::TEXT_PRIMARY),
        proxy_modes,
    ]
    .spacing(12);

    if form.proxy_mode == ProxyModeChoice::Custom {
        proxy_col = proxy_col.push(
            column![
                text("Адрес прокси (http://, https://, socks5://, socks5h://)")
                    .size(12)
                    .color(theme::TEXT_MUTED),
                text_input("socks5h://127.0.0.1:1080", &form.proxy_url)
                    .on_input(Message::SettingsProxyUrlChanged)
                    .padding([9, 12])
                    .style(theme::input_style),
            ]
            .spacing(6),
        );
    }

    let proxy_card = container(proxy_col)
        .padding(Padding::new(18.0))
        .width(Length::Fill)
        .style(theme::surface_card);

    // 3. CurseForge API key card
    let cf_eye = if form.show_curseforge_key {
        icons::icon(icons::EYE_OFF, 15.0, theme::TEXT_SECONDARY)
    } else {
        icons::icon(icons::EYE, 15.0, theme::TEXT_SECONDARY)
    };

    let cf_card = container(
        column![
            text("CurseForge API Key")
                .font(theme::FONT_SEMIBOLD)
                .size(15)
                .color(theme::TEXT_PRIMARY),
            text("Опциональный ключ для поиска и загрузки модов с CurseForge (console.curseforge.com).")
                .size(12)
                .color(theme::TEXT_MUTED),
            row![
                text_input(
                    "Оставьте пустым, если не используется",
                    &form.curseforge_api_key
                )
                .on_input(Message::SettingsCurseForgeKeyChanged)
                .secure(!form.show_curseforge_key)
                .padding([9, 12])
                .style(theme::input_style)
                .width(Length::Fill),
                button(cf_eye)
                    .padding([9, 12])
                    .style(theme::secondary_button)
                    .on_press(Message::ToggleCurseForgeKeyVisibility),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(10),
    )
    .padding(Padding::new(18.0))
    .width(Length::Fill)
    .style(theme::surface_card);

    // 4. Mirrors card (including Modrinth CDN!)
    let mirror_field = |label: &'static str,
                        placeholder: &'static str,
                        value: &str,
                        on_input: fn(String) -> Message| {
        column![
            text(label).size(12).color(theme::TEXT_MUTED),
            text_input(placeholder, value)
                .on_input(on_input)
                .padding([8, 12])
                .style(theme::input_style),
        ]
        .spacing(4)
    };

    let mirrors_card = container(
        column![
            text("Зеркала (опционально)")
                .font(theme::FONT_SEMIBOLD)
                .size(15)
                .color(theme::TEXT_PRIMARY),
            text("Переопределение базовых URL для ускорения загрузок или обхода ограничений. Пустое поле = официальный адрес.")
                .size(12)
                .color(theme::TEXT_MUTED),
            mirror_field(
                "Modrinth CDN (файлы и иконки модов)",
                "https://cdn.modrinth.com",
                &form.mirror_modrinth_cdn,
                Message::SettingsMirrorModrinthCdnChanged,
            ),
            mirror_field(
                "Modrinth API",
                "https://api.modrinth.com",
                &form.mirror_modrinth_api,
                Message::SettingsMirrorModrinthChanged,
            ),
            mirror_field(
                "CurseForge API",
                "https://api.curseforge.com",
                &form.mirror_curseforge_api,
                Message::SettingsMirrorCurseForgeChanged,
            ),
            mirror_field(
                "Mojang Meta",
                "https://piston-meta.mojang.com",
                &form.mirror_mojang_meta,
                Message::SettingsMirrorMojangMetaChanged,
            ),
            mirror_field(
                "Mojang Assets",
                "https://resources.download.minecraft.net",
                &form.mirror_mojang_assets,
                Message::SettingsMirrorMojangAssetsChanged,
            ),
            mirror_field(
                "Mojang Libraries",
                "https://libraries.minecraft.net",
                &form.mirror_mojang_libraries,
                Message::SettingsMirrorMojangLibrariesChanged,
            ),
            mirror_field(
                "Adoptium API (Java Runtimes)",
                "https://api.adoptium.net",
                &form.mirror_adoptium_api,
                Message::SettingsMirrorAdoptiumChanged,
            ),
        ]
        .spacing(11),
    )
    .padding(Padding::new(18.0))
    .width(Length::Fill)
    .style(theme::surface_card);

    // 5. Data paths info card
    let paths_card = container(
        column![
            text("Расположение данных")
                .size(14)
                .color(theme::TEXT_PRIMARY),
            text(format!("Конфигурация: {}", app.paths.config_file().display()))
                .size(12)
                .color(theme::TEXT_MUTED),
            text(format!("Сборки: {}", app.paths.instances_dir().display()))
                .size(12)
                .color(theme::TEXT_MUTED),
        ]
        .spacing(6),
    )
    .padding(Padding::new(16.0))
    .width(Length::Fill)
    .style(theme::surface_card);

    let bottom_actions = row![
        space::horizontal(),
        button(
            row![
                icons::icon(icons::CHECK, 14.0, theme::TEXT_PRIMARY),
                text("Сохранить настройки")
                    .font(theme::FONT_SEMIBOLD)
                    .size(14),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([10, 22])
        .style(theme::primary_button)
        .on_press(Message::SaveSettings),
    ]
    .width(Length::Fill);

    let scroll_body = scrollable(
        column![
            hardware_card,
            memory_card,
            proxy_card,
            cf_card,
            mirrors_card,
            paths_card,
            bottom_actions,
        ]
        .spacing(14)
        .padding(Padding {
            top: 0.0,
            right: 8.0,
            bottom: 8.0,
            left: 0.0,
        }),
    )
    .height(Length::Fill);

    column![header, scroll_body]
        .spacing(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_hardware_card(app: &KosterApp) -> Element<'_, Message> {
    let form = &app.settings_form;
    let mut content = column![].spacing(11);

    if let Some(hw) = &app.hardware {
        let tier = classify_hardware(hw);
        let ram_gb = hw.total_ram_mb as f64 / 1024.0;
        let gpu_label = match &hw.primary_gpu {
            Some(gpu) => match gpu.vram_mb {
                Some(vram) => format!("{} ({:.1} ГБ VRAM)", gpu.name, vram as f64 / 1024.0),
                None => gpu.name.clone(),
            },
            None => "Не определена".to_string(),
        };

        content = content
            .push(
                row![
                    text("Ваше устройство")
                        .font(theme::FONT_SEMIBOLD)
                        .size(15)
                        .color(theme::TEXT_PRIMARY)
                        .width(Length::Fill),
                    container(
                        text(format!("Уровень: {}", tier.label()))
                            .font(theme::FONT_SEMIBOLD)
                            .size(11)
                    )
                    .padding([3, 10])
                    .style(theme::pill_accent),
                ]
                .align_y(Alignment::Center),
            )
            .push(
                column![
                    text(format!(
                        "Процессор: {} ({} ядер / {} потоков)",
                        hw.cpu_brand, hw.physical_cores, hw.logical_cores
                    ))
                    .size(12)
                    .color(theme::TEXT_SECONDARY),
                    text(format!(
                        "Оперативная память: {:.1} ГБ ({} МБ)",
                        ram_gb, hw.total_ram_mb
                    ))
                    .size(12)
                    .color(theme::TEXT_SECONDARY),
                    text(format!(
                        "Видеокарта: {gpu_label}{}",
                        if hw.has_hybrid_graphics {
                            " · гибридная графика"
                        } else {
                            ""
                        }
                    ))
                    .size(12)
                    .color(theme::TEXT_SECONDARY),
                ]
                .spacing(4),
            );
    } else {
        content = content
            .push(text("Ваше устройство").size(15).color(theme::TEXT_PRIMARY))
            .push(
                text("Определение характеристик системы...")
                    .size(12)
                    .color(theme::TEXT_MUTED),
            );
    }

    content = content
        .push(rule::horizontal(1).style(theme::divider_style))
        .push(
            checkbox(form.auto_optimize_new_instances)
                .label("Автоматически оптимизировать новые сборки под это устройство")
                .on_toggle(Message::SettingsAutoOptimizeToggled)
                .size(16)
                .text_size(13),
        )
        .push(
            checkbox(app.config.auto_translate_ru)
                .label("Автоматически переводить описания модов в Каталоге на русский")
                .on_toggle(|_| Message::ToggleAutoTranslateRu)
                .size(16)
                .text_size(13),
        )
        .push(
            button(
                row![
                    icons::icon(icons::SPARKLES, 14.0, theme::ACCENT),
                    text("Подобрать оптимальную RAM по умолчанию").size(13),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([8, 14])
            .style(theme::secondary_button)
            .on_press(Message::SettingsAutoPickRam),
        );

    container(content)
        .padding(Padding::new(18.0))
        .width(Length::Fill)
        .style(theme::surface_card)
        .into()
}
