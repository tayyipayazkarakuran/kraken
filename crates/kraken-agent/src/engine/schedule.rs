//! Play/break sessions. After the play time the bot finishes what it is
//! doing (never in the middle of a bonus map, El Dorado or a map crossing),
//! sails to the nearest corner, waits until nothing is shooting at it and
//! logs out the way the main menu does (`LogoutStartMessage`). After the
//! break it reconnects and carries on where it stopped: the work map timer
//! only counts play time, so the rotation simply continues.
//!
//! Every play and break length is drawn again with the configured variation,
//! so sessions never repeat to the minute.

use kraken_proto::{Activity, EventCode, Level, ScheduleInfo, SchedulePhase, WorkmapPhase};

use super::Engine;
use super::geometry::Geometry;
use super::retreat::{CornerRetreat, Sail};
use super::world::{Action, HeroState, Terrain, World};

/// The longest wait for a bonus map, El Dorado or a crossing to finish.
const SETTLE_MS: u64 = 600_000;
/// The longest sail to the corner.
const RETREAT_MS: u64 = 60_000;
/// No hits for this long before logging out.
const QUIET_MS: u64 = 5_000;
/// No disconnect this long after the logout: send it again.
const LOGOUT_WAIT_MS: u64 = 45_000;
const LOGOUT_TRIES: u32 = 3;
/// After the break the reconnect is retried by the usual recovery.
const RECONNECT_GRACE_MS: u64 = 30_000;

#[derive(Debug, Default)]
pub(super) struct Schedule {
    pub(super) phase: SchedulePhase,
    /// End of the current play or break.
    until: Option<u64>,
    since: u64,
    corner: CornerRetreat,
    logout_at: Option<u64>,
    tries: u32,
}

impl Schedule {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

impl Engine {
    fn varied(&mut self, minutes: u16) -> u64 {
        let base = u64::from(minutes.max(1)) * 60_000;
        let pct = u64::from(self.cfg.schedule.variation_pct.min(50));
        let spread = base * pct / 100;
        base - spread + self.human.range_u64(0, spread * 2)
    }

    pub fn schedule_info(&self, now: u64) -> Option<ScheduleInfo> {
        if !self.cfg.schedule.enabled {
            return None;
        }
        Some(ScheduleInfo {
            phase: self.schedule.phase,
            remaining_secs: self.schedule.until.map_or(0, |t| t.saturating_sub(now) / 1_000),
        })
    }

    /// While on a break (offline on purpose): returns true and keeps the
    /// usual reconnect away until the break is over.
    pub(super) fn schedule_offline(&mut self, now: u64, world: &World, out: &mut Vec<Action>) -> bool {
        if !self.cfg.schedule.enabled {
            return false;
        }
        match self.schedule.phase {
            SchedulePhase::LoggingOut if !world.connected => {
                let until = now + self.varied(self.cfg.schedule.break_minutes);
                self.schedule.phase = SchedulePhase::OnBreak;
                self.schedule.until = Some(until);
                self.emit(
                    Level::Info,
                    EventCode::BreakStarted,
                    &[(until.saturating_sub(now) / 60_000).to_string()],
                );
            }
            SchedulePhase::OnBreak => {}
            _ => return false,
        }
        if world.connected {
            // Someone logged in by hand: the break is over.
            self.end_break(now);
            return false;
        }
        if self.schedule.until.is_some_and(|t| now >= t) {
            self.end_break(now);
            out.push(Action::Reconnect);
            self.recovery.offline_since = Some(now);
            self.recovery.next_at = now + RECONNECT_GRACE_MS;
            return true;
        }
        self.activity = Activity::OnBreak;
        true
    }

    fn end_break(&mut self, now: u64) {
        let until = now + self.varied(self.cfg.schedule.play_minutes);
        self.schedule = super::schedule::Schedule {
            phase: SchedulePhase::Playing,
            until: Some(until),
            ..Default::default()
        };
        self.emit(
            Level::Success,
            EventCode::BreakEnded,
            &[(until.saturating_sub(now) / 60_000).to_string()],
        );
    }

    /// While leaving for a break: returns true (nothing else runs).
    pub(super) fn schedule_step(
        &mut self,
        now: u64,
        hero: &HeroState,
        geometry: Option<Geometry>,
        terrain: &dyn Terrain,
        out: &mut Vec<Action>,
    ) -> bool {
        if !self.cfg.schedule.enabled {
            if self.schedule.phase != SchedulePhase::Playing || self.schedule.until.is_some() {
                self.schedule.reset();
            }
            return false;
        }
        match self.schedule.phase {
            SchedulePhase::Playing => {
                let until = match self.schedule.until {
                    Some(t) => t,
                    None => {
                        let t = now + self.varied(self.cfg.schedule.play_minutes);
                        self.schedule.until = Some(t);
                        t
                    }
                };
                if now < until {
                    return false;
                }
                self.schedule.phase = SchedulePhase::Leaving;
                self.schedule.since = now;
                self.schedule.corner = CornerRetreat::default();
                false
            }
            SchedulePhase::Leaving => {
                let waited = now.saturating_sub(self.schedule.since);
                // A crossing or a teleport on its way finishes first.
                let busy = matches!(
                    self.workmap_phase(),
                    WorkmapPhase::Teleport | WorkmapPhase::Crossing
                ) || self.bonus.phase != kraken_proto::BonusPhase::Waiting
                    || self.eldorado.phase != kraken_proto::ElDoradoPhase::Waiting;
                if busy && waited < SETTLE_MS {
                    return false;
                }
                self.activity = Activity::OnBreak;
                if self.engage.take().is_some() || self.attack_active {
                    out.push(Action::AbortAttack);
                    self.attack_active = false;
                }
                self.collect = None;
                let sailing = match geometry {
                    Some(g) if self.cfg.schedule.retreat && waited < RETREAT_MS => {
                        self.schedule.corner.sail(&mut self.nav, now, hero, g, terrain)
                    }
                    _ => Sail::Done,
                };
                if let Sail::Sailing(action) = sailing {
                    out.extend(action);
                    return true;
                }
                out.extend(self.nav.stop(now, hero));
                let quiet = self.last_damage.is_none_or(|t| now.saturating_sub(t) >= QUIET_MS);
                if quiet && hero.moving != Some(true) {
                    out.push(Action::Logout);
                    self.schedule.phase = SchedulePhase::LoggingOut;
                    self.schedule.logout_at = Some(now);
                    self.schedule.tries = 1;
                    tracing::info!("logging out for the break");
                }
                true
            }
            SchedulePhase::LoggingOut => {
                self.activity = Activity::OnBreak;
                out.extend(self.nav.stop(now, hero));
                if self
                    .schedule
                    .logout_at
                    .is_some_and(|t| now.saturating_sub(t) >= LOGOUT_WAIT_MS)
                {
                    if self.schedule.tries >= LOGOUT_TRIES {
                        // The game never let go: play on and try at the next end.
                        self.warn_once(now, EventCode::BreakStarted, 1, &["logout".into()]);
                        self.end_break(now);
                        return false;
                    }
                    out.push(Action::Logout);
                    self.schedule.logout_at = Some(now);
                    self.schedule.tries += 1;
                }
                true
            }
            SchedulePhase::OnBreak => {
                // Connected during the break: handled by `schedule_offline`.
                false
            }
        }
    }
}
