//! Captains on bonus maps: every slot is kept busy with the rules in order.
//! A finished run is collected, a free slot gets the next rule's map with a
//! free captain (the slot's own one first, else the highest level), and a
//! fresh run is boosted once as the rule says. When a rule has no maps left
//! or played its runs, the next rule takes over; without enough resources the
//! game simply refuses the send or the boost, and the slot is tried again
//! later.

use std::collections::{BTreeMap, HashMap, HashSet};

use kraken_proto::{CaptainEntry, CaptainInfo, CaptainMapEntry, CaptainSlotEntry, EventCode, Level};

use super::Engine;
use super::world::{Action, Captain, CaptainMap, CaptainSlot, World};

/// One captain order per this many milliseconds.
const STEP_MS: u64 = 1_500;
/// After an order for a slot, wait this long for the model to show it.
const SLOT_WAIT_MS: u64 = 5_000;
/// A send the game did not take is tried again after this long.
const REFUSED_MS: u64 = 120_000;
/// Asking for the captain data again while none came.
const INIT_RETRY_MS: u64 = 20_000;

#[derive(Debug, Default)]
pub(super) struct Captains {
    last: Option<u64>,
    pending: HashMap<i32, u64>,
    /// (slot, captain, map) runs already boosted.
    boosted: HashSet<(i32, i64, i32)>,
    /// Runs collected since the bot started, by map.
    done: BTreeMap<i16, u32>,
    /// Sends per slot that were not taken: retry after.
    refused: HashMap<i32, u64>,
    sent: HashMap<i32, (i32, u64)>,
    /// Last `InitCaptain` call (the data only comes after one).
    init_at: Option<u64>,
}

/// Whether a captain can take the job: free, healthy enough for its risk,
/// and with the perk it asks for (any perk when it asks for none).
pub(super) fn fits(captain: &Captain, map: &CaptainMap, taken: &HashSet<i64>) -> bool {
    captain.available
        && !taken.contains(&captain.id)
        && captain.hp >= map.risk
        && (map.perk.is_empty() || map.perk == "NONE" || captain.perks.contains(&map.perk))
}

fn busy(slot: &CaptainSlot) -> bool {
    matches!(
        slot.status.as_str(),
        "ON_DUTY" | "COLLECT_REWARD" | "COOLING_DOWN"
    )
}

impl Engine {
    pub fn captain_info(&self, world: &World) -> Option<CaptainInfo> {
        if !self.cfg.captain.enabled || !world.captains.known {
            return None;
        }
        let c = &world.captains;
        let taken: HashSet<i64> = c
            .slots
            .iter()
            .filter(|s| busy(s) && s.captain != 0)
            .map(|s| s.captain)
            .collect();
        Some(CaptainInfo {
            slots: c
                .slots
                .iter()
                .map(|s| CaptainSlotEntry {
                    slot: s.slot,
                    status: s.status.clone(),
                    captain: (s.captain != 0).then_some(s.captain),
                    map: (s.kind == "BONUSMAP" && s.map > 0).then_some(s.map as i16),
                    // A job's time left lives on its map, not on the slot.
                    remaining_secs: c
                        .maps
                        .iter()
                        .find(|m| s.kind == "BONUSMAP" && m.map == s.map && m.ongoing)
                        .map_or(s.remaining_secs, |m| m.remaining_secs)
                        .max(0) as u64,
                })
                .collect(),
            captains: c
                .captains
                .iter()
                .map(|x| CaptainEntry {
                    id: x.id,
                    name: x.name.clone(),
                    level: x.level,
                    hp_percent: if x.hp_max > 0 {
                        (x.hp * 100 / x.hp_max).clamp(0, 100) as u8
                    } else {
                        100
                    },
                    hp: x.hp,
                    hp_max: x.hp_max,
                    rarity: x.rarity,
                    perks: x.perks.clone(),
                    available: x.available,
                    busy: taken.contains(&x.id),
                    heal_minutes: x.heal_minutes,
                })
                .collect(),
            maps: c
                .maps
                .iter()
                .map(|m| CaptainMapEntry {
                    map: m.map as i16,
                    available: m.available,
                    perk: if m.perk == "NONE" {
                        String::new()
                    } else {
                        m.perk.clone()
                    },
                    risk: m.risk,
                    tier: m.tier,
                    minutes: (m.total_secs.max(0) / 60) as u32,
                    fitting: c.captains.iter().filter(|x| fits(x, m, &taken)).count() as u32,
                })
                .collect(),
            done: self.captains.done.iter().map(|(k, v)| (*k, *v)).collect(),
        })
    }

