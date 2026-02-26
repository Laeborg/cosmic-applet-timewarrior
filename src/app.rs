// SPDX-License-Identifier: GPL-3.0

use crate::config::Config;
use crate::fl;
use crate::taskwarrior::TaskItem;
use crate::timewarrior::{TimewStatus, TrackedSummary};
use cosmic::cosmic_config::{self, CosmicConfigEntry};
use cosmic::iced::{window::Id, Alignment, Length, Limits, Subscription};
use cosmic::iced_winit::commands::popup::{destroy_popup, get_popup};
use cosmic::prelude::*;
use cosmic::widget;
use futures_util::SinkExt;
use std::time::Duration;

const POLL_MIN_SECS: u32 = 5;
const POLL_MAX_SECS: u32 = 60;
const POLL_STEP_SECS: u32 = 5;

pub struct AppModel {
    core: cosmic::Core,
    popup: Option<Id>,
    config: Config,
    config_handler: Option<cosmic_config::Config>,

    // Data
    timew_status: Option<TimewStatus>,
    tracked_summary: Option<TrackedSummary>,
    tasks: Vec<TaskItem>,
    fetch_error: Option<String>,
    action_error: Option<String>,

    // UI state — add task form
    new_task_input: String,
    new_task_tag_input: String,
    show_add_task: bool,
}

impl Default for AppModel {
    fn default() -> Self {
        Self {
            core: cosmic::Core::default(),
            popup: None,
            config: Config::default(),
            config_handler: None,
            timew_status: None,
            tracked_summary: None,
            tasks: vec![],
            fetch_error: None,
            action_error: None,
            new_task_input: String::new(),
            new_task_tag_input: String::new(),
            show_add_task: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    // Popup control
    TogglePopup,
    PopupClosed(Id),

    // Data polling
    TimewStatusFetched(Result<TimewStatus, String>),
    TasksFetched(Result<Vec<TaskItem>, String>),
    SummaryFetched(Result<TrackedSummary, String>),

    // Action result
    ActionDone(Result<(), String>),

    // taskwarrior actions
    TaskStart(String),
    TaskStop(String),
    ToggleAddTask,
    SetNewTaskInput(String),
    SetNewTaskTagInput(String),
    SubmitAddTask,

    // Config
    UpdateConfig(Config),
    SetPollInterval(u32),
}

impl cosmic::Application for AppModel {
    type Executor = cosmic::executor::Default;
    type Flags = ();
    type Message = Message;
    const APP_ID: &'static str = "com.laeborg.CosmicAppletTimewarrior";

    fn core(&self) -> &cosmic::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut cosmic::Core {
        &mut self.core
    }

    fn init(
        core: cosmic::Core,
        _flags: Self::Flags,
    ) -> (Self, cosmic::iced::Task<cosmic::Action<Self::Message>>) {
        let config_handler = cosmic_config::Config::new(Self::APP_ID, Config::VERSION).ok();
        let config = config_handler
            .as_ref()
            .map(|h| match Config::get_entry(h) {
                Ok(c) => c,
                Err((_, c)) => c,
            })
            .unwrap_or_default();

        let app = AppModel {
            core,
            config,
            config_handler,
            ..Default::default()
        };

        (app, cosmic::iced::Task::none())
    }

    fn on_close_requested(&self, id: Id) -> Option<Message> {
        Some(Message::PopupClosed(id))
    }

    /// Panel icon: shows timer icon with colored badge based on tracking state.
    fn view(&self) -> Element<'_, Self::Message> {
        use cosmic::iced::{
            alignment::{Horizontal, Vertical},
            Background, Border, Color,
        };

        let icon_size = self.core.applet.suggested_size(true).0;

        let icon: Element<_> = widget::container(
            widget::icon::from_name("com.laeborg.CosmicAppletTimewarrior").size(icon_size),
        )
        .padding([2, 5, 2, 2])
        .into();

        // Badge: shown only on error or when tracking is active.
        // Error → red "!". Active → green dot. Idle → no badge.
        let is_active = self
            .timew_status
            .as_ref()
            .map(|s| s.is_active())
            .unwrap_or(false)
            || self.tasks.iter().any(|t| t.active);

        let badge_info: Option<(String, Color)> = if self.fetch_error.is_some() {
            Some(("!".into(), Color::from_rgb(0.82, 0.18, 0.18)))
        } else if is_active {
            Some(("●".into(), Color::from_rgb(0.13, 0.65, 0.30)))
        } else {
            None
        };

        let content: Element<_> = if let Some((label, bg_color)) = badge_info {
            let badge: Element<_> = widget::container(
                widget::text(label).size(8).class(Color::WHITE),
            )
            .width(Length::Shrink)
            .height(13)
            .padding([0, 3])
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center)
            .class(cosmic::theme::Container::Custom(Box::new(move |_| {
                cosmic::iced_widget::container::Style {
                    background: Some(Background::Color(bg_color)),
                    border: Border {
                        radius: 100.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            })))
            .into();

            cosmic::iced::widget::Stack::new()
                .push(icon)
                .push(
                    widget::container(badge)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Horizontal::Right)
                        .align_y(Vertical::Bottom),
                )
                .into()
        } else {
            icon
        };

        self.core
            .applet
            .button_from_element(content, true)
            .on_press(Message::TogglePopup)
            .into()
    }

    fn view_window(&self, _id: Id) -> Element<'_, Self::Message> {
        self.core.applet.popup_container(self.main_view()).into()
    }

