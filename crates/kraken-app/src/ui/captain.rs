//! Captains playing bonus maps on their own (the captain window's bonus map
//! tab): rules in order, a boost per run, how many runs, and the slots.

use std::collections::HashMap;

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;
use kraken_proto::CaptainRule;
use rust_i18n::t;

use super::bonus::map_name;
use super::names::Entry;
use super::npc::{picker_labeled, remove_button};
use super::widgets::{Col, Table};
use super::{State, widgets};
use crate::{i18n, theme};

const RULE_COLUMNS: [Col; 5] = [
    Col::Fill,
    Col::Fixed(70.0),
    Col::Fixed(96.0),
    Col::Fixed(160.0),
    Col::Fixed(124.0),
];
const SLOT_COLUMNS: [Col; 4] = [Col::Fixed(54.0), Col::Fill, Col::Fixed(150.0), Col::Fixed(110.0)];

fn slot_status(status: &str) -> RichText {
    let (text, tint) = match status {
        "READY" => (t!("captain.ready").into_owned(), theme::MUTED),
        "ON_DUTY" => (t!("captain.on_duty").into_owned(), theme::ACCENT),
        "COLLECT_REWARD" => (t!("captain.collect").into_owned(), theme::SUCCESS),
        "COOLING_DOWN" => (t!("captain.cooling").into_owned(), theme::WARNING),
        "TO_BE_RENTED" => (t!("captain.locked").into_owned(), theme::MUTED),
        other => (other.to_owned(), theme::MUTED),
    };
    RichText::new(text).color(tint)
}

pub fn show(ui: &mut Ui, state: &mut State) {
    let info = state.live().and_then(|l| l.captain.clone());
    let maps: Vec<(i16, i64)> = info.as_ref().map(|i| i.maps.clone()).unwrap_or_default();
    let done: Vec<(i16, u32)> = info.as_ref().map(|i| i.done.clone()).unwrap_or_default();
    let entries: Vec<Entry> = maps
        .iter()
        .map(|(id, left)| Entry {
            id: i32::from(*id),
            name: t!("bonus.owned", name = map_name(state, *id), count = left).into_owned(),
            nearby: false,
        })
        .collect();
    let names: HashMap<i16, String> = maps
        .iter()
        .map(|(id, _)| *id)
        .chain(state.profile.config.captain.rules.iter().map(|r| r.map))
        .map(|id| (id, map_name(state, id)))
        .collect();
    let captain_names: HashMap<i64, String> = info
        .as_ref()
        .map(|i| {
            i.captains
                .iter()
                .map(|c| (c.id, format!("{} · Lv {} · {}%", c.name, c.level, c.hp_percent)))
                .collect()
        })
        .unwrap_or_default();

    let cfg = &mut state.profile.config.captain;
    widgets::card(ui, icon::USERS_THREE, &t!("captain.title"), |ui| {
        widgets::toggle_row(
            ui,
            &t!("captain.enabled"),
            &t!("captain.enabled_hint"),
            &mut cfg.enabled,
        );
        ui.add_space(theme::SPACE_XS);
        let taken: Vec<i32> = cfg.rules.iter().map(|r| i32::from(r.map)).collect();
        let label = |count: usize| t!("bonus.pick", count = count).into_owned();
        if let Some(entry) = picker_labeled(
            ui,
            "captain-picker",
            &mut state.search.captain,
            &entries,
            &taken,
            label,
        ) {
            let id = entry.id as i16;
            cfg.rules.push(CaptainRule {
                map: id,
                name: names.get(&id).cloned().unwrap_or_default(),
                boost: 0,
                runs: Some(1),
            });
        }
        if info.is_none() {
            widgets::muted(ui, &t!("captain.unknown"));
        }
        widgets::muted(ui, &t!("captain.rules_hint"));
        ui.add_space(theme::SPACE_XS);
        if !cfg.rules.is_empty() {
            let table = Table::new(ui, &RULE_COLUMNS);
            table.header(
                ui,
                &[
                    &t!("bonus.map"),
                    &t!("bonus.left"),
                    &t!("captain.boost"),
                    &t!("bonus.count"),
                    "",
                ],
            );
            let mut remove = None;
            let mut swap = None;
            let len = cfg.rules.len();
            for (index, rule) in cfg.rules.iter_mut().enumerate() {
                let name = names.get(&rule.map).cloned().unwrap_or_else(|| rule.name.clone());
                let left = maps.iter().find(|(m, _)| *m == rule.map).map_or(0, |(_, n)| *n);
                let finished = done.iter().find(|(m, _)| *m == rule.map).map_or(0, |(_, n)| *n);
                table.row(ui, index, |cells| {
                    cells.text(format!("{}. {name}", index + 1));
                    cells.text(left.to_string());
                    cells.cell(|ui| {
                        let none = t!("captain.no_boost").into_owned();
                        ui.add(
                            egui::DragValue::new(&mut rule.boost)
                                .range(0..=5)
                                .speed(0.05)
                                .custom_formatter(
                                    move |v, _| {
                                        if v < 0.5 { none.clone() } else { format!("x{v:.0}") }
                                    },
                                ),
                        )
                        .on_hover_text(t!("captain.boost_hint"));
                    });
                    cells.cell(|ui| {
                        let mut all = rule.runs.is_none();
                        if ui.checkbox(&mut all, t!("bonus.all")).changed() {
                            rule.runs = if all { None } else { Some(1) };
                        }
                        if let Some(runs) = rule.runs.as_mut() {
                            ui.add(egui::DragValue::new(runs).range(1..=999));
                        }
                        widgets::muted(ui, &format!("· {finished}"));
                    });
                    cells.right(|ui| {
                        if remove_button(ui) {
                            remove = Some(index);
                        }
                        if widgets::icon_button(
                            ui,
                            icon::ARROW_DOWN,
                            &t!("bonus.down"),
                            theme::MUTED,
                            index + 1 < len,
                        )
                        .clicked()
                        {
                            swap = Some((index, index + 1));
                        }
                        if widgets::icon_button(ui, icon::ARROW_UP, &t!("bonus.up"), theme::MUTED, index > 0)
                            .clicked()
                        {
                            swap = Some((index - 1, index));
                        }
                    });
                });
            }
            if let Some((a, b)) = swap {
                cfg.rules.swap(a, b);
            }
            if let Some(index) = remove {
                cfg.rules.remove(index);
            }
        }
        let Some(info) = &info else { return };
        if info.slots.is_empty() {
            return;
        }
        ui.add_space(theme::SPACE_S);
        ui.label(RichText::new(t!("captain.slots")).strong());
        let table = Table::new(ui, &SLOT_COLUMNS);
        for (index, slot) in info.slots.iter().enumerate() {
            let captain = slot
                .captain
                .and_then(|c| captain_names.get(&c).cloned())
                .unwrap_or_else(|| "—".into());
            let run = slot.map.map_or_else(
                || "—".to_owned(),
                |m| {
                    let name = names.get(&m).cloned().unwrap_or_else(|| m.to_string());
                    format!("{name} · {}", i18n::duration(slot.remaining_secs))
                },
            );
            table.row(ui, index, |cells| {
                cells.text(format!("#{}", slot.slot));
                cells.text(captain);
                cells.text(run);
                cells.text(slot_status(&slot.status));
            });
        }
    });
}
