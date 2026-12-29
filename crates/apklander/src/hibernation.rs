// SPDX-License-Identifier: GPL-3.0-or-later
//! What happens while Android sleeps. The bridge has Waydroid freeze it once no app was open for some time, but it still
//! fills its memory then. After a while that moves to swap, and if the user wants that, Android is stopped later.

use std::time::{Duration, Instant};

/// How often to look whether Android is still asleep. Nothing tells us when Waydroid freezes it or wakes it up.
const CHECK_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    FreeMemory,
    Stop,
}

/// How long Android has to be asleep for each step. `None` means never.
#[derive(Debug, Clone, Copy, Default)]
pub struct Times {
    pub free_memory: Option<Duration>,
    pub stop: Option<Duration>,
}

#[derive(Default)]
pub struct Hibernation {
    asleep_since: Option<Instant>,
    /// The last step that was taken since then.
    done: Option<Step>,
}

impl Hibernation {
    /// Returns what has to happen now, and when to call this again.
    pub fn next(&mut self, is_asleep: bool, times: Times, now: Instant) -> (Option<Step>, Option<Duration>) {
        if times.free_memory.is_none() && times.stop.is_none() {
            *self = Self::default();
            return (None, None);
        }
        if !is_asleep {
            *self = Self::default();
            return (None, Some(CHECK_INTERVAL));
        }
        let asleep = now - *self.asleep_since.get_or_insert(now);
        let is_due = |time: Option<Duration>| time.is_some_and(|time| asleep >= time);
        let step = if self.done == Some(Step::Stop) {
            None
        } else if is_due(times.stop) {
            Some(Step::Stop)
        } else if self.done.is_none() && is_due(times.free_memory) {
            Some(Step::FreeMemory)
        } else {
            None
        };
        self.done = step.or(self.done);
        let left =
            [times.free_memory, times.stop].into_iter().flatten().filter_map(|time| time.checked_sub(asleep));
        let wait = left.filter(|left| !left.is_zero()).min().unwrap_or(CHECK_INTERVAL);
        (step, Some(wait.min(CHECK_INTERVAL)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    fn times(free_memory: Option<u32>, stop: Option<u32>) -> Times {
        Times { free_memory: free_memory.map(|n| MINUTE * n), stop: stop.map(|n| MINUTE * n) }
    }

    #[test]
    fn each_step_happens_once() {
        let (mut hibernation, start) = (Hibernation::default(), Instant::now());
        let mut steps = Vec::new();
        let mut now = start;
        while now < start + MINUTE * 40 {
            let (step, wait) = hibernation.next(true, times(Some(10), Some(30)), now);
            steps.extend(step.map(|step| ((now - start).as_secs() / 60, step)));
            now += wait.unwrap();
        }
        assert_eq!(steps, [(10, Step::FreeMemory), (30, Step::Stop)]);
    }

    #[test]
    fn waking_up_starts_over() {
        let (mut hibernation, start) = (Hibernation::default(), Instant::now());
        let times = times(Some(10), None);
        assert_eq!(hibernation.next(true, times, start).0, None);
        assert_eq!(hibernation.next(true, times, start + MINUTE * 10).0, Some(Step::FreeMemory));
        assert_eq!(hibernation.next(false, times, start + MINUTE * 11), (None, Some(CHECK_INTERVAL)));
        assert_eq!(hibernation.next(true, times, start + MINUTE * 12).0, None);
        assert_eq!(hibernation.next(true, times, start + MINUTE * 21).0, None);
        assert_eq!(hibernation.next(true, times, start + MINUTE * 22).0, Some(Step::FreeMemory));
    }

    #[test]
    fn changed_times_apply_to_the_current_sleep() {
        let (mut hibernation, start) = (Hibernation::default(), Instant::now());
        assert_eq!(hibernation.next(true, times(Some(60), None), start).0, None);
        assert_eq!(
            hibernation.next(true, times(Some(5), None), start + MINUTE * 6).0,
            Some(Step::FreeMemory)
        );
        // Stopping also frees the memory, so nothing else is left to do.
        assert_eq!(hibernation.next(true, times(Some(5), Some(5)), start + MINUTE * 7).0, Some(Step::Stop));
        assert_eq!(hibernation.next(true, times(Some(5), Some(5)), start + MINUTE * 8).0, None);
        assert_eq!(hibernation.next(true, times(None, None), start + MINUTE * 9), (None, None));
    }
}