    fn subscription(&self) -> Subscription<Self::Message> {
        let interval = self.config.poll_interval_secs;

        Subscription::batch(vec![
            Subscription::run_with_id(
                interval,
                cosmic::iced::stream::channel(8, move |mut tx| async move {
                    loop {
                        let timew = crate::timewarrior::get_status().await;
                        let _ = tx.send(Message::TimewStatusFetched(timew)).await;
                        let tasks = crate::taskwarrior::get_tasks().await;
                        let _ = tx.send(Message::TasksFetched(tasks)).await;
                        let summary = crate::timewarrior::get_tracked_summary().await;
                        let _ = tx.send(Message::SummaryFetched(summary)).await;
                        tokio::time::sleep(Duration::from_secs(interval)).await;
                    }
                }),
            ),
            self.core()
                .watch_config::<Config>(Self::APP_ID)
                .map(|u| Message::UpdateConfig(u.config)),
        ])
    }

    fn update(
        &mut self,
        message: Self::Message,
    ) -> cosmic::iced::Task<cosmic::Action<Self::Message>> {
        match message {
            Message::TimewStatusFetched(Ok(status)) => {
                self.timew_status = Some(status);
                self.fetch_error = None;
            }
            Message::TimewStatusFetched(Err(e)) => {
                self.fetch_error = Some(e);
            }
            Message::TasksFetched(Ok(tasks)) => {
                self.tasks = tasks;
            }
            Message::TasksFetched(Err(e)) => {
                if self.fetch_error.is_none() {
                    self.fetch_error = Some(e);
                }
            }
            Message::UpdateConfig(config) => {
                self.config = config;
            }
            Message::SummaryFetched(Ok(summary)) => {
                self.tracked_summary = Some(summary);
            }
            Message::SummaryFetched(Err(_)) => {
                // Non-critical, silently ignore
            }
            Message::ActionDone(Ok(())) => {
                self.action_error = None;
                return cosmic::iced::Task::batch(vec![
                    cosmic::iced::Task::perform(
                        crate::timewarrior::get_status(),
                        |r| cosmic::Action::App(Message::TimewStatusFetched(r)),
                    ),
                    cosmic::iced::Task::perform(
                        crate::taskwarrior::get_tasks(),
                        |r| cosmic::Action::App(Message::TasksFetched(r)),
                    ),
                    cosmic::iced::Task::perform(
                        crate::timewarrior::get_tracked_summary(),
                        |r| cosmic::Action::App(Message::SummaryFetched(r)),
                    ),
                ]);
            }
            Message::ActionDone(Err(e)) => {
                self.action_error = Some(e);
            }

            // --- taskwarrior actions ---
            Message::TaskStart(uuid) => {
                self.action_error = None;
                let others: Vec<String> = self
                    .tasks
                    .iter()
                    .filter(|t| t.active && t.uuid != uuid)
                    .map(|t| t.uuid.clone())
                    .collect();
                for task in &mut self.tasks {
                    task.active = task.uuid == uuid;
                    if task.uuid == uuid {
                        task.elapsed_secs = 0;
                    }
                }
                return cosmic::iced::Task::perform(
                    async move {
                        for other_uuid in others {
                            let _ = crate::taskwarrior::stop_task(other_uuid).await;
                        }
                        crate::taskwarrior::start_task(uuid).await
                    },
                    |r| cosmic::Action::App(Message::ActionDone(r)),
                );
            }
            Message::TaskStop(uuid) => {
                self.action_error = None;
                if let Some(task) = self.tasks.iter_mut().find(|t| t.uuid == uuid) {
                    task.active = false;
                }
                return cosmic::iced::Task::perform(
                    crate::taskwarrior::stop_task(uuid),
                    |r| cosmic::Action::App(Message::ActionDone(r)),
                );
            }
            Message::ToggleAddTask => {
                self.show_add_task = !self.show_add_task;
                if !self.show_add_task {
                    self.new_task_input.clear();
                    self.new_task_tag_input.clear();
                }
            }
            Message::SetNewTaskInput(s) => {
                self.new_task_input = s;
            }
            Message::SetNewTaskTagInput(s) => {
                self.new_task_tag_input = s;
            }
            Message::SubmitAddTask => {
                let desc = self.new_task_input.clone();
                if !desc.trim().is_empty() {
                    let tags = self.new_task_tag_input.clone();
                    self.show_add_task = false;
                    self.new_task_input.clear();
                    self.new_task_tag_input.clear();
                    self.action_error = None;
                    return cosmic::iced::Task::perform(
                        crate::taskwarrior::add_task(desc, tags),
                        |r| cosmic::Action::App(Message::ActionDone(r)),
                    );
                }
            }

            // --- Config ---
            Message::SetPollInterval(secs) => {
                let secs = (secs / POLL_STEP_SECS * POLL_STEP_SECS)
                    .max(POLL_MIN_SECS)
                    .min(POLL_MAX_SECS);
                self.config.poll_interval_secs = secs as u64;
                if let Some(handler) = &self.config_handler {
                    let _ = self.config.write_entry(handler);
                }
            }

            // --- Popup ---
            Message::TogglePopup => {
                return if let Some(p) = self.popup.take() {
                    destroy_popup(p)
                } else {
                    let new_id = Id::unique();
                    self.popup.replace(new_id);
                    let mut popup_settings = self.core.applet.get_popup_settings(
                        self.core.main_window_id().unwrap(),
                        new_id,
                        None,
                        None,
                        None,
                    );
                    popup_settings.positioner.size_limits = Limits::NONE
                        .max_width(360.0)
                        .min_width(280.0)
                        .min_height(80.0)
                        .max_height(600.0);
                    get_popup(popup_settings)
                };
            }
            Message::PopupClosed(id) => {
                if self.popup.as_ref() == Some(&id) {
                    self.popup = None;
                }
            }
        }
        cosmic::iced::Task::none()
    }

