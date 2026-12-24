//! The order in which what the core says reaches the windows. Each lane's events are made ready one
//! after another, those of different lanes side by side.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How long what takes long to make ready holds up what came after it in the other lanes, so that
/// nothing the client waits for keeps an open thread from showing.
pub const PATIENCE: Duration = Duration::from_millis(50);

struct Arrival<Work> {
    id: u64,
    at: Instant,
    /// None until it is ready.
    work: Option<Work>,
}

/// What the core's events have done, in the order the events came.
pub struct Arrivals<Work> {
    last_id: u64,
    arrivals: VecDeque<Arrival<Work>>,
}

impl<Work> Default for Arrivals<Work> {
    fn default() -> Self {
        Self { last_id: 0, arrivals: VecDeque::new() }
    }
}

impl<Work> Arrivals<Work> {
    /// An event came, which `ready` follows once it is.
    pub fn arrived(&mut self, now: Instant) -> u64 {
        self.last_id += 1;
        self.arrivals.push_back(Arrival { id: self.last_id, at: now, work: None });
        self.last_id
    }

    pub fn ready(&mut self, id: u64, work: Work) {
        if let Some(arrival) = self.arrivals.iter_mut().find(|arrival| arrival.id == id) {
            arrival.work = Some(work);
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.arrivals.len()
    }

    /// How long until the next work may be done, None while none is ready.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let next = self.arrivals.iter().position(|arrival| arrival.work.is_some())?;
        let Some(before) = next.checked_sub(1) else { return Some(Duration::ZERO) };
        Some((self.arrivals[before].at + PATIENCE).saturating_duration_since(now))
    }

    /// Takes the next work. `at_once` it doesn't wait for what came before it.
    pub fn next(&mut self, now: Instant, at_once: bool) -> Option<Work> {
        if !self.wait(now)?.is_zero() && !at_once {
            return None;
        }
        let next = self.arrivals.iter().position(|arrival| arrival.work.is_some())?;
        self.arrivals.remove(next)?.work
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(arrivals: &mut Arrivals<&'static str>, now: Instant, at_once: bool) -> Vec<&'static str> {
        std::iter::from_fn(|| arrivals.next(now, at_once)).collect()
    }

    #[test]
    fn work_is_done_in_the_order_its_events_came() {
        let (now, mut arrivals) = (Instant::now(), Arrivals::default());
        let (read, rows) = (arrivals.arrived(now), arrivals.arrived(now));
        arrivals.ready(rows, "rows");
        assert!(take(&mut arrivals, now, false).is_empty());
        arrivals.ready(read, "read");
        assert_eq!(take(&mut arrivals, now, false), ["read", "rows"]);
    }

    #[test]
    fn what_takes_long_holds_up_the_rest_only_briefly() {
        let (now, mut arrivals) = (Instant::now(), Arrivals::default());
        let (read, rows) = (arrivals.arrived(now), arrivals.arrived(now + Duration::from_millis(10)));
        arrivals.ready(rows, "rows");
        assert_eq!(arrivals.wait(now + Duration::from_millis(20)), Some(PATIENCE - Duration::from_millis(20)));
        assert_eq!(take(&mut arrivals, now + PATIENCE, false), ["rows"]);
        assert_eq!(arrivals.wait(now + PATIENCE), None);
        arrivals.ready(read, "read");
        assert_eq!(take(&mut arrivals, now + PATIENCE, false), ["read"]);
    }

    #[test]
    fn an_opening_thread_waits_for_nothing_before_it() {
        let (now, mut arrivals) = (Instant::now(), Arrivals::default());
        let (_, rows) = (arrivals.arrived(now), arrivals.arrived(now));
        arrivals.ready(rows, "rows");
        assert_eq!(take(&mut arrivals, now, true), ["rows"]);
    }
}
