//! Captains (League of Captains): the jobs in the slots, the captains with
//! their perks and vitality, the bonus maps captains can play and the rules
//! the bot plays them by.

use std::collections::HashMap;

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;
use kraken_proto::{CaptainInfo, CaptainRule};
use rust_i18n::t;

use super::bonus::map_name;
use super::npc::remove_button;
use super::widgets::{Col, Table};
use super::{State, widgets};
use crate::{i18n, theme};

const RULE_COLUMNS: [Col; 6] = [
    Col::Fill,
    Col::Fixed(60.0),
    Col::Fixed(90.0),
    Col::Fixed(150.0),
    Col::Fixed(60.0),
    Col::Fixed(124.0),
];
const SLOT_COLUMNS: [Col; 5] = [
    Col::Fixed(44.0),
    Col::Fixed(110.0),
    Col::Fill,
    Col::Fixed(170.0),
    Col::Fixed(90.0),
];
const CAPTAIN_COLUMNS: [Col; 6] = [
    Col::Fill,
    Col::Fixed(70.0),
    Col::Fixed(46.0),
    Col::Fixed(120.0),
    Col::Fill,
    Col::Fixed(120.0),
];
const MAP_COLUMNS: [Col; 8] = [
    Col::Fill,
    Col::Fixed(56.0),
    Col::Fixed(130.0),
    Col::Fixed(56.0),
    Col::Fixed(50.0),
    Col::Fixed(64.0),
    Col::Fixed(64.0),
    Col::Fixed(44.0),
];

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

fn tier(rarity: i32) -> String {
    let stars = rarity.clamp(0, 5) as usize;
    format!("{}{}", "★".repeat(stars), "☆".repeat(5 - stars))
}

/// "2/4 slots busy · 18 captains", for the page and the HUD.
pub fn summary(info: &CaptainInfo) -> String {
    let open: Vec<_> = info.slots.iter().filter(|s| s.status != "TO_BE_RENTED").collect();
    let busy = open
        .iter()
        .filter(|s| matches!(s.status.as_str(), "ON_DUTY" | "COLLECT_REWARD" | "COOLING_DOWN"))
        .count();
    t!(
        "captain.summary",
        busy = busy,
        slots = open.len(),
        captains = info.captains.len()
    )
    .into_owned()
}

pub fn show(ui: &mut Ui, state: &mut State) {
    widgets::page_title(
        ui,
        icon::USERS_THREE,
        &t!("page.captains"),
        &t!("captain.subtitle"),
    );
    let info = state.live().and_then(|l| l.captain.clone());
    let names: HashMap<i16, String> = info
        .iter()
        .flat_map(|i| i.maps.iter().map(|m| m.map))
        .chain(state.profile.config.captain.rules.iter().map(|r| r.map))
        .map(|id| (id, map_name(state, id)))
        .collect();
    let name_of = |id: i16| names.get(&id).cloned().unwrap_or_else(|| format!("#{id}"));

    automation(ui, state, info.as_ref(), &name_of);
    ui.add_space(theme::SPACE_M);
    let Some(info) = info else {
        widgets::card(ui, icon::INFO, &t!("captain.jobs"), |ui| {
            widgets::muted(ui, &t!("captain.unknown"));
        });
        return;
    };
    jobs(ui, &info, &name_of);
    ui.add_space(theme::SPACE_M);
    captains(ui, &info);
    ui.add_space(theme::SPACE_M);
    maps(ui, state, &info, &name_of);
}

