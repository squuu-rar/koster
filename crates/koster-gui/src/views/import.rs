use iced::widget::{
    button, checkbox, column, container, pick_list, progress_bar, row, rule, scrollable, space,
    text, text_input,
};
use iced::{Alignment, Element, Length, Padding};
use koster_core::{ExternalLauncherKind, ModpackFormat};

use crate::app::{
    ImportLauncherProfileRow, ImportTab, KosterApp, LoaderChoice, Message, PendingManualModalState,
};
use crate::icons;
use crate::theme;

// ---------------------------------------------------------------------------
// 3-Tab Import Wizard Modal ("Из лаунчеров" | "Файл модпака" | "Карта / Мир")
// ---------------------------------------------------------------------------

pub fn view_import_modal(app: &KosterApp) -> Element<'_, Message> {
    let state = &app.import_state;

    let header = row![
        row![
            icons::icon(icons::UPLOAD, 18.0, theme::ACCENT),
            text("Импорт в Костёр")
                .font(theme::FONT_BOLD)
                .size(20)
                .color(theme::TEXT_PRIMARY),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
        button(icons::icon(icons::CLOSE, 15.0, theme::TEXT_SECONDARY))
            .padding([5, 7])
            .style(theme::ghost_button)
            .on_press(Message::CloseImportModal),
    ]
    .align_y(Alignment::Center);

    let mut tab_track = row![].spacing(4);
    for tab in ImportTab::ALL {
        let active = state.active_tab == tab;
        tab_track = tab_track.push(
            button(
                text(tab.label())
                    .font(if active {
                        theme::FONT_SEMIBOLD
                    } else {
                        theme::FONT_MEDIUM
                    })
                    .size(13),
            )
            .padding([7, 15])
            .style(theme::segmented_button(active))
            .on_press(Message::SelectImportTab(tab)),
        );
    }

    let tabs_bar = container(tab_track)
        .padding(Padding::new(4.0))
        .style(theme::segmented_track);

    let mut body = column![
        header,
        rule::horizontal(1).style(theme::divider_style),
        tabs_bar,
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill);

    if let Some(err) = &state.error {
        body = body.push(
            container(
                row![
                    icons::icon(icons::ALERT_TRIANGLE, 14.0, theme::ERROR),
                    text(err).size(12).color(theme::ERROR).width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(theme::conflict_box(true)),
        );
    } else if let Some(notice) = &state.notice {
        body = body.push(
            container(
                row![
                    icons::icon(icons::CHECK, 14.0, theme::SUCCESS),
                    text(notice)
                        .size(12)
                        .color(theme::TEXT_PRIMARY)
                        .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(theme::banner_container(theme::BannerTone::Success)),
        );
    }

    let tab_content: Element<'_, Message> = match state.active_tab {
        ImportTab::Launchers => view_import_launchers_tab(app),
        ImportTab::ModpackFile => view_import_modpack_file_tab(app),
        ImportTab::WorldMap => view_import_world_map_tab(app),
    };

    body = body.push(tab_content);

    let dialog = container(body)
        .padding(Padding::new(22.0))
        .width(Length::Fixed(780.0))
        .height(Length::Fixed(620.0))
        .style(theme::elevated_card);

    container(dialog)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::modal_backdrop)
        .into()
}

fn view_import_launchers_tab(app: &KosterApp) -> Element<'_, Message> {
    let state = &app.import_state;

    let mut rescan_btn = button(
        row![
            icons::icon(icons::REFRESH, 13.0, theme::TEXT_SECONDARY),
            text(if state.scanning {
                "Поиск..."
            } else {
                "Пересканировать"
            })
            .font(theme::FONT_MEDIUM)
            .size(12),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 12])
    .style(theme::secondary_button);
    if !state.scanning {
        rescan_btn = rescan_btn.on_press(Message::ScanExternalLaunchers);
    }

    let toolbar = row![
        container(
            row![
                icons::icon(icons::CHECK, 13.0, theme::SUCCESS),
                text("Только чтение: файлы других лаунчеров копируются и никогда не изменяются.")
                    .size(12)
                    .color(theme::TEXT_SECONDARY),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .width(Length::Fill)
        .style(theme::subtle_panel),
        rescan_btn,
        button(
            row![
                icons::icon(icons::FOLDER, 13.0, theme::TEXT_PRIMARY),
                text("Указать папку…").font(theme::FONT_SEMIBOLD).size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 13])
        .style(theme::primary_button)
        .on_press(Message::PickCustomLauncherFolder),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if state.scanning {
        return column![
            toolbar,
            container(
                text("Сканирование TLauncher, .minecraft, Prism Launcher, MultiMC и Modrinth App...")
                    .size(13)
                    .color(theme::TEXT_MUTED),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(theme::surface_card),
        ]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    }

    if state.profiles.is_empty() && state.discovered_worlds.is_empty() {
        return column![
            toolbar,
            container(
                column![
                    icons::icon(icons::FOLDER, 34.0, theme::TEXT_MUTED),
                    text("Другие лаунчеры не найдены в стандартных папках")
                        .font(theme::FONT_SEMIBOLD)
                        .size(15)
                        .color(theme::TEXT_PRIMARY),
                    text("Нажмите «Указать папку…» и выберите папку .minecraft или конкретную сборку.")
                        .size(12)
                        .color(theme::TEXT_MUTED),
                ]
                .spacing(8)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(theme::surface_card),
        ]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    }

    let mut list = column![].spacing(10).width(Length::Fill);

    for (idx, row_item) in state.profiles.iter().enumerate() {
        list = list.push(view_external_profile_card(app, idx, row_item));
    }

    if !state.discovered_worlds.is_empty() {
        let target_labels: Vec<String> = app
            .instances
            .iter()
            .map(|i| format!("{} (MC {})", i.name, i.mc_version))
            .collect();
        let selected_target = state
            .world_target_instance_id
            .as_deref()
            .and_then(|id| app.instances.iter().find(|i| i.id == id))
            .or_else(|| app.instances.first())
            .map(|i| format!("{} (MC {})", i.name, i.mc_version));

        let mut worlds_header = row![
            icons::icon(icons::MAP, 15.0, theme::ACCENT),
            text(format!(
                "Найденные миры ({})",
                state.discovered_worlds.len()
            ))
            .font(theme::FONT_SEMIBOLD)
            .size(14)
            .color(theme::TEXT_PRIMARY)
            .width(Length::Fill),
        ]
        .spacing(7)
        .align_y(Alignment::Center);

        if !target_labels.is_empty() {
            worlds_header = worlds_header.push(
                row![
                    text("В сборку:").size(12).color(theme::TEXT_MUTED),
                    pick_list(
                        target_labels,
                        selected_target,
                        Message::ImportWorldTargetPicked,
                    )
                    .padding([5, 10])
                    .text_size(12)
                    .style(theme::pick_list_style)
                    .menu_style(theme::menu_style)
                    .width(Length::Fixed(210.0)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }

        let mut worlds_col = column![worlds_header].spacing(8).width(Length::Fill);

        for w in &state.discovered_worlds {
            let key = w.path.to_string_lossy().into_owned();
            let is_busy = state.importing_world_key.as_deref() == Some(key.as_str());
            let is_done = state.imported_world_keys.contains(&key);

            let action: Element<'_, Message> = if is_done {
                container(
                    row![
                        icons::icon(icons::CHECK, 12.0, theme::SUCCESS),
                        text("Перенесён").size(11).color(theme::SUCCESS),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([5, 10])
                .style(theme::pill_success)
                .into()
            } else {
                let mut btn = button(
                    text(if is_busy {
                        "Копирование..."
                    } else {
                        "Перенести"
                    })
                    .font(theme::FONT_SEMIBOLD)
                    .size(12),
                )
                .padding([5, 12])
                .style(theme::secondary_button);
                if state.importing_world_key.is_none() && !app.instances.is_empty() {
                    btn = btn.on_press(Message::ImportExternalWorld(Box::new(w.clone())));
                }
                btn.into()
            };

            worlds_col = worlds_col.push(
                container(
                    row![
                        column![
                            row![
                                text(&w.folder_name)
                                    .font(theme::FONT_SEMIBOLD)
                                    .size(13)
                                    .color(theme::TEXT_PRIMARY),
                                container(text(w.launcher.label_ru()).size(10))
                                    .padding([2, 7])
                                    .style(launcher_pill_style(w.launcher)),
                            ]
                            .spacing(7)
                            .align_y(Alignment::Center),
                            text(format!(
                                "Профиль: {} · {}",
                                w.profile_name,
                                format_size(w.size_bytes)
                            ))
                            .size(11)
                            .color(theme::TEXT_MUTED),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        action,
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([8, 12])
                .width(Length::Fill)
                .style(theme::subtle_panel),
            );
        }

        list = list.push(
            container(worlds_col)
                .padding(Padding::new(14.0))
                .width(Length::Fill)
                .style(theme::surface_card),
        );
    }

    column![
        toolbar,
        scrollable(list.padding(Padding {
            top: 0.0,
            right: 8.0,
            bottom: 4.0,
            left: 0.0,
        }))
        .height(Length::Fill),
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn view_external_profile_card<'a>(
    app: &'a KosterApp,
    idx: usize,
    row_item: &'a ImportLauncherProfileRow,
) -> Element<'a, Message> {
    let p = &row_item.profile;
    let is_busy = app.import_state.importing_profile_idx == Some(idx);
    let any_busy = app.import_state.importing_profile_idx.is_some();

    let stats = format!(
        "Моды: {} · Миры: {} · Ресурспаки: {} · Шейдеры: {}",
        p.mods_count, p.worlds_count, p.resourcepacks_count, p.shaderpacks_count
    );

    let mut loader_row = row![].spacing(5);
    for choice in LoaderChoice::ALL {
        loader_row = loader_row.push(
            button(text(choice.label()).size(11))
                .padding([4, 9])
                .style(theme::chip_button(row_item.loader == choice))
                .on_press(Message::ImportProfileLoaderSelected(idx, choice)),
        );
    }

    let action_btn: Element<'a, Message> = if row_item.imported {
        container(
            row![
                icons::icon(icons::CHECK, 13.0, theme::SUCCESS),
                text("Импортировано")
                    .font(theme::FONT_SEMIBOLD)
                    .size(12)
                    .color(theme::SUCCESS),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([7, 13])
        .style(theme::pill_success)
        .into()
    } else {
        let mut btn = button(
            row![
                icons::icon(icons::UPLOAD, 13.0, theme::TEXT_PRIMARY),
                text(if is_busy {
                    "Импорт..."
                } else {
                    "Импортировать"
                })
                .font(theme::FONT_SEMIBOLD)
                .size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 14])
        .style(theme::primary_button);
        if !any_busy {
            btn = btn.on_press(Message::SubmitImportProfile(idx));
        }
        btn.into()
    };

    let header = row![
        column![
            row![
                text(&p.name)
                    .font(theme::FONT_SEMIBOLD)
                    .size(15)
                    .color(theme::TEXT_PRIMARY),
                container(text(p.launcher.label_ru()).size(10))
                    .padding([2, 8])
                    .style(launcher_pill_style(p.launcher)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(p.game_dir.display().to_string())
                .size(11)
                .color(theme::TEXT_MUTED),
            text(stats).size(11).color(theme::TEXT_SECONDARY),
        ]
        .spacing(3)
        .width(Length::Fill),
        action_btn,
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let edit_row = row![
        text_input("Название в Костре", &row_item.custom_name)
            .on_input(move |v| Message::ImportProfileNameChanged(idx, v))
            .padding([6, 10])
            .size(12)
            .style(theme::input_style)
            .width(Length::FillPortion(3)),
        text_input("Версия MC", &row_item.mc_version)
            .on_input(move |v| Message::ImportProfileMcChanged(idx, v))
            .padding([6, 10])
            .size(12)
            .style(theme::input_style)
            .width(Length::Fixed(105.0)),
        loader_row,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let checks = row![
        checkbox(row_item.copy_mods)
            .label("Моды")
            .on_toggle(move |v| Message::ImportProfileToggleMods(idx, v))
            .size(14)
            .text_size(12),
        checkbox(row_item.copy_saves)
            .label("Миры")
            .on_toggle(move |v| Message::ImportProfileToggleSaves(idx, v))
            .size(14)
            .text_size(12),
        checkbox(row_item.copy_resourcepacks)
            .label("Ресурспаки")
            .on_toggle(move |v| Message::ImportProfileToggleResourcepacks(idx, v))
            .size(14)
            .text_size(12),
        checkbox(row_item.copy_shaderpacks)
            .label("Шейдеры")
            .on_toggle(move |v| Message::ImportProfileToggleShaderpacks(idx, v))
            .size(14)
            .text_size(12),
        checkbox(row_item.copy_config)
            .label("Конфиги")
            .on_toggle(move |v| Message::ImportProfileToggleConfig(idx, v))
            .size(14)
            .text_size(12),
        checkbox(row_item.copy_options)
            .label("options.txt")
            .on_toggle(move |v| Message::ImportProfileToggleOptions(idx, v))
            .size(14)
            .text_size(12),
    ]
    .spacing(12)
    .wrap()
    .vertical_spacing(6);

    container(
        column![
            header,
            rule::horizontal(1).style(theme::divider_style),
            edit_row,
            checks,
        ]
        .spacing(10),
    )
    .padding(Padding::new(14.0))
    .width(Length::Fill)
    .style(theme::surface_card)
    .into()
}

fn view_import_modpack_file_tab(app: &KosterApp) -> Element<'_, Message> {
    let state = &app.import_state;
    let is_installing = app.active_modpack_install.is_some();

    let mut pick_btn = button(
        row![
            icons::icon(icons::ARCHIVE, 15.0, theme::TEXT_PRIMARY),
            text("Выбрать файл .mrpack или .zip…")
                .font(theme::FONT_SEMIBOLD)
                .size(13),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([10, 18])
    .style(theme::primary_button);
    if !is_installing {
        pick_btn = pick_btn.on_press(Message::PickModpackFile);
    }

    let mut col = column![
        container(
            row![
                column![
                    text("Локальный архив модпака")
                        .font(theme::FONT_SEMIBOLD)
                        .size(15)
                        .color(theme::TEXT_PRIMARY),
                    text("Поддерживаются Modrinth (.mrpack) и CurseForge (.zip). Закрытые CurseForge-моды автоматически ищутся на Modrinth по SHA-1.")
                        .size(12)
                        .color(theme::TEXT_MUTED),
                ]
                .spacing(4)
                .width(Length::Fill),
                pick_btn,
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding(Padding::new(16.0))
        .width(Length::Fill)
        .style(theme::surface_card),
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill);

    if let Some(mp) = &app.active_modpack_install {
        col = col.push(
            container(
                column![
                    row![
                        icons::icon(icons::DOWNLOAD, 15.0, theme::ACCENT),
                        text(format!("Установка «{}»", mp.title))
                            .font(theme::FONT_SEMIBOLD)
                            .size(14)
                            .color(theme::TEXT_PRIMARY)
                            .width(Length::Fill),
                        button(
                            row![
                                icons::icon(icons::CLOSE, 13.0, theme::ERROR),
                                text("Отмена").font(theme::FONT_MEDIUM).size(12),
                            ]
                            .spacing(5)
                            .align_y(Alignment::Center),
                        )
                        .padding([6, 12])
                        .style(theme::danger_button)
                        .on_press(Message::CancelModpackInstall),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    text(&mp.stage).size(12).color(theme::TEXT_SECONDARY),
                    progress_bar(0.0..=1.0, mp.progress_ratio())
                        .girth(6)
                        .style(theme::progress_bar_style),
                ]
                .spacing(8),
            )
            .padding(Padding::new(16.0))
            .width(Length::Fill)
            .style(theme::surface_card),
        );
    } else if let Some(err) = &state.modpack_inspect_error {
        col = col.push(
            container(
                row![
                    icons::icon(icons::ALERT_TRIANGLE, 15.0, theme::ERROR),
                    text(err).size(13).color(theme::ERROR).width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(Padding::new(14.0))
            .width(Length::Fill)
            .style(theme::conflict_box(true)),
        );
    } else if let Some(preview) = &state.modpack_preview {
        let format_style: fn(&iced::Theme) -> container::Style = match preview.format {
            ModpackFormat::ModrinthMrpack => theme::pill_success,
            ModpackFormat::CurseForgeZip => theme::pill_accent,
        };

        let mut preview_col = column![
            row![
                text(&preview.name)
                    .font(theme::FONT_BOLD)
                    .size(17)
                    .color(theme::TEXT_PRIMARY)
                    .width(Length::Fill),
                container(text(preview.format.label()).font(theme::FONT_MEDIUM).size(11))
                    .padding([3, 9])
                    .style(format_style),
            ]
            .align_y(Alignment::Center),
            row![
                container(text(format!("MC {}", preview.mc_version)).size(11))
                    .padding([3, 9])
                    .style(theme::pill_muted),
                container(text(preview.loader.to_string()).size(11))
                    .padding([3, 9])
                    .style(theme::pill_purple),
                container(text(format!("Файлов: {}", preview.file_count)).size(11))
                    .padding([3, 9])
                    .style(theme::pill_info),
            ]
            .spacing(7),
        ]
        .spacing(10);

        if let Some(summary) = &preview.summary
            && !summary.trim().is_empty()
        {
            preview_col = preview_col.push(
                text(summary)
                    .size(12)
                    .color(theme::TEXT_SECONDARY),
            );
        }

        if let Some(path) = &state.modpack_file_path {
            preview_col = preview_col.push(
                text(format!("Файл: {}", path.display()))
                    .size(11)
                    .color(theme::TEXT_MUTED),
            );
        }

        preview_col = preview_col
            .push(rule::horizontal(1).style(theme::divider_style))
            .push(
                column![
                    text("Название новой сборки")
                        .font(theme::FONT_MEDIUM)
                        .size(12)
                        .color(theme::TEXT_MUTED),
                    text_input("Название сборки", &state.modpack_custom_name)
                        .on_input(Message::ImportModpackNameChanged)
                        .padding([9, 12])
                        .style(theme::input_style),
                ]
                .spacing(5),
            )
            .push(
                row![
                    space::horizontal(),
                    button(
                        row![
                            icons::icon(icons::DOWNLOAD, 14.0, theme::TEXT_PRIMARY),
                            text("Установить модпак").font(theme::FONT_SEMIBOLD).size(13),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                    )
                    .padding([10, 20])
                    .style(theme::primary_button)
                    .on_press(Message::SubmitImportModpackFile),
                ]
                .width(Length::Fill),
            );

        col = col.push(
            container(preview_col)
                .padding(Padding::new(18.0))
                .width(Length::Fill)
                .style(theme::surface_card),
        );
    }

    col.into()
}

fn view_import_world_map_tab(app: &KosterApp) -> Element<'_, Message> {
    let state = &app.import_state;

    if app.instances.is_empty() {
        return container(
            column![
                icons::icon(icons::MAP, 36.0, theme::TEXT_MUTED),
                text("Сначала создайте хотя бы одну сборку")
                    .font(theme::FONT_SEMIBOLD)
                    .size(15)
                    .color(theme::TEXT_PRIMARY),
                text("Карты и миры импортируются в папку saves выбранной сборки.")
                    .size(12)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::surface_card)
        .into();
    }

    let target_labels: Vec<String> = app
        .instances
        .iter()
        .map(|i| format!("{} (MC {})", i.name, i.mc_version))
        .collect();
    let selected_target = state
        .world_target_instance_id
        .as_deref()
        .and_then(|id| app.instances.iter().find(|i| i.id == id))
        .or_else(|| app.instances.first())
        .map(|i| format!("{} (MC {})", i.name, i.mc_version));

    let mut zip_btn = button(
        row![
            icons::icon(icons::ARCHIVE, 15.0, theme::TEXT_PRIMARY),
            text(if state.world_import_busy {
                "Импорт..."
            } else {
                "Выбрать ZIP-архив карты…"
            })
            .font(theme::FONT_SEMIBOLD)
            .size(13),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .padding([10, 18])
    .style(theme::primary_button);

    let mut folder_btn = button(
        row![
            icons::icon(icons::FOLDER, 15.0, theme::TEXT_SECONDARY),
            text("Выбрать папку мира…").font(theme::FONT_MEDIUM).size(13),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .padding([10, 18])
    .style(theme::secondary_button);

    if !state.world_import_busy {
        zip_btn = zip_btn.on_press(Message::ImportMapPickZip);
        folder_btn = folder_btn.on_press(Message::ImportMapPickFolder);
    }

    container(
        column![
            text("Импорт карты или мира Minecraft")
                .font(theme::FONT_SEMIBOLD)
                .size(16)
                .color(theme::TEXT_PRIMARY),
            text("Поддерживаются ZIP-архивы с вложенными папками (Костёр сам найдёт level.dat и защитит от дубликатов и Zip Slip) и обычные папки миров.")
                .size(12)
                .color(theme::TEXT_MUTED),
            column![
                text("Целевая сборка")
                    .font(theme::FONT_MEDIUM)
                    .size(12)
                    .color(theme::TEXT_MUTED),
                pick_list(
                    target_labels,
                    selected_target,
                    Message::ImportWorldTargetPicked,
                )
                .padding([9, 12])
                .style(theme::pick_list_style)
                .menu_style(theme::menu_style)
                .width(Length::Fill),
            ]
            .spacing(6),
            row![zip_btn, folder_btn]
                .spacing(10)
                .align_y(Alignment::Center),
        ]
        .spacing(14),
    )
    .padding(Padding::new(20.0))
    .width(Length::Fill)
    .style(theme::surface_card)
    .into()
}

// ---------------------------------------------------------------------------
// Prism-Style Manual CurseForge Downloads Modal
// ---------------------------------------------------------------------------

pub fn view_manual_downloads_modal(app: &KosterApp) -> Element<'_, Message> {
    let Some(modal) = &app.pending_manual_modal else {
        return space().into();
    };
    view_manual_modal_body(modal)
}

fn view_manual_modal_body(modal: &PendingManualModalState) -> Element<'_, Message> {
    let remaining_n = modal.items.len();

    let header = row![
        row![
            icons::icon(icons::ALERT_TRIANGLE, 18.0, theme::ACCENT),
            text(format!(
                "Требуется ручная докачка ({remaining_n})"
            ))
            .font(theme::FONT_BOLD)
            .size(19)
            .color(theme::TEXT_PRIMARY),
        ]
        .spacing(9)
        .align_y(Alignment::Center)
        .width(Length::Fill),
        button(icons::icon(icons::CLOSE, 15.0, theme::TEXT_SECONDARY))
            .padding([5, 7])
            .style(theme::ghost_button)
            .on_press(Message::CloseManualDownloadsModal),
    ]
    .align_y(Alignment::Center);

    let intro = text(format!(
        "Для сборки «{}» авторы этих файлов запретили автозагрузку через API CurseForge (и копии на Modrinth по SHA-1 не нашлось). Откройте ссылки, сохраните файлы в «Загрузки» и нажмите «Подхватить из Загрузок» — Костёр найдёт их по имени или SHA-1.",
        modal.instance_name
    ))
    .size(12)
    .color(theme::TEXT_SECONDARY);

    let mut body = column![
        header,
        rule::horizontal(1).style(theme::divider_style),
        intro,
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill);

    if remaining_n > 10 {
        body = body.push(
            container(
                text("Файлов больше 10 — кнопка «Открыть в браузере» открывает по 5 вкладок за раз, чтобы не перегрузить браузер.")
                    .size(11)
                    .color(theme::TEXT_SECONDARY),
            )
            .padding([7, 11])
            .width(Length::Fill)
            .style(theme::subtle_panel),
        );
    }

    if let Some(note) = &modal.status_note {
        let tone = if modal.status_is_error {
            theme::BannerTone::Error
        } else {
            theme::BannerTone::Info
        };
        body = body.push(
            container(text(note).size(12).color(theme::TEXT_PRIMARY))
                .padding([8, 12])
                .width(Length::Fill)
                .style(theme::banner_container(tone)),
        );
    }

    let mut list = column![].spacing(8).width(Length::Fill);
    for item in &modal.items {
        list = list.push(
            container(
                row![
                    column![
                        row![
                            text(&item.mod_name)
                                .font(theme::FONT_SEMIBOLD)
                                .size(13)
                                .color(theme::TEXT_PRIMARY),
                            container(text(&item.target_subdir).size(10))
                                .padding([2, 7])
                                .style(theme::pill_muted),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                        text(&item.file_name)
                            .size(11)
                            .color(theme::TEXT_MUTED),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(
                        row![
                            icons::icon(icons::EXTERNAL_LINK, 13.0, theme::TEXT_SECONDARY),
                            text("Открыть на CurseForge").font(theme::FONT_MEDIUM).size(12),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding([6, 12])
                    .style(theme::secondary_button)
                    .on_press(Message::OpenExternalUrl(item.website_url.clone())),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding([9, 12])
            .width(Length::Fill)
            .style(theme::surface_card),
        );
    }

    body = body.push(
        scrollable(list.padding(Padding {
            top: 0.0,
            right: 8.0,
            bottom: 4.0,
            left: 0.0,
        }))
        .height(Length::Fill),
    );

    let batch_count = remaining_n.min(5);
    let mut pickup_btn = button(
        row![
            icons::icon(icons::DOWNLOAD, 14.0, theme::TEXT_PRIMARY),
            text(if modal.busy {
                "Проверка..."
            } else {
                "Подхватить из Загрузок"
            })
            .font(theme::FONT_SEMIBOLD)
            .size(13),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([9, 16])
    .style(theme::primary_button);

    let mut other_folder_btn = button(
        row![
            icons::icon(icons::FOLDER, 13.0, theme::TEXT_SECONDARY),
            text("Другая папка…").font(theme::FONT_MEDIUM).size(12),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([9, 13])
    .style(theme::secondary_button);

    if !modal.busy {
        pickup_btn = pickup_btn.on_press(Message::ManualPickupDefaultDownloads);
        other_folder_btn = other_folder_btn.on_press(Message::ManualPickupCustomFolder);
    }

    let footer = row![
        button(
            row![
                icons::icon(icons::EXTERNAL_LINK, 13.0, theme::TEXT_SECONDARY),
                text(format!("Открыть в браузере ({batch_count})"))
                    .font(theme::FONT_MEDIUM)
                    .size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([9, 13])
        .style(theme::secondary_button)
        .on_press(Message::ManualOpenBatchInBrowser),
        pickup_btn,
        other_folder_btn,
        space::horizontal(),
        button(text("Завершить без оставшихся").font(theme::FONT_MEDIUM).size(12))
            .padding([9, 12])
            .style(theme::ghost_button)
            .on_press(Message::CloseManualDownloadsModal),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    body = body
        .push(rule::horizontal(1).style(theme::divider_style))
        .push(footer);

    let dialog = container(body)
        .padding(Padding::new(22.0))
        .width(Length::Fixed(760.0))
        .height(Length::Fixed(560.0))
        .style(theme::elevated_card);

    container(dialog)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::modal_backdrop)
        .into()
}

fn launcher_pill_style(kind: ExternalLauncherKind) -> fn(&iced::Theme) -> container::Style {
    match kind {
        ExternalLauncherKind::TLauncher => theme::pill_info,
        ExternalLauncherKind::PrismLauncher | ExternalLauncherKind::MultiMc => theme::pill_purple,
        ExternalLauncherKind::ModrinthApp => theme::pill_success,
        ExternalLauncherKind::OfficialMinecraft => theme::pill_accent,
        ExternalLauncherKind::Custom => theme::pill_muted,
    }
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} ГБ", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} МБ", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} КБ", bytes / 1024)
    } else {
        format!("{bytes} Б")
    }
}
