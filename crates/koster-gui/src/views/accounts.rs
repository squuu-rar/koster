use iced::widget::{button, column, container, row, rule, scrollable, text, text_input};
use iced::{Alignment, Element, Length, Padding};
use koster_core::{Account, AccountKind, offline_minecraft_uuid, validate_username};

use crate::app::{KosterApp, Message};
use crate::icons;
use crate::theme;

pub fn view(app: &KosterApp) -> Element<'_, Message> {
    let header = column![
        text("Аккаунты")
            .font(theme::FONT_BOLD)
            .size(26)
            .color(theme::TEXT_PRIMARY),
        text("Офлайн-профили и учётные записи Ely.by с поддержкой скинов.")
            .size(13)
            .color(theme::TEXT_MUTED),
    ]
    .spacing(3);

    let add_cards = row![view_add_offline_card(app), view_elyby_login_card(app)]
        .spacing(16)
        .width(Length::Fill);

    let list_section = view_accounts_list(app);

    column![header, add_cards, list_section]
        .spacing(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_add_offline_card(app: &KosterApp) -> Element<'_, Message> {
    let trimmed = app.new_offline_username.trim();
    let validation_status: Element<'_, Message> = if trimmed.is_empty() {
        text("Ник: от 3 до 16 символов (латиница, цифры и _).")
            .size(12)
            .color(theme::TEXT_MUTED)
            .into()
    } else {
        match validate_username(trimmed) {
            Ok(()) => {
                let preview_uuid = offline_minecraft_uuid(trimmed);
                text(format!("UUID: {preview_uuid}"))
                    .size(12)
                    .color(theme::SUCCESS)
                    .into()
            }
            Err(_) => text("Недопустимый ник: используйте 3–16 символов [A-Za-z0-9_].")
                .size(12)
                .color(theme::ERROR)
                .into(),
        }
    };

    let can_submit = !trimmed.is_empty() && validate_username(trimmed).is_ok();
    let mut add_btn = button(
        row![
            icons::icon(
                icons::PLUS,
                14.0,
                if can_submit {
                    theme::TEXT_PRIMARY
                } else {
                    theme::TEXT_MUTED
                },
            ),
            text("Добавить").font(theme::FONT_SEMIBOLD).size(13),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([9, 16])
    .style(theme::primary_button);
    if can_submit {
        add_btn = add_btn.on_press(Message::AddOfflineAccount);
    }

    container(
        column![
            text("Офлайн-аккаунт")
                .font(theme::FONT_SEMIBOLD)
                .size(15)
                .color(theme::TEXT_PRIMARY),
            text("Локальный профиль без авторизации (UUID совместим с офлайн-серверами).")
                .size(12)
                .color(theme::TEXT_MUTED),
            row![
                text_input("Никнейм игрока (например, Steve)", &app.new_offline_username)
                    .on_input(Message::OfflineUsernameChanged)
                    .on_submit(Message::AddOfflineAccount)
                    .padding([9, 12])
                    .style(theme::input_style)
                    .width(Length::Fill),
                add_btn,
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            validation_status,
        ]
        .spacing(10),
    )
    .padding(Padding::new(18.0))
    .width(Length::FillPortion(5))
    .style(theme::surface_card)
    .into()
}

fn view_elyby_login_card(app: &KosterApp) -> Element<'_, Message> {
    let can_submit = !app.elyby_loading
        && !app.elyby_username.trim().is_empty()
        && !app.elyby_password.is_empty();

    let btn_label = if app.elyby_loading {
        "Вход..."
    } else {
        "Войти"
    };

    let mut submit_btn = button(text(btn_label).font(theme::FONT_SEMIBOLD).size(13))
        .padding([9, 18])
        .style(theme::primary_button);
    if can_submit {
        submit_btn = submit_btn.on_press(Message::SubmitElyByLogin);
    }

    let totp_label = if app.elyby_needs_2fa {
        text("Код 2FA (требуется для этого аккаунта)")
            .size(12)
            .color(theme::ACCENT)
    } else {
        text("Код 2FA (опционально)").size(12).color(theme::TEXT_MUTED)
    };

    container(
        column![
            row![
                text("Вход через Ely.by")
                    .font(theme::FONT_SEMIBOLD)
                    .size(15)
                    .color(theme::TEXT_PRIMARY)
                    .width(Length::Fill),
                container(
                    text("Скины + authlib-injector")
                        .font(theme::FONT_MEDIUM)
                        .size(11)
                )
                .padding([3, 9])
                .style(theme::pill_success),
            ]
            .align_y(Alignment::Center),
            text_input("Логин или Email Ely.by", &app.elyby_username)
                .on_input(Message::ElyByUsernameChanged)
                .padding([9, 12])
                .style(theme::input_style),
            text_input("Пароль", &app.elyby_password)
                .on_input(Message::ElyByPasswordChanged)
                .on_submit(Message::SubmitElyByLogin)
                .secure(true)
                .padding([9, 12])
                .style(theme::input_style),
            column![
                totp_label,
                row![
                    text_input("6-значный код TOTP", &app.elyby_totp)
                        .on_input(Message::ElyByTotpChanged)
                        .on_submit(Message::SubmitElyByLogin)
                        .padding([9, 12])
                        .style(theme::input_style)
                        .width(Length::Fill),
                    submit_btn,
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(5),
        ]
        .spacing(10),
    )
    .padding(Padding::new(18.0))
    .width(Length::FillPortion(5))
    .style(theme::surface_card)
    .into()
}

fn view_accounts_list(app: &KosterApp) -> Element<'_, Message> {
    let accounts = app.accounts.list();
    if accounts.is_empty() {
        return container(
            column![
                icons::icon(icons::USER, 36.0, theme::TEXT_MUTED),
                text("Список аккаунтов пуст")
                    .size(16)
                    .color(theme::TEXT_PRIMARY),
                text("Добавьте офлайн-аккаунт или войдите через Ely.by выше, чтобы запускать сборки.")
                    .size(13)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .padding(Padding::new(32.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::surface_card)
        .into();
    }

    let mut list = column![].spacing(8).width(Length::Fill);
    for acc in accounts {
        let is_active = app.config.active_account_id == Some(acc.id);
        list = list.push(view_account_row(acc, is_active));
    }

    container(
        column![
            text(format!("Сохранённые аккаунты ({})", accounts.len()))
                .size(14)
                .color(theme::TEXT_PRIMARY),
            rule::horizontal(1).style(theme::divider_style),
            scrollable(list.padding(Padding {
                top: 2.0,
                right: 6.0,
                bottom: 4.0,
                left: 0.0,
            }))
            .height(Length::Fill),
        ]
        .spacing(12)
        .height(Length::Fill),
    )
    .padding(Padding::new(18.0))
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::surface_card)
    .into()
}

fn view_account_row(acc: &Account, is_active: bool) -> Element<'_, Message> {
    let (kind_text, kind_style, avatar_color): (
        &'static str,
        fn(&iced::Theme) -> container::Style,
        iced::Color,
    ) = match &acc.kind {
        AccountKind::Offline => ("Offline", theme::pill_muted, theme::ACCENT),
        AccountKind::ElyBy { .. } => ("Ely.by", theme::pill_success, theme::SUCCESS),
        AccountKind::Microsoft { .. } => ("Microsoft", theme::pill_accent, theme::INFO),
    };

    let initial = acc
        .username
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string());

    let avatar = container(
        text(initial)
            .font(theme::FONT_BOLD)
            .size(15)
            .color(theme::TEXT_ON_ACCENT),
    )
    .width(Length::Fixed(36.0))
    .height(Length::Fixed(36.0))
    .center_x(Length::Fixed(36.0))
    .center_y(Length::Fixed(36.0))
    .style(theme::avatar_circle(avatar_color));

    let mut title_row = row![
        text(&acc.username)
            .font(theme::FONT_SEMIBOLD)
            .size(15)
            .color(theme::TEXT_PRIMARY),
        container(text(kind_text).font(theme::FONT_MEDIUM).size(11))
            .padding([2, 8])
            .style(kind_style),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if is_active {
        title_row = title_row.push(
            container(text("Активный").size(11))
                .padding([2, 8])
                .style(theme::pill_accent),
        );
    }

    let info = column![
        title_row,
        text(format!("UUID: {}", acc.mc_uuid))
            .size(11)
            .color(theme::TEXT_MUTED),
    ]
    .spacing(4)
    .width(Length::Fill);

    let mut actions = row![].spacing(8).align_y(Alignment::Center);
    if !is_active {
        actions = actions.push(
            button(
                row![
                    icons::icon(icons::CHECK, 13.0, theme::TEXT_PRIMARY),
                    text("Выбрать").size(12),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([7, 13])
            .style(theme::secondary_button)
            .on_press(Message::SelectActiveAccount(acc.id)),
        );
    }
    actions = actions.push(
        button(icons::icon(icons::TRASH, 14.0, theme::ERROR))
            .padding([7, 10])
            .style(theme::danger_button)
            .on_press(Message::DeleteAccount(acc.id)),
    );

    container(
        row![avatar, info, actions]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .padding([10, 14])
    .width(Length::Fill)
    .style(if is_active {
        theme::elevated_card
    } else {
        theme::subtle_panel
    })
    .into()
}
