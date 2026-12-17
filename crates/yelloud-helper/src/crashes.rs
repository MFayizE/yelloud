//! Crashes of the Windows audio engine, taken from the Windows event log.

use crate::wait::{wide, Event};
use std::io;
use std::ptr::null;
use std::time::Duration;
use windows_sys::Win32::System::EventLog::{
    EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtSubscribe, EvtSubscribeToFutureEvents,
    EVT_HANDLE,
};

/// Crashes further apart than this are not a pattern.
const WINDOW: Duration = Duration::from_secs(10 * 60);
const TOO_MANY: usize = 2;

/// Whether the booster has to go. `count` tells how many crashes happened within a period, either
/// all of them or only those inside our DLL.
///
/// Crashes inside our DLL always count. Others may be somebody else's fault, so they count only
/// shortly after we changed something, and only since then.
pub fn too_often(since_change: Duration, count: impl Fn(Duration, bool) -> usize) -> bool {
    let period = since_change.min(WINDOW);
    count(period, true) >= TOO_MANY || (since_change <= WINDOW && count(period, false) >= TOO_MANY)
}

fn query(within: Option<Duration>, ours_only: bool) -> Vec<u16> {
    let time = within.map_or(String::new(), |t| {
        format!(" and TimeCreated[timediff(@SystemTime) <= {}]", t.as_millis())
    });
    let ours = if ours_only { " and EventData[Data='yelloud_apo.dll']" } else { "" };
    wide(&format!(
        "*[System[Provider[@Name='Application Error'] and (EventID=1000){time}] \
         and EventData[Data='audiodg.exe' or Data='AUDIODG.EXE']{ours}]"
    ))
}

/// Takes all waiting events and returns how many there were.
fn drain(events: EVT_HANDLE) -> usize {
    let mut total = 0;
    loop {
        let mut batch: [EVT_HANDLE; 16] = [0; 16];
        let mut got = 0;
        let more = unsafe { EvtNext(events, 16, batch.as_mut_ptr(), 0, 0, &mut got) };
        if more == 0 || got == 0 {
            return total;
        }
        for event in &batch[..got as usize] {
            unsafe { EvtClose(*event) };
        }
        total += got as usize;
    }
}

pub fn count(within: Duration, ours_only: bool) -> usize {
    let channel = wide("Application");
    let query = query(Some(within), ours_only);
    unsafe {
        let found = EvtQuery(0, channel.as_ptr(), query.as_ptr(), EvtQueryChannelPath);
        if found == 0 {
            return 0;
        }
        let total = drain(found);
        EvtClose(found);
        total
    }
}

/// Sets its event whenever the audio engine crashes.
pub struct CrashWatch {
    subscription: EVT_HANDLE,
    pub happened: Event,
}

impl CrashWatch {
    pub fn new() -> io::Result<Self> {
        let happened = Event::new()?;
        let channel = wide("Application");
        let query = query(None, false);
        let subscription = unsafe {
            EvtSubscribe(
                0,
                happened.raw(),
                channel.as_ptr(),
                query.as_ptr(),
                0,
                null(),
                None,
                EvtSubscribeToFutureEvents,
            )
        };
        if subscription == 0 {
            return Err(io::Error::last_os_error());
        }
        let watch = Self { subscription, happened };
        watch.acknowledge();
        Ok(watch)
    }

    /// Makes the event ready for the next crash.
    pub fn acknowledge(&self) {
        self.happened.reset();
        drain(self.subscription);
    }
}

impl Drop for CrashWatch {
    fn drop(&mut self) {
        unsafe { EvtClose(self.subscription) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    /// Crashes as (how long ago, inside our DLL).
    fn verdict(since_change: Duration, crashes: &[(Duration, bool)]) -> bool {
        too_often(since_change, |period, ours_only| {
            crashes.iter().filter(|(ago, ours)| *ago <= period && (*ours || !ours_only)).count()
        })
    }

    #[test]
    fn one_crash_is_bad_luck() {
        assert!(!verdict(MINUTE, &[(MINUTE / 2, true)]));
    }

    #[test]
    fn two_crashes_right_after_a_change_are_our_problem() {
        assert!(verdict(5 * MINUTE, &[(MINUTE, false), (2 * MINUTE, false)]));
    }

    #[test]
    fn crashes_before_the_change_do_not_count() {
        assert!(!verdict(5 * MINUTE, &[(MINUTE, true), (6 * MINUTE, true)]));
    }

    #[test]
    fn long_after_a_change_only_crashes_inside_our_dll_count() {
        let month = 30 * 24 * 60 * MINUTE;
        assert!(!verdict(month, &[(MINUTE, false), (2 * MINUTE, false)]));
        assert!(verdict(month, &[(MINUTE, true), (2 * MINUTE, true)]));
        assert!(!verdict(month, &[(MINUTE, true), (20 * MINUTE, true)]));
    }

    #[test]
    fn windows_accepts_the_queries() {
        let channel = wide("Application");
        for ours_only in [false, true] {
            let query = query(Some(MINUTE), ours_only);
            let found =
                unsafe { EvtQuery(0, channel.as_ptr(), query.as_ptr(), EvtQueryChannelPath) };
            assert_ne!(found, 0, "{}", io::Error::last_os_error());
            unsafe { EvtClose(found) };
        }
        CrashWatch::new().unwrap();
    }
}
