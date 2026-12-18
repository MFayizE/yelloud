//! Keeps the booster attached and working: finds what is wrong, fixes it, and proves the result.

use yelloud_endpoints::helper::DeviceState;
use yelloud_endpoints::{Attacher, Attempt, Change, Condition, Endpoint, Registry, Result};
use yelloud_engine::selftest::Probe;
use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

/// How long devices get to come back after audio was restarted.
const AFTER_RESTART: Duration = Duration::from_secs(8);
/// How long a device that is already there gets to accept a stream.
const CONNECTED: Duration = Duration::from_secs(3);
/// A result of playing something is not questioned for this long. Playing makes Windows write to
/// the registry, which would start the next test right away.
const RECHECK: Duration = Duration::from_secs(60);
/// Reattaching more often than this means that another program wants the same place.
const MAX_REPAIRS_PER_HOUR: usize = 3;

/// What the keeper needs from the sound system.
pub trait Audio {
    /// Plays something inaudible on a device and reports whether it went through the booster.
    fn probe(&self, endpoint: &str, patience: Duration) -> Probe;
    fn restart(&self) -> io::Result<()>;
    /// Whether Windows loaded our DLL at all since the last restart.
    fn loaded(&self) -> bool;
}

/// How far a check may go. Each step includes the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    /// Something in the configuration changed. Fix it, and test only what was never seen working.
    Changed,
    /// Test every connected device.
    Verify,
    /// Nothing is playing, so audio may be restarted.
    Quiet,
    /// The user is waiting. Restart audio right away, and retry devices that were given up on.
    Now,
}

#[derive(Debug, Default)]
pub struct Report {
    pub devices: Vec<(Endpoint, DeviceState)>,
    /// What was done, for the log.
    pub notes: Vec<String>,
    /// Audio settings were changed or audio was restarted.
    pub changed: bool,
    /// Windows did not load the booster on any device. Everything is back the way it was.
    pub blocked: bool,
}

impl Report {
    pub fn needs_restart(&self) -> bool {
        self.devices.iter().any(|(_, s)| *s == DeviceState::NeedsRestart)
    }
}

/// A connected device whose state has to be found out by playing something.
struct Candidate {
    endpoint: Endpoint,
    attempts: Vec<Attempt>,
    current: usize,
}

enum Step {
    Known(DeviceState),
    Test(Candidate),
}

pub struct Keeper<R, A> {
    reg: R,
    audio: A,
    dll: String,
    repairs: HashMap<String, Vec<Instant>>,
    /// Results that are not settled by the configuration alone, and when they were found.
    findings: HashMap<String, (Instant, DeviceState)>,
}

impl<R: Registry + Clone, A: Audio> Keeper<R, A> {
    pub fn new(reg: R, audio: A, dll: String) -> Self {
        Self {
            reg,
            audio,
            dll,
            repairs: HashMap::new(),
            findings: HashMap::new(),
        }
    }

    pub fn check(&mut self, mut mode: Mode) -> Result<Report> {
        let mut attacher = Attacher::new(self.reg.clone());
        let mut report = Report::default();

        if !attacher.is_ready(&self.dll) && (mode == Mode::Now || self.may_repair("registration")) {
            attacher.allow_uncertified_effects()?;
            attacher.register(&self.dll)?;
            report.notes.push("registered the booster again".into());
            report.changed = true;
            mode = mode.max(Mode::Verify);
        }
        if mode == Mode::Now {
            attacher.forget_failures()?;
            self.repairs.clear();
            self.findings.clear();
        }

        let mut open = Vec::new();
        for endpoint in attacher.endpoints() {
            match self.prepare(&mut attacher, &endpoint, mode, &mut report) {
                Step::Known(state) => report.devices.push((endpoint, state)),
                Step::Test(candidate) => open.push(candidate),
            }
        }

        if mode != Mode::Now {
            // Often the change is picked up without a restart, so ask before interrupting anyone.
            let candidates = std::mem::take(&mut open);
            for c in candidates {
                match self.audio.probe(&c.endpoint.id, CONNECTED) {
                    Probe::NotRunning if mode == Mode::Quiet => open.push(c),
                    Probe::NotRunning => {
                        let state = self.note(&c.endpoint.id, DeviceState::NeedsRestart);
                        report.devices.push((c.endpoint, state));
                    }
                    other => self.settle(&mut attacher, c, other, &mut report)?,
                }
            }
        }
        if mode == Mode::Now || !open.is_empty() {
            self.restart_and_test(&mut attacher, open, &mut report)?;
        }
        Ok(report)
    }

