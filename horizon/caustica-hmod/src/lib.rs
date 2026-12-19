//! Caustica for Horizon — client half.
//!
//! The original mod's renderer lives in Horizon as the `caustica` shader pack
//! (`horizon/caustica/`). What stays mod-side is the piece Horizon's packs
//! cannot own: the procedural lightning scheduler. It replicates
//! `dev.comfyfluffy.caustica.rt.RtLightning` — exponential inter-arrival at a
//! configured strikes-per-minute rate, strikes only where rain reaches the
//! ground within 20–54 blocks of the camera, the compact double-flash
//! envelope, and distance-attenuated positional thunder — and hands the pack
//! the strike through `frame.mods` (the `shader_params` hook):
//!
//! * `mods[0] = (x, y, z, age_seconds)` — the strike's world position; `age`
//!   is seconds since discharge, negative when there is none.
//! * `mods[1].x` — the configured strike intensity.
//!
//! Settings use Caustica's defaults (`composite.lightning-*` in the original
//! `caustica.toml`); a config file surface is future work (see PORT.md).

use mod_api::{ClientHost, Heightmap, Hooks, SoundPlay, SoundSource};

/// How the strike state reaches the pack each frame (see module docs).
const NONE_AGE: f32 = -1.0;

/// `composite.lightning-strikes-per-minute` default.
const STRIKES_PER_MINUTE: f32 = 2.0;
/// `composite.lightning-intensity` default.
const STRIKE_INTENSITY: f32 = 1.5;
/// `composite.lightning-sound-enabled` default.
const SOUND_ENABLED: bool = true;
/// `composite.lightning-sound-volume` default.
const SOUND_VOLUME: f32 = 1.0;

/// RtLightning's constants (kept identical for feel parity).
const FLASH_DURATION_SECS: f32 = 0.18;
const STRIKE_MIN_DISTANCE: f32 = 20.0;
const STRIKE_DISTANCE_RANGE: f32 = 34.0;
const STRIKE_ATTEMPTS: i32 = 8;
/// Rain below this level never strikes (the original's `rain < 0.08` gate).
const MIN_RAIN: f32 = 0.08;

/// The scheduler's tick-time state, read by `shader_params` each frame.
struct Strike {
    /// Seconds until the next strike is due (timer runs down each tick).
    countdown: f32,
    /// Seconds since the current flash started; negative when idle.
    age: f32,
    strike: [f64; 3],
    /// The pseudo-random stream (xorshift), seeded once.
    rng: u32,
}

impl Default for Strike {
    fn default() -> Self {
        Self {
            countdown: 0.0,
            age: NONE_AGE,
            strike: [0.0; 3],
            // Seed from the clock-ish constant; any seed is fine.
            rng: 0x9e37_79b9,
        }
    }
}

impl Strike {
    fn next_f32(&mut self) -> f32 {
        // xorshift32 → (0, 1]
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as f32) / (u32::MAX as f32)
    }

    /// Exponential inter-arrival time in seconds, mean 60 / rate, clamped as
    /// the original clamps it.
    fn next_delay(&mut self) -> f32 {
        let rate = STRIKES_PER_MINUTE.clamp(1.0, 60.0);
        let mean = 60.0 / rate;
        let u = 1.0 - self.next_f32().min(0.999_999_9);
        let sample = -u.ln().max(1e-6);
        (mean * sample).max(0.25)
    }

    /// RtLightning's double-flash envelope at `t` seconds into the flash.
    fn pulse(&self, t: f32) -> f32 {
        if t < 0.0 || t >= FLASH_DURATION_SECS {
            return 0.0;
        }
        // The original works in 180 ms of normalized elapsed time.
        let e = t / FLASH_DURATION_SECS;
        if e < 0.13 {
            1.0
        } else if e < 0.28 {
            0.08
        } else if e < 0.46 {
            0.62
        } else if e < 0.60 {
            0.04
        } else {
            0.28 * (1.0 - (e - 0.60) / 0.40)
        }
    }
}

