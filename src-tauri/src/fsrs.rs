//! Thin wrapper over the `rs-fsrs` scheduler (PRD §9.3 — adopt an existing FSRS
//! implementation; do not reinvent scheduling). Translates between stored card
//! rows and `rs_fsrs::Card`, applies a grade, and previews the four intervals.

use crate::error::{Error, Result};
use chrono::{DateTime, Utc};
use rs_fsrs::{Card as FsrsCard, Parameters, Rating, State, FSRS};

#[derive(Clone)]
pub struct FsrsEngine {
    fsrs: FSRS,
}

/// The FSRS-relevant columns of a `card` row.
pub struct StoredCard {
    pub due: DateTime<Utc>,
    pub stability: f64,
    pub difficulty: f64,
    pub elapsed_days: i64,
    pub scheduled_days: i64,
    pub reps: i64,
    pub lapses: i64,
    pub state: i64,
    pub last_review: Option<DateTime<Utc>>,
}

/// Result of grading: the new card state plus the review-log row to persist.
pub struct Scheduled {
    pub due: DateTime<Utc>,
    pub stability: f64,
    pub difficulty: f64,
    pub elapsed_days: i64,
    pub scheduled_days: i64,
    pub reps: i64,
    pub lapses: i64,
    pub state: i64,
    // review_log fields (state/intervals as they were *before* this review)
    pub log_state: i64,
    pub log_elapsed_days: i64,
    pub log_scheduled_days: i64,
}

pub struct Preview {
    pub rating: i64,
    pub interval_days: i64,
    pub due: DateTime<Utc>,
}

impl FsrsEngine {
    pub fn new(request_retention: f64, maximum_interval: i32) -> Self {
        let mut p = Parameters::default();
        p.request_retention = request_retention;
        p.maximum_interval = maximum_interval;
        Self {
            fsrs: FSRS::new(p),
        }
    }

    fn to_fsrs(c: &StoredCard, now: DateTime<Utc>) -> FsrsCard {
        FsrsCard {
            due: c.due,
            stability: c.stability,
            difficulty: c.difficulty,
            elapsed_days: c.elapsed_days,
            scheduled_days: c.scheduled_days,
            reps: c.reps as i32,
            lapses: c.lapses as i32,
            state: state_from_i64(c.state),
            last_review: c.last_review.unwrap_or(now),
        }
    }

    /// Apply a 1..=4 grade and return the new schedule + the log row.
    pub fn schedule(&self, c: &StoredCard, rating: i64, now: DateTime<Utc>) -> Result<Scheduled> {
        let r = rating_from_i64(rating)
            .ok_or_else(|| Error::Invalid(format!("rating must be 1..=4, got {rating}")))?;
        let info = self.fsrs.next(Self::to_fsrs(c, now), now, r);
        let nc = info.card;
        let log = info.review_log;
        Ok(Scheduled {
            due: nc.due,
            stability: nc.stability,
            difficulty: nc.difficulty,
            elapsed_days: nc.elapsed_days,
            scheduled_days: nc.scheduled_days,
            reps: nc.reps as i64,
            lapses: nc.lapses as i64,
            state: state_to_i64(nc.state),
            log_state: state_to_i64(log.state),
            log_elapsed_days: log.elapsed_days,
            log_scheduled_days: log.scheduled_days,
        })
    }

    /// Preview the interval each grade would produce (for the four buttons).
    pub fn preview(&self, c: &StoredCard, now: DateTime<Utc>) -> Vec<Preview> {
        let log = self.fsrs.repeat(Self::to_fsrs(c, now), now);
        let mut out = Vec::with_capacity(4);
        for rating in [Rating::Again, Rating::Hard, Rating::Good, Rating::Easy] {
            if let Some(info) = log.get(&rating) {
                out.push(Preview {
                    rating: rating as i64,
                    interval_days: info.card.scheduled_days,
                    due: info.card.due,
                });
            }
        }
        out
    }
}

pub fn state_from_i64(s: i64) -> State {
    match s {
        1 => State::Learning,
        2 => State::Review,
        3 => State::Relearning,
        _ => State::New,
    }
}

pub fn state_to_i64(s: State) -> i64 {
    s as i64
}

pub fn rating_from_i64(r: i64) -> Option<Rating> {
    match r {
        1 => Some(Rating::Again),
        2 => Some(Rating::Hard),
        3 => Some(Rating::Good),
        4 => Some(Rating::Easy),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn new_stored() -> StoredCard {
        StoredCard {
            due: Utc::now(),
            stability: 0.0,
            difficulty: 0.0,
            elapsed_days: 0,
            scheduled_days: 0,
            reps: 0,
            lapses: 0,
            state: 0,
            last_review: None,
        }
    }

    #[test]
    fn rating_and_state_mapping() {
        assert!(matches!(rating_from_i64(1), Some(Rating::Again)));
        assert!(matches!(rating_from_i64(4), Some(Rating::Easy)));
        assert!(rating_from_i64(0).is_none());
        assert!(rating_from_i64(5).is_none());
        assert_eq!(state_to_i64(State::New), 0);
        assert_eq!(state_to_i64(State::Review), 2);
        assert_eq!(state_from_i64(3) as i64, 3);
    }

    #[test]
    fn grading_a_new_card_advances_state_and_schedules_future() {
        let engine = FsrsEngine::new(0.9, 36500);
        let now = Utc::now();
        let sched = engine.schedule(&new_stored(), 3, now).unwrap();
        assert_eq!(sched.reps, 1);
        assert_ne!(
            sched.state, 0,
            "card should leave the New state after grading"
        );
        assert!(sched.due >= now, "next due must not be in the past");
    }

    #[test]
    fn preview_returns_four_intervals_in_order() {
        let engine = FsrsEngine::new(0.9, 36500);
        let previews = engine.preview(&new_stored(), Utc::now());
        let ratings: Vec<i64> = previews.iter().map(|p| p.rating).collect();
        assert_eq!(ratings, vec![1, 2, 3, 4]);
    }

    #[test]
    fn rejects_invalid_rating() {
        let engine = FsrsEngine::new(0.9, 36500);
        assert!(engine.schedule(&new_stored(), 9, Utc::now()).is_err());
    }
}
