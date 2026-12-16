use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Color, Element, Font, Length, Padding};

use crate::app::{KosterApp, LogEntry, Message, ProcessState};
use crate::icons;
use crate::theme;

pub fn view(app: &KosterApp) -> Element<'_, Message> {
    let (status_label, status_badge_style): (String, fn(&iced::Theme) -> container::Style) =
        match &app.process_state {
            ProcessState::Idle => ("Ожидание запуска".to_string(), theme::pill_muted),
            ProcessState::Preparing {
                instance_name,
                stage,
                ..
            } => (
                format!("Подготовка «{instance_name}»: {stage}"),
                theme::pill_accent,
            ),
            ProcessState::Running { pid, instance_name } => (
                format!("Запущена — {instance_name} (PID {pid})"),
                theme::pill_success,
            ),
            ProcessState::Exited {
                exit_code,
                instance_name,
            } => match exit_code {
                Some(0) => (
                    format!("Остановлена — {instance_name} (код 0)"),
                    theme::pill_muted,
                ),
                Some(code) => (
                    format!("Завершена с кодом {code} — {instance_name}"),
                    theme::pill_error,
                ),
                None => (format!("Остановлена — {instance_name}"), theme::pill_muted),
            },
            ProcessState::Failed { error } => (format!("Ошибка: {error}"), theme::pill_error),
        };

    let mut action_row = row![].spacing(8).align_y(Alignment::Center);

    if app.is_launch_active() {
        action_row = action_row.push(
            button(
                row![
                    icons::icon(icons::STOP, 13.0, theme::ERROR),
                    text("Остановить").size(13),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([8, 14])
            .style(theme::danger_button)
            .on_press(Message::StopActiveLaunch),
        );
    }

    action_row = action_row
        .push(
            button(
                row![
                    icons::icon(icons::COPY, 13.0, theme::TEXT_SECONDARY),
                    text("Копировать").size(13),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([8, 13])
            .style(theme::secondary_button)
            .on_press(Message::CopyConsoleLogs),
        )
        .push(
            button(
                row![
                    icons::icon(icons::TRASH, 13.0, theme::TEXT_SECONDARY),
                    text("Очистить").size(13),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([8, 13])
            .style(theme::secondary_button)
            .on_press(Message::ClearConsoleLogs),
        );

    let header = row![
        column![
            row![
                text("Консоль")
                    .font(theme::FONT_BOLD)
                    .size(26)
                    .color(theme::TEXT_PRIMARY),
                container(text(status_label).font(theme::FONT_MEDIUM).size(11))
                    .padding([3, 10])
                    .style(status_badge_style),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            text(format!(
                "Строк в буфере: {} / {} (stdout и stderr Minecraft в реальном времени)",
                app.console_logs.len(),
                crate::app::MAX_CONSOLE_LINES
            ))
            .size(12)
            .color(theme::TEXT_MUTED),
        ]
        .spacing(4)
        .width(Length::Fill),
        action_row,
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let body: Element<'_, Message> = if app.console_logs.is_empty() {
        container(
            column![
                icons::icon(icons::TERMINAL, 36.0, theme::TEXT_MUTED),
                text("Консоль пока пуста")
                    .size(16)
                    .color(theme::TEXT_PRIMARY),
                text("Запустите сборку на вкладке «Сборки», чтобы видеть живые логи процесса Minecraft.")
                    .size(13)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(10)
            .align_x(Alignment::Center),
        )
        .padding(Padding::new(36.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::console_container)
        .into()
    } else {
        let mut log_col = column![].spacing(3).width(Length::Fill);
        for entry in &app.console_logs {
            let color = classify_log_color(entry);
            let rendered = if entry.is_stderr {
                format!("[ERR] {}", entry.line)
            } else {
                entry.line.clone()
            };
            log_col = log_col.push(
                text(rendered)
                    .size(12)
                    .font(Font::MONOSPACE)
                    .color(color),
            );
        }

        container(
            scrollable(log_col.padding(Padding::new(14.0)))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::console_container)
        .into()
    };

    column![header, body]
        .spacing(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn classify_log_color(entry: &LogEntry) -> Color {
    let line = &entry.line;
    if entry.is_stderr
        || line.contains("/ERROR")
        || line.contains("ERROR]")
        || line.contains("FATAL")
        || line.contains("Exception")
        || line.contains("Caused by:")
    {
        theme::LOG_ERROR
    } else if line.contains("/WARN") || line.contains("WARN]") {
        theme::ACCENT
    } else if line.starts_with("[Koster]") {
        theme::SUCCESS
    } else {
        theme::TEXT_SECONDARY
    }
}
