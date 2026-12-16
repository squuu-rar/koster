use iced::widget::{
    button, checkbox, column, container, image, markdown, pick_list, progress_bar, row, rule,
    scrollable, space, svg, text, text_input,
};
use iced::{Alignment, ContentFit, Element, Length, Padding};
use koster_core::{
    CatalogCategory, CatalogSort, ConflictSeverity, ContentKind, DependencyKind,
    InstalledModEntry, InstanceConfig, ModConflict, ModLoader, ModSearchHit, ModSource,
    ProjectVersionItem, SideSupport, VersionChannel, resolve_curseforge_api_key,
};

use crate::app::{
    ActiveModInstall, CachedImage, CatalogSourceFilter, ImportTab, KosterApp, MAX_IMAGE_RETRIES,
    MODPACK_MC_ANY_OPTION, Message, ModpackLoaderFilter, ProjectPageState, ProjectSubTab, Tab,
    VersionChannelFilter, gallery_display_url,
};
use crate::icons;
use crate::theme;

pub fn view(app: &KosterApp) -> Element<'_, Message> {
    let is_modpacks = app.catalog_kind == ContentKind::Modpacks;
    let selected_inst = app.selected_instance();

    // Clean single-row store top bar (always visible so Modpacks works even with 0 instances!)
    let mut kind_track = row![].spacing(3);
    for kind in ContentKind::ALL {
        let active = app.catalog_kind == kind;
        kind_track = kind_track.push(
            button(
                text(kind.label_ru())
                    .font(if active {
                        theme::FONT_SEMIBOLD
                    } else {
                        theme::FONT_MEDIUM
                    })
                    .size(13),
            )
            .padding([6, 13])
            .style(theme::segmented_button(active))
            .on_press(Message::CatalogKindSelected(kind)),
        );
    }

    let left_nav = container(kind_track)
        .padding(Padding::new(3.0))
        .style(theme::segmented_track);

    let ru_btn = button(
        row![
            icons::icon(
                icons::GLOBE,
                14.0,
                if app.config.auto_translate_ru {
                    theme::ACCENT
                } else {
                    theme::TEXT_MUTED
                },
            ),
            text(if app.config.auto_translate_ru {
                "RU"
            } else {
                "EN"
            })
            .font(theme::FONT_SEMIBOLD)
            .size(12),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([7, 11])
    .style(theme::chip_button(app.config.auto_translate_ru))
    .on_press(Message::ToggleAutoTranslateRu);

    let mut top_bar = row![left_nav].spacing(8).align_y(Alignment::Center);

    if is_modpacks {
        top_bar = top_bar
            .push(space::horizontal())
            .push(
                button(
                    row![
                        icons::icon(icons::ARCHIVE, 14.0, theme::TEXT_SECONDARY),
                        text("Импорт .mrpack / .zip")
                            .font(theme::FONT_MEDIUM)
                            .size(12),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([7, 12])
                .style(theme::secondary_button)
                .on_press(Message::OpenImportModal(ImportTab::ModpackFile)),
            )
            .push(ru_btn);
    } else if let Some(inst) = selected_inst {
        let mut content_shortcut_row = row![
            icons::icon(icons::PACKAGE, 14.0, theme::TEXT_SECONDARY),
            text(format!("Контент ({})", app.installed_content.len()))
                .font(theme::FONT_MEDIUM)
                .size(12),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if !app.installed_conflicts.is_empty() {
            content_shortcut_row = content_shortcut_row.push(
                container(
                    text(format!("!{}", app.installed_conflicts.len()))
                        .font(theme::FONT_BOLD)
                        .size(10),
                )
                .padding([1, 6])
                .style(theme::pill_error),
            );
        } else if !app.available_updates.is_empty() {
            content_shortcut_row = content_shortcut_row.push(
                container(
                    text(format!("+{}", app.available_updates.len()))
                        .font(theme::FONT_BOLD)
                        .size(10),
                )
                .padding([1, 6])
                .style(theme::pill_accent),
            );
        }

        let content_shortcut_btn = button(content_shortcut_row)
            .padding([7, 12])
            .style(theme::secondary_button)
            .on_press(Message::OpenInstanceContentFromCatalog);

        let instance_labels: Vec<String> = app
            .instances
            .iter()
            .map(|i| format!("{} (MC {})", i.name, i.mc_version))
            .collect();
        let current_label = Some(format!("{} (MC {})", inst.name, inst.mc_version));

        let folder_btn = button(icons::icon(icons::FOLDER, 15.0, theme::TEXT_SECONDARY))
            .padding([7, 10])
            .style(theme::secondary_button)
            .on_press(Message::OpenContentFolder);

        top_bar = top_bar
            .push(content_shortcut_btn)
            .push(space::horizontal())
            .push(
                pick_list(
                    instance_labels,
                    current_label,
                    Message::CatalogInstancePicked,
                )
                .padding([7, 11])
                .text_size(12)
                .style(theme::pick_list_style)
                .menu_style(theme::menu_style)
                .width(Length::Fixed(215.0)),
            )
            .push(ru_btn)
            .push(folder_btn);
    } else {
        top_bar = top_bar.push(space::horizontal()).push(ru_btn);
    }

    let body: Element<'_, Message> = if !is_modpacks && selected_inst.is_none() {
        container(
            column![
                icons::icon(icons::COMPASS, 40.0, theme::TEXT_MUTED),
                text("Нет активной сборки")
                    .font(theme::FONT_BOLD)
                    .size(20)
                    .color(theme::TEXT_PRIMARY),
                text("Создайте сборку на вкладке «Сборки» или перейдите в раздел «Модпаки» выше, чтобы установить готовую сборку.")
                    .size(13)
                    .color(theme::TEXT_MUTED),
                row![
                    button(
                        text("Перейти к сборкам")
                            .font(theme::FONT_SEMIBOLD)
                            .size(13)
                    )
                    .padding([9, 18])
                    .style(theme::primary_button)
                    .on_press(Message::SelectTab(Tab::Instances)),
                    button(
                        text("Смотреть модпаки")
                            .font(theme::FONT_SEMIBOLD)
                            .size(13)
                    )
                    .padding([9, 18])
                    .style(theme::secondary_button)
                    .on_press(Message::CatalogKindSelected(ContentKind::Modpacks)),
                ]
                .spacing(10),
            ]
            .spacing(12)
            .align_x(Alignment::Center),
        )
        .padding(Padding::new(40.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::surface_card)
        .into()
    } else if !is_modpacks
        && app.catalog_kind.requires_loader()
        && selected_inst.is_some_and(|i| matches!(i.loader, ModLoader::Vanilla))
    {
        view_vanilla_notice(selected_inst.map(|i| i.name.as_str()).unwrap_or(""))
    } else if let Some(proj) = &app.active_project {
        view_project_details(app, selected_inst, proj)
    } else {
        view_catalog_subtab(app, selected_inst)
    };

    column![top_bar, body]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_vanilla_notice<'a>(instance_name: &str) -> Element<'a, Message> {
    container(
        column![
            icons::icon(icons::LAYERS, 38.0, theme::PURPLE),
            text("Для установки модов нужен Fabric, NeoForge или Forge")
                .font(theme::FONT_BOLD)
                .size(18)
                .color(theme::TEXT_PRIMARY),
            text(format!(
                "Сборка «{instance_name}» использует Vanilla. Переведите её на Fabric в один клик (или выберите «Ресурспаки» / «Шейдеры» выше)."
            ))
            .size(13)
            .color(theme::TEXT_MUTED),
            button(
                row![
                    icons::icon(icons::SPARKLES, 14.0, theme::TEXT_PRIMARY),
                    text("Перевести сборку на Fabric (Авто)")
                        .font(theme::FONT_SEMIBOLD)
                        .size(13),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([10, 18])
            .style(theme::primary_button)
            .on_press(Message::SwitchSelectedToFabric),
        ]
        .spacing(12)
        .align_x(Alignment::Center),
    )
    .padding(Padding::new(36.0))
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .style(theme::surface_card)
    .into()
}

fn view_icon_tile<'a>(
    app: &'a KosterApp,
    icon_url: Option<&str>,
    title: &str,
    size: f32,
) -> Element<'a, Message> {
    if let Some(url) = icon_url
        && let Some(cached) = app.image_cache.get(url)
    {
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

    let letter = title
        .trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string());
    let font_size = (size * 0.42).clamp(14.0, 28.0);

    container(text(letter).size(font_size).color(theme::ACCENT))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(theme::icon_tile_container)
        .into()
}

fn view_restricted_banner<'a>(app: &'a KosterApp) -> Option<Element<'a, Message>> {
    let (mod_name, website_url) = app.restricted_mod_banner.as_ref()?;
    Some(
        container(
            row![
                icons::icon(icons::ALERT_TRIANGLE, 15.0, theme::ACCENT),
                text(format!(
                    "Автор мода «{mod_name}» запретил автозагрузку с CurseForge."
                ))
                .size(12)
                .color(theme::TEXT_PRIMARY)
                .width(Length::Fill),
                button(
                    row![
                        icons::icon(icons::EXTERNAL_LINK, 13.0, theme::TEXT_ON_ACCENT),
                        text("Открыть на сайте").size(12),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([6, 12])
                .style(theme::primary_button)
                .on_press(Message::OpenExternalUrl(website_url.clone())),
                button(
                    row![
                        icons::icon(icons::FOLDER, 13.0, theme::TEXT_SECONDARY),
                        text("Папка модов").size(12),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([6, 10])
                .style(theme::secondary_button)
                .on_press(Message::OpenContentFolder),
                button(icons::icon(icons::CLOSE, 13.0, theme::TEXT_SECONDARY))
                    .padding([4, 6])
                    .style(theme::ghost_button)
                    .on_press(Message::DismissRestrictedBanner),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([9, 13])
        .width(Length::Fill)
        .style(theme::banner_container(theme::BannerTone::Info))
        .into(),
    )
}

fn view_active_modpack_banner<'a>(app: &'a KosterApp) -> Option<Element<'a, Message>> {
    let mp = app.active_modpack_install.as_ref()?;
    let pct = (mp.progress_ratio() * 100.0).round() as u32;
    Some(
        container(
            column![
                row![
                    icons::icon(icons::ARCHIVE, 15.0, theme::ACCENT),
                    text(format!("Установка модпака «{}» · {pct}%", mp.title))
                        .font(theme::FONT_SEMIBOLD)
                        .size(13)
                        .color(theme::TEXT_PRIMARY)
                        .width(Length::Fill),
                    button(
                        row![
                            icons::icon(icons::CLOSE, 12.0, theme::ERROR),
                            text("Отмена").font(theme::FONT_MEDIUM).size(12),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding([5, 11])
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
            .spacing(7),
        )
        .padding([12, 14])
        .width(Length::Fill)
        .style(theme::elevated_card)
        .into(),
    )
}

fn view_slow_cdn_hint<'a>(app: &'a KosterApp) -> Option<Element<'a, Message>> {
    if !app.slow_cdn_hint {
        return None;
    }
    Some(
        container(
            row![
                icons::icon(icons::GLOBE, 14.0, theme::ACCENT),
                text("Медленный CDN Modrinth — вы можете указать прокси или зеркало Modrinth CDN в Настройках.")
                    .size(12)
                    .color(theme::TEXT_SECONDARY)
                    .width(Length::Fill),
                button(text("Настройки").size(12))
                    .padding([5, 11])
                    .style(theme::secondary_button)
                    .on_press(Message::SelectTab(Tab::Settings)),
                button(icons::icon(icons::CLOSE, 13.0, theme::TEXT_MUTED))
                    .padding([4, 6])
                    .style(theme::ghost_button)
                    .on_press(Message::DismissSlowCdnHint),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(theme::subtle_panel)
        .into(),
    )
}

// ---------------------------------------------------------------------------
// Catalog Search & List View
// ---------------------------------------------------------------------------

fn view_catalog_subtab<'a>(
    app: &'a KosterApp,
    inst: Option<&'a InstanceConfig>,
) -> Element<'a, Message> {
    let is_modpacks = app.catalog_kind == ContentKind::Modpacks;
    let placeholder = match app.catalog_kind {
        ContentKind::Mods => "Поиск модов (пусто = популярные)...",
        ContentKind::Modpacks => "Поиск модпаков (пусто = популярные)...",
        ContentKind::ResourcePacks => "Поиск ресурспаков...",
        ContentKind::Shaders => "Поиск шейдеров...",
    };

    // Single-row search + optional modpack filters + sort + source bar
    let mut search_bar = row![
        container(
            row![
                icons::icon(icons::SEARCH, 15.0, theme::TEXT_MUTED),
                text_input(placeholder, &app.catalog_query)
                    .on_input(Message::CatalogQueryChanged)
                    .on_submit(Message::CatalogSearchSubmit)
                    .padding([8, 6])
                    .style(theme::input_style)
                    .width(Length::Fill),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([0, 6])
        .width(Length::Fill)
        .style(theme::subtle_panel),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if is_modpacks {
        let mc_opts = app.modpack_mc_filter_options();
        let selected_mc = if app.modpack_mc_filter.trim().is_empty() {
            Some(MODPACK_MC_ANY_OPTION.to_string())
        } else {
            Some(app.modpack_mc_filter.clone())
        };
        search_bar = search_bar
            .push(
                pick_list(mc_opts, selected_mc, Message::ModpackMcFilterPicked)
                    .padding([8, 10])
                    .text_size(12)
                    .style(theme::pick_list_style)
                    .menu_style(theme::menu_style)
                    .width(Length::Fixed(118.0)),
            )
            .push(
                pick_list(
                    &ModpackLoaderFilter::ALL[..],
                    Some(app.modpack_loader_filter),
                    Message::ModpackLoaderFilterPicked,
                )
                .padding([8, 10])
                .text_size(12)
                .style(theme::pick_list_style)
                .menu_style(theme::menu_style)
                .width(Length::Fixed(144.0)),
            );
    }

    search_bar = search_bar
        .push(
            pick_list(
                &CatalogSort::ALL[..],
                Some(app.catalog_sort),
                Message::CatalogSortSelected,
            )
            .padding([8, 11])
            .text_size(12)
            .style(theme::pick_list_style)
            .menu_style(theme::menu_style)
            .width(Length::Fixed(152.0)),
        )
        .push(
            pick_list(
                &CatalogSourceFilter::ALL[..],
                Some(app.catalog_source),
                Message::CatalogSourceSelected,
            )
            .padding([8, 11])
            .text_size(12)
            .style(theme::pick_list_style)
            .menu_style(theme::menu_style)
            .width(Length::Fixed(138.0)),
        )
        .push(
            button(text(if app.catalog_loading { "..." } else { "Найти" }).size(13))
                .padding([8, 16])
                .style(theme::primary_button)
                .on_press(Message::CatalogSearchSubmit),
        );

    let mut content = column![search_bar]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(mp_banner) = view_active_modpack_banner(app) {
        content = content.push(mp_banner);
    }

    // Compact single-row wrapping category chips (only for Mods)
    if app.catalog_kind == ContentKind::Mods {
        let mut cat_chips = row![].spacing(6);
        for cat in CatalogCategory::ALL {
            cat_chips = cat_chips.push(
                button(text(cat.label_ru()).size(12))
                    .padding([4, 11])
                    .style(theme::chip_button(app.catalog_category == cat))
                    .on_press(Message::CatalogCategorySelected(cat)),
            );
        }
        content = content.push(cat_chips.wrap().vertical_spacing(6));
    }

    // Subtle CurseForge API key hint
    let has_cf_key = resolve_curseforge_api_key(&app.config).is_some();
    if !has_cf_key
        && matches!(
            app.catalog_source,
            CatalogSourceFilter::All | CatalogSourceFilter::CurseForge
        )
    {
        content = content.push(
            container(
                row![
                    text("Для CurseForge укажите бесплатный API-ключ (console.curseforge.com)")
                        .size(12)
                        .color(theme::TEXT_MUTED)
                        .width(Length::Fill),
                    button(text("Настройки").size(12))
                        .padding([5, 11])
                        .style(theme::secondary_button)
                        .on_press(Message::SelectTab(Tab::Settings)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(theme::subtle_panel),
        );
    }

    if let Some(banner) = view_restricted_banner(app) {
        content = content.push(banner);
    }
    if let Some(hint) = view_slow_cdn_hint(app) {
        content = content.push(hint);
    }

    // Catalog hits list
    if app.catalog_loading && app.catalog_hits.is_empty() {
        let ctx_label = if is_modpacks {
            if app.modpack_mc_filter.trim().is_empty() {
                "все версии MC".to_string()
            } else {
                format!("MC {}", app.modpack_mc_filter)
            }
        } else {
            format!(
                "MC {}",
                inst.map(|i| i.mc_version.as_str()).unwrap_or("")
            )
        };
        content = content.push(
            container(
                text(format!(
                    "Загрузка ({} · {ctx_label})...",
                    app.catalog_kind.label_ru(),
                ))
                .size(14)
                .color(theme::TEXT_MUTED),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(theme::surface_card),
        );
    } else if app.catalog_hits.is_empty() {
        let empty_msg = if !has_cf_key && app.catalog_source == CatalogSourceFilter::CurseForge {
            "Укажите CurseForge API-ключ в Настройках или выберите Modrinth."
        } else {
            "Ничего не найдено для выбранной версии и фильтра."
        };
        content = content.push(
            container(text(empty_msg).size(14).color(theme::TEXT_MUTED))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .style(theme::surface_card),
        );
    } else {
        let mut cards = column![].spacing(10).width(Length::Fill);
        for hit in &app.catalog_hits {
            cards = cards.push(view_catalog_hit_card(app, hit));
        }

        if (app.catalog_hits.len() as u64) < app.catalog_total_hits {
            let load_more_label = if app.catalog_loading {
                "Загрузка..."
            } else {
                "Загрузить ещё"
            };
            let mut more_btn = button(text(load_more_label).size(13))
                .padding([9, 22])
                .style(theme::secondary_button);
            if !app.catalog_loading {
                more_btn = more_btn.on_press(Message::CatalogLoadMore);
            }
            cards = cards.push(
                container(more_btn)
                    .padding([8, 0])
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            );
        }

        content = content.push(
            scrollable(cards.padding(Padding {
                top: 0.0,
                right: 8.0,
                bottom: 6.0,
                left: 0.0,
            }))
            .height(Length::Fill),
        );
    }

    content.into()
}

fn view_per_project_install_control<'a>(
    active_install: Option<&'a ActiveModInstall>,
    is_installed: bool,
    on_install: Message,
    installed_label: &'static str,
    install_label: &'static str,
) -> Element<'a, Message> {
    if let Some(active) = active_install {
        let mut col = column![
            row![
                container(
                    text(active.progress_label())
                        .size(12)
                        .color(theme::ACCENT),
                )
                .padding([6, 10])
                .style(theme::pill_accent),
                button(icons::icon(icons::CLOSE, 13.0, theme::ERROR))
                    .padding([6, 8])
                    .style(theme::danger_button)
                    .on_press(Message::CancelModInstall(active.key.clone())),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(5)
        .align_x(Alignment::End);

        if let Some(ratio) = active.progress_ratio() {
            col = col.push(
                progress_bar(0.0..=1.0, ratio)
                    .girth(4)
                    .length(Length::Fixed(148.0))
                    .style(theme::progress_bar_style),
            );
        }
        return col.into();
    }

    if is_installed {
        return container(
            row![
                icons::icon(icons::CHECK, 13.0, theme::SUCCESS),
                text(installed_label).size(12).color(theme::SUCCESS),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([7, 13])
        .style(theme::pill_success)
        .into();
    }

    button(
        row![
            icons::icon(icons::DOWNLOAD, 13.0, theme::TEXT_PRIMARY),
            text(install_label).font(theme::FONT_SEMIBOLD).size(13),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([8, 15])
    .style(theme::primary_button)
    .on_press(on_install)
    .into()
}

fn view_catalog_hit_card<'a>(app: &'a KosterApp, hit: &'a ModSearchHit) -> Element<'a, Message> {
    let active_install = app.active_install_for(hit.source, &hit.id);
    let is_installed = app.is_catalog_hit_installed(hit);
    let conflicts = app.candidate_conflicts_for_hit(hit);

    let source_style: fn(&iced::Theme) -> container::Style = match hit.source {
        ModSource::Modrinth => theme::pill_success,
        ModSource::CurseForge => theme::pill_accent,
        ModSource::Local => theme::pill_muted,
    };

    let desc_text = truncate_chars(app.display_summary_for_hit(hit), 165);

    let mut title_row = row![
        text(&hit.title)
            .font(theme::FONT_SEMIBOLD)
            .size(16)
            .color(theme::TEXT_PRIMARY),
        container(
            text(hit.source.label())
                .font(theme::FONT_MEDIUM)
                .size(10)
        )
        .padding([2, 8])
        .style(source_style),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    for cat in hit.categories.iter().take(2) {
        if !cat.trim().is_empty() {
            title_row = title_row.push(
                container(text(cat).size(10))
                    .padding([2, 7])
                    .style(theme::pill_muted),
            );
        }
    }

    let mut footer_row = row![].spacing(10).align_y(Alignment::Center);
    if !hit.author.trim().is_empty() {
        footer_row = footer_row.push(
            text(format!("от {}", hit.author))
                .size(11)
                .color(theme::TEXT_MUTED),
        );
    }
    footer_row = footer_row.push(
        row![
            icons::icon(icons::DOWNLOAD, 12.0, theme::TEXT_MUTED),
            text(format_downloads(hit.downloads))
                .size(11)
                .color(theme::TEXT_MUTED),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    );

    if let Some(first_conflict) = conflicts.first() {
        let is_err = first_conflict.severity == ConflictSeverity::Error;
        let pill_style = if is_err {
            theme::pill_error
        } else {
            theme::pill_accent
        };
        let icon_color = if is_err { theme::ERROR } else { theme::ACCENT };
        footer_row = footer_row.push(
            container(
                row![
                    icons::icon(icons::ALERT_TRIANGLE, 11.0, icon_color),
                    text(format!("Конфликт с {}", first_conflict.mod_b_name)).size(10),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([2, 8])
            .style(pill_style),
        );
    }

    let icon = view_icon_tile(app, hit.icon_url.as_deref(), &hit.title, 56.0);

    let text_col = column![
        title_row.wrap().vertical_spacing(4),
        text(desc_text).size(13).color(theme::TEXT_SECONDARY),
        footer_row.wrap().vertical_spacing(4),
    ]
    .spacing(5)
    .width(Length::Fill);

    let clickable_body = button(
        row![icon, text_col]
            .spacing(14)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(theme::catalog_card_body_button)
    .on_press(Message::OpenProjectDetails(hit.clone()));

    let action_ctrl: Element<'a, Message> = if hit.kind == ContentKind::Modpacks {
        let mut btn = button(
            row![
                icons::icon(icons::DOWNLOAD, 13.0, theme::TEXT_PRIMARY),
                text("Установить сборку")
                    .font(theme::FONT_SEMIBOLD)
                    .size(13),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 15])
        .style(theme::primary_button);
        if app.active_modpack_install.is_none() {
            btn = btn.on_press(Message::CatalogInstallHit(hit.clone()));
        }
        btn.into()
    } else {
        view_per_project_install_control(
            active_install,
            is_installed,
            Message::CatalogInstallHit(hit.clone()),
            "Установлен",
            "Установить",
        )
    };

    container(
        row![clickable_body, action_ctrl]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .padding([6, 12])
    .width(Length::Fill)
    .style(theme::surface_card)
    .into()
}

// ---------------------------------------------------------------------------
// 2-Column Modrinth-Style Project Details Page (68% Main | 32% Info Sidebar)
// ---------------------------------------------------------------------------

fn view_project_details<'a>(
    app: &'a KosterApp,
    inst: Option<&'a InstanceConfig>,
    proj: &'a ProjectPageState,
) -> Element<'a, Message> {
    let ctx_badge = if proj.kind == ContentKind::Modpacks {
        "Модпак · новая сборка".to_string()
    } else if let Some(inst) = inst {
        format!("MC {} · {}", inst.mc_version, inst.loader)
    } else {
        proj.kind.label_ru().to_string()
    };

    let top_nav = row![
        button(
            row![
                icons::icon(icons::ARROW_LEFT, 14.0, theme::TEXT_PRIMARY),
                text("Назад в каталог").size(13),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 13])
        .style(theme::secondary_button)
        .on_press(Message::CloseProjectDetails),
        space::horizontal(),
        container(text(ctx_badge).size(11))
            .padding([4, 10])
            .style(theme::pill_muted),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let installed_entry = if proj.kind == ContentKind::Modpacks {
        None
    } else {
        app.installed_entry_for_project(proj.source, &proj.id, &proj.slug)
    };
    let active_install = app.active_install_for(proj.source, &proj.id);
    let candidate_conflicts = app.candidate_conflicts_for_project(proj);

    // ---- LEFT COLUMN (~68%): Compact Header + Tabs + Tab Body ----
    let icon_big = view_icon_tile(app, proj.icon_url.as_deref(), &proj.title, 64.0);

    let author_str = proj
        .details
        .as_ref()
        .map(|d| d.author.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            if proj.author_hint.trim().is_empty() {
                None
            } else {
                Some(proj.author_hint.as_str())
            }
        });

    let mut title_meta = column![
        text(&proj.title)
            .font(theme::FONT_BOLD)
            .size(23)
            .color(theme::TEXT_PRIMARY),
    ]
    .spacing(4)
    .width(Length::Fill);

    if let Some(author) = author_str {
        title_meta = title_meta.push(
            text(format!("Автор: {author}"))
                .font(theme::FONT_MEDIUM)
                .size(12)
                .color(theme::TEXT_MUTED),
        );
    }

    if let Some(details) = &proj.details {
        let summary_text = app.display_summary_for_project(proj, details);
        if !summary_text.trim().is_empty() {
            title_meta = title_meta.push(
                text(truncate_chars(summary_text, 180))
                    .size(13)
                    .color(theme::TEXT_SECONDARY),
            );
        }
    }

    let left_header = container(
        row![icon_big, title_meta]
            .spacing(14)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::surface_card);

    // Inner tabs bar + contextual control (RU translate toggle on Description, All-Versions toggle on Versions)
    let versions_label = if proj.loading_versions {
        "Версии (...)".to_string()
    } else {
        format!("Версии ({})", proj.versions.len())
    };

    let mut tab_track = row![
        button(text("Описание").size(13))
            .padding([6, 14])
            .style(theme::segmented_button(
                proj.active_subtab == ProjectSubTab::Description
            ))
            .on_press(Message::ProjectSubTabSelected(ProjectSubTab::Description)),
        button(text(versions_label).size(13))
            .padding([6, 14])
            .style(theme::segmented_button(
                proj.active_subtab == ProjectSubTab::Versions
            ))
            .on_press(Message::ProjectSubTabSelected(ProjectSubTab::Versions)),
    ]
    .spacing(3);

    let gallery_count = proj.details.as_ref().map(|d| d.gallery.len()).unwrap_or(0);
    if gallery_count > 0 {
        tab_track = tab_track.push(
            button(text(format!("Галерея ({gallery_count})")).size(13))
                .padding([6, 14])
                .style(theme::segmented_button(
                    proj.active_subtab == ProjectSubTab::Gallery,
                ))
                .on_press(Message::ProjectSubTabSelected(ProjectSubTab::Gallery)),
        );
    }

    let mut tabs_bar = row![
        container(tab_track)
            .padding(Padding::new(3.0))
            .style(theme::segmented_track),
        space::horizontal(),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if proj.active_subtab == ProjectSubTab::Description && proj.details.is_some() {
        let tr_label = if proj.translating_body {
            "Перевод RU..."
        } else if proj.show_translated_body && proj.body_markdown_ru.is_some() {
            "Показать оригинал"
        } else {
            "Перевод RU"
        };
        let mut tr_btn = button(
            row![
                icons::icon(
                    icons::GLOBE,
                    13.0,
                    if proj.show_translated_body {
                        theme::ACCENT
                    } else {
                        theme::TEXT_SECONDARY
                    },
                ),
                text(tr_label).size(12),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(theme::chip_button(proj.show_translated_body));
        if !proj.translating_body {
            tr_btn = tr_btn.on_press(Message::ToggleProjectTranslation);
        }
        tabs_bar = tabs_bar.push(tr_btn);
    } else if proj.active_subtab == ProjectSubTab::Versions {
        tabs_bar = tabs_bar.push(
            checkbox(proj.include_all_mc_versions)
                .label("Показать все версии MC")
                .on_toggle(Message::ToggleProjectAllVersions)
                .size(15)
                .text_size(12),
        );
    }

    let tab_body: Element<'a, Message> = match proj.active_subtab {
        ProjectSubTab::Description => view_project_description_tab(proj),
        ProjectSubTab::Versions => {
            view_project_versions_tab(app, proj, installed_entry, active_install)
        }
        ProjectSubTab::Gallery => view_project_gallery_tab(app, proj),
    };

    let left_col = column![left_header, tabs_bar, tab_body]
        .spacing(12)
        .width(Length::FillPortion(68))
        .height(Length::Fill);

    // ---- RIGHT INFO SIDEBAR (~32%): Install + Conflicts + Metadata + Links ----
    let right_col = view_project_info_sidebar(
        app,
        proj,
        installed_entry,
        active_install,
        &candidate_conflicts,
    );

    let main_split = row![left_col, right_col]
        .spacing(16)
        .width(Length::Fill)
        .height(Length::Fill);

    let mut page_col = column![top_nav]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill);
    if let Some(mp_banner) = view_active_modpack_banner(app) {
        page_col = page_col.push(mp_banner);
    }
    if let Some(banner) = view_restricted_banner(app) {
        page_col = page_col.push(banner);
    }
    if let Some(hint) = view_slow_cdn_hint(app) {
        page_col = page_col.push(hint);
    }
    page_col = page_col.push(main_split);

    page_col.into()
}

fn view_project_info_sidebar<'a>(
    app: &'a KosterApp,
    proj: &'a ProjectPageState,
    installed_entry: Option<&'a InstalledModEntry>,
    active_install: Option<&'a ActiveModInstall>,
    conflicts: &[ModConflict],
) -> Element<'a, Message> {
    let mut cards = column![].spacing(12).width(Length::Fill);

    // 1. Primary Install / Progress Action Card
    let mut action_col = column![].spacing(10).width(Length::Fill);

    if proj.kind == ContentKind::Modpacks {
        let mut btn = button(
            row![
                icons::icon(icons::DOWNLOAD, 15.0, theme::TEXT_PRIMARY),
                text(if app.active_modpack_install.is_some() {
                    "Идёт установка..."
                } else {
                    "Установить сборку"
                })
                .font(theme::FONT_SEMIBOLD)
                .size(14),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([11, 16])
        .width(Length::Fill)
        .style(theme::primary_button);
        if app.active_modpack_install.is_none() {
            btn = btn.on_press(Message::InstallProjectLatest);
        }
        action_col = action_col.push(btn);
    } else if let Some(active) = active_install {
        action_col = action_col.push(
            row![
                icons::icon(icons::DOWNLOAD, 15.0, theme::ACCENT),
                text(active.progress_label())
                    .size(13)
                    .color(theme::ACCENT)
                    .width(Length::Fill),
                button(
                    row![
                        icons::icon(icons::CLOSE, 13.0, theme::ERROR),
                        text("Отмена").size(12),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([5, 10])
                .style(theme::danger_button)
                .on_press(Message::CancelModInstall(active.key.clone())),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        if let Some(ratio) = active.progress_ratio() {
            action_col = action_col.push(
                progress_bar(0.0..=1.0, ratio)
                    .girth(6)
                    .style(theme::progress_bar_style),
            );
        }
    } else {
        let btn_label = if installed_entry.is_some() {
            "Обновить до последней"
        } else {
            "Установить последнюю"
        };
        action_col = action_col.push(
            button(
                row![
                    icons::icon(icons::DOWNLOAD, 15.0, theme::TEXT_PRIMARY),
                    text(btn_label).font(theme::FONT_SEMIBOLD).size(14),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([11, 16])
            .width(Length::Fill)
            .style(theme::primary_button)
            .on_press(Message::InstallProjectLatest),
        );
    }

    if let Some(entry) = installed_entry {
        let ver_text = entry
            .meta
            .as_ref()
            .and_then(|m| m.version_number.as_deref())
            .filter(|v| !v.trim().is_empty())
            .map(|v| format!("Установлена v{v}"))
            .unwrap_or_else(|| "Установлена в сборке".to_string());
        action_col = action_col.push(
            container(
                row![
                    icons::icon(icons::CHECK, 13.0, theme::SUCCESS),
                    text(ver_text).size(12).color(theme::SUCCESS),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([5, 10])
            .width(Length::Fill)
            .style(theme::pill_success),
        );
    }

    cards = cards.push(
        container(action_col)
            .padding(Padding::new(14.0))
            .width(Length::Fill)
            .style(theme::elevated_card),
    );

    // 2. Pre-Install Conflict Warning Card
    if !conflicts.is_empty() {
        let has_err = conflicts
            .iter()
            .any(|c| c.severity == ConflictSeverity::Error);
        let title_color = if has_err { theme::ERROR } else { theme::ACCENT };

        let mut c_col = column![
            row![
                icons::icon(icons::ALERT_TRIANGLE, 15.0, title_color),
                text("Обнаружен конфликт")
                    .size(13)
                    .color(title_color),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        ]
        .spacing(7);

        for c in conflicts {
            c_col = c_col.push(
                column![
                    text(format!("• Конфликт с {}", c.mod_b_name))
                        .size(12)
                        .color(theme::TEXT_PRIMARY),
                    text(c.reason.clone()).size(11).color(theme::TEXT_SECONDARY),
                ]
                .spacing(2),
            );
        }

        cards = cards.push(
            container(c_col)
                .padding(Padding::new(13.0))
                .width(Length::Fill)
                .style(theme::conflict_box(has_err)),
        );
    }

    // 3. Metadata Card
    let source_style: fn(&iced::Theme) -> container::Style = match proj.source {
        ModSource::Modrinth => theme::pill_success,
        ModSource::CurseForge => theme::pill_accent,
        ModSource::Local => theme::pill_muted,
    };

    let mut meta_col = column![
        row![
            text("Информация")
                .size(13)
                .color(theme::TEXT_PRIMARY)
                .width(Length::Fill),
            container(text(proj.source.label()).size(10))
                .padding([2, 8])
                .style(source_style),
        ]
        .align_y(Alignment::Center),
        rule::horizontal(1).style(theme::divider_style),
    ]
    .spacing(10);

    if let Some(details) = &proj.details {
        meta_col = meta_col.push(
            row![
                icons::icon(icons::DOWNLOAD, 14.0, theme::TEXT_MUTED),
                text("Скачивания")
                    .size(12)
                    .color(theme::TEXT_MUTED)
                    .width(Length::Fill),
                text(format_downloads(details.downloads))
                    .size(13)
                    .color(theme::TEXT_PRIMARY),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        );

        if let Some(followers) = details.followers {
            meta_col = meta_col.push(
                row![
                    icons::icon(icons::STAR, 14.0, theme::TEXT_MUTED),
                    text("Подписчики")
                        .size(12)
                        .color(theme::TEXT_MUTED)
                        .width(Length::Fill),
                    text(format_downloads(followers))
                        .size(13)
                        .color(theme::TEXT_PRIMARY),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            );
        }

        if let Some(lic) = &details.license {
            meta_col = meta_col.push(
                row![
                    text("Лицензия")
                        .size(12)
                        .color(theme::TEXT_MUTED)
                        .width(Length::Fill),
                    text(lic).size(12).color(theme::TEXT_SECONDARY),
                ]
                .align_y(Alignment::Center),
            );
        }

        if details.client_side != SideSupport::Unknown
            || details.server_side != SideSupport::Unknown
        {
            meta_col = meta_col.push(rule::horizontal(1).style(theme::divider_style));
            let mut env_row = row![].spacing(6);
            if details.client_side != SideSupport::Unknown {
                env_row = env_row.push(
                    container(text(format!("Клиент: {}", details.client_side.label_ru())).size(11))
                        .padding([3, 9])
                        .style(side_support_style(details.client_side)),
                );
            }
            if details.server_side != SideSupport::Unknown {
                env_row = env_row.push(
                    container(text(format!("Сервер: {}", details.server_side.label_ru())).size(11))
                        .padding([3, 9])
                        .style(side_support_style(details.server_side)),
                );
            }
            meta_col = meta_col.push(env_row.wrap().vertical_spacing(6));
        }

        if !details.categories.is_empty() {
            meta_col = meta_col.push(rule::horizontal(1).style(theme::divider_style));
            let mut cats = row![].spacing(5);
            for cat in details.categories.iter().take(8) {
                cats = cats.push(
                    container(text(cat).size(10))
                        .padding([2, 8])
                        .style(theme::pill_muted),
                );
            }
            meta_col = meta_col.push(cats.wrap().vertical_spacing(5));
        }
    } else if proj.loading_details {
        meta_col = meta_col.push(text("Загрузка...").size(12).color(theme::TEXT_MUTED));
    }

    cards = cards.push(
        container(meta_col)
            .padding(Padding::new(14.0))
            .width(Length::Fill)
            .style(theme::surface_card),
    );

    // 4. External Links Card
    if let Some(details) = &proj.details {
        let mut links_col = column![text("Ссылки").size(13).color(theme::TEXT_PRIMARY)].spacing(6);
        let mut has_any = false;

        let link_row = |label: &'static str, url: String| {
            button(
                row![
                    text(label)
                        .size(12)
                        .color(theme::TEXT_SECONDARY)
                        .width(Length::Fill),
                    icons::icon(icons::EXTERNAL_LINK, 13.0, theme::TEXT_MUTED),
                ]
                .align_y(Alignment::Center),
            )
            .padding([7, 10])
            .width(Length::Fill)
            .style(theme::ghost_button)
            .on_press(Message::OpenExternalUrl(url))
        };

        if !details.links.website_url.trim().is_empty() {
            links_col = links_col.push(link_row(
                "Страница проекта",
                details.links.website_url.clone(),
            ));
            has_any = true;
        }
        if let Some(url) = &details.links.source_url {
            links_col = links_col.push(link_row("Исходный код", url.clone()));
            has_any = true;
        }
        if let Some(url) = &details.links.wiki_url {
            links_col = links_col.push(link_row("Документация / Вики", url.clone()));
            has_any = true;
        }
        if let Some(url) = &details.links.issues_url {
            links_col = links_col.push(link_row("Трекер проблем", url.clone()));
            has_any = true;
        }
        if let Some(url) = &details.links.discord_url {
            links_col = links_col.push(link_row("Discord", url.clone()));
            has_any = true;
        }

        if has_any {
            cards = cards.push(
                container(links_col)
                    .padding(Padding::new(14.0))
                    .width(Length::Fill)
                    .style(theme::surface_card),
            );
        }
    }

    scrollable(cards.padding(Padding {
        top: 0.0,
        right: 4.0,
        bottom: 6.0,
        left: 0.0,
    }))
    .width(Length::FillPortion(32))
    .height(Length::Fill)
    .into()
}

fn view_project_description_tab<'a>(proj: &'a ProjectPageState) -> Element<'a, Message> {
    if proj.loading_details {
        return container(
            text("Загрузка описания проекта...")
                .size(13)
                .color(theme::TEXT_MUTED),
        )
        .padding(Padding::new(28.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::surface_card)
        .into();
    }

    if let Some(err) = &proj.details_error {
        return container(
            text(format!("Не удалось загрузить описание: {err}"))
                .size(13)
                .color(theme::ERROR),
        )
        .padding(Padding::new(20.0))
        .width(Length::Fill)
        .style(theme::conflict_box(true))
        .into();
    }

    let items = proj.active_body_markdown();
    if items.is_empty() {
        return container(text("Описание отсутствует.").size(13).color(theme::TEXT_MUTED))
            .padding(Padding::new(24.0))
            .width(Length::Fill)
            .style(theme::surface_card)
            .into();
    }

    let md_view = markdown::view(
        items,
        markdown::Settings::with_text_size(14, theme::markdown_style()),
    )
    .map(Message::OpenExternalUrl);

    scrollable(
        container(md_view)
            .padding([16, 20])
            .width(Length::Fill)
            .style(theme::surface_card),
    )
    .height(Length::Fill)
    .into()
}

fn view_project_versions_tab<'a>(
    app: &'a KosterApp,
    proj: &'a ProjectPageState,
    installed_entry: Option<&'a InstalledModEntry>,
    active_install: Option<&'a ActiveModInstall>,
) -> Element<'a, Message> {
    let mut filter_chips = row![].spacing(6);
    for ch in VersionChannelFilter::ALL {
        filter_chips = filter_chips.push(
            button(text(ch.label()).size(12))
                .padding([5, 11])
                .style(theme::chip_button(proj.channel_filter == ch))
                .on_press(Message::VersionChannelSelected(ch)),
        );
    }

    let filtered: Vec<&ProjectVersionItem> = proj
        .versions
        .iter()
        .filter(|v| proj.channel_filter.matches(v.channel))
        .collect();

    let top_bar = row![
        filter_chips,
        space::horizontal(),
        text(format!("Показано: {}", filtered.len()))
            .size(12)
            .color(theme::TEXT_MUTED),
    ]
    .align_y(Alignment::Center);

    let list_el: Element<'a, Message> = if proj.loading_versions {
        container(
            text("Загрузка списка версий...")
                .size(13)
                .color(theme::TEXT_MUTED),
        )
        .padding(Padding::new(28.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::surface_card)
        .into()
    } else if let Some(err) = &proj.versions_error {
        container(
            text(format!("Не удалось загрузить версии: {err}"))
                .size(13)
                .color(theme::ERROR),
        )
        .padding(Padding::new(18.0))
        .width(Length::Fill)
        .style(theme::conflict_box(true))
        .into()
    } else if filtered.is_empty() {
        container(
            column![
                text("Нет версий для выбранного фильтра.")
                    .size(14)
                    .color(theme::TEXT_PRIMARY),
                text("Попробуйте включить «Показать все версии MC» выше, чтобы увидеть всю историю релизов.")
                    .size(12)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .padding(Padding::new(28.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::surface_card)
        .into()
    } else {
        let mut cards = column![].spacing(10).width(Length::Fill);
        for ver in filtered {
            cards = cards.push(view_version_card(
                app,
                proj,
                ver,
                installed_entry,
                active_install,
            ));
        }
        scrollable(cards.padding(Padding {
            top: 0.0,
            right: 8.0,
            bottom: 6.0,
            left: 0.0,
        }))
        .height(Length::Fill)
        .into()
    };

    column![top_bar, list_el]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_version_card<'a>(
    app: &'a KosterApp,
    proj: &'a ProjectPageState,
    ver: &'a ProjectVersionItem,
    installed_entry: Option<&'a InstalledModEntry>,
    active_install: Option<&'a ActiveModInstall>,
) -> Element<'a, Message> {
    let channel_style: fn(&iced::Theme) -> container::Style = match ver.channel {
        VersionChannel::Release => theme::pill_success,
        VersionChannel::Beta => theme::pill_accent,
        VersionChannel::Alpha => theme::pill_error,
    };

    let is_this_installed = installed_entry.is_some_and(|e| {
        let by_ver_id = e
            .meta
            .as_ref()
            .and_then(|m| m.version_id.as_deref())
            .is_some_and(|vid| vid == ver.version_id);
        let base_fname = e.filename.strip_suffix(".disabled").unwrap_or(&e.filename);
        let by_fname = base_fname.eq_ignore_ascii_case(&ver.file_name);
        by_ver_id || by_fname
    });

    let this_version_active =
        active_install.filter(|a| a.version_id.as_deref() == Some(ver.version_id.as_str()));
    let project_busy_other_ver = active_install.is_some() && this_version_active.is_none();

    let install_ctrl: Element<'a, Message> = if proj.kind == ContentKind::Modpacks {
        let mut btn = button(text("Установить сборку").font(theme::FONT_SEMIBOLD).size(12))
            .padding([6, 13])
            .style(theme::primary_button);
        if app.active_modpack_install.is_none() {
            btn = btn.on_press(Message::InstallSpecificVersion(ver.clone()));
        }
        btn.into()
    } else if let Some(active) = this_version_active {
        row![
            container(text(active.progress_label()).size(11).color(theme::ACCENT))
                .padding([5, 9])
                .style(theme::pill_accent),
            button(icons::icon(icons::CLOSE, 12.0, theme::ERROR))
                .padding([5, 7])
                .style(theme::danger_button)
                .on_press(Message::CancelModInstall(active.key.clone())),
        ]
        .spacing(5)
        .align_y(Alignment::Center)
        .into()
    } else if is_this_installed {
        container(
            row![
                icons::icon(icons::CHECK, 12.0, theme::SUCCESS),
                text("Установлена").size(11).color(theme::SUCCESS),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([6, 11])
        .style(theme::pill_success)
        .into()
    } else {
        let label = if installed_entry.is_some() {
            "Переключить"
        } else if !ver.compatible_with_instance {
            "Всё равно поставить"
        } else {
            "Установить"
        };
        let style = if ver.compatible_with_instance {
            theme::primary_button
        } else {
            theme::secondary_button
        };
        let mut btn = button(text(label).size(12)).padding([6, 13]).style(style);
        if !project_busy_other_ver {
            btn = btn.on_press(Message::InstallSpecificVersion(ver.clone()));
        }
        btn.into()
    };

    let is_changelog_open = proj.expanded_changelogs.contains_key(&ver.version_id);
    let is_changelog_loading =
        proj.loading_changelog_id.as_deref() == Some(ver.version_id.as_str());

    let changelog_label = if is_changelog_loading {
        "Загрузка..."
    } else if is_changelog_open {
        "Скрыть"
    } else {
        "Changelog"
    };
    let mut changelog_btn = button(text(changelog_label).size(12))
        .padding([6, 11])
        .style(theme::secondary_button);
    if !is_changelog_loading {
        changelog_btn = changelog_btn.on_press(Message::ToggleVersionChangelog(ver.clone()));
    }

    let date_short = ver.date_published.get(..10).unwrap_or(&ver.date_published);
    let mut meta_parts = Vec::new();
    if !date_short.is_empty() {
        meta_parts.push(date_short.to_string());
    }
    if let Some(sz) = ver.file_size_bytes {
        meta_parts.push(format_file_size(sz));
    }
    if ver.downloads > 0 {
        meta_parts.push(format!("{} скач.", format_downloads(ver.downloads)));
    }
    meta_parts.push(ver.file_name.clone());

    let mut title_row = row![
        text(&ver.name).size(14).color(if ver.compatible_with_instance {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        }),
        container(text(ver.channel.label()).size(10))
            .padding([2, 8])
            .style(channel_style),
        text(format!("v{}", ver.version_number))
            .size(11)
            .color(theme::TEXT_MUTED),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    if !ver.compatible_with_instance {
        title_row = title_row.push(
            container(
                row![
                    icons::icon(icons::ALERT_TRIANGLE, 10.0, theme::ACCENT),
                    text("Другая MC / загрузчик").size(10),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([2, 8])
            .style(theme::pill_accent),
        );
    }

    let top_row = row![
        column![
            title_row.wrap().vertical_spacing(4),
            text(meta_parts.join("  ·  "))
                .size(11)
                .color(theme::TEXT_MUTED),
        ]
        .spacing(4)
        .width(Length::Fill),
        row![changelog_btn, install_ctrl]
            .spacing(7)
            .align_y(Alignment::Center),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let mut card_col = column![top_row].spacing(8).width(Length::Fill);

    // Show supported MC versions & loaders pills when showing full version history
    if proj.include_all_mc_versions
        && (!ver.game_versions.is_empty() || !ver.loaders.is_empty())
    {
        let mut compat_row = row![].spacing(5);
        for l in ver.loaders.iter().take(4) {
            compat_row = compat_row.push(
                container(text(l).size(10))
                    .padding([2, 7])
                    .style(theme::pill_purple),
            );
        }
        for gv in ver.game_versions.iter().take(6) {
            compat_row = compat_row.push(
                container(text(gv).size(10))
                    .padding([2, 7])
                    .style(theme::pill_muted),
            );
        }
        if ver.game_versions.len() > 6 {
            compat_row = compat_row.push(
                text(format!("+{}", ver.game_versions.len() - 6))
                    .size(10)
                    .color(theme::TEXT_MUTED),
            );
        }
        card_col = card_col.push(compat_row.wrap().vertical_spacing(4));
    }

    // Dependencies pills
    if !ver.dependencies.is_empty() {
        let mut dep_row = row![].spacing(6);
        for dep in &ver.dependencies {
            let dep_label = dep
                .resolved_title
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(dep.project_id.as_str());

            match dep.kind {
                DependencyKind::Required => {
                    dep_row = dep_row.push(
                        button(text(format!("Обязательно: {dep_label}")).size(11))
                            .padding([3, 9])
                            .style(theme::chip_button(true))
                            .on_press(Message::OpenProjectById {
                                source: proj.source,
                                project_id: dep.project_id.clone(),
                                title: dep_label.to_string(),
                            }),
                    );
                }
                DependencyKind::Optional => {
                    dep_row = dep_row.push(
                        button(
                            row![
                                text(format!("Опционально: {dep_label}")).size(11),
                                icons::icon(icons::EXTERNAL_LINK, 10.0, theme::TEXT_MUTED),
                            ]
                            .spacing(4)
                            .align_y(Alignment::Center),
                        )
                        .padding([3, 9])
                        .style(theme::dep_link_button)
                        .on_press(Message::OpenProjectById {
                            source: proj.source,
                            project_id: dep.project_id.clone(),
                            title: dep_label.to_string(),
                        }),
                    );
                }
                DependencyKind::Incompatible => {
                    let conflict_present = app.is_dependency_installed(proj.source, dep);
                    let badge_text = if conflict_present {
                        format!("Конфликт (установлен!): {dep_label}")
                    } else {
                        format!("Несовместимо: {dep_label}")
                    };
                    dep_row = dep_row.push(
                        container(
                            row![
                                icons::icon(icons::ALERT_TRIANGLE, 11.0, theme::ERROR),
                                text(badge_text).size(11),
                            ]
                            .spacing(4)
                            .align_y(Alignment::Center),
                        )
                        .padding([3, 9])
                        .style(theme::pill_error),
                    );
                }
                DependencyKind::Embedded => {
                    dep_row = dep_row.push(
                        container(text(format!("Встроено: {dep_label}")).size(11))
                            .padding([3, 9])
                            .style(theme::pill_muted),
                    );
                }
            }
        }
        card_col = card_col.push(dep_row.wrap().vertical_spacing(5));
    }

    // Expanded changelog block
    if let Some(items) = proj.expanded_changelogs.get(&ver.version_id) {
        let md = markdown::view(
            items,
            markdown::Settings::with_text_size(13, theme::markdown_style()),
        )
        .map(Message::OpenExternalUrl);

        card_col = card_col.push(
            container(md)
                .padding([10, 14])
                .width(Length::Fill)
                .style(theme::subtle_panel),
        );
    }

    container(card_col)
        .padding([12, 14])
        .width(Length::Fill)
        .style(theme::surface_card)
        .into()
}

fn view_project_gallery_tab<'a>(
    app: &'a KosterApp,
    proj: &'a ProjectPageState,
) -> Element<'a, Message> {
    let Some(details) = &proj.details else {
        return container(text("Загрузка галереи...").size(13).color(theme::TEXT_MUTED))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(theme::surface_card)
            .into();
    };

    if details.gallery.is_empty() {
        return container(
            text("У этого проекта нет скриншотов.")
                .size(13)
                .color(theme::TEXT_MUTED),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::surface_card)
        .into();
    }

    let idx = proj.gallery_index.min(details.gallery.len() - 1);
    let current = &details.gallery[idx];
    let display_url = gallery_display_url(details.source, current);
    let open_url = current.raw_url.as_deref().unwrap_or(&current.url);

    let mut prev_btn = button(
        row![
            icons::icon(icons::ARROW_LEFT, 13.0, theme::TEXT_PRIMARY),
            text("Пред.").size(12),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(theme::secondary_button);
    let mut next_btn = button(text("След.").size(12))
        .padding([6, 12])
        .style(theme::secondary_button);
    if details.gallery.len() > 1 {
        prev_btn = prev_btn.on_press(Message::GalleryPrev);
        next_btn = next_btn.on_press(Message::GalleryNext);
    }

    let nav_bar = row![
        prev_btn,
        text(format!("{} / {}", idx + 1, details.gallery.len()))
            .size(12)
            .color(theme::TEXT_SECONDARY),
        next_btn,
        space::horizontal(),
        button(
            row![
                text("Оригинал").size(12),
                icons::icon(icons::EXTERNAL_LINK, 12.0, theme::TEXT_SECONDARY),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 11])
        .style(theme::secondary_button)
        .on_press(Message::OpenExternalUrl(open_url.to_string())),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let failed = app
        .image_retry_counts
        .get(display_url)
        .copied()
        .unwrap_or(0)
        >= MAX_IMAGE_RETRIES;

    let frame_content: Element<'a, Message> = match app.image_cache.get(display_url) {
        Some(CachedImage::Raster(handle)) => image(handle.clone())
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(ContentFit::Contain)
            .into(),
        Some(CachedImage::Svg(handle)) => svg(handle.clone())
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(ContentFit::Contain)
            .into(),
        None if failed => text("Не удалось загрузить скриншот (или превышен лимит 8 МБ)")
            .size(13)
            .color(theme::TEXT_MUTED)
            .into(),
        None => text("Загрузка скриншота...")
            .size(13)
            .color(theme::TEXT_MUTED)
            .into(),
    };

    let image_box = container(frame_content)
        .padding(Padding::new(12.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::gallery_frame);

    let mut gal_col = column![nav_bar, image_box]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill);

    if current.title.is_some() || current.description.is_some() {
        let mut caption_col = column![].spacing(3);
        if let Some(title) = &current.title {
            caption_col = caption_col.push(text(title).size(14).color(theme::TEXT_PRIMARY));
        }
        if let Some(desc) = &current.description {
            caption_col = caption_col.push(text(desc).size(12).color(theme::TEXT_SECONDARY));
        }
        gal_col = gal_col.push(
            container(caption_col)
                .padding([10, 14])
                .width(Length::Fill)
                .style(theme::surface_card),
        );
    }

    gal_col.into()
}

// ---------------------------------------------------------------------------
// Installed Sub-tab (Conflict Detector + Presets + Batch Updates)
// ---------------------------------------------------------------------------

/// Renders the Mod Conflict Detector warning card when active mods conflict.
pub fn view_conflicts_card(app: &KosterApp) -> Option<Element<'_, Message>> {
    if app.installed_conflicts.is_empty() {
        return None;
    }

    let has_error = app
        .installed_conflicts
        .iter()
        .any(|c| c.severity == ConflictSeverity::Error);
    let title_color = if has_error {
        theme::ERROR
    } else {
        theme::ACCENT
    };

    let mut conflict_col = column![
        row![
            icons::icon(icons::ALERT_TRIANGLE, 16.0, title_color),
            text(format!(
                "Обнаружены конфликты модов ({})",
                app.installed_conflicts.len()
            ))
            .font(theme::FONT_SEMIBOLD)
            .size(14)
            .color(title_color),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(8);

    for c in &app.installed_conflicts {
        let sev_pill = match c.severity {
            ConflictSeverity::Error => {
                container(text("Ошибка").font(theme::FONT_SEMIBOLD).size(10))
                    .padding([2, 7])
                    .style(theme::pill_error)
            }
            ConflictSeverity::Warning => {
                container(text("Предупреждение").font(theme::FONT_SEMIBOLD).size(10))
                    .padding([2, 7])
                    .style(theme::pill_accent)
            }
        };

        let mut item_row = row![
            column![
                row![
                    sev_pill,
                    text(format!("{} ↔ {}", c.mod_a_name, c.mod_b_name))
                        .font(theme::FONT_SEMIBOLD)
                        .size(13)
                        .color(theme::TEXT_PRIMARY),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
                text(&c.reason).size(11).color(theme::TEXT_SECONDARY),
            ]
            .spacing(3)
            .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        if !c.mod_a_filename.is_empty() {
            item_row = item_row.push(
                button(
                    text(format!("Выкл {}", truncate_chars(&c.mod_a_name, 16)))
                        .font(theme::FONT_MEDIUM)
                        .size(11),
                )
                .padding([5, 10])
                .style(theme::secondary_button)
                .on_press(Message::ToggleInstalledContent(c.mod_a_filename.clone())),
            );
        }
        if let Some(b_fname) = &c.mod_b_filename {
            item_row = item_row.push(
                button(
                    text(format!("Выкл {}", truncate_chars(&c.mod_b_name, 16)))
                        .font(theme::FONT_MEDIUM)
                        .size(11),
                )
                .padding([5, 10])
                .style(theme::secondary_button)
                .on_press(Message::ToggleInstalledContent(b_fname.clone())),
            );
        }

        conflict_col = conflict_col.push(item_row);
    }

    Some(
        container(conflict_col)
            .padding([12, 14])
            .width(Length::Fill)
            .style(theme::conflict_box(has_error))
            .into(),
    )
}

pub fn view_installed_row<'a>(
    app: &'a KosterApp,
    entry: &'a InstalledModEntry,
) -> Element<'a, Message> {
    let display_name = entry
        .meta
        .as_ref()
        .map(|m| m.name.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&entry.filename);

    let source = entry
        .meta
        .as_ref()
        .map(|m| m.source)
        .unwrap_or(ModSource::Local);

    let icon_url = entry.meta.as_ref().and_then(|m| m.icon_url.as_deref());
    let icon = view_icon_tile(app, icon_url, display_name, 40.0);

    let update_cand = app.available_updates.get(&entry.filename);

    let mut badges = row![
        text(display_name)
            .font(theme::FONT_SEMIBOLD)
            .size(14)
            .color(if entry.enabled {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            }),
        container(text(source.label()).font(theme::FONT_MEDIUM).size(10))
            .padding([2, 8])
            .style(theme::pill_muted),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    if let Some(ver) = entry
        .meta
        .as_ref()
        .and_then(|m| m.version_number.as_deref())
        .filter(|v| !v.trim().is_empty())
    {
        badges = badges.push(
            text(format!("v{ver}"))
                .font(theme::FONT_MEDIUM)
                .size(11)
                .color(theme::TEXT_MUTED),
        );
    }

    if entry
        .meta
        .as_ref()
        .is_some_and(|m| m.installed_by_optimizer)
    {
        badges = badges.push(
            container(text("Оптимизация").font(theme::FONT_SEMIBOLD).size(10))
                .padding([2, 8])
                .style(theme::pill_purple),
        );
    }

    if !entry.enabled {
        badges = badges.push(
            container(text("Выкл").font(theme::FONT_SEMIBOLD).size(10))
                .padding([2, 8])
                .style(theme::pill_error),
        );
    }

    if let Some(cand) = update_cand {
        badges = badges.push(
            container(
                text(format!("Доступна v{}", cand.latest_version.version_number))
                    .font(theme::FONT_SEMIBOLD)
                    .size(10),
            )
            .padding([2, 8])
            .style(theme::pill_accent),
        );
    }

    let info = column![
        badges.wrap().vertical_spacing(4),
        text(format!(
            "{} · {}",
            entry.filename,
            format_file_size(entry.file_size_bytes)
        ))
        .size(11)
        .color(theme::TEXT_MUTED),
    ]
    .spacing(4)
    .width(Length::Fill);

    let left_body: Element<'a, Message> = if source != ModSource::Local
        && let Some(pid) = entry.meta.as_ref().and_then(|m| m.project_id.clone())
        && !pid.trim().is_empty()
    {
        button(
            row![icon, info]
                .spacing(12)
                .align_y(Alignment::Center)
                .width(Length::Fill),
        )
        .padding([4, 6])
        .width(Length::Fill)
        .style(theme::catalog_card_body_button)
        .on_press(Message::OpenProjectById {
            source,
            project_id: pid,
            title: display_name.to_string(),
        })
        .into()
    } else {
        row![icon, info]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
    };

    let mut actions = row![].spacing(7).align_y(Alignment::Center);

    if let Some(cand) = update_cand {
        let is_updating_this =
            app.updating_filename.as_deref() == Some(entry.filename.as_str()) || app.updating_all;
        let mut upd_btn = button(
            text(if is_updating_this {
                "Обновление..."
            } else {
                "Обновить"
            })
            .font(theme::FONT_SEMIBOLD)
            .size(12),
        )
        .padding([6, 13])
        .style(theme::primary_button);
        if !is_updating_this && app.updating_filename.is_none() && !app.updating_all {
            upd_btn = upd_btn.on_press(Message::ApplySingleUpdate(cand.clone()));
        }
        actions = actions.push(upd_btn);
    }

    let toggle_label = if entry.enabled { "Выкл" } else { "Вкл" };
    actions = actions
        .push(
            button(text(toggle_label).font(theme::FONT_MEDIUM).size(12))
                .padding([6, 12])
                .style(theme::secondary_button)
                .on_press(Message::ToggleInstalledContent(entry.filename.clone())),
        )
        .push(
            button(icons::icon(icons::TRASH, 14.0, theme::ERROR))
                .padding([6, 9])
                .style(theme::danger_button)
                .on_press(Message::RemoveInstalledContent(entry.filename.clone())),
        );

    container(
        row![left_body, actions]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .padding([10, 14])
    .width(Length::Fill)
    .style(theme::surface_card)
    .into()
}

fn side_support_style(side: SideSupport) -> fn(&iced::Theme) -> container::Style {
    match side {
        SideSupport::Required => theme::pill_success,
        SideSupport::Optional => theme::pill_info,
        SideSupport::Unsupported => theme::pill_error,
        SideSupport::Unknown => theme::pill_muted,
    }
}

fn format_downloads(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

fn format_file_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} МБ", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} КБ", bytes / 1024)
    } else {
        format!("{bytes} Б")
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}
