use std::time::{Duration, SystemTime};

const SLEEP_RECHECK: Duration = Duration::from_secs(60);

pub(crate) fn wait_slice(deadline: SystemTime, now: SystemTime) -> Duration {
    deadline
        .duration_since(now)
        .unwrap_or_default()
        .min(SLEEP_RECHECK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_are_bounded_and_wall_clock_jumps_can_pass_the_deadline() {
        let start = SystemTime::UNIX_EPOCH;
        let deadline = start + Duration::from_hours(12);
        assert_eq!(wait_slice(deadline, start), Duration::from_secs(60));
        assert_eq!(
            wait_slice(deadline, deadline - Duration::from_secs(1)),
            Duration::from_secs(1)
        );
        assert_eq!(
            wait_slice(deadline, start + Duration::from_hours(13)),
            Duration::ZERO
        );
    }
}
