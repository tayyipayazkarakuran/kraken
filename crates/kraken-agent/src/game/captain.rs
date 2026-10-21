//! Captains on bonus maps, through the game's own captain system
//! (`network.captainMapInfoMessageHandler.captainSystem`):
//!
//! - state: `CaptainModel.captainSlots` (slot, status, captain, run),
//!   `maps` (bonus maps captains can play, how many are left) and
//!   `captains`;
//! - send: `CaptainSendMessage{slotId, automatedId = map, captainId,
//!   type = BONUSMAP}`, what the send button builds from the chosen map;
//! - boost: `CaptainSystem.BoostCaptain(slot, amount)`
//!   (`CaptainSpeedUpMessage{amount, slot, isInstant = false}`);
//! - collect: `CaptainSystem.CollectReward(slot)`.
//!
//! Also the two session messages the bot needs elsewhere: the main menu's
//! logout (`LogoutStartMessage{duration = 0}`, `MainMenuPanel.
//! ClickLogoutButton`) and the world map's NPC data request
//! (`RequestMinimapNpcDataMessage`, `WorldMapDataSystem.RequestWorldMapNpcData`).

use std::time::{Duration, Instant};

use super::{GAME, Game, PROTOCOL};
use crate::engine::world::{Captain, CaptainMap, CaptainSlot, CaptainWorld};
use crate::il2cpp::{Class, Method, Ptr, read_string};

const READ_EVERY: Duration = Duration::from_millis(1_000);

#[derive(Clone, Copy, Default)]
pub struct CaptainBindings {
    send: Option<Class>,
    boost: Option<Method>,
    collect: Option<Method>,
    logout: Option<Class>,
    sightings: Option<Class>,
}

impl CaptainBindings {
    pub fn resolve(registry: &crate::il2cpp::Registry, missing: &mut Vec<String>) -> Self {
        let system = registry.find("Seafight.CaptainsSystem.CaptainSystem", Some(GAME));
        let message = |name: &str| registry.find(name, Some(PROTOCOL));
        let bindings = Self {
            send: message("CaptainSendMessage"),
            boost: system.and_then(|c| c.method("BoostCaptain", 2)),
            collect: system.and_then(|c| c.method("CollectReward", 1)),
            logout: message("LogoutStartMessage"),
            sightings: message("RequestMinimapNpcDataMessage"),
        };
        for (label, found) in [
            ("CaptainSendMessage", bindings.send.is_some()),
            ("CaptainSystem.BoostCaptain", bindings.boost.is_some()),
            ("CaptainSystem.CollectReward", bindings.collect.is_some()),
            ("LogoutStartMessage", bindings.logout.is_some()),
            ("RequestMinimapNpcDataMessage", bindings.sightings.is_some()),
        ] {
            if !found {
                missing.push(label.into());
            }
        }
        bindings
    }
}

#[derive(Default)]
pub struct CaptainCache {
    at: Option<Instant>,
    world: CaptainWorld,
}

impl Game {
    fn captain_system(&mut self, network: Ptr) -> Ptr {
        let handler = self.obj(network, "captainmapinfomessagehandler");
        self.obj(handler, "captainsystem")
    }

    fn enum_text(&mut self, object: Ptr, name: &'static str) -> String {
        let Some(field) = Class::of(object).and_then(|c| self.field(c, name)) else {
            return String::new();
        };
        let value = unsafe { crate::il2cpp::get_i64(object, field) }.unwrap_or(-1);
        self.enum_name(field.ty(), value).unwrap_or_default()
    }