    pub(super) fn captain_step(&mut self, now: u64, world: &World, out: &mut Vec<Action>) {
        let cfg = self.cfg.captain.clone();
        let c = &world.captains;
        if !cfg.enabled {
            return;
        }
        // Like opening the captain window: the server sends the data after it.
        let stale = !c.known || c.slots.is_empty();
        // Only while nothing came: the call clears the game's captain model
        // for a moment, and the server pushes every change on its own.
        let due = stale
            && self
                .captains
                .init_at
                .is_none_or(|t| now.saturating_sub(t) >= INIT_RETRY_MS);
        if due {
            self.captains.init_at = Some(now);
            out.push(Action::CaptainInit);
            return;
        }
        if stale || cfg.rules.is_empty() {
            return;
        }
        if self
            .captains
            .last
            .is_some_and(|t| now.saturating_sub(t) < STEP_MS)
        {
            return;
        }
        let st = &mut self.captains;
        st.pending.retain(|_, t| now.saturating_sub(*t) < SLOT_WAIT_MS);
        st.refused.retain(|_, t| *t > now);

        // A send that never showed up as a run was refused (no maps, no
        // resources, captain not ready): leave that slot alone a while.
        let refused: Vec<i32> = st
            .sent
            .iter()
            .filter(|(slot, (_, at))| {
                now.saturating_sub(*at) >= SLOT_WAIT_MS * 2
                    && c.slots.iter().any(|s| s.slot == **slot && s.status == "READY")
            })
            .map(|(slot, _)| *slot)
            .collect();
        for slot in refused {
            st.sent.remove(&slot);
            st.refused.insert(slot, now + REFUSED_MS);
            tracing::info!(slot, "captain send not taken");
        }

        let mut no_fit = None;
        for slot in &c.slots {
            if st.pending.contains_key(&slot.slot) {
                continue;
            }
            match slot.status.as_str() {
                "COLLECT_REWARD" => {
                    out.push(Action::CaptainCollect { slot: slot.slot });
                    st.pending.insert(slot.slot, now);
                    st.boosted.retain(|(s, _, _)| *s != slot.slot);
                    st.sent.remove(&slot.slot);
                    let map = slot.map as i16;
                    if slot.kind == "BONUSMAP" {
                        *st.done.entry(map).or_default() += 1;
                    }
                    self.captains.last = Some(now);
                    self.emit(Level::Success, EventCode::CaptainCollected, &[map.to_string()]);
                    return;
                }
                "ON_DUTY" if slot.kind == "BONUSMAP" => {
                    st.sent.remove(&slot.slot);
                    let key = (slot.slot, slot.captain, slot.map);
                    let boost = cfg
                        .rules
                        .iter()
                        .find(|r| i32::from(r.map) == slot.map)
                        .map_or(0, |r| r.boost);
                    if boost > 0 && !st.boosted.contains(&key) {
                        st.boosted.insert(key);
                        st.pending.insert(slot.slot, now);
                        out.push(Action::CaptainBoost {
                            slot: slot.slot,
                            amount: i32::from(boost),
                        });
                        self.captains.last = Some(now);
                        self.emit(
                            Level::Info,
                            EventCode::CaptainBoosted,
                            &[slot.map.to_string(), format!("x{boost}")],
                        );
                        return;
                    }
                }
                // One send at a time per slot, until it shows up or is refused.
                "READY" if !st.refused.contains_key(&slot.slot) && !st.sent.contains_key(&slot.slot) => {
                    // Runs under way per map, so a rule's count is not overshot.
                    let running = |map: i32| {
                        c.slots
                            .iter()
                            .filter(|s| s.kind == "BONUSMAP" && s.map == map && busy(s))
                            .count() as u32
                    };
                    let rule = cfg.rules.iter().find(|r| {
                        let left = c
                            .maps
                            .iter()
                            .find(|m| m.map == i32::from(r.map))
                            .map_or(0, |m| m.available);
                        let done = st.done.get(&r.map).copied().unwrap_or(0);
                        left > 0
                            && r.runs
                                .is_none_or(|n| done + running(i32::from(r.map)) < u32::from(n))
                    });
                    let Some(rule) = rule else { continue };
                    let taken: HashSet<i64> = c
                        .slots
                        .iter()
                        .filter(|s| busy(s) && s.captain != 0)
                        .map(|s| s.captain)
                        .collect();
                    let job = c.maps.iter().find(|m| m.map == i32::from(rule.map));
                    let captain = job.and_then(|job| {
                        c.captains
                            .iter()
                            .filter(|x| fits(x, job, &taken))
                            .max_by_key(|x| (x.id == slot.captain, x.level, x.hp))
                            .map(|x| x.id)
                    });
                    let Some(captain) = captain else {
                        no_fit = Some(rule.map);
                        continue;
                    };
                    let map = i32::from(rule.map);
                    out.push(Action::CaptainSend {
                        slot: slot.slot,
                        map,
                        captain,
                    });
                    st.pending.insert(slot.slot, now);
                    st.sent.insert(slot.slot, (map, now));
                    self.captains.last = Some(now);
                    self.emit(Level::Info, EventCode::CaptainSent, &[map.to_string()]);
                    return;
                }
                _ => {}
            }
        }
        if let Some(map) = no_fit {
            self.warn_once(now, EventCode::CaptainNoFit, i64::from(map), &[map.to_string()]);
        }
    }
}
