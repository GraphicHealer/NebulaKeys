//! Key-press feedback: a click through whatever player is on PATH, and a
//! rumble on a force-feedback device, or feedbackd when none opens.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use evdev::{FFEffect, FFEffectCode, FFEffectData, FFEffectKind, FFReplay, FFTrigger};

/// A tick can't restart inside this span of the last one.
const TICK_MIN: Duration = Duration::from_millis(20);

pub struct Feedback {
    /// How the click plays (None: no known player).
    player: Option<Player>,
    /// The generated click file.
    click: PathBuf,
    /// 0..1
    volume: f32,
    /// The rumble uploaded to each force-feedback device that took it.
    effects: Vec<FFEffect>,
    /// feedbackd's key-pressed event, when it has an owner.
    feedbackd: bool,
    /// The last tick, so held keys can't click or buzz too fast.
    last: Option<Instant>,
}

#[derive(Clone, Copy)]
enum Player {
    PipeWire,
    Pulse,
    Alsa,
}

impl Player {
    fn detect() -> Option<Player> {
        [("pw-play", Player::PipeWire), ("paplay", Player::Pulse), ("aplay", Player::Alsa)]
            .into_iter()
            .find(|(name, _)| Command::new(name).arg("--version").output().is_ok())
            .map(|(_, player)| player)
    }

    fn play(&self, file: &PathBuf, volume: f32) {
        let mut command = match self {
            // pw-play/paplay volumes go 0..1 and 0..65536.
            Player::PipeWire => {
                let mut c = Command::new("pw-play");
                c.arg(format!("--volume={volume:.2}"));
                c
            }
            Player::Pulse => {
                let mut c = Command::new("paplay");
                c.arg(format!("--volume={}", (volume * 65536.0) as u32));
                c
            }
            Player::Alsa => {
                let mut c = Command::new("aplay");
                c.arg("-q");
                c
            }
        };
        let _ = command.arg(file).spawn();
    }
}

impl Feedback {
    pub fn new(sound: bool, volume: u32, vibrate: bool, vibrate_ms: u32) -> Self {
        let click = crate::config::data_dir().join("click.wav");
        let player = if sound && !crate::config::greeter() && write_click(&click).is_ok() { Player::detect() } else { None };
        Feedback {
            player,
            click,
            volume: volume.min(100) as f32 / 100.0,
            effects: if vibrate { haptics(vibrate_ms) } else { Vec::new() },
            feedbackd: vibrate && feedbackd_available(),
            last: None,
        }
    }

    /// Nothing ever plays (a `--render-png` run).
    pub fn disabled() -> Self {
        Feedback { player: None, click: PathBuf::new(), volume: 0.0, effects: Vec::new(), feedbackd: false, last: None }
    }

    /// A key was pressed: click and rumble.
    pub fn tick(&mut self) {
        if self.last.is_some_and(|t| t.elapsed() < TICK_MIN) {
            return;
        }
        self.last = Some(Instant::now());
        if let Some(player) = self.player {
            let click = self.click.clone();
            let volume = self.volume;
            std::thread::spawn(move || player.play(&click, volume));
        }
        for effect in &mut self.effects {
            let _ = effect.play(1);
        }
        if self.effects.is_empty() && self.feedbackd {
            std::thread::spawn(feedbackd);
        }
    }
}

/// The 18ms click, written once: a short sine burst with a fast decay.
fn write_click(path: &PathBuf) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    const RATE: u32 = 48000;
    let n = RATE as usize * 18 / 1000;
    let mut wav = Vec::with_capacity(44 + n * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + n as u32 * 2).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(n as u32 * 2).to_le_bytes());
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let envelope = (-t * 220.0).exp();
        let sample = (t * 2500.0 * std::f32::consts::TAU).sin() * envelope * 0.6;
        let s = (sample * i16::MAX as f32) as i16;
        wav.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, wav)
}

/// A rumble of `ms` uploaded to every force-feedback device that takes it.
/// Devices we can't open for write — most of them, outside the `input`
/// group — fail the upload and are skipped, leaving feedbackd to try.
fn haptics(ms: u32) -> Vec<FFEffect> {
    let data = FFEffectData {
        direction: 0,
        trigger: FFTrigger::default(),
        replay: FFReplay { length: ms.clamp(5, 2000) as u16, delay: 0 },
        kind: FFEffectKind::Rumble { strong_magnitude: 0x4000, weak_magnitude: 0x4000 },
    };
    evdev::enumerate()
        .filter(|(_, device)| device.supported_ff().is_some_and(|ff| ff.contains(FFEffectCode::FF_RUMBLE)))
        .filter_map(|(_, mut device)| device.upload_ff_effect(data).ok())
        .collect()
}

/// Whether feedbackd's service has an owner right now.
fn feedbackd_available() -> bool {
    let check = (|| -> zbus::Result<bool> {
        let conn = zbus::blocking::Connection::session()?;
        let proxy = zbus::blocking::Proxy::new(&conn, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus")?;
        proxy.call("NameHasOwner", &"org.sigxcpu.Feedback")
    })();
    check.unwrap_or(false)
}

/// feedbackd's standard key-press event, off the event thread.
fn feedbackd() {
    let _ = (|| -> zbus::Result<()> {
        let conn = zbus::blocking::Connection::session()?;
        let proxy = zbus::blocking::Proxy::new(&conn, "org.sigxcpu.Feedback", "/org/sigxcpu/Feedback", "org.sigxcpu.Feedback")?;
        let hints = std::collections::HashMap::<String, zbus::zvariant::Value>::new();
        proxy.call::<_, _, ()>("TriggerFeedback", &("io.nebulakeys", "key-pressed", hints, 500i32))?;
        Ok(())
    })();
}
