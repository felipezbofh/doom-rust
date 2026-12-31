//! Doom I + Doom II thing catalog and weapon specifications.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThingClass {
    PlayerStart,
    DeathmatchStart,
    TeleportDest,
    Monster,
    Pickup,
    Decoration,
    Barrel,
    Projectile,
    Effect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AmmoKind {
    None,
    Bullets,
    Shells,
    Rockets,
    Cells,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WeaponKind {
    Fist = 0,
    Pistol = 1,
    Shotgun = 2,
    Chaingun = 3,
    RocketLauncher = 4,
    PlasmaRifle = 5,
    Bfg9000 = 6,
    Chainsaw = 7,
    SuperShotgun = 8,
}

impl WeaponKind {
    pub const ALL: [WeaponKind; 9] = [
        WeaponKind::Fist,
        WeaponKind::Pistol,
        WeaponKind::Shotgun,
        WeaponKind::Chaingun,
        WeaponKind::RocketLauncher,
        WeaponKind::PlasmaRifle,
        WeaponKind::Bfg9000,
        WeaponKind::Chainsaw,
        WeaponKind::SuperShotgun,
    ];

    pub fn spec(self) -> WeaponSpec {
        match self {
            WeaponKind::Fist => WeaponSpec {
                name: "Fist",
                sprite: *b"PUNG",
                ammo: AmmoKind::None,
                ammo_per_shot: 0,
                fire_tics: 14,
                flash_tics: 0,
                fire_sfx: "DSPUNCH",
                is_hitscan: true,
                pellets: 1,
                damage_min: 2,
                damage_steps: 10,
                spread_deg: 0.0,
                range: 64.0,
                projectile_type: None,
                slot: 1,
            },
            WeaponKind::Chainsaw => WeaponSpec {
                name: "Chainsaw",
                sprite: *b"SAWG",
                ammo: AmmoKind::None,
                ammo_per_shot: 0,
                fire_tics: 5,
                flash_tics: 0,
                fire_sfx: "DSSAWFUL",
                is_hitscan: true,
                pellets: 1,
                damage_min: 2,
                damage_steps: 10,
                spread_deg: 0.0,
                range: 65.0,
                projectile_type: None,
                slot: 1,
            },
            WeaponKind::Pistol => WeaponSpec {
                name: "Pistol",
                sprite: *b"PISG",
                ammo: AmmoKind::Bullets,
                ammo_per_shot: 1,
                fire_tics: 14,
                flash_tics: 4,
                fire_sfx: "DSPISTOL",
                is_hitscan: true,
                pellets: 1,
                damage_min: 5,
                damage_steps: 3,
                spread_deg: 5.6,
                range: 2048.0,
                projectile_type: None,
                slot: 2,
            },
            WeaponKind::Shotgun => WeaponSpec {
                name: "Shotgun",
                sprite: *b"SHTG",
                ammo: AmmoKind::Shells,
                ammo_per_shot: 1,
                fire_tics: 37,
                flash_tics: 6,
                fire_sfx: "DSSHOTGN",
                is_hitscan: true,
                pellets: 7,
                damage_min: 5,
                damage_steps: 3,
                spread_deg: 5.6,
                range: 2048.0,
                projectile_type: None,
                slot: 3,
            },
            WeaponKind::SuperShotgun => WeaponSpec {
                name: "Super Shotgun",
                sprite: *b"SHT2",
                ammo: AmmoKind::Shells,
                ammo_per_shot: 2,
                fire_tics: 57,
                flash_tics: 7,
                fire_sfx: "DSDSHTGN",
                is_hitscan: true,
                pellets: 20,
                damage_min: 5,
                damage_steps: 3,
                spread_deg: 11.2,
                range: 2048.0,
                projectile_type: None,
                slot: 3,
            },
            WeaponKind::Chaingun => WeaponSpec {
                name: "Chaingun",
                sprite: *b"CHGG",
                ammo: AmmoKind::Bullets,
                ammo_per_shot: 1,
                fire_tics: 4,
                flash_tics: 4,
                fire_sfx: "DSPISTOL",
                is_hitscan: true,
                pellets: 1,
                damage_min: 5,
                damage_steps: 3,
                spread_deg: 5.6,
                range: 2048.0,
                projectile_type: None,
                slot: 4,
            },
            WeaponKind::RocketLauncher => WeaponSpec {
                name: "Rocket Launcher",
                sprite: *b"MISG",
                ammo: AmmoKind::Rockets,
                ammo_per_shot: 1,
                fire_tics: 20,
                flash_tics: 6,
                fire_sfx: "DSRLAUNC",
                is_hitscan: false,
                pellets: 1,
                damage_min: 20,
                damage_steps: 8,
                spread_deg: 0.0,
                range: 2048.0,
                projectile_type: Some(ProjectileKind::Rocket),
                slot: 5,
            },
            WeaponKind::PlasmaRifle => WeaponSpec {
                name: "Plasma Rifle",
                sprite: *b"PLSG",
                ammo: AmmoKind::Cells,
                ammo_per_shot: 1,
                fire_tics: 3,
                flash_tics: 3,
                fire_sfx: "DSPLASMA",
                is_hitscan: false,
                pellets: 1,
                damage_min: 5,
                damage_steps: 8,
                spread_deg: 0.0,
                range: 2048.0,
                projectile_type: Some(ProjectileKind::Plasma),
                slot: 6,
            },
            WeaponKind::Bfg9000 => WeaponSpec {
                name: "BFG 9000",
                sprite: *b"BFGG",
                ammo: AmmoKind::Cells,
                ammo_per_shot: 40,
                fire_tics: 40,
                flash_tics: 10,
                fire_sfx: "DSBFG",
                is_hitscan: false,
                pellets: 1,
                damage_min: 100,
                damage_steps: 8,
                spread_deg: 0.0,
                range: 2048.0,
                projectile_type: Some(ProjectileKind::BfgBall),
                slot: 7,
            },
        }
    }

    pub fn from_slot(slot: u8, owned: &[bool; 9], current: WeaponKind) -> Option<WeaponKind> {
        let candidate = match slot {
            1 => {
                if current == WeaponKind::Chainsaw || !owned[WeaponKind::Chainsaw as usize] {
                    WeaponKind::Fist
                } else {
                    WeaponKind::Chainsaw
                }
            }
            2 => WeaponKind::Pistol,
            3 => {
                if owned[WeaponKind::SuperShotgun as usize] && current != WeaponKind::SuperShotgun {
                    WeaponKind::SuperShotgun
                } else {
                    WeaponKind::Shotgun
                }
            }
            4 => WeaponKind::Chaingun,
            5 => WeaponKind::RocketLauncher,
            6 => WeaponKind::PlasmaRifle,
            7 => WeaponKind::Bfg9000,
            _ => return None,
        };
        if owned[candidate as usize] {
            Some(candidate)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WeaponSpec {
    pub name: &'static str,
    pub sprite: [u8; 4],
    pub ammo: AmmoKind,
    pub ammo_per_shot: i32,
    pub fire_tics: i32,
    pub flash_tics: i32,
    pub fire_sfx: &'static str,
    pub is_hitscan: bool,
    pub pellets: u32,
    pub damage_min: i32,
    pub damage_steps: i32,
    pub spread_deg: f32,
    pub range: f32,
    pub projectile_type: Option<ProjectileKind>,
    pub slot: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectileKind {
    Rocket,
    Plasma,
    BfgBall,
    ImpFireball,
    CacoBall,
    BaronBall,
    MancubusBall,
}

impl ProjectileKind {
    pub fn sprite(self) -> [u8; 4] {
        match self {
            Self::Rocket => *b"MISL",
            Self::Plasma => *b"PLSS",
            Self::BfgBall => *b"BFS1",
            Self::ImpFireball => *b"BAL1",
            Self::CacoBall => *b"BAL2",
            Self::BaronBall => *b"BAL7",
            Self::MancubusBall => *b"MANF",
        }
    }
    pub fn speed(self) -> f32 {
        match self {
            Self::Rocket => 20.0,
            Self::Plasma => 25.0,
            Self::BfgBall => 25.0,
            Self::ImpFireball => 10.0,
            Self::CacoBall => 10.0,
            Self::BaronBall => 15.0,
            Self::MancubusBall => 20.0,
        }
    }
    pub fn radius(self) -> f32 {
        match self {
            Self::Rocket => 11.0,
            Self::Plasma | Self::BfgBall => 13.0,
            _ => 6.0,
        }
    }
    pub fn damage(self) -> i32 {
        match self {
            Self::Rocket => 20,
            Self::Plasma => 5,
            Self::BfgBall => 100,
            Self::ImpFireball => 3,
            Self::CacoBall => 5,
            Self::BaronBall => 8,
            Self::MancubusBall => 8,
        }
    }
    pub fn splash_damage(self) -> i32 {
        match self {
            Self::Rocket => 128,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ThingDef {
    pub class: ThingClass,
    pub name: &'static str,
    pub sprite: [u8; 4],
    pub frame: u8,
    pub radius: f32,
    pub height: f32,
    pub hp: i32,
    pub speed: f32,
    pub melee_only: bool,
    pub solid: bool,
    pub fullbright: bool,
    pub sight_sfx: &'static str,
    pub pain_sfx: &'static str,
    pub death_sfx: &'static str,
}

impl ThingDef {
    const fn dec(name: &'static str, sprite: [u8; 4], frame: u8, radius: f32, height: f32, solid: bool, fullbright: bool) -> Self {
        Self {
            class: ThingClass::Decoration,
            name,
            sprite,
            frame,
            radius,
            height,
            hp: 0,
            speed: 0.0,
            melee_only: false,
            solid,
            fullbright,
            sight_sfx: "",
            pain_sfx: "",
            death_sfx: "",
        }
    }

    const fn pickup(name: &'static str, sprite: [u8; 4], frame: u8, fullbright: bool) -> Self {
        Self {
            class: ThingClass::Pickup,
            name,
            sprite,
            frame,
            radius: 20.0,
            height: 24.0,
            hp: 0,
            speed: 0.0,
            melee_only: false,
            solid: false,
            fullbright,
            sight_sfx: "",
            pain_sfx: "",
            death_sfx: "",
        }
    }

    const fn monster(
        name: &'static str,
        sprite: [u8; 4],
        radius: f32,
        height: f32,
        hp: i32,
        speed: f32,
        melee_only: bool,
        sight_sfx: &'static str,
        pain_sfx: &'static str,
        death_sfx: &'static str,
    ) -> Self {
        Self {
            class: ThingClass::Monster,
            name,
            sprite,
            frame: b'A',
            radius,
            height,
            hp,
            speed,
            melee_only,
            solid: true,
            fullbright: false,
            sight_sfx,
            pain_sfx,
            death_sfx,
        }
    }
}

pub fn lookup_thing(ed_num: u16) -> Option<ThingDef> {
    let d = match ed_num {
        1..=4 => return Some(ThingDef {
            class: ThingClass::PlayerStart,
            name: "Player Start",
            sprite: *b"PLAY",
            frame: b'A',
            radius: 16.0,
            height: 56.0,
            hp: 100,
            speed: 0.0,
            melee_only: false,
            solid: false,
            fullbright: false,
            sight_sfx: "",
            pain_sfx: "",
            death_sfx: "",
        }),
        11 => return Some(ThingDef {
            class: ThingClass::DeathmatchStart,
            name: "DM Start",
            sprite: *b"PLAY",
            frame: b'A',
            radius: 16.0,
            height: 56.0,
            hp: 0,
            speed: 0.0,
            melee_only: false,
            solid: false,
            fullbright: false,
            sight_sfx: "",
            pain_sfx: "",
            death_sfx: "",
        }),
        14 => return Some(ThingDef {
            class: ThingClass::TeleportDest,
            name: "Teleport Dest",
            sprite: *b"TFOG",
            frame: b'A',
            radius: 16.0,
            height: 16.0,
            hp: 0,
            speed: 0.0,
            melee_only: false,
            solid: false,
            fullbright: false,
            sight_sfx: "",
            pain_sfx: "",
            death_sfx: "",
        }),

        // Monsters
        3004 => ThingDef::monster("Zombieman", *b"POSS", 20.0, 56.0, 20, 8.0, false, "DSPOSIT1", "DSPOPAIN", "DSPODTH1"),
        9 => ThingDef::monster("Shotgun Guy", *b"SPOS", 20.0, 56.0, 30, 8.0, false, "DSPOSIT2", "DSPOPAIN", "DSPODTH2"),
        65 => ThingDef::monster("Chaingunner", *b"CPOS", 20.0, 56.0, 70, 8.0, false, "DSPOSIT3", "DSPOPAIN", "DSPODTH3"),
        3001 => ThingDef::monster("Imp", *b"TROO", 20.0, 56.0, 60, 8.0, false, "DSBGSIT1", "DSPOPAIN", "DSBGDTH1"),
        3002 => ThingDef::monster("Demon", *b"SARG", 30.0, 56.0, 150, 10.0, true, "DSSGTSIT", "DSDMPAIN", "DSSGTDTH"),
        58 => ThingDef::monster("Spectre", *b"SARG", 30.0, 56.0, 150, 10.0, true, "DSSGTSIT", "DSDMPAIN", "DSSGTDTH"),
        3005 => ThingDef::monster("Cacodemon", *b"HEAD", 31.0, 56.0, 400, 8.0, false, "DSCACSIT", "DSDMPAIN", "DSCACDTH"),
        3006 => ThingDef::monster("Lost Soul", *b"SKUL", 16.0, 56.0, 100, 8.0, true, "DSSKLATK", "DSDMPAIN", "DSFIRXPL"),
        3003 => ThingDef::monster("Baron of Hell", *b"BOSS", 24.0, 64.0, 1000, 8.0, false, "DSBRSSIT", "DSDMPAIN", "DSBRSDTH"),
        69 => ThingDef::monster("Hell Knight", *b"BOS2", 24.0, 64.0, 500, 8.0, false, "DSKNTSIT", "DSDMPAIN", "DSKNTDTH"),
        64 => ThingDef::monster("Arch-Vile", *b"VILE", 20.0, 56.0, 700, 15.0, false, "DSVILSIT", "DSVIPAIN", "DSVILDTH"),
        66 => ThingDef::monster("Revenant", *b"SKEL", 20.0, 56.0, 300, 10.0, false, "DSSKESIT", "DSPOPAIN", "DSSKEDTH"),
        67 => ThingDef::monster("Mancubus", *b"FATT", 48.0, 64.0, 600, 8.0, false, "DSMANSIT", "DSMNPAIN", "DSMANDTH"),
        68 => ThingDef::monster("Arachnotron", *b"BSPI", 64.0, 64.0, 500, 12.0, false, "DSBSPSIT", "DSDMPAIN", "DSBSPDTH"),
        71 => ThingDef::monster("Pain Elemental", *b"PAIN", 31.0, 56.0, 400, 8.0, false, "DSPESIT", "DSPEPAIN", "DSPEDTH"),
        7 => ThingDef::monster("Spider Mastermind", *b"SPID", 128.0, 100.0, 3000, 12.0, false, "DSSPISIT", "DSDMPAIN", "DSSPIDTH"),
        16 => ThingDef::monster("Cyberdemon", *b"CYBR", 40.0, 110.0, 4000, 16.0, false, "DSCYBSIT", "DSDMPAIN", "DSCYBDTH"),
        84 => ThingDef::monster("Wolf SS", *b"SSWV", 20.0, 56.0, 50, 8.0, false, "DSSSSIT", "DSPOPAIN", "DSSSDTH"),

        // Barrel
        2035 => ThingDef {
            class: ThingClass::Barrel,
            name: "Barrel",
            sprite: *b"BAR1",
            frame: b'A',
            radius: 10.0,
            height: 42.0,
            hp: 20,
            speed: 0.0,
            melee_only: false,
            solid: true,
            fullbright: false,
            sight_sfx: "",
            pain_sfx: "",
            death_sfx: "DSBAREXP",
        },

        // Weapons
        2001 => ThingDef::pickup("Shotgun", *b"SHOT", b'A', false),
        82 => ThingDef::pickup("Super Shotgun", *b"SGN2", b'A', false),
        2002 => ThingDef::pickup("Chaingun", *b"MGUN", b'A', false),
        2003 => ThingDef::pickup("Rocket Launcher", *b"LAUN", b'A', false),
        2004 => ThingDef::pickup("Plasma Rifle", *b"PLAS", b'A', false),
        2005 => ThingDef::pickup("Chainsaw", *b"CSAW", b'A', false),
        2006 => ThingDef::pickup("BFG 9000", *b"BFUG", b'A', false),

        // Ammo
        2007 => ThingDef::pickup("Ammo Clip", *b"CLIP", b'A', false),
        2048 => ThingDef::pickup("Box of Bullets", *b"AMMO", b'A', false),
        2008 => ThingDef::pickup("Shotgun Shells", *b"SHEL", b'A', false),
        2049 => ThingDef::pickup("Box of Shells", *b"SBOX", b'A', false),
        2010 => ThingDef::pickup("Rocket", *b"ROCK", b'A', false),
        2046 => ThingDef::pickup("Box of Rockets", *b"BROK", b'A', false),
        2047 => ThingDef::pickup("Energy Cell", *b"CELL", b'A', true),
        17 => ThingDef::pickup("Energy Cell Pack", *b"CELP", b'A', true),
        8 => ThingDef::pickup("Backpack", *b"BPAK", b'A', false),

        // Health & Armor
        2011 => ThingDef::pickup("Stimpack", *b"STIM", b'A', false),
        2012 => ThingDef::pickup("Medikit", *b"MEDI", b'A', false),
        2013 => ThingDef::pickup("Supercharge", *b"SOUL", b'A', true),
        2014 => ThingDef::pickup("Health Bonus", *b"BON1", b'A', false),
        2015 => ThingDef::pickup("Armor Bonus", *b"BON2", b'A', false),
        2018 => ThingDef::pickup("Green Armor", *b"ARM1", b'A', true),
        2019 => ThingDef::pickup("Blue Armor", *b"ARM2", b'A', true),
        83 => ThingDef::pickup("Megasphere", *b"MEGA", b'A', true),
        2022 => ThingDef::pickup("Invulnerability", *b"PINV", b'A', true),
        2023 => ThingDef::pickup("Berserk", *b"PSTR", b'A', true),
        2024 => ThingDef::pickup("Invisibility", *b"PINS", b'A', true),
        2025 => ThingDef::pickup("Radiation Suit", *b"SUIT", b'A', false),
        2026 => ThingDef::pickup("Computer Map", *b"PMAP", b'A', true),
        2045 => ThingDef::pickup("Light Amp Visor", *b"PVIS", b'A', true),

        // Keys
        5 => ThingDef::pickup("Blue Keycard", *b"BKEY", b'A', true),
        6 => ThingDef::pickup("Yellow Keycard", *b"YKEY", b'A', true),
        13 => ThingDef::pickup("Red Keycard", *b"RKEY", b'A', true),
        38 => ThingDef::pickup("Red Skull Key", *b"RSKU", b'A', true),
        39 => ThingDef::pickup("Yellow Skull Key", *b"YSKU", b'A', true),
        40 => ThingDef::pickup("Blue Skull Key", *b"BSKU", b'A', true),

        // Common decorations
        2028 => ThingDef::dec("Floor Lamp", *b"COLU", b'A', 16.0, 48.0, true, true),
        48 => ThingDef::dec("Tech Pillar", *b"ELEC", b'A', 16.0, 128.0, true, false),
        85 => ThingDef::dec("Tech Lamp", *b"TLMP", b'A', 16.0, 80.0, true, true),
        86 => ThingDef::dec("Short Tech Lamp", *b"TLP2", b'A', 16.0, 60.0, true, true),
        30 => ThingDef::dec("Tall Green Pillar", *b"COL1", b'A', 16.0, 56.0, true, false),
        31 => ThingDef::dec("Short Green Pillar", *b"COL2", b'A', 16.0, 40.0, true, false),
        32 => ThingDef::dec("Tall Red Pillar", *b"COL3", b'A', 16.0, 56.0, true, false),
        33 => ThingDef::dec("Short Red Pillar", *b"COL4", b'A', 16.0, 40.0, true, false),
        34 => ThingDef::dec("Candle", *b"CAND", b'A', 16.0, 16.0, false, true),
        35 => ThingDef::dec("Candelabra", *b"CBRA", b'A', 16.0, 60.0, true, true),
        44 => ThingDef::dec("Blue Torch", *b"TBLU", b'A', 16.0, 68.0, true, true),
        45 => ThingDef::dec("Green Torch", *b"TGRN", b'A', 16.0, 68.0, true, true),
        46 => ThingDef::dec("Red Torch", *b"TRED", b'A', 16.0, 68.0, true, true),
        55 => ThingDef::dec("Short Blue Torch", *b"SMBT", b'A', 16.0, 37.0, true, true),
        56 => ThingDef::dec("Short Green Torch", *b"SMGT", b'A', 16.0, 37.0, true, true),
        57 => ThingDef::dec("Short Red Torch", *b"SMRT", b'A', 16.0, 37.0, true, true),
        10 => ThingDef::dec("Bloody Mess", *b"PLAY", b'W', 16.0, 8.0, false, false),
        12 => ThingDef::dec("Bloody Mess 2", *b"PLAY", b'W', 16.0, 8.0, false, false),
        15 => ThingDef::dec("Dead Marine", *b"PLAY", b'N', 16.0, 8.0, false, false),
        18 => ThingDef::dec("Dead Zombie", *b"POSS", b'L', 16.0, 8.0, false, false),
        19 => ThingDef::dec("Dead Sergeant", *b"SPOS", b'L', 16.0, 8.0, false, false),
        20 => ThingDef::dec("Dead Imp", *b"TROO", b'M', 16.0, 8.0, false, false),
        21 => ThingDef::dec("Dead Demon", *b"SARG", b'N', 16.0, 8.0, false, false),
        22 => ThingDef::dec("Dead Cacodemon", *b"HEAD", b'L', 16.0, 8.0, false, false),
        24 => ThingDef::dec("Pool of Blood", *b"POL5", b'A', 16.0, 4.0, false, false),
        25 => ThingDef::dec("Impaled Human", *b"POL1", b'A', 16.0, 64.0, true, false),
        26 => ThingDef::dec("Twitching Impaled", *b"POL6", b'A', 16.0, 64.0, true, false),
        27 => ThingDef::dec("Skull on Pole", *b"POL4", b'A', 16.0, 64.0, true, false),
        28 => ThingDef::dec("Skulls on Pole", *b"POL2", b'A', 16.0, 64.0, true, false),
        29 => ThingDef::dec("Pile of Skulls", *b"POL3", b'A', 16.0, 42.0, true, true),
        37 => ThingDef::dec("Short Green Skull", *b"COL6", b'A', 16.0, 40.0, true, false),
        41 => ThingDef::dec("Evil Eye", *b"CEYE", b'A', 16.0, 54.0, true, true),
        42 => ThingDef::dec("Floating Skull", *b"FSKU", b'A', 16.0, 48.0, true, true),
        43 => ThingDef::dec("Burnt Tree", *b"TRE1", b'A', 16.0, 108.0, true, false),
        47 => ThingDef::dec("Stalagmite", *b"SMIT", b'A', 16.0, 48.0, true, false),
        54 => ThingDef::dec("Large Brown Tree", *b"TRE2", b'A', 32.0, 128.0, true, false),
        70 => ThingDef::dec("Burning Barrel", *b"FCAN", b'A', 16.0, 42.0, true, true),
        73 => ThingDef::dec("Hanging Victim", *b"HDB1", b'A', 16.0, 88.0, true, false),
        74 => ThingDef::dec("Hanging Victim 2", *b"HDB2", b'A', 16.0, 88.0, true, false),
        75..=78 => ThingDef::dec("Hanging Torso", *b"HDB3", b'A', 16.0, 64.0, true, false),
        79..=81 => ThingDef::dec("Pool of Guts", *b"POB1", b'A', 16.0, 4.0, false, false),
        _ => return None,
    };
    Some(d)
}
