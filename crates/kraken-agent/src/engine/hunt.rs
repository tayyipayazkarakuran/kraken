//! Target hunter: the server's world map lists special NPCs per map
//! (`MinimapDataMessage`: fleets, bosses, event ships). When one of the
//! chosen NPC types shows up, the bot travels there (teleport or map edges,
//! the same way as the work maps), fights only that target while
//! `focus` is on, and goes back to its usual work when the target is gone,
//! lost from sight for a while, or the time on the map is up.

use std::collections::HashMap;

use kraken_proto::{Activity, EventCode, HuntInfo, HuntPhase, Level};

use super::Engine;
use super::geometry::Geometry;
use super::workmap::Travel;
use super::world::{Action, HeroState, MapKind, MapState, Terrain, World};

/// A sighting hunted (or given up on) is left alone this long.
const DONE_COOLDOWN_MS: u64 = 600_000;
/// A map that cannot be reached is left alone this long.
const UNREACHABLE_MS: u64 = 1_800_000;
/// How long a fight with the target counts as "we fought it".
const FOUGHT_WINDOW_MS: u64 = 30_000;

#[derive(Debug, Default)]
pub(super) struct Hunt {
    pub(super) phase: HuntPhase,
    /// (NPC type, map).
    target: Option<(i32, i16)>,
    since: u64,
    last_seen: u64,
    fought_at: Option<u64>,
    sightings: Vec<(i16, i32)>,
    sightings_at: Option<u64>,
    last_request: Option<u64>,
    cooldown: HashMap<(i16, i32), u64>,
    kills: u32,
}

impl Hunt {
    fn finish(&mut self, now: u64, ms: u64) {
        if let Some((npc, map)) = self.target.take() {
            self.cooldown.insert((map, npc), now + ms);
        }
        self.phase = HuntPhase::Idle;
        self.fought_at = None;
    }

    pub(super) fn reset(&mut self) {
        self.phase = HuntPhase::Idle;
        self.target = None;
        self.fought_at = None;
    }
}

impl Engine {
    /// NPC types the hunt fights right now (only while on the hunt's map).
    pub(super) fn hunted(&self) -> Option<i32> {
        (self.hunt.phase == HuntPhase::Hunting)
            .then_some(self.hunt.target.map(|(npc, _)| npc))
            .flatten()
    }

    /// While hunting with focus, everything but the target is ignored.
    pub(super) fn hunt_focus(&self) -> bool {
        self.cfg.hunt.focus && self.hunted().is_some()
    }

    pub(super) fn hunt_sightings(&mut self, now: u64, sightings: Vec<(i16, i32)>) {
        tracing::info!(count = sightings.len(), ?sightings, "world map sightings");
        self.hunt.sightings = sightings;
        self.hunt.sightings_at = Some(now);
    }

    pub fn hunt_info(&self, now: u64) -> Option<HuntInfo> {
        let cfg = &self.cfg.hunt;
        if !cfg.enabled {
            return None;
        }
        let h = &self.hunt;
        let remaining = match h.phase {
            HuntPhase::Hunting => {
                (u64::from(cfg.minutes.max(1)) * 60_000).saturating_sub(now.saturating_sub(h.since)) / 1_000
            }
            _ => 0,
        };
        Some(HuntInfo {
            phase: h.phase,
            target: h.target.map(|(npc, _)| npc),
            map: h.target.map(|(_, map)| map),
            remaining_secs: remaining,
            // All of them: the page offers to add the ones not hunted yet.
            sightings: h.sightings.clone(),
            kills: h.kills,
        })
    }

