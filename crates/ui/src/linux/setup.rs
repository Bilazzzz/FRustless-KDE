//! Remember the previous monitor assignments for rollback after a failed start.
use frame_scene::MonitorWallpaperAssignment;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
const ROLLBACK_WINDOW: Duration = Duration::from_secs(30);

type Assignments = BTreeMap<String, MonitorWallpaperAssignment>;

/// Remembers the assignments from before the latest change.
#[derive(Debug, Default)]
pub(crate) struct AssignmentHistory {
    current: Assignments,
    previous: Assignments,
    changed_at: Option<Instant>,
}

impl AssignmentHistory {
    pub(crate) fn new(current: Assignments) -> Self {
        Self {
            current,
            ..Self::default()
        }
    }

    /// Records `now` if it differs from what was last seen.
    pub(crate) fn observe(&mut self, now: &Assignments) {
        if *now != self.current {
            self.previous = std::mem::replace(&mut self.current, now.clone());
            self.changed_at = Some(Instant::now());
        }
    }

    /// Returns `true` shortly after a change, when a failure is that change's.
    pub(crate) fn recently_changed(&self) -> bool {
        self.changed_at
            .is_some_and(|at| at.elapsed() < ROLLBACK_WINDOW)
    }

    /// The assignments to restore after a failed change.
    pub(crate) fn roll_back(&mut self) -> Assignments {
        self.changed_at = None;
        self.current = self.previous.clone();
        self.current.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_failed_change_rolls_back_once() {
        let of = |name: &str| {
            Assignments::from([(
                "default".to_string(),
                MonitorWallpaperAssignment {
                    wallpaper_path: PathBuf::from(name),
                    ..Default::default()
                },
            )])
        };
        let mut history = AssignmentHistory::new(of("a"));
        history.observe(&of("a"));
        assert!(!history.recently_changed());
        history.observe(&of("b"));
        assert!(history.recently_changed());
        assert_eq!(history.roll_back(), of("a"));
        assert!(!history.recently_changed());
        history.observe(&of("a"));
        assert!(!history.recently_changed());
    }
}
