//! Play/break sessions: how long to play, how long to stay logged out, and
//! how much every session may vary.

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;
use kraken_proto::{ScheduleInfo, SchedulePhase};
use rust_i18n::t;

use super::{State, widgets};
use crate::{i18n, theme};

/// "Playing · break in 1:12:00", "On a break · back in 2:40:00"…
pub fn status(info: &ScheduleInfo) -> String {
    let left = i18n::duration(info.remaining_secs);
    match info.phase {
        SchedulePhase::Playing => t!("schedule.playing", left = left).into_owned(),
        SchedulePhase::Leaving => t!("schedule.leaving").into_owned(),
        SchedulePhase::LoggingOut => t!("schedule.logging_out").into_owned(),
        SchedulePhase::OnBreak => t!("schedule.on_break", left = left).into_owned(),
    }
}

pub fn show(ui: &mut Ui, state: &mut State) {
    widgets::page_title(ui, icon::CLOCK, &t!("page.schedule"), &t!("schedule.subtitle"));
    let info = state.live().and_then(|l| l.schedule);
    let cfg = &mut state.profile.config.schedule;
    widgets::masonry(ui, "schedule", 2, |index, ui| {
        if index == 0 {
            widgets::card(ui, icon::GEAR, &t!("schedule.settings"), |ui| {
                if let Some(info) = &info {
                    ui.label(RichText::new(status(info)).strong().color(theme::ACCENT));
                    ui.add_space(theme::SPACE_XS);
                }
                widgets::toggle_row(
                    ui,
                    &t!("schedule.enabled"),
                    &t!("schedule.enabled_hint"),
                    &mut cfg.enabled,
                );
                widgets::field_row(ui, &t!("schedule.play"), |ui| {
                    ui.add(egui::Slider::new(&mut cfg.play_minutes, 10..=1440).suffix(" min"));
                });
                widgets::field_row(ui, &t!("schedule.break"), |ui| {
                    ui.add(egui::Slider::new(&mut cfg.break_minutes, 5..=1440).suffix(" min"));
                });
                widgets::field_row(ui, &t!("schedule.variation"), |ui| {
                    ui.add(egui::Slider::new(&mut cfg.variation_pct, 0..=50).suffix("%"));
                });
                widgets::toggle_row(
                    ui,
                    &t!("schedule.retreat"),
                    &t!("schedule.retreat_hint"),
                    &mut cfg.retreat,
                );
            });
        } else {
            widgets::card(ui, icon::INFO, &t!("schedule.how"), |ui| {
                let play = u64::from(cfg.play_minutes) * 60;
                let pause = u64::from(cfg.break_minutes) * 60;
                let spread = |secs: u64| secs * u64::from(cfg.variation_pct) / 100;
                ui.label(t!(
                    "schedule.example",
                    play_min = i18n::duration(play - spread(play)),
                    play_max = i18n::duration(play + spread(play)),
                    break_min = i18n::duration(pause - spread(pause)),
                    break_max = i18n::duration(pause + spread(pause))
                ));
                ui.add_space(theme::SPACE_XS);
                widgets::muted(ui, &t!("schedule.how_text"));
            });
        }
    });
}