    /// Returns true while travelling to a hunt (nothing else runs).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn hunt_step(
        &mut self,
        now: u64,
        world: &World,
        hero: &HeroState,
        map: &MapState,
        geometry: Option<Geometry>,
        terrain: &dyn Terrain,
        out: &mut Vec<Action>,
    ) -> bool {
        let cfg = self.cfg.hunt.clone();
        if !cfg.enabled || cfg.targets.is_empty() {
            self.hunt.reset();
            return false;
        }
        let refresh = u64::from(cfg.refresh_secs.max(15)) * 1_000;
        if self
            .hunt
            .last_request
            .is_none_or(|t| now.saturating_sub(t) >= refresh)
        {
            self.hunt.last_request = Some(now);
            out.push(Action::RequestSightings);
        }
        if map.kind == MapKind::Death || Self::on_eldorado(map) || self.on_bonus(world, map) {
            return false;
        }
        self.hunt.cooldown.retain(|_, until| *until > now);
        let Ok(here) = i16::try_from(map.id) else {
            return false;
        };

        if self.hunt.phase == HuntPhase::Idle {
            // The first listed type that is reported somewhere; this map first.
            let pick = cfg.targets.iter().find_map(|t| {
                let mut maps: Vec<i16> = self
                    .hunt
                    .sightings
                    .iter()
                    .filter(|(m, npc)| *npc == t.type_id && !self.hunt.cooldown.contains_key(&(*m, *npc)))
                    .map(|(m, _)| *m)
                    .collect();
                maps.sort_by_key(|m| *m != here);
                maps.first().map(|m| (t.type_id, *m, t.name.clone()))
            });
            let Some((npc, target_map, name)) = pick else {
                return false;
            };
            self.hunt.target = Some((npc, target_map));
            self.hunt.phase = HuntPhase::Travelling;
            self.emit(Level::Info, EventCode::HuntFound, &[name, target_map.to_string()]);
        }
        let Some((npc, target_map)) = self.hunt.target else {
            self.hunt.reset();
            return false;
        };

        if self.hunt.phase == HuntPhase::Travelling {
            if target_map == here {
                self.hunt.phase = HuntPhase::Hunting;
                self.hunt.since = now;
                self.hunt.last_seen = now;
                self.emit(Level::Info, EventCode::HuntStarted, &[npc.to_string()]);
            } else {
                return match self.travel(now, world, hero, map, geometry, terrain, target_map, out) {
                    Travel::Moving => true,
                    Travel::Idle => false,
                    Travel::Unreachable => {
                        self.hunt.finish(now, UNREACHABLE_MS);
                        false
                    }
                };
            }
        }

        // Hunting on the target's map: the usual work runs, limited to it.
        if map.id != i32::from(target_map) {
            // Moved off the map (death, a portal): start over.
            self.hunt.reset();
            return false;
        }
        if world.actors.iter().any(|a| a.visible && a.type_id == npc) {
            self.hunt.last_seen = now;
        }
        if self.engage.as_ref().is_some_and(|e| e.type_id == npc) {
            self.hunt.fought_at = Some(now);
            self.activity = Activity::Hunting;
        }
        let reported = self.hunt.sightings_at.is_some_and(|t| t > self.hunt.since)
            && self
                .hunt
                .sightings
                .iter()
                .any(|(m, n)| *m == target_map && *n == npc);
        let refreshed = self.hunt.sightings_at.is_some_and(|t| t > self.hunt.since);
        let fought = self
            .hunt
            .fought_at
            .is_some_and(|t| now.saturating_sub(t) < FOUGHT_WINDOW_MS);
        let gone = refreshed && !reported && !world.actors.iter().any(|a| a.type_id == npc);
        let late = now.saturating_sub(self.hunt.since) >= u64::from(cfg.minutes.max(1)) * 60_000;
        let lost = now.saturating_sub(self.hunt.last_seen) >= u64::from(cfg.lost_secs.max(10)) * 1_000;
        if gone || late || lost {
            let why = if gone && fought {
                self.hunt.kills += 1;
                "killed"
            } else if gone {
                "gone"
            } else if late {
                "time"
            } else {
                "lost"
            };
            self.emit(
                Level::Success,
                EventCode::HuntDone,
                &[npc.to_string(), why.into()],
            );
            self.hunt.finish(now, DONE_COOLDOWN_MS);
        }
        false
    }
}
