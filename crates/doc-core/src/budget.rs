use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::{DocError, Result};

/// A parse deadline that readers check as they go, so a slow or hostile
/// file stops itself instead of running on after the caller gave up.
#[derive(Clone, Debug)]
pub struct Budget {
    deadline: Instant,
    cancelled: Arc<AtomicBool>,
}

impl Budget {
    pub fn new(timeout: Duration) -> Self {
        Budget { deadline: Instant::now() + timeout, cancelled: Arc::new(AtomicBool::new(false)) }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Relaxed) || Instant::now() >= self.deadline {
            return Err(DocError::Timeout);
        }
        Ok(())
    }
}

/// Calls `Budget::check` only every `every` ticks, to keep hot loops cheap.
pub struct Ticker<'a> {
    budget: &'a Budget,
    every: u32,
    n: u32,
}

impl<'a> Ticker<'a> {
    pub fn new(budget: &'a Budget, every: u32) -> Self {
        // The first tick checks, so even short jobs respect an expired deadline.
        let every = every.max(1);
        Ticker { budget, every, n: every - 1 }
    }

    pub fn tick(&mut self) -> Result<()> {
        self.n += 1;
        if self.n >= self.every {
            self.n = 0;
            self.budget.check()?;
        }
        Ok(())
    }
}
