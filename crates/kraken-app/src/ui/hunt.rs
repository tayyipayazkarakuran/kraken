//! Target hunter: which NPCs to hunt where the world map reports them, how
//! long to stay, and what the server reports right now.

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icon;
use kraken_proto::names::NameKind;
use kraken_proto::{HuntInfo, HuntPhase, HuntTarget};
use rust_i18n::t;

use super::names;
use super::npc::{entry_text, picker, remove_button};
use super::widgets::{Col, Table};
use super::{State, widgets};
use crate::{i18n, theme};

const COLUMNS: [Col; 2] = [Col::Fill, Col::Fixed(44.0)];
const SIGHT_COLUMNS: [Col; 3] = [Col::Fill, Col::Fixed(110.0), Col::Fixed(96.0)];

pub fn npc_name(state: &State, id: i32) -> String {
    let seen = state
        .catalog
        .npcs
        .iter()
        .find(|n| n.type_id == id)
        .map_or("", |n| n.name.as_str());
    names::name(state, NameKind::Npc, id, seen)
}

/// "Hunting Boss on 30/1 · 12:00 left", "Sailing to Boss on 30/1"…
pub fn status(state: &State, info: &HuntInfo) -> String {
    let target = info.target.map(|id| npc_name(state, id)).unwrap_or_default();
    let map = info
        .map
        .map(|id| super::workmap::map_name(state, id))
        .unwrap_or_default();
    match info.phase {
        HuntPhase::Idle => t!("hunt.idle", count = info.sightings.len()).into_owned(),
        HuntPhase::Travelling => t!("hunt.travelling", npc = target, map = map).into_owned(),
        HuntPhase::Hunting => t!(
            "hunt.hunting",
            npc = target,
            map = map,
            left = i18n::duration(info.remaining_secs)
        )
        .into_owned(),
    }
}

pub fn show(ui: &mut Ui, state: &mut State) {
    widgets::page_title(ui, icon::BINOCULARS, &t!("page.hunt"), &t!("hunt.subtitle"));
    let info = state.live().and_then(|l| l.hunt.clone());
    let line = info.as_ref().map(|i| status(state, i));
    let entries = names::entries(state, NameKind::Npc, &state.catalog.npcs);
    let sightings: Vec<(String, String, i32)> = info
        .as_ref()
        .map(|i| {
            i.sightings
                .iter()
                .map(|(map, npc)| (npc_name(state, *npc), super::workmap::map_name(state, *map), *npc))
                .collect()
        })
        .unwrap_or_default();
    let kills = info.as_ref().map_or(0, |i| i.kills);
    let names: std::collections::HashMap<i32, String> = state
        .profile
        .config
        .hunt
        .targets
        .iter()
        .map(|t| (t.type_id, npc_name(state, t.type_id)))
        .collect();

    let cfg = &mut state.profile.config.hunt;
    widgets::card(ui, icon::GEAR, &t!("hunt.settings"), |ui| {
        if let Some(line) = &line {
            ui.label(RichText::new(line).strong().color(theme::ACCENT));
            widgets::muted(ui, &t!("hunt.kills", count = kills));
            ui.add_space(theme::SPACE_XS);
        }
        widgets::columns(ui, 2, |index, ui| {
            if index == 0 {
                widgets::toggle_row(
                    ui,
                    &t!("hunt.enabled"),
                    &t!("hunt.enabled_hint"),
                    &mut cfg.enabled,
                );
                widgets::toggle_row(ui, &t!("hunt.focus"), &t!("hunt.focus_hint"), &mut cfg.focus);
            } else {
                widgets::field_row(ui, &t!("hunt.minutes"), |ui| {
                    ui.add(egui::Slider::new(&mut cfg.minutes, 1..=120).suffix(" min"));
                });
                widgets::field_row(ui, &t!("hunt.lost"), |ui| {
                    ui.add(egui::Slider::new(&mut cfg.lost_secs, 10..=600).suffix(" s"));
                });
                widgets::field_row(ui, &t!("hunt.refresh"), |ui| {
                    ui.add(egui::Slider::new(&mut cfg.refresh_secs, 15..=600).suffix(" s"));
                });
            }
        });
        widgets::muted(ui, &t!("hunt.workmap_hint"));
    });
    ui.add_space(theme::SPACE_M);

    widgets::masonry(ui, "hunt", 2, |index, ui| {
        if index == 0 {
            widgets::card(
                ui,
                icon::TARGET,
                &t!("hunt.targets", count = cfg.targets.len()),
                |ui| {
                    let taken: Vec<i32> = cfg.targets.iter().map(|t| t.type_id).collect();
                    if let Some(entry) = picker(ui, "hunt-picker", &mut state.search.hunt, &entries, &taken) {
                        cfg.targets.push(HuntTarget {
                            type_id: entry.id,
                            name: entry.name,
                        });
                    }
                    widgets::muted(ui, &t!("hunt.targets_hint"));
                    ui.add_space(theme::SPACE_XS);
                    if cfg.targets.is_empty() {
                        widgets::muted(ui, &t!("target.none"));
                        return;
                    }
                    let table = Table::new(ui, &COLUMNS);
                    let mut remove = None;
                    for (index, target) in cfg.targets.iter().enumerate() {
                        let name = names
                            .get(&target.type_id)
                            .cloned()
                            .unwrap_or_else(|| target.name.clone());
                        table.row(ui, index, |cells| {
                            cells.text(entry_text(&names::Entry {
                                id: target.type_id,
                                name,
                                nearby: false,
                            }));
                            cells.right(|ui| {
                                if remove_button(ui) {
                                    remove = Some(index);
                                }
                            });
                        });
                    }
                    if let Some(index) = remove {
                        cfg.targets.remove(index);
                    }
                },
            );
        } else {
            widgets::card(ui, icon::MAP_PIN, &t!("hunt.sightings"), |ui| {
                widgets::muted(ui, &t!("hunt.sightings_hint"));
                ui.add_space(theme::SPACE_XS);
                if sightings.is_empty() {
                    widgets::muted(ui, &t!("hunt.no_sightings"));
                    return;
                }
                let table = Table::new(ui, &SIGHT_COLUMNS);
                table.header(ui, &[&t!("hunt.npc"), &t!("workmap.map"), ""]);
                for (index, (npc, map, id)) in sightings.iter().enumerate() {
                    table.row(ui, index, |cells| {
                        cells.text(npc.as_str());
                        cells.text(map.as_str());
                        cells.right(|ui| {
                            let listed = cfg.targets.iter().any(|t| t.type_id == *id);
                            if listed {
                                ui.label(RichText::new(icon::CHECK).color(theme::SUCCESS));
                            } else if ui
                                .small_button(format!("{} {}", icon::PLUS, t!("hunt.add")))
                                .clicked()
                            {
                                cfg.targets.push(HuntTarget {
                                    type_id: *id,
                                    name: npc.clone(),
                                });
                            }
                        });
                    });
                }
            });
        }
    });
}
