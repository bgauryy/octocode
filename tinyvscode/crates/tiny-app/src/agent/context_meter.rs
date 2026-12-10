//! The context gauge every chat shows (the Tiny Agent and ACP composers, the CLI chat header):
//! the last model request's whole prompt, cached part included, against the window a source
//! states, `48.2k / 200k`, or `48.2k used` when none does. Its tooltip breaks the turn's tokens
//! down: cached, cache write, uncached, output and the cache hit rate.
use std::fmt::Write as _;

use egui::{Response, Ui};
use tiny_ui::{design, theme};

/// Start an empty chat at zero for a known model. Live reports describe their own model.
pub(super) fn for_model(
    measured: Option<super::acp::turn::ContextMeter>,
    catalog_size: Option<u64>,
    empty: bool,
) -> Option<super::acp::turn::ContextMeter> {
    if measured.is_some() {
        return measured;
    }
    empty.then_some(super::acp::turn::ContextMeter {
        used: 0,
        size: Some(catalog_size?),
        turn: Breakdown::default(),
    })
}

/// The turn's tokens behind the gauge; `None` where the agent did not report one. `input` is
/// the whole prompt, so `cached + cache_write + uncached == input`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Breakdown {
    pub input: Option<u64>,
    pub cached: Option<u64>,
    pub cache_write: Option<u64>,
    pub output: Option<u64>,
}

impl Breakdown {
    /// The share of the prompt read from the cache, in whole percent.
    pub(crate) fn hit_rate(&self) -> Option<u64> {
        let input = self.input.filter(|n| *n > 0)?;
        u64::try_from(u128::from(self.cached?.min(input)) * 100 / u128::from(input)).ok()
    }

    /// The prompt neither read from nor written to the cache.
    pub(crate) fn uncached(&self) -> Option<u64> {
        let input = self.input?;
        input
            .checked_sub(self.cached?)?
            .checked_sub(self.cache_write?)
    }

    /// `14.5k cached · 21.6k cache write · 2 uncached · 4 out · 40% hit`, leaving out what was
    /// not reported.
    pub(crate) fn parts(&self) -> Vec<String> {
        let mut parts = Vec::new();
        let mut push = |value: Option<u64>, word: &str| {
            if let Some(value) = value {
                parts.push(format!("{} {word}", compact(value)));
            }
        };
        push(self.cached, "cached");
        push(self.cache_write.filter(|n| *n > 0), "cache write");
        push(self.uncached(), "uncached");
        push(self.output, "out");
        if let Some(rate) = self.hit_rate() {
            parts.push(format!("{rate}% hit"));
        }
        parts
    }
}

/// `48213` as `48.2k`, `200000` as `200k`, `1000000` as `1M`.
pub(crate) fn compact(count: u64) -> String {
    let (unit, suffix) = match count {
        0..1_000 => return count.to_string(),
        1_000..1_000_000 => (1_000, "k"),
        _ => (1_000_000, "M"),
    };
    if count / unit >= 100 {
        return format!("{}{suffix}", count / unit);
    }
    let step = unit / 10;
    let whole = count / step;
    let remainder = count % step;
    let tenths =
        whole + u64::from(remainder * 2 > step || (remainder * 2 == step && whole % 2 == 1));
    if tenths.is_multiple_of(10) || tenths >= 1_000 {
        format!("{}{suffix}", tenths / 10)
    } else {
        format!("{}.{}{suffix}", tenths / 10, tenths % 10)
    }
}

/// `150000` as `150,000`.
fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The share of the window in use, `0.0..=1.0`; `None` when the window is not known.
pub(crate) fn share(used: u64, size: Option<u64>) -> Option<f32> {
    let size = size.filter(|size| *size > 0)?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "a share for a meter: f64 holds token counts far past any window"
    )]
    let share = used as f64 / size as f64;
    #[expect(clippy::cast_possible_truncation, reason = "clamped to 0..=1 first")]
    let share = share.clamp(0.0, 1.0) as f32;
    Some(share)
}

/// `48.2k / 200k`, or `48.2k used` when the window is not known.
pub(crate) fn label(used: u64, size: Option<u64>) -> String {
    size.filter(|size| *size > 0).map_or_else(
        || format!("{} used", compact(used)),
        |size| format!("{} / {}", compact(used), compact(size)),
    )
}

/// The figures behind the gauge, one line each: the window, then the turn's tokens.
pub(crate) fn tooltip(used: u64, size: Option<u64>, turn: &Breakdown) -> String {
    let mut text = match (size.filter(|size| *size > 0), share(used, size)) {
        (Some(size), Some(share)) => format!(
            "Context · {} of {} tokens ({:.0}%)",
            grouped(used),
            grouped(size),
            share * 100.0
        ),
        _ => format!(
            "Context · {} tokens · the agent states no window size",
            grouped(used)
        ),
    };
    text.push_str("\nThe last request's prompt, cached part included");
    if let Some(input) = turn.input {
        let _ = write!(text, "\nThis turn · {} in", compact(input));
        for part in turn.parts() {
            text.push_str(" · ");
            text.push_str(&part);
        }
    }
    text
}