    fn style(&self) -> Option<cosmic::iced_runtime::Appearance> {
        Some(cosmic::applet::style())
    }
}

impl AppModel {
    fn main_view(&self) -> Element<'_, Message> {
        let mut col = widget::column().width(Length::Fill);

        // --- Error banner ---
        if let Some(err) = &self.action_error {
            col = col.push(
                widget::container(widget::text(err.clone()).size(12))
                    .padding([8, 16])
                    .width(Length::Fill),
            );
            col = col.push(widget::divider::horizontal::default());
        }

        // --- Settings section ---
        col = col.push(
            widget::container(widget::text(fl!("settings-title")))
                .padding([12, 16, 6, 16])
                .width(Length::Fill),
        );

        // --- Poll interval slider ---
        let current_secs = (self.config.poll_interval_secs as u32)
            .max(POLL_MIN_SECS)
            .min(POLL_MAX_SECS);

        col = col.push(
            widget::container(
                widget::row()
                    .push(widget::text(fl!("poll-interval-label")))
                    .push(
                        widget::slider(
                            POLL_MIN_SECS..=POLL_MAX_SECS,
                            current_secs,
                            Message::SetPollInterval,
                        )
                        .step(POLL_STEP_SECS),
                    )
                    .push(widget::text(format!("{}s", current_secs)).size(13))
                    .spacing(12)
                    .align_y(Alignment::Center),
            )
            .padding([10, 16])
            .width(Length::Fill),
        );

        col = col.push(widget::divider::horizontal::default());
        col = col.push(self.tracked_section());
        col = col.push(widget::divider::horizontal::default());
        col = col.push(self.tasks_section());

