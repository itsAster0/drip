//! Minimizes a failing simulation `Schedule` to the smallest sequence of steps and disturbances
//! that still triggers the same fault.

use super::run::{Plan, run_one};
use super::trace::{CallOutcome, Fault, Injected, Schedule};

/// Maximum replay attempts spent shrinking one unique fault.
const BUDGET: usize = 200;

/// Shrinks `fault` while preserving its `(kind, spot, title)` deduplication key.
pub fn shrink(plan: &Plan, mut fault: Fault) -> Fault {
    let target = fault.dedup_key();
    let test_index = fault.test_index;
    let seed = fault.seed;
    let mut left = BUDGET;

    let try_schedule = |left: &mut usize, candidate: &Schedule, best: &mut Fault| -> bool {
        if *left == 0 {
            return false;
        }
        *left -= 1;
        let res = run_one(plan, test_index, seed, Some(candidate));
        if let Some(found) = res.fault
            && found.dedup_key() == target
        {
            let ways = best.other_ways;
            *best = found;
            best.schedule = candidate.clone();
            best.other_ways = ways;
            return true;
        }
        false
    };

    // 1. Drop chunks of injected actions (delta debugging), then single actions.
    let mut chunk = (fault.schedule.actions.len() / 2).max(1);
    while !fault.schedule.actions.is_empty() && left > 0 {
        let mut improved = false;
        let mut i = 0;
        while i < fault.schedule.actions.len() && left > 0 {
            let end = (i + chunk).min(fault.schedule.actions.len());
            let mut candidate = fault.schedule.clone();
            candidate.actions.drain(i..end);
            if try_schedule(&mut left, &candidate, &mut fault) {
                improved = true;
            } else {
                i = end;
            }
        }
        if !improved {
            if chunk == 1 {
                break;
            }
            chunk = (chunk / 2).max(1);
        }
    }

    // 2. Simplify each effect call: remove injected failure, then shrink delay.
    for i in 0..fault.schedule.calls.len() {
        if left == 0 {
            break;
        }
        let outcome = fault.schedule.calls[i].outcome.clone();
        match outcome {
            CallOutcome::FailAfter { case, name } => {
                // First try Answer; if needed, try FailBefore.
                let mut cand = fault.schedule.clone();
                cand.calls[i].outcome = CallOutcome::Answer;
                if !try_schedule(&mut left, &cand, &mut fault) {
                    cand.calls[i].outcome = CallOutcome::FailBefore { case, name };
                    try_schedule(&mut left, &cand, &mut fault);
                }
            }
            CallOutcome::FailBefore { .. } => {
                let mut cand = fault.schedule.clone();
                cand.calls[i].outcome = CallOutcome::Answer;
                try_schedule(&mut left, &cand, &mut fault);
            }
            CallOutcome::Answer => {}
        }
        let delay = fault.schedule.calls[i].delay_ms;
        if delay > 0 && left > 0 {
            let mut cand = fault.schedule.clone();
            cand.calls[i].delay_ms = 0;
            if !try_schedule(&mut left, &cand, &mut fault) && delay > 100 && left > 0 {
                cand.calls[i].delay_ms = 100;
                try_schedule(&mut left, &cand, &mut fault);
            }
        }
    }

    // 3. Simplify remaining injected actions (e.g. drop `lose_unsynced`/`clear_cache`, shrink `Away` and `ClockJump`).
    for i in 0..fault.schedule.actions.len() {
        if left == 0 {
            break;
        }
        if let Injected::Kill {
            clear_cache,
            lose_unsynced,
        } = fault.schedule.actions[i].1
        {
            if lose_unsynced && left > 0 {
                let mut cand = fault.schedule.clone();
                cand.actions[i].1 = Injected::Kill {
                    clear_cache,
                    lose_unsynced: false,
                };
                try_schedule(&mut left, &cand, &mut fault);
            }
            if let Injected::Kill {
                clear_cache: true,
                lose_unsynced,
            } = fault.schedule.actions[i].1
                && left > 0
            {
                let mut cand = fault.schedule.clone();
                cand.actions[i].1 = Injected::Kill {
                    clear_cache: false,
                    lose_unsynced,
                };
                try_schedule(&mut left, &cand, &mut fault);
            }
            continue;
        }
        let simplified = match fault.schedule.actions[i].1 {
            Injected::Away {
                wait_ms,
                online,
                renderer,
            } if wait_ms > 0 || online || renderer => Some(Injected::Away {
                wait_ms: 0,
                online: false,
                renderer: false,
            }),
            Injected::ClockJump { delta_ms } if delta_ms.abs() > 60_000 => {
                Some(Injected::ClockJump {
                    delta_ms: if delta_ms > 0 { 60_000 } else { -60_000 },
                })
            }
            _ => None,
        };
        if let Some(next) = simplified {
            let mut cand = fault.schedule.clone();
            cand.actions[i].1 = next;
            try_schedule(&mut left, &cand, &mut fault);
        }
    }

    fault
}