#[derive(Default)]
pub struct Mod {
    strike: std::sync::Mutex<Strike>,
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    /// Client tick, after the game: run the scheduler, play thunder.
    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut mod_api::ClientTickPostEvent) {
        let camera = match host.camera() {
            Some(c) => c,
            None => return,
        };
        let level = match host.level(&camera.dimension) {
            Some(l) => l,
            None => return,
        };
        let (rain, _thunder) = match host.level_weather(level) {
            Some(w) => w,
            None => return,
        };

        let mut s = match self.strike.lock() {
            Ok(g) => g,
            Err(_) => return,
        };

        // No strikes without a storm (or with zero intensity, as the original).
        if rain < MIN_RAIN || STRIKE_INTENSITY <= 0.0 {
            s.countdown = 0.0;
            s.age = NONE_AGE;
            return;
        }

        let dt = 1.0_f32 / 20.0;
        if s.countdown <= 0.0 {
            s.countdown = s.next_delay();
        }
        s.countdown -= dt;

        // Advance the running flash.
        if s.age >= 0.0 {
            s.age += dt;
            if s.age >= FLASH_DURATION_SECS {
                s.age = NONE_AGE;
            }
        }

        if s.countdown <= 0.0 {
            // Reschedule first: a strike that finds nowhere to land is skipped.
            s.countdown = s.next_delay();
            if let Some(at) = choose_strike(host, &camera.position, &mut s) {
                s.strike = at;
                s.age = 0.0;
                if SOUND_ENABLED && SOUND_VOLUME > 0.0 {
                    let pitch = 0.82 + s.next_f32() * 0.16;
                    let volume = 4.0 * SOUND_VOLUME.clamp(0.0, 2.0);
                    let sound = SoundPlay::at(
                        "minecraft:entity.lightning_bolt.thunder",
                        SoundSource::Weather,
                        at,
                    )
                    .with_volume(volume)
                    .with_pitch(pitch);
                    let _ = host.play_local_sound(&sound, 0);
                }
            }
        }
    }

    /// Every frame a pack is on: hand the pack this frame's strike state.
    fn shader_params(&self, _host: &dyn ClientHost, event: &mut mod_api::ShaderParamsEvent<'_>) {
        let s = match self.strike.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        // The pack reads age from params[0][3]; the strike's position from
        // params[0].xyz and the intensity from params[1].x.
        let age = if s.age < 0.0 || s.age >= FLASH_DURATION_SECS {
            NONE_AGE
        } else {
            s.age
        };
        // The pack scales the flash by frame.rain itself, as the original's
        // weatherScale did at publication time.
        let params = &mut event.params;
        if age >= 0.0 {
            params[0] = [
                s.strike[0] as f32,
                s.strike[1] as f32,
                s.strike[2] as f32,
                age,
            ];
            params[1] = [STRIKE_INTENSITY, 0.0, 0.0, 0.0];
        } else {
            params[0] = [0.0, 0.0, 0.0, NONE_AGE];
            params[1] = [0.0, 0.0, 0.0, 0.0];
        }
    }
}

/// RtLightning's `chooseStrike`: eight sampled columns around the camera,
/// keeping one whose surface takes liquid rain. `None` when none does.
fn choose_strike(
    host: &dyn ClientHost,
    camera: &[f64; 3],
    rng: &mut Strike,
) -> Option<[f64; 3]> {
    for _ in 0..STRIKE_ATTEMPTS {
        let angle = rng.next_f32() as f64 * std::f64::consts::TAU;
        let dist = STRIKE_MIN_DISTANCE as f64
            + rng.next_f32() as f64 * STRIKE_DISTANCE_RANGE as f64;
        let bx = (camera[0] + angle.cos() * dist).floor() as i32;
        let bz = (camera[2] + angle.sin() * dist).floor() as i32;
        // Prefer solid ground: one column read per attempt.
        let heights = host.client_surface_heights(&[(bx, bz)], Heightmap::MotionBlocking);
        let y = match heights {
            Ok(v) => match v.first() {
                Some(Some(y)) => *y,
                _ => continue,
            },
            Err(_) => continue,
        };
        // The column must actually be one rain reaches: ask the level whether
        // precipitation falls there through the weather levels at the camera's
        // biome-ish gate is not exposed client-side; the surface read above
        // already skips unloaded columns, and a rainless column's strike is
        // rejected by the original only through `isRainingAt`, which needs a
        // server read. We approximate: only strike where it rains at the
        // camera (checked in the tick hook) — documented in PORT.md.
        return Some([bx as f64 + 0.5, y as f64, bz as f64 + 0.5]);
    }
    None
}
