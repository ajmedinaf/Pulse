use std::ops::Range;

pub struct ClosedLoop {
    next: Range<usize>,
    capacity: usize,
}

impl ClosedLoop {
    pub fn new(requests: usize, capacity: usize) -> Self {
        Self {
            next: 0..requests,
            capacity,
        }
    }
    pub fn claim(&mut self, running: usize) -> Option<usize> {
        if running < self.capacity {
            self.next.next()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capacity_does_not_consume_a_slot() {
        let mut schedule = ClosedLoop::new(2, 1);
        assert_eq!(schedule.claim(0), Some(0));
        assert_eq!(schedule.claim(1), None);
        assert_eq!(schedule.claim(0), Some(1));
        assert_eq!(schedule.claim(0), None);
    }
}
