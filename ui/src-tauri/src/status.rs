//! The one line that tells the user how the booster is doing, and the one thing they can do.

use yelloud_endpoints::helper::{Activity, DeviceState, HelperStatus, Stopped};
use serde::Serialize;
use std::time::Duration;

/// Sound may skip the booster for this long before that counts as a fault.
pub const MISSED_AFTER: Duration = Duration::from_secs(5);
/// By then the helper has had a look. If sound still skips the booster, the app that plays it
/// talks to the device directly, and no system-wide effect can reach it.
const DIRECT_AFTER: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusLine {
    /// Nothing is wrong.
    pub ok: bool,
    pub text: &'static str,
    /// Label of the button that solves the problem.
    pub fix: Option<&'static str>,
}

pub struct Facts<'a> {
    pub paused: bool,
    /// Sound is going through the booster right now.
    pub live: bool,
    /// How long sound has been playing without going through the booster.
    pub missed: Duration,
    pub helper_running: bool,
    pub helper: &'a HelperStatus,
    /// State of the device Windows plays to, if there is one.
    pub device: Option<DeviceState>,
    pub any_output: bool,
}

pub fn describe(facts: &Facts) -> StatusLine {
    let fine = |text| StatusLine { ok: true, text, fix: None };
    let bad = |text, fix| StatusLine { ok: false, text, fix };

    if facts.paused {
        return bad("Paused, sound plays as recorded", Some("Resume"));
    }
    match facts.helper.stopped {
        Some(Stopped::Crashes) => {
            return bad("Turned off, because Windows audio kept crashing", Some("Try again"));
        }
        Some(Stopped::Blocked) => {
            return bad("Windows or your antivirus is blocking the booster", Some("Try again"));
        }
        None => {}
    }
    if facts.helper.activity == Activity::Fixing {
        return fine("Fixing\u{2026}");
    }
    if facts.live {
        return fine("Active");
    }
    if !facts.any_output {
        return bad("No speakers or headphones connected", None);
    }
    match facts.device {
        Some(DeviceState::SwitchedOff) => {
            bad("Audio enhancements are off for this device in Windows", Some("Turn on"))
        }
        Some(DeviceState::Unsupported) => bad("Can't boost this device", None),
        Some(DeviceState::Contested) => {
            bad("Another program keeps removing the booster from this device", Some("Put it back"))
        }
        Some(DeviceState::Failed) => {
            bad("Windows refused to set up this device", Some("Try again"))
        }
        Some(DeviceState::NeedsRestart) => {
            bad("Will be ready once nothing is playing", Some("Finish now"))
        }
        _ if !facts.helper_running => bad("The background helper is not running", Some("Fix")),
        _ if facts.missed > DIRECT_AFTER => {
            bad("An app is using this device directly, past the booster", None)
        }
        // The helper has been told and is looking into it.
        _ if facts.missed > MISSED_AFTER => fine("Checking this device\u{2026}"),
        _ => fine("Waiting for sound"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(change: impl FnOnce(&mut Facts, &mut HelperStatus)) -> StatusLine {
        let empty = HelperStatus::default();
        let mut helper = HelperStatus::default();
        let mut facts = Facts {
            paused: false,
            live: false,
            missed: Duration::ZERO,
            helper_running: true,
            helper: &empty,
            device: Some(DeviceState::Works),
            any_output: true,
        };
        change(&mut facts, &mut helper);
        describe(&Facts { helper: &helper, ..facts })
    }

    #[test]
    fn working_states() {
        assert_eq!(line(|_, _| {}).text, "Waiting for sound");
        assert_eq!(line(|f, _| f.live = true).text, "Active");
        assert_eq!(line(|_, h| h.activity = Activity::Fixing).text, "Fixing\u{2026}");
        assert!(line(|f, _| f.live = true).ok);
    }

    #[test]
    fn sound_going_through_beats_an_old_verdict() {
        let l = line(|f, _| {
            f.live = true;
            f.device = Some(DeviceState::Unsupported);
            f.helper_running = false;
        });
        assert_eq!(l.text, "Active");
    }

    #[test]
    fn every_problem_the_user_can_solve_has_a_button() {
        let solvable = [
            line(|_, h| h.stopped = Some(Stopped::Crashes)),
            line(|_, h| h.stopped = Some(Stopped::Blocked)),
            line(|f, _| f.paused = true),
            line(|f, _| f.helper_running = false),
            line(|f, _| f.device = Some(DeviceState::SwitchedOff)),
            line(|f, _| f.device = Some(DeviceState::Contested)),
            line(|f, _| f.device = Some(DeviceState::Failed)),
            line(|f, _| f.device = Some(DeviceState::NeedsRestart)),
        ];
        assert!(solvable.iter().all(|l| !l.ok && l.fix.is_some()), "{solvable:?}");
    }

    #[test]
    fn sound_that_skips_the_booster_is_checked_then_explained() {
        let after = |s| line(|f, _| f.missed = Duration::from_secs(s));
        assert_eq!(after(2).text, "Waiting for sound");
        assert_eq!(after(10).text, "Checking this device\u{2026}");
        assert!(!after(60).ok);
    }

    #[test]
    fn a_hopeless_device_offers_nothing() {
        let l = line(|f, _| f.device = Some(DeviceState::Unsupported));
        assert_eq!((l.ok, l.fix), (false, None));
    }
}
