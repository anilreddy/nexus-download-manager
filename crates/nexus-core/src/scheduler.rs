use thiserror::Error;

/// Tracks scheduler capacity only. Starting actual work remains an engine's
/// responsibility and is deliberately not implemented in Phase 1.
#[derive(Debug)]
pub struct Scheduler {
    max_concurrent: usize,
    active: usize,
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum SchedulerError {
    #[error("maximum concurrent downloads must be greater than zero")]
    ZeroCapacity,
    #[error("scheduler has no available slot")]
    AtCapacity,
    #[error("no active download to finish")]
    NotActive,
}

impl Scheduler {
    pub fn new(max_concurrent: usize) -> Result<Self, SchedulerError> {
        if max_concurrent == 0 {
            return Err(SchedulerError::ZeroCapacity);
        }
        Ok(Self {
            max_concurrent,
            active: 0,
        })
    }

    pub const fn can_start(&self) -> bool {
        self.active < self.max_concurrent
    }

    pub fn start(&mut self) -> Result<(), SchedulerError> {
        if !self.can_start() {
            return Err(SchedulerError::AtCapacity);
        }
        self.active += 1;
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), SchedulerError> {
        if self.active == 0 {
            return Err(SchedulerError::NotActive);
        }
        self.active -= 1;
        Ok(())
    }

    pub const fn active(&self) -> usize {
        self.active
    }

    pub const fn max_concurrent(&self) -> usize {
        self.max_concurrent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduler_enforces_capacity() {
        let mut scheduler = Scheduler::new(1).unwrap();
        scheduler.start().unwrap();
        assert_eq!(scheduler.start(), Err(SchedulerError::AtCapacity));
        scheduler.finish().unwrap();
        assert!(scheduler.can_start());
        assert_eq!(scheduler.finish(), Err(SchedulerError::NotActive));
        assert!(matches!(
            Scheduler::new(0),
            Err(SchedulerError::ZeroCapacity)
        ));
    }
}
