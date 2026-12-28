use super::*;
use std::time::Duration;

struct Until(Instant);
impl CancellationCheck for Until {
    fn check(&self) -> Result<(), String> {
        Ok(())
    }
    fn deadline(&self) -> Option<Instant> {
        Some(self.0)
    }
}

/// A resumable build extracts for half of what its call has left; one
/// that cannot resume, or has no deadline, until the call stops.
#[test]
fn extraction_takes_half_of_a_resumable_calls_budget() {
    let budget = Duration::from_secs(600);
    let request = Until(Instant::now() + budget);
    let turn = ExtractionTurn::new(&request, true);
    let ends = turn.deadline().expect("a share");
    let share = ends.saturating_duration_since(Instant::now());
    assert!(
        share <= budget / 2 && share + Duration::from_secs(60) > budget / 2,
        "{share:?}"
    );
    assert!(turn.check().is_ok() && !turn.ended());
    assert_eq!(
        ExtractionTurn::new(&request, false).deadline(),
        Some(request.0)
    );
    let never = octocode_runtime_base::execution::cancel::NeverCancel;
    assert_eq!(ExtractionTurn::new(&never, true).deadline(), None);
    let spent = Until(Instant::now());
    let turn = ExtractionTurn::new(&spent, true);
    assert!(turn.check().is_err() && turn.ended());
}

/// When `cancel::halfway` is `None`, `ExtractionTurn` still forwards the
/// cancellation signal and reports cancellation cleanly (never as a pause).
#[test]
fn extraction_turn_forwards_cancellation_signal_without_deadline() {
    struct Signalled(octocode_io::cancellation::Cancellation);
    impl CancellationCheck for Signalled {
        fn check(&self) -> Result<(), String> {
            if self.0.is_cancelled() {
                Err("cancelled".into())
            } else {
                Ok(())
            }
        }
        fn signal(&self) -> Option<&octocode_io::cancellation::Cancellation> {
            Some(&self.0)
        }
    }
    let token = octocode_io::cancellation::Cancellation::new();
    let request = Signalled(token.clone());
    let turn = ExtractionTurn::new(&request, true);
    assert_eq!(turn.deadline(), None);
    assert!(turn.signal().is_some());
    assert!(turn.check().is_ok() && !turn.ended());
    token.cancel();
    assert!(turn.check().is_err());
    assert!(
        !turn.ended(),
        "an explicit cancellation must never be reported as a resumable pause"
    );
}
