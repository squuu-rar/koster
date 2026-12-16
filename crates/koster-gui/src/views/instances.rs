use iced::widget::{
    button, checkbox, column, container, image, pick_list, progress_bar, row, rule, scrollable,
    slider, space, svg, text, text_input,
};
use iced::{Alignment, Color, ContentFit, Element, Length, Padding};
use koster_core::{
    ContentKind, InstanceConfig, InstanceWorldEntry, ModLoader, OptimizationBackup,
    build_optimization_plan, classify_hardware, estimate_java_major_for_mc,
    select_optimization_mod_slugs,
};

use crate::app::{
    CachedImage, ImportTab, InstanceDetailTab, InstanceEditorForm, InstanceViewMode, KosterApp,
    LOADER_AUTO_OPTION, LoaderChoice, Message, ProcessState, Tab,
};
use crate::icons;
use crate::theme;
use crate::views::mods::{view_conflicts_card, view_installed_row};

pub fn view(app: &KosterApp) -> Element<'_, Message> {
    if app.instances.is_empty() {
        return column![view_grid_header(0), view_empty_state()]
            .spacing(16)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    match app.instance_view_mode {
        InstanceViewMode::Grid => view_instances_grid(app),
        InstanceViewMode::Detail => {
            if let (Some(inst), Some(editor)) = (app.selected_instance(), app.editor.as_ref()) {
                view_instance_detail_page(app, inst, editor)
            } else {
                view_instances_grid(app)
            }
        }
    }
}

