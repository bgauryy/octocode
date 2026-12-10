//! The quiet line under a turn: how long it ran, its tokens, its model requests and the
//! subagents at work (`42s · 16k in · 2.1k out · 12k cached · 5 req · 2 agents`).
//! The usage line stays quiet while the transcript or composer shows the live phase.
use egui::Ui;
use tiny_core::agent::acp::LiveUsage;
use tiny_ui::{design, icons, theme::Theme};

/// A token count in a few figures: `820`, `4.1k`, `18k`, `190k`, `1.2M`.
pub(in crate::agent) fn tokens(count: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a count shown to one decimal; f64 is exact far past any turn"
    )]
    let value = count as f64;
    if count < 1000 {
        count.to_string()
    } else if count < 10_000 {
        format!("{:.1}k", value / 1000.0)
    } else if count < 1_000_000 {
        format!("{:.0}k", value / 1000.0)
    } else {
        format!("{:.1}M", value / 1_000_000.0)
    }
}

/// The figures of a turn in the order of their weight: its time, then tokens in (which
/// include the cache reads, so the cached share is shown beside them, never added), out,
/// cached, its requests and the agents that helped. A narrow line drops from the end.
fn parts(live: &LiveUsage) -> Vec<(String, &'static str)> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "milliseconds of a turn, far below f64's exact range"
    )]
    let seconds = live.elapsed_ms as f64 / 1000.0;
    let mut parts = vec![(super::clock::label(seconds), "")];
    for (count, label) in [
        (live.input_tokens, "in"),
        (live.output_tokens, "out"),
        (live.cache_read_tokens, "cached"),
    ] {
        if let Some(count) = count.filter(|&n| n > 0) {
            parts.push((tokens(count), label));
        }
    }
    if live.model_requests > 0 {
        parts.push((live.model_requests.to_string(), "req"));
    }
    if live.active_subagents > 0 {
        let label = if live.active_subagents == 1 {
            "agent"
        } else {
            "agents"
        };
        parts.push((live.active_subagents.to_string(), label));
    }
    parts
}

/// How many of `parts` fit on one line `width` wide, given the width of each with its
/// separator: the line never wraps in the middle of a figure.
fn fitting(widths: &[f32], width: f32) -> usize {
    let mut used = 0.0;
    widths
        .iter()
        .take_while(|w| {
            used += **w;
            used <= width
        })
        .count()
        .max(1)
}

/// What the chat knows about its turn beyond the transcript, taken once a frame: the live
/// totals and the retry the agent is waiting out.
pub(in crate::agent) struct Extras {
    live: Option<LiveUsage>,
    retry: Option<crate::agent::acp::turn::Retry>,
}

impl Extras {
    pub(in crate::agent) fn of(turn: &crate::agent::acp::turn::TurnState) -> Self {
        Self {
            live: turn.live().cloned(),
            retry: turn.retry().cloned(),
        }
    }
}

/// Draws, under the transcript, the retry banner while the agent waits to try again, and the
/// usage line for the current or last turn. Returns whether **Retry now** was clicked.
pub(in crate::agent) fn show(ui: &mut Ui, extras: &Extras, theme: &Theme) -> bool {
    let mut retry_now = false;
    if let Some(retry) = &extras.retry {
        let left = retry.remaining(std::time::Instant::now());
        let title = format!("Retrying in {}s", left.as_secs() + 1);
        let reason = retry.reason.replace('_', " ");
        let detail = format!(
            "Attempt {} of {} · {reason}",
            retry.attempt, retry.max_attempts
        );
        let tone = (icons::SYNC, theme.modified);
        let action = design::banner(ui, tone, &title, &detail, Some("Retry now"));
        if let Some(action) = &action {
            super::publish_button(ui.ctx(), "Retry now", action.rect);
        }
        retry_now = action.is_some_and(|r| r.clicked());
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
        ui.add_space(design::UNIT);
    }
    let Some(live) = &extras.live else {
        return retry_now;
    };
    let parts = parts(live);
    ui.horizontal(|ui| {
        let ink = ui.visuals().weak_text_color();
        let widths: Vec<f32> = parts
            .iter()
            .map(|(value, label)| {
                let text = format!(" · {value} {label}");
                design::label_galley(ui, &text, design::SMALL, ink, f32::INFINITY)
                    .size()
                    .x
            })
            .collect();
        let shown = fitting(&widths, ui.available_width());
        let borrowed: Vec<(&str, &str)> = parts[..shown]
            .iter()
            .map(|(value, label)| (value.as_str(), *label))
            .collect();
        design::meta_line(ui, &borrowed);
    });
    retry_now
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_read_in_a_few_figures() {
        assert_eq!(tokens(820), "820");
        assert_eq!(tokens(4_120), "4.1k");
        assert_eq!(tokens(16_000), "16k");
        assert_eq!(tokens(190_419), "190k");
        assert_eq!(tokens(1_250_000), "1.2M");
    }

    #[test]
    fn the_line_names_only_what_the_turn_reported() {
        let live = LiveUsage {
            elapsed_ms: 12_400,
            model_requests: 5,
            input_tokens: Some(4_100),
            output_tokens: Some(820),
            cache_read_tokens: Some(0),
            ..LiveUsage::default()
        };
        let labels: Vec<_> = parts(&live).into_iter().map(|(_, label)| label).collect();
        assert_eq!(labels, ["", "in", "out", "req"]);
        assert_eq!(fitting(&[10.0, 10.0, 10.0], 25.0), 2);
        assert_eq!(fitting(&[40.0, 10.0], 25.0), 1, "the time always shows");
    }
}