    fn read_captains(&mut self, network: Ptr) -> CaptainWorld {
        let system = self.captain_system(network);
        let model = self.obj(system, "captainmodel");
        if model.is_null() {
            return CaptainWorld::default();
        }
        let mut world = CaptainWorld {
            known: true,
            ..CaptainWorld::default()
        };
        let slots = self.obj(model, "captainslots");
        for (_, stub) in self.collections.dict(slots) {
            let stub = stub.object();
            let Some(slot) = self.int(stub, "slotid") else {
                continue;
            };
            world.slots.push(CaptainSlot {
                slot: slot as i32,
                status: self.enum_text(stub, "status"),
                kind: self.enum_text(stub, "type"),
                captain: self.int(stub, "captainid").unwrap_or(0),
                map: self.int(stub, "automatedid").unwrap_or(0) as i32,
                remaining_secs: self.int(stub, "remainingactivetime").unwrap_or(0).max(0),
            });
        }
        world.slots.sort_by_key(|s| s.slot);
        let maps = self.obj(model, "maps");
        for (_, stub) in self.collections.dict(maps) {
            let stub = stub.object();
            let Some(map) = self.int(stub, "mapid") else {
                continue;
            };
            world.maps.push(CaptainMap {
                map: map as i32,
                available: self.int(stub, "availableamount").unwrap_or(0),
                ongoing: self.int(stub, "isongoing").is_some_and(|v| v != 0),
            });
        }
        world.maps.sort_by_key(|m| m.map);
        let captains = self.obj(model, "captains");
        for (_, stub) in self.collections.dict(captains) {
            let stub = stub.object();
            let Some(id) = self.int(stub, "captainid") else {
                continue;
            };
            world.captains.push(Captain {
                id,
                name: read_string(self.obj(stub, "name")),
                level: self.int(stub, "level").unwrap_or(0) as i32,
                hp: self.int(stub, "currenthitpoints").unwrap_or(0),
                hp_max: self.int(stub, "maxhitpoints").unwrap_or(0),
            });
        }
        world.captains.sort_by_key(|c| c.id);
        world
    }

    pub fn cached_captains(&mut self, network: Ptr) -> CaptainWorld {
        if self.captain_cache.at.is_none_or(|t| t.elapsed() >= READ_EVERY) {
            let world = self.read_captains(network);
            if world.slots != self.captain_cache.world.slots {
                tracing::info!(slots = ?world.slots, "captain slots");
            }
            self.captain_cache = CaptainCache {
                at: Some(Instant::now()),
                world,
            };
        }
        self.captain_cache.world.clone()
    }

    pub fn send_captain(&mut self, network: Ptr, slot: i32, map: i32, captain: i64) -> Result<(), String> {
        let (class, message) = self.message(self.captain_bindings.send, "CaptainSendMessage")?;
        self.set_number(message, "slotid", f64::from(slot))?;
        self.set_number(message, "automatedid", f64::from(map))?;
        self.set_number(message, "captainid", captain as f64)?;
        self.set_enum(message, "type", "BONUSMAP")?;
        self.captain_cache.at = None;
        self.deliver(network, class, message)
    }

    pub fn boost_captain(&mut self, network: Ptr, slot: i32, amount: i32) -> Result<(), String> {
        let method = self.captain_bindings.boost.ok_or("BoostCaptain unavailable")?;
        let system = self.captain_system(network);
        if system.is_null() {
            return Err("no captain system".into());
        }
        let (mut slot, mut amount) = (slot, amount);
        self.captain_cache.at = None;
        method
            .invoke(system, &mut [(&raw mut slot).cast(), (&raw mut amount).cast()])
            .map(|_| ())
    }

    pub fn collect_captain(&mut self, network: Ptr, slot: i32) -> Result<(), String> {
        let method = self.captain_bindings.collect.ok_or("CollectReward unavailable")?;
        let system = self.captain_system(network);
        if system.is_null() {
            return Err("no captain system".into());
        }
        let mut slot = slot;
        self.captain_cache.at = None;
        method.invoke(system, &mut [(&raw mut slot).cast()]).map(|_| ())
    }

    pub fn logout(&mut self, network: Ptr) -> Result<(), String> {
        let (class, message) = self.message(self.captain_bindings.logout, "LogoutStartMessage")?;
        self.set_number(message, "duration", 0.0)?;
        self.deliver(network, class, message)
    }

    pub fn request_sightings(&mut self, network: Ptr) -> Result<(), String> {
        let (class, message) =
            self.message(self.captain_bindings.sightings, "RequestMinimapNpcDataMessage")?;
        self.deliver(network, class, message)
    }
}
