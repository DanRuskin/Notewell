//! When a step of the search across a folder (`folder_search.rs`) stops: its time budget, and
//! how often the loop over the tries for a match (`folder_search/scan.rs`) looks at the clock.
//!
//! A try can take tens of nanoseconds (the next short word that is not a whole one) or many
//! milliseconds (a regex reading a long line to its end). Reading the clock costs about as much
//! as a quick try, so it is read after every try only while tries are slow, and while they are
//! quick after twice as many as the last time, up to [`MOST_TRIES`].

use web_time::{Duration, Instant};

/// The most tries between two looks at the clock. When quick tries turn slow, this many slow
/// ones can pass before it is noticed.
const MOST_TRIES: u32 = 64;

/// The tries between two looks were quick when they took less than this together.
const QUICK: Duration = Duration::from_micros(200);

/// The time budget of one step.
pub(super) struct Pace {
    start: Instant,
    budget: Duration,
    /// The last look at the clock.
    last: Instant,
    /// The tries from that look to the next one, and how many of them are left.
    tries: u32,
    left: u32,
}

impl Pace {
    /// A step of `budget`, starting now.
    pub(super) fn new(budget: Duration) -> Pace {
        let now = Instant::now();
        Pace {
            start: now,
            budget,
            last: now,
            tries: 1,
            left: 1,
        }
    }

    /// Call after each try: the time, when it is time to look at it.
    pub(super) fn look(&mut self) -> Option<Instant> {
        self.left -= 1;
        if self.left > 0 {
            return None;
        }
        let now = Instant::now();
        self.tries = if now.duration_since(self.last) < QUICK {
            (self.tries * 2).min(MOST_TRIES)
        } else {
            1
        };
        self.left = self.tries;
        self.last = now;
        Some(now)
    }

    /// Whether the budget is used up at `now`.
    pub(super) fn is_over(&self, now: Instant) -> bool {
        now.duration_since(self.start) >= self.budget
    }
}
