use std::time::Instant;

pub struct Bucket {
    tokens: f64,
    at: Instant,
    burst: f64,
    per_second: f64,
}

impl Bucket {
    pub fn new(burst: f64, per_second: f64) -> Self {
        Bucket {
            tokens: burst,
            at: Instant::now(),
            burst,
            per_second,
        }
    }

    pub fn take(&mut self, now: Instant) -> bool {
        self.take_many(now, 1)
    }

    pub fn take_many(&mut self, now: Instant, cost: usize) -> bool {
        self.tokens =
            (self.tokens + now.saturating_duration_since(self.at).as_secs_f64() * self.per_second).min(self.burst);
        self.at = self.at.max(now);
        if self.tokens >= cost as f64 {
            self.tokens -= cost as f64;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn limits_bursts_and_refills() {
        let mut b = Bucket::new(50.0, 5.0);
        let now = b.at;
        assert_eq!((0..100).filter(|_| b.take(now)).count(), 50);
        assert!(b.take(now + Duration::from_secs(1)));
    }
}
