//! How long a transcript row has run: the time it was first seen live and the time it
//! stopped, kept in the view's memory (the events carry no times). A row never seen live (a
//! reopened session) has no duration.
use egui::{Id, Ui};

#[derive(Clone, Copy)]
struct Span {
    start: f64,
    end: Option<f64>,
}

/// The seconds the row under `id` has run so far (while `live`) or ran for.
pub(super) fn seconds(ui: &Ui, id: Id, live: bool) -> Option<f64> {
    let now = ui.input(|input| input.time);
    let key = id.with("clock");
    let mut span = ui.data(|d| d.get_temp::<Span>(key));
    match (&mut span, live) {
        (None, true) => {
            span = Some(Span {
                start: now,
                end: None,
            });
        }
        (Some(s), false) if s.end.is_none() => s.end = Some(now),
        (Some(s), true) => s.end = None,
        _ => {}
    }
    if let Some(s) = span {
        ui.data_mut(|d| d.insert_temp(key, s));
    }
    span.map(|s| s.end.unwrap_or(now) - s.start)
}

/// Whole seconds, at least one.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a turn's seconds are positive and far below u64::MAX"
)]
pub(super) fn whole(seconds: f64) -> u64 {
    seconds.max(1.0).round() as u64
}

/// `12s`, or `2m 05s` from a minute on.
pub(super) fn label(seconds: f64) -> String {
    let secs = whole(seconds);
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {:02}s", secs / 60, secs % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::label;

    #[test]
    fn durations_read_in_seconds_then_minutes() {
        assert_eq!(label(0.2), "1s");
        assert_eq!(label(12.4), "12s");
        assert_eq!(label(125.0), "2m 05s");
    }
}