fn automation(ui: &mut Ui, state: &mut State, info: Option<&CaptainInfo>, name_of: &dyn Fn(i16) -> String) {
    let cfg = &mut state.profile.config.captain;
    widgets::card(ui, icon::GEAR, &t!("captain.automation"), |ui| {
        if let Some(info) = info {
            ui.label(RichText::new(summary(info)).strong().color(theme::ACCENT));
            ui.add_space(theme::SPACE_XS);
        }
        widgets::toggle_row(
            ui,
            &t!("captain.enabled"),
            &t!("captain.enabled_hint"),
            &mut cfg.enabled,
        );
        widgets::muted(ui, &t!("captain.rules_hint"));
        ui.add_space(theme::SPACE_XS);
        if cfg.rules.is_empty() {
            widgets::muted(ui, &t!("captain.no_rules"));
            return;
        }
        let table = Table::new(ui, &RULE_COLUMNS);
        table.header(
            ui,
            &[
                &t!("bonus.map"),
                &t!("bonus.left"),
                &t!("captain.boost"),
                &t!("bonus.count"),
                &t!("bonus.done"),
                "",
            ],
        );
        let mut remove = None;
        let mut swap = None;
        let len = cfg.rules.len();
        for (index, rule) in cfg.rules.iter_mut().enumerate() {
            let map = info.and_then(|i| i.maps.iter().find(|m| m.map == rule.map));
            let left = map.map_or(0, |m| m.available);
            let finished = info
                .and_then(|i| i.done.iter().find(|(m, _)| *m == rule.map))
                .map_or(0, |(_, n)| *n);
            let fitting = map.map_or(0, |m| m.fitting);
            table.row(ui, index, |cells| {
                cells.cell(|ui| {
                    ui.add(egui::Label::new(format!("{}. {}", index + 1, name_of(rule.map))).truncate());
                    if map.is_some() && fitting == 0 {
                        ui.label(RichText::new(icon::WARNING).color(theme::WARNING))
                            .on_hover_text(t!("captain.no_fit"));
                    }
                });
                cells.text(left.to_string());
                cells.cell(|ui| {
                    let none = t!("captain.no_boost").into_owned();
                    ui.add(
                        egui::DragValue::new(&mut rule.boost)
                            .range(0..=5)
                            .speed(0.05)
                            .custom_formatter(
                                move |v, _| if v < 0.5 { none.clone() } else { format!("x{v:.0}") },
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
                });
                cells.text(finished.to_string());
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
    });
}

fn jobs(ui: &mut Ui, info: &CaptainInfo, name_of: &dyn Fn(i16) -> String) {
    let names: HashMap<i64, String> = info.captains.iter().map(|c| (c.id, c.name.clone())).collect();
    widgets::card(ui, icon::ANCHOR, &t!("captain.jobs"), |ui| {
        let table = Table::new(ui, &SLOT_COLUMNS);
        table.header(
            ui,
            &[
                "#",
                &t!("captain.state"),
                &t!("captain.captain"),
                &t!("captain.job"),
                &t!("captain.left"),
            ],
        );
        for (index, slot) in info.slots.iter().enumerate() {
            let captain = slot
                .captain
                .and_then(|c| names.get(&c).cloned())
                .unwrap_or_else(|| "—".into());
            let job = slot.map.map_or_else(|| "—".to_owned(), name_of);
            let left = if slot.remaining_secs > 0 {
                i18n::duration(slot.remaining_secs)
            } else {
                "—".into()
            };
            table.row(ui, index, |cells| {
                cells.text(format!("{}", slot.slot));
                cells.text(slot_status(&slot.status));
                cells.text(captain);
                cells.text(job);
                cells.text(left);
            });
        }
    });
}

fn captains(ui: &mut Ui, info: &CaptainInfo) {
    let mut list: Vec<_> = info.captains.iter().collect();
    list.sort_by_key(|c| {
        (
            std::cmp::Reverse(c.rarity),
            std::cmp::Reverse(c.level),
            c.name.clone(),
        )
    });
    widgets::card(
        ui,
        icon::USERS,
        &t!("captain.captains", count = list.len()),
        |ui| {
            let table = Table::new(ui, &CAPTAIN_COLUMNS);
            table.header(
                ui,
                &[
                    &t!("captain.captain"),
                    &t!("captain.tier"),
                    &t!("captain.level"),
                    &t!("captain.hp"),
                    &t!("captain.perks"),
                    &t!("captain.state"),
                ],
            );
            for (index, c) in list.iter().enumerate() {
                let perks = if c.perks.is_empty() {
                    "—".to_owned()
                } else {
                    c.perks.join(", ")
                };
                let state = if c.busy {
                    RichText::new(t!("captain.on_duty")).color(theme::ACCENT)
                } else if !c.available {
                    RichText::new(t!("captain.unavailable")).color(theme::MUTED)
                } else if c.heal_minutes > 0 {
                    RichText::new(t!(
                        "captain.healing",
                        left = i18n::duration(c.heal_minutes as u64 * 60)
                    ))
                    .color(theme::WARNING)
                } else {
                    RichText::new(t!("captain.free")).color(theme::SUCCESS)
                };
                table.row(ui, index, |cells| {
                    cells.text(RichText::new(&c.name).strong());
                    cells.text(RichText::new(tier(c.rarity)).color(theme::WARNING));
                    cells.text(c.level.to_string());
                    cells.cell(|ui| {
                        let fraction = if c.hp_max > 0 {
                            c.hp as f32 / c.hp_max as f32
                        } else {
                            1.0
                        };
                        ui.add(
                            egui::Label::new(RichText::new(format!("{}/{}", c.hp, c.hp_max)).small())
                                .truncate(),
                        );
                        widgets::bar(ui, fraction, widgets::hp_tint(fraction * 100.0));
                    });
                    cells.text(perks);
                    cells.text(state);
                });
            }
        },
    );
}

fn maps(ui: &mut Ui, state: &mut State, info: &CaptainInfo, name_of: &dyn Fn(i16) -> String) {
    let rules = &mut state.profile.config.captain.rules;
    widgets::card(
        ui,
        icon::MAP_TRIFOLD,
        &t!("captain.maps", count = info.maps.len()),
        |ui| {
            widgets::muted(ui, &t!("captain.maps_hint"));
            ui.add_space(theme::SPACE_XS);
            let table = Table::new(ui, &MAP_COLUMNS);
            table.header(
                ui,
                &[
                    &t!("bonus.map"),
                    &t!("bonus.left"),
                    &t!("captain.perk"),
                    &t!("captain.risk"),
                    &t!("captain.tier_short"),
                    &t!("captain.duration"),
                    &t!("captain.fitting"),
                    "",
                ],
            );
            for (index, map) in info.maps.iter().enumerate() {
                let listed = rules.iter().any(|r| r.map == map.map);
                let fit = if map.fitting > 0 {
                    RichText::new(map.fitting.to_string()).color(theme::SUCCESS)
                } else {
                    RichText::new("0").color(theme::DANGER)
                };
                table.row(ui, index, |cells| {
                    cells.text(name_of(map.map));
                    cells.text(map.available.to_string());
                    cells.text(if map.perk.is_empty() {
                        t!("captain.perk_any").into_owned()
                    } else {
                        map.perk.clone()
                    });
                    cells.text(map.risk.to_string());
                    cells.text(map.tier.to_string());
                    cells.text(i18n::duration(u64::from(map.minutes) * 60));
                    cells.text(fit);
                    cells.right(|ui| {
                        if listed {
                            ui.label(RichText::new(icon::CHECK).color(theme::SUCCESS));
                        } else if widgets::icon_button(
                            ui,
                            icon::PLUS,
                            &t!("captain.add_rule"),
                            theme::ACCENT,
                            map.available > 0,
                        )
                        .clicked()
                        {
                            rules.push(CaptainRule {
                                map: map.map,
                                name: name_of(map.map),
                                boost: 0,
                                runs: Some(1),
                            });
                        }
                    });
                });
            }
        },
    );
}