/// Paints the gauge: a capsule filled to the share (amber from [`design::METER_WARN`], red
/// from [`design::METER_ALARM`]) and its label, or the label alone when no window is known.
pub(crate) fn show(
    ui: &mut Ui,
    colors: &theme::Theme,
    (used, size): (u64, Option<u64>),
    available: f32,
    tooltip: &str,
) -> Response {
    let tones = (colors.weak_text, colors.modified, colors.removed);
    design::context_meter(
        ui,
        share(used, size),
        &label(used, size),
        available,
        tones,
        tooltip,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalog_window_gives_an_empty_chat_a_gauge_and_measured_limits_take_priority() {
        let empty = for_model(None, Some(200_000), true).unwrap();
        assert_eq!(label(empty.used, empty.size), "0 / 200k");
        assert_eq!(for_model(Some(empty), Some(4096), false), Some(empty));
        assert!(for_model(None, Some(200_000), false).is_none());
        assert!(for_model(None, None, true).is_none());
    }

    #[test]
    fn counts_read_as_the_person_would_say_them() {
        let cases = [
            (0, "0"),
            (999, "999"),
            (1_000, "1k"),
            (48_213, "48.2k"),
            (200_000, "200k"),
            (999_999, "999k"),
            (1_000_000, "1M"),
            (1_048_576, "1M"),
            (1_250_000, "1.2M"),
        ];
        for (count, shown) in cases {
            assert_eq!(compact(count), shown, "{count}");
        }
    }

    #[test]
    fn the_label_has_a_window_only_when_one_is_stated() {
        assert_eq!(label(48_213, Some(200_000)), "48.2k / 200k");
        assert_eq!(label(48_213, None), "48.2k used");
        assert_eq!(label(48_213, Some(0)), "48.2k used");
        assert_eq!(share(48_213, None), None);
        assert_eq!(share(9, Some(3)), Some(1.0));
        assert!((share(50_000, Some(200_000)).unwrap() - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn the_breakdown_parts_add_up_to_the_prompt_and_give_the_hit_rate() {
        // From a real Claude turn: 2 fresh, 14,527 read, 21,648 written.
        let turn = Breakdown {
            input: Some(36_177),
            cached: Some(14_527),
            cache_write: Some(21_648),
            output: Some(4),
        };
        assert_eq!(turn.hit_rate(), Some(40));
        assert_eq!(turn.uncached(), Some(2));
        assert_eq!(
            turn.parts(),
            [
                "14.5k cached",
                "21.6k cache write",
                "2 uncached",
                "4 out",
                "40% hit"
            ]
        );
        let unknown = Breakdown::default();
        assert!(unknown.parts().is_empty());
        assert_eq!(unknown.hit_rate(), None);
        let tip = tooltip(36_177, Some(1_000_000), &turn);
        assert!(
            tip.starts_with("Context · 36,177 of 1,000,000 tokens (4%)"),
            "{tip}"
        );
        assert!(tip.contains("This turn · 36.2k in · 14.5k cached"), "{tip}");
        assert!(tooltip(5, None, &unknown).contains("states no window size"));
    }

    /// Painted, a known window adds the capsule before the label; an unknown one shows the
    /// label alone, and both say the figures to assistive technology.
    #[test]
    fn the_gauge_paints_a_capsule_only_for_a_known_window() {
        let ctx = tiny_ui::typeface::test_context();
        let colors = theme::Theme::dark();
        let mut widths = Vec::new();
        for (size, budget) in [
            (Some(200_000), f32::INFINITY),
            (None, f32::INFINITY),
            (Some(200_000), 0.0),
        ] {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.horizontal(|ui| {
                    let tip = tooltip(48_213, size, &Breakdown::default());
                    widths.push(show(ui, &colors, (48_213, size), budget, &tip).rect.width());
                });
            })
            .drop_without_applying_deltas();
        }
        let ui_width = |label: &str| {
            let mut width = 0.0;
            ctx.run_ui(egui::RawInput::default(), |ui| {
                width =
                    design::label_galley(ui, label, design::SMALL, colors.weak_text, f32::INFINITY)
                        .size()
                        .x;
            })
            .drop_without_applying_deltas();
            width
        };
        assert!(
            widths[0] > ui_width("48.2k / 200k"),
            "capsule + gap + label"
        );
        assert!(
            (widths[2] - ui_width("48.2k / 200k")).abs() < 0.5,
            "the track fits under the full label when the activity needs the space"
        );
        assert!(
            (widths[1] - ui_width("48.2k used")).abs() < 0.5,
            "label alone"
        );
    }
}