        col.into()
    }

    fn tasks_section(&self) -> Element<'_, Message> {
        use cosmic::iced::Color;
        // Muted secondary text color for tags/project/elapsed
        let muted = Color::from_rgb(0.55, 0.55, 0.60);

        let mut col = widget::column().width(Length::Fill);

        // Section title
        col = col.push(
            widget::container(widget::text(fl!("tasks-title")))
                .padding([10, 16, 4, 16])
                .width(Length::Fill),
        );

        if self.tasks.is_empty() {
            col = col.push(
                widget::container(widget::text(fl!("no-tasks")).size(13))
                    .padding([6, 16])
                    .width(Length::Fill),
            );
        } else {
            for task in &self.tasks {
                let uuid_toggle = task.uuid.clone();
                let is_active = task.active;

                // Description (main text)
                let mut label_col = widget::column()
                    .push(widget::text(task.description.clone()).size(13));

                // Project · Tags: tag1, tag2 · elapsed  (all on one muted line)
                let mut meta_parts: Vec<String> = Vec::new();
                if let Some(p) = &task.project {
                    meta_parts.push(p.clone());
                }
                if !task.tags.is_empty() {
                    meta_parts.push(format!("Tags: {}", task.tags.join(", ")));
                }
                if let Some(elapsed) = self.timew_elapsed_for_task(task) {
                    meta_parts.push(crate::timewarrior::format_elapsed(elapsed));
                }
                if !meta_parts.is_empty() {
                    label_col = label_col.push(
                        widget::text(meta_parts.join("  ·  "))
                            .size(11)
                            .class(muted),
                    );
                }

                let toggle: Element<_> = widget::toggler(is_active)
                    .on_toggle(move |on| {
                        if on {
                            Message::TaskStart(uuid_toggle.clone())
                        } else {
                            Message::TaskStop(uuid_toggle.clone())
                        }
                    })
                    .into();

                col = col.push(
                    widget::container(
                        widget::row()
                            .push(label_col)
                            .push(widget::horizontal_space())
                            .push(toggle)
                            .align_y(Alignment::Center)
                            .spacing(8),
                    )
                    .padding([6, 16])
                    .width(Length::Fill),
                );
            }
        }

        col = col.push(widget::divider::horizontal::default());

        // Add task — chevron header (chevron button is the clickable part)
        let chevron = if self.show_add_task { "▴" } else { "▾" };
        col = col.push(
            widget::container(
                widget::row()
                    .push(widget::text(fl!("add-task")))
                    .push(widget::horizontal_space())
                    .push(widget::button::text(chevron).on_press(Message::ToggleAddTask)),
            )
            .padding([4, 16, 4, 16])
            .width(Length::Fill),
        );

        if self.show_add_task {
            col = col.push(
                widget::container(
                    widget::text_input(fl!("task-tag-placeholder"), &self.new_task_tag_input)
                        .on_input(Message::SetNewTaskTagInput),
                )
                .padding([4, 16])
                .width(Length::Fill),
            );
            col = col.push(
                widget::container(
                    widget::row()
                        .push(
                            widget::text_input(
                                fl!("task-placeholder"),
                                &self.new_task_input,
                            )
                            .on_input(Message::SetNewTaskInput)
                            .on_submit(|_| Message::SubmitAddTask),
                        )
                        .push(
                            widget::button::suggested(fl!("add"))
                                .on_press(Message::SubmitAddTask),
                        )
                        .spacing(8),
                )
                .padding([4, 16, 8, 16])
                .width(Length::Fill),
            );
        }

        col.into()
    }

    /// Returns elapsed seconds from the active timew interval that matches this task
    /// (matched by overlapping tags or description). Returns None if timew isn't
    /// tracking this task right now.
    fn timew_elapsed_for_task(&self, task: &TaskItem) -> Option<u64> {
        let intervals = self
            .timew_status
            .as_ref()
            .map(|s| s.active_intervals.as_slice())
            .unwrap_or(&[]);

        for interval in intervals {
            let tags_match = task.tags.iter().any(|t| interval.tags.contains(t));
            let desc_match = interval.tags.iter().any(|t| t == &task.description);
            if tags_match || desc_match {
                return Some(interval.elapsed_secs);
            }
        }
        None
    }
}