    /// Makes sure the configuration of one device is right.
    fn prepare(
        &mut self,
        attacher: &mut Attacher<R>,
        endpoint: &Endpoint,
        mode: Mode,
        report: &mut Report,
    ) -> Step {
        let id = &endpoint.id;
        if !endpoint.active {
            self.findings.remove(id);
        }
        let attempts = attacher.attempts(endpoint);
        let mut current = 0;
        let mut was_proven = false;
        let condition = attacher.condition(endpoint);
        match condition {
            Condition::Unsupported => return Step::Known(DeviceState::Unsupported),
            Condition::SwitchedOff if mode != Mode::Now => {
                return Step::Known(DeviceState::SwitchedOff);
            }
            Condition::Attached { attempt, proven } if mode != Mode::Now => {
                current = attempts.iter().position(|a| *a == attempt).unwrap_or(0);
                was_proven = proven;
            }
            _ => {
                if mode != Mode::Now {
                    let settled = self.recent(id).filter(|s| {
                        mode == Mode::Changed
                            && matches!(s, DeviceState::Works | DeviceState::Contested)
                    });
                    if let Some(state) = settled {
                        return Step::Known(state);
                    }
                    // Attaching next to a manager that already runs us would boost twice. Without
                    // one, sound going through us means nothing: Windows keeps using the settings
                    // it read when audio started, long after they are gone.
                    if condition == (Condition::Missing { taken_over: true })
                        && endpoint.active
                        && self.audio.probe(id, CONNECTED) == Probe::Running
                    {
                        return Step::Known(self.note(id, DeviceState::Works));
                    }
                    if !self.may_repair(id) {
                        return Step::Known(self.note(id, DeviceState::Contested));
                    }
                }
                self.findings.remove(id);
                match attacher.attach(id, attempts[0]) {
                    Err(e) => {
                        report.notes.push(format!("{endpoint}: {e}"));
                        return Step::Known(DeviceState::Failed);
                    }
                    Ok(Change::Attached) => {
                        report.notes.push(format!("{endpoint}: attached"));
                        report.changed = true;
                    }
                    Ok(Change::None) => {}
                }
            }
        }

        if !endpoint.active {
            return Step::Known(if was_proven { DeviceState::Works } else { DeviceState::Prepared });
        }
        if mode == Mode::Changed {
            if let Some(state) = self.recent(id) {
                return Step::Known(state);
            }
            if was_proven && !self.findings.contains_key(id) {
                return Step::Known(DeviceState::Works);
            }
        }
        Step::Test(Candidate {
            endpoint: endpoint.clone(),
            attempts,
            current,
        })
    }

    /// Restarts audio until every candidate either works or has run out of ways to attach.
    fn restart_and_test(
        &mut self,
        attacher: &mut Attacher<R>,
        mut open: Vec<Candidate>,
        report: &mut Report,
    ) -> Result<()> {
        loop {
            report.changed = true;
            report.notes.push("restarted audio".into());
            self.audio.restart()?;

            let mut again = Vec::new();
            let mut gave_up = false;
            for mut c in open {
                let result = self.audio.probe(&c.endpoint.id, AFTER_RESTART);
                if result != Probe::NotRunning {
                    self.settle(attacher, c, result, report)?;
                    continue;
                }
                c.current += 1;
                match c.attempts.get(c.current) {
                    Some(next) => {
                        report.notes.push(format!("{}: trying {next:?}", c.endpoint));
                        attacher.attach(&c.endpoint.id, *next)?;
                        again.push(c);
                    }
                    None => {
                        report.notes.push(format!("{}: nothing works, put back", c.endpoint));
                        attacher.give_up(&c.endpoint.id)?;
                        report.devices.push((c.endpoint, DeviceState::Unsupported));
                        gave_up = true;
                    }
                }
            }
            // Not one device got as far as loading the DLL. Other slots will not change that, and
            // leaving entries Windows cannot load could also take down the maker's own effects.
            if (gave_up || !again.is_empty()) && !self.audio.loaded() {
                report.notes.push("Windows does not load the booster".into());
                report.blocked = true;
                return self.stand_down();
            }
            if !gave_up && again.is_empty() {
                return Ok(());
            }
            open = again;
        }
    }

    /// Records a test that says something definite about the device, or that could not be done.
    fn settle(
        &mut self,
        attacher: &mut Attacher<R>,
        c: Candidate,
        result: Probe,
        report: &mut Report,
    ) -> Result<()> {
        if let Probe::CouldNotPlay(why) = result {
            report.notes.push(format!("{}: could not be tested: {why}", c.endpoint));
            let state = self.note(&c.endpoint.id, DeviceState::Untested);
            report.devices.push((c.endpoint, state));
            return Ok(());
        }
        self.findings.remove(&c.endpoint.id);
        attacher.remember_working(&c.endpoint.id, c.attempts[c.current])?;
        report.devices.push((c.endpoint, DeviceState::Works));
        Ok(())
    }

    fn note(&mut self, id: &str, state: DeviceState) -> DeviceState {
        self.findings.insert(id.to_string(), (Instant::now(), state));
        state
    }

    fn recent(&self, id: &str) -> Option<DeviceState> {
        let (when, state) = self.findings.get(id)?;
        (when.elapsed() < RECHECK).then_some(*state)
    }

    fn may_repair(&mut self, id: &str) -> bool {
        let recent = self.repairs.entry(id.to_string()).or_default();
        recent.retain(|t| t.elapsed() < Duration::from_secs(3600));
        let allowed = recent.len() < MAX_REPAIRS_PER_HOUR;
        if allowed {
            recent.push(Instant::now());
        }
        allowed
    }

    /// Takes the booster out of every device and restores Windows' Protected Audio setting.
    pub fn stand_down(&mut self) -> Result<()> {
        let mut attacher = Attacher::new(self.reg.clone());
        let failed = attacher.detach_all();
        let _ = attacher.restore_protected_audio();
        self.audio.restart()?;
        failed.into_iter().next().map_or(Ok(()), |(_, error)| Err(error))
    }
}

#[cfg(test)]
#[path = "keeper_tests.rs"]
mod tests;