fn view_grid_header<'a>(count: usize) -> Element<'a, Message> {
    row![
        column![
            row![
                text("Мои сборки")
                    .font(theme::FONT_BOLD)
                    .size(26)
                    .color(theme::TEXT_PRIMARY),
                container(
                    text(count.to_string())
                        .font(theme::FONT_SEMIBOLD)
                        .size(12)
                )
                .padding([3, 10])
                .style(theme::pill_muted),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            text("Выберите сборку для настройки контента или запускайте в один клик.")
                .size(13)
                .color(theme::TEXT_MUTED),
        ]
        .spacing(4)
        .width(Length::Fill),
        button(
            row![
                icons::icon(icons::UPLOAD, 14.0, theme::TEXT_SECONDARY),
                text("Импорт").font(theme::FONT_SEMIBOLD).size(13),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([10, 15])
        .style(theme::secondary_button)
        .on_press(Message::OpenImportModal(ImportTab::Launchers)),
        button(
            row![
                icons::icon(icons::PLUS, 15.0, theme::TEXT_PRIMARY),
                text("Новая сборка").font(theme::FONT_SEMIBOLD).size(13),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([10, 18])
        .style(theme::primary_button)
        .on_press(Message::OpenCreateModal),
    ]
    .align_y(Alignment::Center)
    .spacing(10)
    .into()
}

fn view_empty_state<'a>() -> Element<'a, Message> {
    container(
        column![
            icons::logo_campfire(64.0),
            text("Пока нет ни одной сборки")
                .font(theme::FONT_BOLD)
                .size(22)
                .color(theme::TEXT_PRIMARY),
            text("Создайте сборку, импортируйте из другого лаунчера или установите готовый модпак из Каталога.")
                .size(13)
                .color(theme::TEXT_MUTED),
            row![
                button(
                    row![
                        icons::icon(icons::PLUS, 15.0, theme::TEXT_PRIMARY),
                        text("Создать первую сборку")
                            .font(theme::FONT_SEMIBOLD)
                            .size(14),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([11, 22])
                .style(theme::primary_button)
                .on_press(Message::OpenCreateModal),
                button(
                    row![
                        icons::icon(icons::UPLOAD, 15.0, theme::TEXT_SECONDARY),
                        text("Импорт из лаунчера / .mrpack")
                            .font(theme::FONT_SEMIBOLD)
                            .size(14),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([11, 20])
                .style(theme::secondary_button)
                .on_press(Message::OpenImportModal(ImportTab::Launchers)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(14)
        .align_x(Alignment::Center),
    )
    .padding(Padding::new(44.0))
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .style(theme::surface_card)
    .into()
}

fn view_instance_icon_tile<'a>(
    app: &'a KosterApp,
    inst: &'a InstanceConfig,
    size: f32,
) -> Element<'a, Message> {
    if let Some(cached) = app.instance_icons.get(&inst.id) {
        let media: Element<'a, Message> = match cached {
            CachedImage::Raster(handle) => image(handle.clone())
                .width(Length::Fixed(size))
                .height(Length::Fixed(size))
                .content_fit(ContentFit::Cover)
                .into(),
            CachedImage::Svg(handle) => svg(handle.clone())
                .width(Length::Fixed(size))
                .height(Length::Fixed(size))
                .content_fit(ContentFit::Contain)
                .into(),
        };

        return container(media)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .center_x(Length::Fixed(size))
            .center_y(Length::Fixed(size))
            .clip(true)
            .style(theme::icon_tile_container)
            .into();
    }

    let loader_color = loader_accent_color(&inst.loader);
    let icon_sz = (size * 0.46).clamp(18.0, 32.0);
    container(icons::icon(icons::LAYERS, icon_sz, loader_color))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(theme::loader_tile(loader_color))
        .into()
}

fn loader_badge_style(loader: &ModLoader) -> fn(&iced::Theme) -> container::Style {
    match loader {
        ModLoader::Vanilla => theme::pill_success,
        ModLoader::Fabric { .. } => theme::pill_purple,
        ModLoader::NeoForge { .. } => theme::pill_info,
        ModLoader::Forge { .. } => theme::pill_accent,
    }
}

fn loader_accent_color(loader: &ModLoader) -> Color {
    match loader {
        ModLoader::Vanilla => theme::SUCCESS,
        ModLoader::Fabric { .. } => theme::PURPLE,
        ModLoader::NeoForge { .. } => theme::INFO,
        ModLoader::Forge { .. } => theme::ACCENT,
    }
}

// ---------------------------------------------------------------------------
// Level 1: Spacious Gaming Grid ("Мои сборки")
// ---------------------------------------------------------------------------

fn view_instances_grid(app: &KosterApp) -> Element<'_, Message> {
    let cols = if app.instances.len() > 4 { 3 } else { 2 };
    let mut grid = column![].spacing(14).width(Length::Fill);

    for chunk in app.instances.chunks(cols) {
        let mut grid_row = row![].spacing(14).width(Length::Fill);
        for inst in chunk {
            grid_row = grid_row.push(
                container(view_grid_card(app, inst))
                    .width(Length::FillPortion(1)),
            );
        }
        // Keep trailing row card widths aligned identically to full rows
        for _ in chunk.len()..cols {
            grid_row = grid_row.push(space().width(Length::FillPortion(1)));
        }
        grid = grid.push(grid_row);
    }

    column![
        view_grid_header(app.instances.len()),
        scrollable(grid.padding(Padding {
            top: 2.0,
            right: 8.0,
            bottom: 8.0,
            left: 0.0,
        }))
        .height(Length::Fill),
    ]
    .spacing(16)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn view_grid_card<'a>(app: &'a KosterApp, inst: &'a InstanceConfig) -> Element<'a, Message> {
    let meta = app.instance_card_meta.get(&inst.id);
    let is_this_active = app.is_instance_running_or_preparing(&inst.id);
    let any_launch_active = app.is_launch_active();

    let tile = view_instance_icon_tile(app, inst, 48.0);

    let mut pills = row![
        container(
            text(format!("MC {}", inst.mc_version))
                .font(theme::FONT_MEDIUM)
                .size(11)
        )
        .padding([3, 9])
        .style(theme::pill_muted),
        container(
            text(inst.loader.kind_name())
                .font(theme::FONT_MEDIUM)
                .size(11)
        )
        .padding([3, 9])
        .style(loader_badge_style(&inst.loader)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if meta.is_some_and(|m| m.is_optimized_up_to_date) {
        pills = pills.push(
            container(
                row![
                    icons::icon(icons::CHECK, 11.0, theme::SUCCESS),
                    text("Оптимизировано").font(theme::FONT_MEDIUM).size(11),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([3, 9])
            .style(theme::pill_success),
        );
    }

    let card_body_btn = button(
        row![
            tile,
            column![
                text(&inst.name)
                    .font(theme::FONT_SEMIBOLD)
                    .size(16)
                    .color(theme::TEXT_PRIMARY),
                pills.wrap().vertical_spacing(4),
            ]
            .spacing(7)
            .width(Length::Fill),
        ]
        .spacing(14)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([10, 10])
    .width(Length::Fill)
    .style(theme::catalog_card_body_button)
    .on_press(Message::OpenInstanceDetail(inst.id.clone()));

    let stats_text = if let Some(m) = meta {
        let total_other = m.resourcepacks_count + m.shaders_count;
        if !matches!(inst.loader, ModLoader::Vanilla) || m.mods_count > 0 {
            if total_other > 0 {
                format!("{} · +{} пак.", format_mods_count(m.mods_count), total_other)
            } else {
                format_mods_count(m.mods_count)
            }
        } else if total_other > 0 {
            format!("Файлов контента: {total_other}")
        } else {
            let ram_gb = f64::from(inst.memory_mb.unwrap_or(app.config.default_memory_mb)) / 1024.0;
            format!("Ванилла · {ram_gb:.1} ГБ RAM")
        }
    } else {
        "Нажмите, чтобы открыть".to_string()
    };

    let play_action_btn: Element<'a, Message> = if is_this_active {
        button(
            row![
                icons::icon(icons::STOP, 13.0, theme::ERROR),
                text("Стоп").font(theme::FONT_SEMIBOLD).size(13),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 16])
        .style(theme::danger_button)
        .on_press(Message::StopActiveLaunch)
        .into()
    } else {
        let mut btn = button(
            row![
                icons::icon(
                    icons::PLAY,
                    13.0,
                    if any_launch_active {
                        theme::TEXT_MUTED
                    } else {
                        theme::TEXT_ON_PLAY
                    },
                ),
                text("Играть").font(theme::FONT_SEMIBOLD).size(13),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 18])
        .style(theme::play_button);
        if !any_launch_active {
            btn = btn.on_press(Message::QuickLaunchInstance(inst.id.clone()));
        }
        btn.into()
    };

    let footer = row![
        row![
            icons::icon(icons::PACKAGE, 13.0, theme::TEXT_MUTED),
            text(stats_text)
                .font(theme::FONT_MEDIUM)
                .size(12)
                .color(theme::TEXT_MUTED),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill),
        play_action_btn,
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .padding([4, 8]);

    container(
        column![
            card_body_btn,
            rule::horizontal(1).style(theme::divider_style),
            footer,
        ]
        .spacing(8)
        .width(Length::Fill),
    )
    .padding(Padding::new(10.0))
    .width(Length::Fill)
    .style(theme::surface_card)
    .into()
}

// ---------------------------------------------------------------------------
// Level 2: Full-Width Instance Detail Page (Content | Optimization | Settings)
// ---------------------------------------------------------------------------

fn view_instance_detail_page<'a>(
    app: &'a KosterApp,
    inst: &'a InstanceConfig,
    editor: &'a InstanceEditorForm,
) -> Element<'a, Message> {
    let loader_color = loader_accent_color(&inst.loader);
    let effective_ram = inst.memory_mb.unwrap_or(app.config.default_memory_mb);
    let ram_gb = f64::from(effective_ram) / 1024.0;
    let is_this_active = app.is_instance_running_or_preparing(&inst.id);
    let any_launch_active = app.is_launch_active();
    let is_optimized = app.is_selected_optimized_up_to_date();

    // Top bar: Back to Grid + quick folder/duplicate/delete tools
    let top_nav = row![
        button(
            row![
                icons::icon(icons::ARROW_LEFT, 15.0, theme::TEXT_SECONDARY),
                text("Все сборки").font(theme::FONT_MEDIUM).size(13),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::ghost_button)
        .on_press(Message::BackToInstancesGrid),
        space::horizontal(),
        button(
            row![
                icons::icon(icons::FOLDER, 14.0, theme::TEXT_SECONDARY),
                text("Папка").font(theme::FONT_MEDIUM).size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(Message::OpenInstanceFolder),
        button(
            row![
                icons::icon(icons::COPY, 14.0, theme::TEXT_SECONDARY),
                text("Дублировать").font(theme::FONT_MEDIUM).size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(Message::OpenDuplicatePanel),
        button(
            row![
                icons::icon(icons::TRASH, 14.0, theme::ERROR),
                text("Удалить").font(theme::FONT_MEDIUM).size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::danger_button)
        .on_press(Message::RequestDeleteInstance(inst.id.clone())),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Full-width gradient Hero Banner with clickable custom icon tile
    let hero_tile = button(view_instance_icon_tile(app, inst, 60.0))
        .padding(0)
        .style(theme::catalog_card_body_button)
        .on_press(Message::PickInstanceIcon);

    let mut hero_pills = row![
        container(
            text(format!("MC {}", inst.mc_version))
                .font(theme::FONT_SEMIBOLD)
                .size(11)
        )
        .padding([3, 10])
        .style(theme::pill_accent),
        container(
            text(inst.loader.to_string())
                .font(theme::FONT_MEDIUM)
                .size(11)
        )
        .padding([3, 10])
        .style(loader_badge_style(&inst.loader)),
        container(
            text(format!("RAM {ram_gb:.1} ГБ"))
                .font(theme::FONT_MEDIUM)
                .size(11)
        )
        .padding([3, 10])
        .style(theme::pill_muted),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    if is_optimized {
        hero_pills = hero_pills.push(
            button(
                row![
                    icons::icon(icons::CHECK, 12.0, theme::SUCCESS),
                    text("Оптимизировано")
                        .font(theme::FONT_SEMIBOLD)
                        .size(11)
                        .color(theme::SUCCESS),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([3, 10])
            .style(theme::ghost_button)
            .on_press(Message::SelectInstanceDetailTab(
                InstanceDetailTab::Optimization,
            )),
        );
    }

    let hero_play_btn: Element<'a, Message> = if is_this_active {
        button(
            row![
                icons::icon(icons::STOP, 16.0, theme::ERROR),
                text("Остановить").font(theme::FONT_BOLD).size(15),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([12, 26])
        .style(theme::danger_button)
        .on_press(Message::StopActiveLaunch)
        .into()
    } else {
        let mut btn = button(
            row![
                icons::icon(
                    icons::PLAY,
                    16.0,
                    if any_launch_active {
                        theme::TEXT_MUTED
                    } else {
                        theme::TEXT_ON_PLAY
                    },
                ),
                text("Играть").font(theme::FONT_BOLD).size(15),
            ]
            .spacing(9)
            .align_y(Alignment::Center),
        )
        .padding([12, 30])
        .style(theme::play_button);
        if !any_launch_active {
            btn = btn.on_press(Message::LaunchSelectedInstance);
        }
        btn.into()
    };

    let mut hero_inner = column![
        row![
            hero_tile,
            column![
                text(&inst.name)
                    .font(theme::FONT_BOLD)
                    .size(24)
                    .color(theme::TEXT_PRIMARY),
                hero_pills.wrap().vertical_spacing(4),
            ]
            .spacing(7)
            .width(Length::Fill),
            hero_play_btn,
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .spacing(12);

    // Live launch progress / running banner inside hero
    match &app.process_state {
        ProcessState::Preparing {
            stage,
            current,
            total,
            ..
        } if is_this_active => {
            let ratio = if *total > 0 {
                (*current as f32 / *total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            hero_inner = hero_inner.push(
                container(
                    column![
                        row![
                            text(stage)
                                .font(theme::FONT_MEDIUM)
                                .size(12)
                                .color(theme::TEXT_PRIMARY)
                                .width(Length::Fill),
                            button(
                                row![
                                    icons::icon(icons::TERMINAL, 12.0, theme::ACCENT),
                                    text("Консоль").font(theme::FONT_MEDIUM).size(12),
                                ]
                                .spacing(5)
                                .align_y(Alignment::Center),
                            )
                            .padding([3, 9])
                            .style(theme::ghost_button)
                            .on_press(Message::SelectTab(Tab::Console)),
                        ]
                        .align_y(Alignment::Center),
                        progress_bar(0.0..=1.0, ratio)
                            .girth(6)
                            .style(theme::progress_bar_style),
                    ]
                    .spacing(8),
                )
                .padding([10, 12])
                .width(Length::Fill)
                .style(theme::subtle_panel),
            );
        }
        ProcessState::Running { pid, instance_name } if is_this_active => {
            hero_inner = hero_inner.push(
                container(
                    row![
                        container(text("LIVE").font(theme::FONT_BOLD).size(10))
                            .padding([2, 8])
                            .style(theme::pill_success),
                        text(format!("Запущена «{instance_name}» · PID {pid}"))
                            .font(theme::FONT_MEDIUM)
                            .size(12)
                            .color(theme::TEXT_PRIMARY)
                            .width(Length::Fill),
                        button(
                            row![
                                icons::icon(icons::TERMINAL, 12.0, theme::TEXT_PRIMARY),
                                text("Консоль").font(theme::FONT_MEDIUM).size(12),
                            ]
                            .spacing(5)
                            .align_y(Alignment::Center),
                        )
                        .padding([5, 10])
                        .style(theme::secondary_button)
                        .on_press(Message::SelectTab(Tab::Console)),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([10, 12])
                .width(Length::Fill)
                .style(theme::subtle_panel),
            );
        }
        _ => {}
    }

    let hero_banner = container(hero_inner)
        .padding([18, 22])
        .width(Length::Fill)
        .style(theme::hero_card(loader_color));

    // Inline duplicate / delete confirmation drawers
    let mut page_col = column![top_nav, hero_banner]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill);

    if app.show_duplicate_panel {
        page_col = page_col.push(
            container(
                column![
                    text("Дублирование сборки")
                        .font(theme::FONT_SEMIBOLD)
                        .size(14)
                        .color(theme::TEXT_PRIMARY),
                    text("Копируются instance.json и вся папка game/ (моды, миры, настройки).")
                        .size(12)
                        .color(theme::TEXT_MUTED),
                    row![
                        text_input("Название копии", &app.duplicate_name_input)
                            .on_input(Message::DuplicateNameChanged)
                            .on_submit(Message::ConfirmDuplicateInstance)
                            .padding([8, 12])
                            .style(theme::input_style)
                            .width(Length::Fill),
                        button(text("Создать").font(theme::FONT_SEMIBOLD).size(13))
                            .padding([8, 16])
                            .style(theme::primary_button)
                            .on_press(Message::ConfirmDuplicateInstance),
                        button(text("Отмена").font(theme::FONT_MEDIUM).size(13))
                            .padding([8, 12])
                            .style(theme::ghost_button)
                            .on_press(Message::CancelDuplicatePanel),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                ]
                .spacing(8),
            )
            .padding(Padding::new(14.0))
            .width(Length::Fill)
            .style(theme::surface_card),
        );
    }

    if app.confirm_delete_id.as_deref() == Some(inst.id.as_str()) {
        page_col = page_col.push(
            container(
                column![
                    row![
                        icons::icon(icons::ALERT_TRIANGLE, 15.0, theme::ERROR),
                        text(format!("Удалить сборку «{}»?", inst.name))
                            .font(theme::FONT_SEMIBOLD)
                            .size(14)
                            .color(theme::ERROR),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    text("Все файлы сборки, включая моды, миры и конфиги, будут удалены безвозвратно.")
                        .size(12)
                        .color(theme::TEXT_SECONDARY),
                    row![
                        button(text("Да, удалить").font(theme::FONT_SEMIBOLD).size(13))
                            .padding([7, 16])
                            .style(theme::danger_button)
                            .on_press(Message::ConfirmDeleteInstance),
                        button(text("Отмена").font(theme::FONT_MEDIUM).size(13))
                            .padding([7, 13])
                            .style(theme::secondary_button)
                            .on_press(Message::CancelDeleteInstance),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
            )
            .padding(Padding::new(14.0))
            .width(Length::Fill)
            .style(theme::conflict_box(true)),
        );
    }

    // 4 clear inner tabs: Контент | Миры | Оптимизация | Настройки
    let (mods_n, rp_n, sh_n) = app.selected_content_counts();
    let total_content_n = mods_n + rp_n + sh_n;
    let worlds_n = app.selected_worlds_count();

    let mut content_tab_row = row![
        icons::icon(
            icons::PACKAGE,
            14.0,
            if app.instance_detail_tab == InstanceDetailTab::Content {
                theme::ACCENT
            } else {
                theme::TEXT_MUTED
            },
        ),
        text(format!("Контент ({total_content_n})"))
            .font(if app.instance_detail_tab == InstanceDetailTab::Content {
                theme::FONT_SEMIBOLD
            } else {
                theme::FONT_MEDIUM
            })
            .size(13),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if !app.installed_conflicts.is_empty() {
        content_tab_row = content_tab_row.push(
            container(
                text(format!("!{}", app.installed_conflicts.len()))
                    .font(theme::FONT_BOLD)
                    .size(10),
            )
            .padding([1, 6])
            .style(theme::pill_error),
        );
    }

    let worlds_tab_row = row![
        icons::icon(
            icons::MAP,
            14.0,
            if app.instance_detail_tab == InstanceDetailTab::Worlds {
                theme::ACCENT
            } else {
                theme::TEXT_MUTED
            },
        ),
        text(format!("Миры ({worlds_n})"))
            .font(if app.instance_detail_tab == InstanceDetailTab::Worlds {
                theme::FONT_SEMIBOLD
            } else {
                theme::FONT_MEDIUM
            })
            .size(13),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut opt_tab_row = row![
        icons::icon(
            icons::SPARKLES,
            14.0,
            if app.instance_detail_tab == InstanceDetailTab::Optimization {
                theme::ACCENT
            } else if is_optimized {
                theme::SUCCESS
            } else {
                theme::TEXT_MUTED
            },
        ),
        text("Оптимизация")
            .font(if app.instance_detail_tab == InstanceDetailTab::Optimization {
                theme::FONT_SEMIBOLD
            } else {
                theme::FONT_MEDIUM
            })
            .size(13),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if is_optimized {
        opt_tab_row = opt_tab_row.push(icons::icon(icons::CHECK, 12.0, theme::SUCCESS));
    }

    let settings_tab_row = row![
        icons::icon(
            icons::SLIDERS,
            14.0,
            if app.instance_detail_tab == InstanceDetailTab::Settings {
                theme::ACCENT
            } else {
                theme::TEXT_MUTED
            },
        ),
        text("Настройки")
            .font(if app.instance_detail_tab == InstanceDetailTab::Settings {
                theme::FONT_SEMIBOLD
            } else {
                theme::FONT_MEDIUM
            })
            .size(13),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let tabs_bar = container(
        row![
            button(content_tab_row)
                .padding([7, 15])
                .style(theme::segmented_button(
                    app.instance_detail_tab == InstanceDetailTab::Content
                ))
                .on_press(Message::SelectInstanceDetailTab(InstanceDetailTab::Content)),
            button(worlds_tab_row)
                .padding([7, 15])
                .style(theme::segmented_button(
                    app.instance_detail_tab == InstanceDetailTab::Worlds
                ))
                .on_press(Message::SelectInstanceDetailTab(InstanceDetailTab::Worlds)),
            button(opt_tab_row)
                .padding([7, 15])
                .style(theme::segmented_button(
                    app.instance_detail_tab == InstanceDetailTab::Optimization
                ))
                .on_press(Message::SelectInstanceDetailTab(
                    InstanceDetailTab::Optimization
                )),
            button(settings_tab_row)
                .padding([7, 15])
                .style(theme::segmented_button(
                    app.instance_detail_tab == InstanceDetailTab::Settings
                ))
                .on_press(Message::SelectInstanceDetailTab(InstanceDetailTab::Settings)),
        ]
        .spacing(4),
    )
    .padding(Padding::new(4.0))
    .style(theme::segmented_track);

    let tab_body: Element<'a, Message> = match app.instance_detail_tab {
        InstanceDetailTab::Content => view_instance_content_tab(app, inst),
        InstanceDetailTab::Worlds => view_instance_worlds_tab(app),
        InstanceDetailTab::Optimization => view_instance_optimization_tab(app, inst),
        InstanceDetailTab::Settings => view_instance_settings_tab(app, inst, editor),
    };

    page_col = page_col.push(tabs_bar).push(tab_body);
    page_col.into()
}

// ---------------------------------------------------------------------------
// Inner Tab 1: "Контент" (Modrinth App style content manager inside instance)
// ---------------------------------------------------------------------------

fn view_instance_content_tab<'a>(
    app: &'a KosterApp,
    inst: &'a InstanceConfig,
) -> Element<'a, Message> {
    let (mods_n, rp_n, sh_n) = app.selected_content_counts();

    let kind_count = |k: ContentKind| match k {
        ContentKind::Mods => mods_n,
        ContentKind::Modpacks => 0,
        ContentKind::ResourcePacks => rp_n,
        ContentKind::Shaders => sh_n,
    };

    let mut sub_switcher = row![].spacing(4);
    for kind in ContentKind::INSTANCE_CONTENT {
        let active = app.catalog_kind == kind;
        sub_switcher = sub_switcher.push(
            button(
                text(format!("{} ({})", kind.label_ru(), kind_count(kind)))
                    .font(if active {
                        theme::FONT_SEMIBOLD
                    } else {
                        theme::FONT_MEDIUM
                    })
                    .size(12),
            )
            .padding([6, 12])
            .style(theme::segmented_button(active))
            .on_press(Message::InstanceContentKindSelected(kind)),
        );
    }

    let mut toolbar = row![
        container(sub_switcher)
            .padding(Padding::new(3.0))
            .style(theme::segmented_track),
        text_input("Поиск среди установленных...", &app.instance_content_filter)
            .on_input(Message::InstanceContentFilterChanged)
            .padding([7, 12])
            .style(theme::input_style)
            .width(Length::Fill),
        button(
            row![
                icons::icon(icons::PLUS, 14.0, theme::TEXT_PRIMARY),
                text("Добавить из каталога")
                    .font(theme::FONT_SEMIBOLD)
                    .size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 14])
        .style(theme::primary_button)
        .on_press(Message::OpenCatalogForSelected(app.catalog_kind)),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if app.catalog_kind == ContentKind::Mods && !matches!(inst.loader, ModLoader::Vanilla) {
        let mut skins_btn = button(
            row![
                icons::icon(icons::USER, 13.0, theme::TEXT_SECONDARY),
                text("Скины (CSL)").font(theme::FONT_MEDIUM).size(12),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .style(theme::secondary_button);
        if !app.mods_preset_busy {
            skins_btn = skins_btn.on_press(Message::InstallSkinsModPreset);
        }
        toolbar = toolbar.push(skins_btn);
    }

    if !app.installed_content.is_empty() {
        let mut check_btn = button(
            row![
                icons::icon(icons::REFRESH, 13.0, theme::TEXT_SECONDARY),
                text(if app.updates_checking {
                    "Проверка..."
                } else {
                    "Обновления"
                })
                .font(theme::FONT_MEDIUM)
                .size(12),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .style(theme::secondary_button);
        if !app.updates_checking && !app.updating_all && app.updating_filename.is_none() {
            check_btn = check_btn.on_press(Message::CheckUpdates);
        }
        toolbar = toolbar.push(check_btn);

        if !app.available_updates.is_empty() {
            let mut upd_all_btn = button(
                row![
                    icons::icon(icons::DOWNLOAD, 13.0, theme::TEXT_PRIMARY),
                    text(if app.updating_all {
                        "Обновление...".to_string()
                    } else {
                        format!("Обновить всё ({})", app.available_updates.len())
                    })
                    .font(theme::FONT_SEMIBOLD)
                    .size(12),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([8, 13])
            .style(theme::primary_button);
            if !app.updating_all && app.updating_filename.is_none() && !app.updates_checking {
                upd_all_btn = upd_all_btn.on_press(Message::ApplyAllUpdates);
            }
            toolbar = toolbar.push(upd_all_btn);
        }
    }

    let mut col = column![toolbar]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill);

    // Compact Vanilla -> Fabric 1-click switch card when on Mods sub-tab
    if app.catalog_kind == ContentKind::Mods && matches!(inst.loader, ModLoader::Vanilla) {
        col = col.push(
            container(
                row![
                    icons::icon(icons::LAYERS, 22.0, theme::PURPLE),
                    column![
                        text("Vanilla не поддерживает моды")
                            .font(theme::FONT_SEMIBOLD)
                            .size(14)
                            .color(theme::TEXT_PRIMARY),
                        text("Переведите сборку на Fabric в один клик (ресурспаки и шейдеры работают и на Vanilla).")
                            .size(12)
                            .color(theme::TEXT_MUTED),
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                    button(
                        row![
                            icons::icon(icons::SPARKLES, 14.0, theme::TEXT_PRIMARY),
                            text("Перевести на Fabric")
                                .font(theme::FONT_SEMIBOLD)
                                .size(12),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 14])
                    .style(theme::primary_button)
                    .on_press(Message::SwitchSelectedToFabric),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
            )
            .padding([14, 16])
            .width(Length::Fill)
            .style(theme::surface_card),
        );
    }

    // Conflict detector card directly inside the instance Content tab
    if app.catalog_kind == ContentKind::Mods
        && let Some(conflict_card) = view_conflicts_card(app)
    {
        col = col.push(conflict_card);
    }

    // Filtered installed list
    let filter_low = app.instance_content_filter.trim().to_ascii_lowercase();
    let filtered: Vec<_> = app
        .installed_content
        .iter()
        .filter(|entry| {
            if filter_low.is_empty() {
                return true;
            }
            let fname_match = entry.filename.to_ascii_lowercase().contains(&filter_low);
            let name_match = entry
                .meta
                .as_ref()
                .is_some_and(|m| m.name.to_ascii_lowercase().contains(&filter_low));
            fname_match || name_match
        })
        .collect();

    if app.installed_content.is_empty() {
        col = col.push(
            container(
                column![
                    icons::icon(icons::PACKAGE, 36.0, theme::TEXT_MUTED),
                    text(format!(
                        "Здесь пока нет установленных файлов ({})",
                        app.catalog_kind.label_ru()
                    ))
                    .font(theme::FONT_SEMIBOLD)
                    .size(15)
                    .color(theme::TEXT_PRIMARY),
                    text("Нажмите «+ Добавить из каталога», чтобы подобрать моды, ресурспаки или шейдеры с Modrinth и CurseForge.")
                        .size(12)
                        .color(theme::TEXT_MUTED),
                    button(
                        row![
                            icons::icon(icons::COMPASS, 14.0, theme::TEXT_PRIMARY),
                            text("Открыть каталог")
                                .font(theme::FONT_SEMIBOLD)
                                .size(13),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                    )
                    .padding([9, 18])
                    .style(theme::primary_button)
                    .on_press(Message::OpenCatalogForSelected(app.catalog_kind)),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .padding(Padding::new(34.0))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(theme::surface_card),
        );
    } else if filtered.is_empty() {
        col = col.push(
            container(
                text(format!(
                    "По фильтру «{}» ничего не найдено",
                    app.instance_content_filter.trim()
                ))
                .size(13)
                .color(theme::TEXT_MUTED),
            )
            .padding(Padding::new(28.0))
            .width(Length::Fill)
            .center_x(Length::Fill)
            .style(theme::surface_card),
        );
    } else {
        let mut list = column![].spacing(8).width(Length::Fill);
        for entry in filtered {
            list = list.push(view_installed_row(app, entry));
        }
        col = col.push(
            scrollable(list.padding(Padding {
                top: 0.0,
                right: 8.0,
                bottom: 8.0,
                left: 0.0,
            }))
            .height(Length::Fill),
        );
    }

    col.into()
}

// ---------------------------------------------------------------------------
// Inner Tab 2: "Миры" (Instance Saves Manager + Map ZIP/Folder Importer)
// ---------------------------------------------------------------------------

fn view_instance_worlds_tab(app: &KosterApp) -> Element<'_, Message> {
    let toolbar = row![
        button(
            row![
                icons::icon(icons::ARCHIVE, 14.0, theme::TEXT_PRIMARY),
                text("Импортировать карту (.zip)")
                    .font(theme::FONT_SEMIBOLD)
                    .size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 14])
        .style(theme::primary_button)
        .on_press(Message::PickWorldZipForSelected),
        button(
            row![
                icons::icon(icons::FOLDER, 14.0, theme::TEXT_SECONDARY),
                text("Импортировать папку мира")
                    .font(theme::FONT_MEDIUM)
                    .size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 13])
        .style(theme::secondary_button)
        .on_press(Message::PickWorldFolderForSelected),
        space::horizontal(),
        button(
            row![
                icons::icon(icons::FOLDER, 13.0, theme::TEXT_SECONDARY),
                text("Папка saves").font(theme::FONT_MEDIUM).size(12),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(Message::OpenSavesFolder),
        button(icons::icon(icons::REFRESH, 14.0, theme::TEXT_SECONDARY))
            .padding([7, 9])
            .style(theme::secondary_button)
            .on_press(Message::RefreshInstanceWorlds),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut col = column![toolbar]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(world_name) = &app.confirm_delete_world {
        col = col.push(
            container(
                column![
                    row![
                        icons::icon(icons::ALERT_TRIANGLE, 15.0, theme::ERROR),
                        text(format!("Удалить мир «{world_name}»?"))
                            .font(theme::FONT_SEMIBOLD)
                            .size(14)
                            .color(theme::ERROR),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    text("Папка мира в saves/ будет удалена безвозвратно.")
                        .size(12)
                        .color(theme::TEXT_SECONDARY),
                    row![
                        button(text("Да, удалить").font(theme::FONT_SEMIBOLD).size(12))
                            .padding([7, 15])
                            .style(theme::danger_button)
                            .on_press(Message::ConfirmDeleteWorld),
                        button(text("Отмена").font(theme::FONT_MEDIUM).size(12))
                            .padding([7, 13])
                            .style(theme::secondary_button)
                            .on_press(Message::CancelDeleteWorld),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
            )
            .padding(Padding::new(14.0))
            .width(Length::Fill)
            .style(theme::conflict_box(true)),
        );
    }

    if app.instance_worlds.is_empty() {
        col = col.push(
            container(
                column![
                    icons::icon(icons::MAP, 38.0, theme::TEXT_MUTED),
                    text("В этой сборке пока нет миров")
                        .font(theme::FONT_SEMIBOLD)
                        .size(15)
                        .color(theme::TEXT_PRIMARY),
                    text("Запустите игру или импортируйте готовую карту из .zip архива или папки.")
                        .size(12)
                        .color(theme::TEXT_MUTED),
                    button(
                        row![
                            icons::icon(icons::ARCHIVE, 14.0, theme::TEXT_PRIMARY),
                            text("Импортировать карту (.zip)")
                                .font(theme::FONT_SEMIBOLD)
                                .size(13),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                    )
                    .padding([9, 18])
                    .style(theme::primary_button)
                    .on_press(Message::PickWorldZipForSelected),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .padding(Padding::new(34.0))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(theme::surface_card),
        );
    } else {
        let mut list = column![].spacing(8).width(Length::Fill);
        for world in &app.instance_worlds {
            list = list.push(view_world_row(app, world));
        }
        col = col.push(
            scrollable(list.padding(Padding {
                top: 0.0,
                right: 8.0,
                bottom: 8.0,
                left: 0.0,
            }))
            .height(Length::Fill),
        );
    }

    col.into()
}

fn view_world_row<'a>(app: &'a KosterApp, world: &'a InstanceWorldEntry) -> Element<'a, Message> {
    let icon_tile: Element<'a, Message> = if let Some(cached) = app.world_icons.get(&world.path) {
        let media: Element<'a, Message> = match cached {
            CachedImage::Raster(handle) => image(handle.clone())
                .width(Length::Fixed(48.0))
                .height(Length::Fixed(48.0))
                .content_fit(ContentFit::Cover)
                .into(),
            CachedImage::Svg(handle) => svg(handle.clone())
                .width(Length::Fixed(48.0))
                .height(Length::Fixed(48.0))
                .content_fit(ContentFit::Contain)
                .into(),
        };
        container(media)
            .width(Length::Fixed(48.0))
            .height(Length::Fixed(48.0))
            .center_x(Length::Fixed(48.0))
            .center_y(Length::Fixed(48.0))
            .clip(true)
            .style(theme::icon_tile_container)
            .into()
    } else {
        container(icons::icon(icons::MAP, 22.0, theme::TEXT_MUTED))
            .width(Length::Fixed(48.0))
            .height(Length::Fixed(48.0))
            .center_x(Length::Fixed(48.0))
            .center_y(Length::Fixed(48.0))
            .style(theme::icon_tile_container)
            .into()
    };

    let size_str = format_world_size(world.size_bytes);
    let meta_str = match world.modified_unix {
        Some(ts) => format!("{size_str} · обновлён {}", format_unix_date(ts)),
        None => size_str,
    };

    container(
        row![
            icon_tile,
            column![
                text(&world.folder_name)
                    .font(theme::FONT_SEMIBOLD)
                    .size(15)
                    .color(theme::TEXT_PRIMARY),
                text(meta_str).size(12).color(theme::TEXT_MUTED),
            ]
            .spacing(3)
            .width(Length::Fill),
            button(
                row![
                    icons::icon(icons::FOLDER, 13.0, theme::TEXT_SECONDARY),
                    text("Папка").font(theme::FONT_MEDIUM).size(12),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([6, 11])
            .style(theme::secondary_button)
            .on_press(Message::OpenWorldFolder(world.path.clone())),
            button(
                row![
                    icons::icon(icons::TRASH, 13.0, theme::ERROR),
                    text("Удалить").font(theme::FONT_MEDIUM).size(12),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([6, 11])
            .style(theme::danger_button)
            .on_press(Message::RequestDeleteWorld(world.folder_name.clone())),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([10, 14])
    .width(Length::Fill)
    .style(theme::surface_card)
    .into()
}

fn format_world_size(bytes: u64) -> String {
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

/// Formats a Unix timestamp (seconds) as `DD.MM.YYYY` without external datetime crates.
fn format_unix_date(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    // Civil date from days since 1970-01-01 (Howard Hinnant's exact algorithm)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{d:02}.{m:02}.{year:04}")
}

// ---------------------------------------------------------------------------
// Inner Tab 3: "Оптимизация" (Idempotent status card vs preview + apply)
// ---------------------------------------------------------------------------

fn view_instance_optimization_tab<'a>(
    app: &'a KosterApp,
    inst: &'a InstanceConfig,
) -> Element<'a, Message> {
    let mut col = column![].spacing(14).width(Length::Fill);

    // 1. Hardware Profile Card
    let hw_card: Element<'a, Message> = if let Some(hw) = &app.hardware {
        let tier = classify_hardware(hw);
        let gpu_label = match &hw.primary_gpu {
            Some(gpu) => match gpu.vram_mb {
                Some(vram) => format!("{} ({:.1} ГБ VRAM)", gpu.name, vram as f64 / 1024.0),
                None => gpu.name.clone(),
            },
            None => "Не определена".to_string(),
        };

        container(
            column![
                row![
                    icons::icon(icons::SPARKLES, 16.0, theme::ACCENT),
                    text("Профиль вашего ПК")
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
                .spacing(8)
                .align_y(Alignment::Center),
                kv_row(
                    "Процессор",
                    format!(
                        "{} ({} ядер / {} потоков)",
                        hw.cpu_brand, hw.physical_cores, hw.logical_cores
                    ),
                ),
                kv_row(
                    "Оперативная память",
                    format!(
                        "{:.1} ГБ ({} МБ)",
                        hw.total_ram_mb as f64 / 1024.0,
                        hw.total_ram_mb
                    ),
                ),
                kv_row(
                    "Видеокарта",
                    format!(
                        "{gpu_label}{}",
                        if hw.has_hybrid_graphics {
                            " · гибридная графика"
                        } else {
                            ""
                        }
                    ),
                ),
            ]
            .spacing(8),
        )
        .padding(Padding::new(18.0))
        .width(Length::Fill)
        .style(theme::surface_card)
        .into()
    } else {
        container(
            text("Определение характеристик ПК для умной оптимизации...")
                .size(13)
                .color(theme::TEXT_MUTED),
        )
        .padding(Padding::new(18.0))
        .width(Length::Fill)
        .style(theme::surface_card)
        .into()
    };

    col = col.push(hw_card);

    // 2. Idempotent Status Card OR Preview + Apply Card
    if let Some(backup) = &app.selected_opt_backup
        && backup.is_up_to_date_for(inst)
    {
        col = col.push(view_optimized_status_card(app, inst, backup));
    } else {
        col = col.push(view_optimization_preview_card(app, inst));
    }

    scrollable(col.padding(Padding {
        top: 0.0,
        right: 8.0,
        bottom: 8.0,
        left: 0.0,
    }))
    .height(Length::Fill)
    .into()
}

fn view_optimized_status_card<'a>(
    app: &'a KosterApp,
    inst: &'a InstanceConfig,
    backup: &'a OptimizationBackup,
) -> Element<'a, Message> {
    let tier_str = backup.applied_tier.as_deref().unwrap_or("Авто");
    let ram_str = backup
        .applied_ram_mb
        .or(inst.memory_mb)
        .map(|mb| format!("{mb} МБ"))
        .unwrap_or_else(|| format!("{} МБ", app.config.default_memory_mb));
    let gc_str = backup.applied_gc.as_deref().unwrap_or("Авто GC");
    let rd_str = backup
        .applied_render_distance
        .as_deref()
        .map(|d| format!("{d} чанков"))
        .unwrap_or_else(|| "Авто".to_string());

    let mut content = column![
        row![
            container(icons::icon(icons::CHECK, 16.0, theme::SUCCESS))
                .width(Length::Fixed(32.0))
                .height(Length::Fixed(32.0))
                .center_x(Length::Fixed(32.0))
                .center_y(Length::Fixed(32.0))
                .style(theme::pill_success),
            column![
                text("Сборка оптимизирована под ваш ПК")
                    .font(theme::FONT_BOLD)
                    .size(16)
                    .color(theme::TEXT_PRIMARY),
                text(format!(
                    "Параметры актуальны для MC {} · {}",
                    inst.mc_version,
                    inst.loader.kind_name()
                ))
                .size(12)
                .color(theme::TEXT_SECONDARY),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        row![
            metric_chip("Профиль", tier_str),
            metric_chip("RAM", &ram_str),
            metric_chip("Сборщик GC", gc_str),
            metric_chip("Прорисовка", &rd_str),
        ]
        .spacing(10)
        .wrap()
        .vertical_spacing(8),
    ]
    .spacing(14);

    if !backup.installed_mod_names.is_empty() {
        let mut chips = row![].spacing(6).align_y(Alignment::Center);
        for slug in &backup.installed_mod_names {
            chips = chips.push(
                container(
                    text(pretty_opt_mod_name(slug))
                        .font(theme::FONT_MEDIUM)
                        .size(11),
                )
                .padding([4, 10])
                .style(theme::pill_purple),
            );
        }

        content = content.push(
            container(
                column![
                    row![
                        text(format!(
                            "Установленные моды оптимизации ({})",
                            backup.installed_mod_names.len()
                        ))
                        .font(theme::FONT_SEMIBOLD)
                        .size(13)
                        .color(theme::TEXT_PRIMARY)
                        .width(Length::Fill),
                        button(
                            row![
                                text("Посмотреть в Контенте")
                                    .font(theme::FONT_MEDIUM)
                                    .size(12),
                                icons::icon(icons::ARROW_RIGHT, 13.0, theme::ACCENT),
                            ]
                            .spacing(5)
                            .align_y(Alignment::Center),
                        )
                        .padding([4, 10])
                        .style(theme::ghost_button)
                        .on_press(Message::OpenInstanceModsContent),
                    ]
                    .align_y(Alignment::Center),
                    chips.wrap().vertical_spacing(6),
                ]
                .spacing(9),
            )
            .padding([12, 14])
            .width(Length::Fill)
            .style(theme::subtle_panel),
        );
    }

    if !backup.already_present_mods.is_empty() {
        let names: Vec<String> = backup
            .already_present_mods
            .iter()
            .map(|s| pretty_opt_mod_name(s))
            .collect();
        content = content.push(
            text(format!(
                "Уже были установлены (дубликаты не создавались): {}",
                names.join(", ")
            ))
            .size(12)
            .color(theme::TEXT_SECONDARY),
        );
    }

    if !backup.skipped_conflicts.is_empty() {
        content = content.push(
            container(
                row![
                    icons::icon(icons::ALERT_TRIANGLE, 14.0, theme::ACCENT),
                    text(format!(
                        "Пропущено из-за конфликта: {}",
                        backup.skipped_conflicts.join("; ")
                    ))
                    .size(12)
                    .color(theme::TEXT_PRIMARY)
                    .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([9, 12])
            .width(Length::Fill)
            .style(theme::conflict_box(false)),
        );
    }

    if !backup.skipped_incompatible.is_empty() {
        let names: Vec<String> = backup
            .skipped_incompatible
            .iter()
            .map(|s| pretty_opt_mod_name(s))
            .collect();
        content = content.push(
            text(format!(
                "Пропущено (нет совместимой версии для MC {}): {}",
                inst.mc_version,
                names.join(", ")
            ))
            .size(12)
            .color(theme::TEXT_MUTED),
        );
    }

    // Only 2 clean secondary actions when already up-to-date!
    let mut recheck_btn = button(
        row![
            icons::icon(icons::REFRESH, 13.0, theme::TEXT_SECONDARY),
            text(if app.mods_preset_busy {
                "Перепроверка..."
            } else {
                "Перепроверить"
            })
            .font(theme::FONT_MEDIUM)
            .size(13),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([8, 15])
    .style(theme::secondary_button);
    if !app.mods_preset_busy {
        recheck_btn = recheck_btn.on_press(Message::OptimizeSelectedInstance);
    }

    let revert_btn = button(
        row![
            icons::icon(icons::TRASH, 13.0, theme::ERROR),
            text("Откатить всё").font(theme::FONT_MEDIUM).size(13),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([8, 15])
    .style(theme::danger_button)
    .on_press(Message::RevertSelectedOptimization);

    content = content
        .push(rule::horizontal(1).style(theme::divider_style))
        .push(row![recheck_btn, revert_btn].spacing(10));

    container(content)
        .padding(Padding::new(20.0))
        .width(Length::Fill)
        .style(theme::optimized_status_card)
        .into()
}

fn view_optimization_preview_card<'a>(
    app: &'a KosterApp,
    inst: &'a InstanceConfig,
) -> Element<'a, Message> {
    let mut content = column![
        text("Умная автооптимизация")
            .font(theme::FONT_BOLD)
            .size(16)
            .color(theme::TEXT_PRIMARY),
        text("Подбирает оптимальный лимит RAM, сборщик мусора под версию Java, настройки графики options.txt (сохраняя управление) и совместимые FPS-моды без дубликатов и конфликтов.")
            .size(12)
            .color(theme::TEXT_SECONDARY),
    ]
    .spacing(12);

    if app.selected_opt_backup.is_some() {
        content = content.push(
            container(
                row![
                    icons::icon(icons::ALERT_TRIANGLE, 14.0, theme::ACCENT),
                    text("Версия Minecraft или загрузчик изменились с момента прошлой оптимизации — нажмите кнопку ниже, чтобы актуализировать параметры.")
                        .size(12)
                        .color(theme::TEXT_PRIMARY)
                        .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([10, 12])
            .width(Length::Fill)
            .style(theme::conflict_box(false)),
        );
    }

    if let Some(hw) = &app.hardware {
        let is_modded = !matches!(inst.loader, ModLoader::Vanilla);
        let java_major = estimate_java_major_for_mc(&inst.mc_version);
        let plan = build_optimization_plan(hw, &inst.mc_version, java_major, is_modded);
        let mod_specs = select_optimization_mod_slugs(hw, &inst.loader);

        let mut notes_col = column![
            text("Что будет применено:")
                .font(theme::FONT_SEMIBOLD)
                .size(13)
                .color(theme::TEXT_PRIMARY),
        ]
        .spacing(5);

        for note in &plan.summary_notes {
            notes_col = notes_col.push(
                text(format!("• {note}"))
                    .size(12)
                    .color(theme::TEXT_SECONDARY),
            );
        }

        if !mod_specs.is_empty() {
            let names: Vec<String> = mod_specs
                .iter()
                .map(|s| pretty_opt_mod_name(s.slug))
                .collect();
            notes_col = notes_col.push(
                text(format!("• Кандидаты FPS-модов: {}", names.join(", ")))
                    .size(12)
                    .color(theme::TEXT_SECONDARY),
            );
        } else {
            notes_col = notes_col.push(
                text("• Для Vanilla применяются настройки RAM, JVM и options.txt (переключитесь на Fabric для FPS-модов)")
                    .size(12)
                    .color(theme::TEXT_MUTED),
            );
        }

        content = content.push(
            container(notes_col)
                .padding([12, 14])
                .width(Length::Fill)
                .style(theme::subtle_panel),
        );
    }

    let mut apply_btn = button(
        row![
            icons::icon(icons::SPARKLES, 15.0, theme::TEXT_PRIMARY),
            text(if app.mods_preset_busy {
                "Подбор и установка FPS-модов..."
            } else {
                "Оптимизировать сборку под мой ПК"
            })
            .font(theme::FONT_SEMIBOLD)
            .size(14),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([11, 22])
    .style(theme::primary_button);

    if !app.mods_preset_busy {
        apply_btn = apply_btn.on_press(Message::OptimizeSelectedInstance);
    }

    let mut actions = row![apply_btn].spacing(10).align_y(Alignment::Center);

    if app.selected_opt_backup.is_some() {
        actions = actions.push(
            button(
                row![
                    icons::icon(icons::REFRESH, 13.0, theme::TEXT_SECONDARY),
                    text("Откатить всё").font(theme::FONT_MEDIUM).size(13),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([10, 16])
            .style(theme::secondary_button)
            .on_press(Message::RevertSelectedOptimization),
        );
    }

    content = content.push(actions);

    container(content)
        .padding(Padding::new(20.0))
        .width(Length::Fill)
        .style(theme::surface_card)
        .into()
}

fn metric_chip<'a>(label: &'static str, value: &str) -> Element<'a, Message> {
    container(
        column![
            text(label)
                .font(theme::FONT_MEDIUM)
                .size(10)
                .color(theme::TEXT_MUTED),
            text(value.to_string())
                .font(theme::FONT_SEMIBOLD)
                .size(13)
                .color(theme::TEXT_PRIMARY),
        ]
        .spacing(2),
    )
    .padding([8, 12])
    .style(theme::subtle_panel)
    .into()
}

fn pretty_opt_mod_name(slug: &str) -> String {
    match slug.to_ascii_lowercase().as_str() {
        "sodium" => "Sodium".to_string(),
        "lithium" => "Lithium".to_string(),
        "ferrite-core" | "ferritecore" => "FerriteCore".to_string(),
        "immediatelyfast" | "immediately-fast" => "ImmediatelyFast".to_string(),
        "entityculling" | "entity-culling" => "EntityCulling".to_string(),
        "modernfix" | "modern-fix" => "ModernFix".to_string(),
        "dynamic-fps" | "dynamicfps" => "Dynamic FPS".to_string(),
        "moreculling" | "more-culling" => "MoreCulling".to_string(),
        "nvidium" => "Nvidium".to_string(),
        "embeddium" => "Embeddium".to_string(),
        other => other.to_string(),
    }
}

fn format_mods_count(n: usize) -> String {
    let mod100 = n % 100;
    let mod10 = n % 10;
    let word = if (11..=14).contains(&mod100) {
        "модов"
    } else if mod10 == 1 {
        "мод"
    } else if (2..=4).contains(&mod10) {
        "мода"
    } else {
        "модов"
    };
    format!("{n} {word}")
}

fn kv_row<'a>(label: &'static str, value: String) -> Element<'a, Message> {
    row![
        text(label)
            .font(theme::FONT_MEDIUM)
            .size(12)
            .color(theme::TEXT_MUTED)
            .width(Length::Fixed(155.0)),
        text(value)
            .size(12)
            .color(theme::TEXT_SECONDARY)
            .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Start)
    .into()
}

// ---------------------------------------------------------------------------
// Inner Tab 4: "Настройки" (Instance editor form + custom icon picker)
// ---------------------------------------------------------------------------

fn view_instance_settings_tab<'a>(
    app: &'a KosterApp,
    inst: &'a InstanceConfig,
    editor: &'a InstanceEditorForm,
) -> Element<'a, Message> {
    let global_memory_mb = app.config.default_memory_mb;

    let mut loader_buttons = row![].spacing(6);
    for choice in LoaderChoice::ALL {
        loader_buttons = loader_buttons.push(
            button(
                text(choice.label())
                    .font(if editor.loader == choice {
                        theme::FONT_SEMIBOLD
                    } else {
                        theme::FONT_MEDIUM
                    })
                    .size(12),
            )
            .padding([6, 13])
            .style(theme::chip_button(editor.loader == choice))
            .on_press(Message::EditLoaderSelected(choice)),
        );
    }

    let mc_options = app.mc_version_options(&editor.mc_version, editor.show_snapshots);
    let selected_mc = Some(editor.mc_version.clone());

    let mut icon_actions = row![
        view_instance_icon_tile(app, inst, 52.0),
        column![
            text("Иконка сборки")
                .font(theme::FONT_SEMIBOLD)
                .size(13)
                .color(theme::TEXT_PRIMARY),
            text("PNG, JPG, WebP, GIF или SVG до 4 МБ (можно также кликнуть по иконке в шапке)")
                .size(11)
                .color(theme::TEXT_MUTED),
        ]
        .spacing(2)
        .width(Length::Fill),
        button(
            row![
                icons::icon(icons::IMAGE, 13.0, theme::TEXT_SECONDARY),
                text("Выбрать иконку…").font(theme::FONT_MEDIUM).size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 13])
        .style(theme::secondary_button)
        .on_press(Message::PickInstanceIcon),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    if inst.icon_file.is_some() {
        icon_actions = icon_actions.push(
            button(text("Сбросить").font(theme::FONT_MEDIUM).size(12))
                .padding([7, 12])
                .style(theme::ghost_button)
                .on_press(Message::ClearInstanceIcon),
        );
    }

    let icon_row = container(icon_actions)
        .padding([10, 14])
        .width(Length::Fill)
        .style(theme::subtle_panel);

    let mut form = column![
        icon_row,
        column![
            text("Название сборки")
                .font(theme::FONT_MEDIUM)
                .size(12)
                .color(theme::TEXT_MUTED),
            text_input("Название сборки", &editor.name)
                .on_input(Message::EditNameChanged)
                .padding([9, 12])
                .style(theme::input_style),
        ]
        .spacing(5),
        column![
            row![
                text(if app.mc_versions_loading {
                    "Версия Minecraft (загрузка...)"
                } else {
                    "Версия Minecraft"
                })
                .font(theme::FONT_MEDIUM)
                .size(12)
                .color(theme::TEXT_MUTED)
                .width(Length::Fill),
                checkbox(editor.show_snapshots)
                    .label("Снапшоты")
                    .on_toggle(Message::EditShowSnapshotsToggled)
                    .size(15)
                    .text_size(12),
            ]
            .align_y(Alignment::Center),
            pick_list(mc_options, selected_mc, Message::EditMcVersionPicked)
                .placeholder("Выберите версию Minecraft...")
                .padding([9, 12])
                .style(theme::pick_list_style)
                .menu_style(theme::menu_style)
                .width(Length::Fill),
        ]
        .spacing(6),
        column![
            text("Загрузчик модов")
                .font(theme::FONT_MEDIUM)
                .size(12)
                .color(theme::TEXT_MUTED),
            loader_buttons,
        ]
        .spacing(6),
    ]
    .spacing(13);

    if editor.loader != LoaderChoice::Vanilla {
        let loader_opts = app.loader_version_options(&editor.loader_version);
        let picked = if editor.loader_version.trim().is_empty() {
            Some(LOADER_AUTO_OPTION.to_string())
        } else {
            Some(editor.loader_version.clone())
        };

        form = form.push(
            column![
                row![
                    text(if app.loader_versions_loading {
                        format!("Версия {} (загрузка...)", editor.loader.label())
                    } else {
                        format!("Версия {}", editor.loader.label())
                    })
                    .font(theme::FONT_MEDIUM)
                    .size(12)
                    .color(theme::TEXT_MUTED)
                    .width(Length::Fill),
                    button(
                        row![
                            icons::icon(icons::REFRESH, 12.0, theme::TEXT_SECONDARY),
                            text("Обновить").font(theme::FONT_MEDIUM).size(11),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([3, 8])
                    .style(theme::ghost_button)
                    .on_press(Message::RequestLoaderVersions(
                        editor.loader,
                        editor.mc_version.clone(),
                    )),
                ]
                .align_y(Alignment::Center),
                pick_list(loader_opts, picked, Message::EditLoaderVersionPicked)
                    .placeholder(LOADER_AUTO_OPTION)
                    .padding([9, 12])
                    .style(theme::pick_list_style)
                    .menu_style(theme::menu_style)
                    .width(Length::Fill),
            ]
            .spacing(5),
        );
    }

    let ram_section: Element<'a, Message> = if editor.use_custom_memory {
        column![
            checkbox(editor.use_custom_memory)
                .label("Свой лимит RAM для этой сборки")
                .on_toggle(Message::EditCustomMemoryToggled)
                .size(16)
                .text_size(13),
            row![
                slider(
                    512..=16384,
                    editor.memory_mb.clamp(512, 16384),
                    Message::EditMemorySliderChanged,
                )
                .step(256_u32)
                .style(theme::slider_style)
                .width(Length::Fill),
                text_input("4096", &editor.memory_input)
                    .on_input(Message::EditMemoryInputChanged)
                    .padding([7, 10])
                    .width(Length::Fixed(92.0))
                    .style(theme::input_style),
                text("МБ").size(12).color(theme::TEXT_MUTED),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(8)
        .into()
    } else {
        column![
            checkbox(editor.use_custom_memory)
                .label(format!(
                    "Свой лимит RAM (сейчас глобальный: {global_memory_mb} МБ)"
                ))
                .on_toggle(Message::EditCustomMemoryToggled)
                .size(16)
                .text_size(13),
        ]
        .into()
    };

    form = form
        .push(ram_section)
        .push(
            column![
                text("Аргументы JVM")
                    .font(theme::FONT_MEDIUM)
                    .size(12)
                    .color(theme::TEXT_MUTED),
                text_input("Например: -XX:+UseZGC", &editor.jvm_args_input)
                    .on_input(Message::EditJvmArgsChanged)
                    .padding([9, 12])
                    .style(theme::input_style),
            ]
            .spacing(5),
        )
        .push(
            column![
                text("Свой путь к Java (пусто = авто)")
                    .font(theme::FONT_MEDIUM)
                    .size(12)
                    .color(theme::TEXT_MUTED),
                text_input(
                    "Автоматический подбор через Adoptium / систему",
                    &editor.java_path_input,
                )
                .on_input(Message::EditJavaPathChanged)
                .padding([9, 12])
                .style(theme::input_style),
            ]
            .spacing(5),
        );

    let show_gpu_toggle = cfg!(target_os = "linux")
        || app
            .hardware
            .as_ref()
            .is_some_and(|hw| hw.has_hybrid_graphics);
    if show_gpu_toggle {
        form = form.push(
            checkbox(editor.prefer_discrete_gpu)
                .label("Предпочитать дискретную видеокарту (Linux PRIME)")
                .on_toggle(Message::EditPreferDiscreteGpuToggled)
                .size(16)
                .text_size(13),
        );
    }

    form = form.push(
        row![
            space::horizontal(),
            button(
                row![
                    icons::icon(icons::CHECK, 14.0, theme::TEXT_PRIMARY),
                    text("Сохранить изменения")
                        .font(theme::FONT_SEMIBOLD)
                        .size(13),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([9, 18])
            .style(theme::primary_button)
            .on_press(Message::SaveInstanceEdits),
        ]
        .width(Length::Fill),
    );

    scrollable(
        container(form)
            .padding(Padding::new(20.0))
            .width(Length::Fill)
            .style(theme::surface_card),
    )
    .height(Length::Fill)
    .into()
}

// ---------------------------------------------------------------------------
// Create Instance Modal
// ---------------------------------------------------------------------------

pub fn view_create_modal(app: &KosterApp) -> Element<'_, Message> {
    let form = &app.create_form;

    let mc_options = app.mc_version_options(&form.mc_version, form.show_snapshots);
    let selected_mc = Some(form.mc_version.clone());

    let mut loader_buttons = row![].spacing(6);
    for choice in LoaderChoice::ALL {
        loader_buttons = loader_buttons.push(
            button(
                text(choice.label())
                    .font(if form.loader == choice {
                        theme::FONT_SEMIBOLD
                    } else {
                        theme::FONT_MEDIUM
                    })
                    .size(12),
            )
            .padding([6, 13])
            .style(theme::chip_button(form.loader == choice))
            .on_press(Message::CreateLoaderSelected(choice)),
        );
    }

    let mut body = column![
        row![
            text("Новая сборка")
                .font(theme::FONT_BOLD)
                .size(20)
                .color(theme::TEXT_PRIMARY)
                .width(Length::Fill),
            button(icons::icon(icons::CLOSE, 15.0, theme::TEXT_SECONDARY))
                .padding([5, 7])
                .style(theme::ghost_button)
                .on_press(Message::CloseCreateModal),
        ]
        .align_y(Alignment::Center),
        rule::horizontal(1).style(theme::divider_style),
        column![
            text("Название сборки")
                .font(theme::FONT_MEDIUM)
                .size(12)
                .color(theme::TEXT_MUTED),
            text_input("Например: Выживание 1.21.4", &form.name)
                .on_input(Message::CreateNameChanged)
                .on_submit(Message::SubmitCreateInstance)
                .padding([9, 12])
                .style(theme::input_style),
        ]
        .spacing(5),
        column![
            row![
                text(if app.mc_versions_loading {
                    "Версия Minecraft (загрузка списка Mojang...)"
                } else {
                    "Версия Minecraft"
                })
                .font(theme::FONT_MEDIUM)
                .size(12)
                .color(theme::TEXT_MUTED)
                .width(Length::Fill),
                checkbox(form.show_snapshots)
                    .label("Снапшоты")
                    .on_toggle(Message::CreateShowSnapshotsToggled)
                    .size(15)
                    .text_size(12),
            ]
            .align_y(Alignment::Center),
            pick_list(mc_options, selected_mc, Message::CreateMcVersionPicked)
                .placeholder("Выберите версию Minecraft...")
                .padding([9, 12])
                .style(theme::pick_list_style)
                .menu_style(theme::menu_style)
                .width(Length::Fill),
        ]
        .spacing(6),
        column![
            text("Загрузчик")
                .font(theme::FONT_MEDIUM)
                .size(12)
                .color(theme::TEXT_MUTED),
            loader_buttons,
        ]
        .spacing(6),
    ]
    .spacing(13);

    if form.loader != LoaderChoice::Vanilla {
        let loader_opts = app.loader_version_options(&form.loader_version);
        let picked = if form.loader_version.trim().is_empty() {
            Some(LOADER_AUTO_OPTION.to_string())
        } else {
            Some(form.loader_version.clone())
        };

        body = body.push(
            column![
                text(if app.loader_versions_loading {
                    format!("Версия {} (загрузка...)", form.loader.label())
                } else {
                    format!("Версия {}", form.loader.label())
                })
                .font(theme::FONT_MEDIUM)
                .size(12)
                .color(theme::TEXT_MUTED),
                pick_list(loader_opts, picked, Message::CreateLoaderVersionPicked)
                    .placeholder(LOADER_AUTO_OPTION)
                    .padding([9, 12])
                    .style(theme::pick_list_style)
                    .menu_style(theme::menu_style)
                    .width(Length::Fill),
            ]
            .spacing(5),
        );
    }

    body = body.push(
        column![
            text(format!(
                "RAM (МБ, пусто = авто / {} МБ)",
                app.config.default_memory_mb
            ))
            .font(theme::FONT_MEDIUM)
            .size(12)
            .color(theme::TEXT_MUTED),
            text_input("По умолчанию", &form.memory_input)
                .on_input(Message::CreateMemoryChanged)
                .on_submit(Message::SubmitCreateInstance)
                .padding([9, 12])
                .style(theme::input_style),
        ]
        .spacing(5),
    );

    if let Some(err) = &form.error {
        body = body.push(
            container(text(err).size(12).color(theme::ERROR))
                .padding([8, 12])
                .width(Length::Fill)
                .style(theme::conflict_box(true)),
        );
    }

    body = body.push(
        row![
            space::horizontal(),
            button(text("Отмена").font(theme::FONT_MEDIUM).size(13))
                .padding([9, 16])
                .style(theme::secondary_button)
                .on_press(Message::CloseCreateModal),
            button(
                row![
                    icons::icon(icons::PLUS, 14.0, theme::TEXT_PRIMARY),
                    text("Создать сборку").font(theme::FONT_SEMIBOLD).size(13),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([9, 18])
            .style(theme::primary_button)
            .on_press(Message::SubmitCreateInstance),
        ]
        .spacing(10),
    );

    let dialog = container(body)
        .padding(Padding::new(22.0))
        .width(Length::Fixed(500.0))
        .style(theme::elevated_card);

    container(dialog)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::modal_backdrop)
        .into()
}
