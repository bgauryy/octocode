//! A swarm call's subagents as a small tree inside its card: a live summary (`2 running ·
//! 1 done · 42s · 18k tok`) over a bar stacked by the workers' states, then one row per
//! worker: a dot in the worker's own color, its role, a mode tag, its model and last action,
//! its rounds, calls, time and tokens in figures of one width, and how it ended. A row opens
//! on its brief and its latest calls. A figure a worker did not report reads "—", never 0.
//! A running worker's time is ticked here from its last report, once a second.
use egui::{Align, Color32, Layout, Rect, Sense, Ui, vec2};
use tiny_core::agent::acp::SwarmWorker;
use tiny_ui::{design, icons, theme::mix};

mod drill;

/// The colors of the card: the agent's, the three outcomes, and the quiet one.
#[derive(Clone, Copy)]
pub(in super::super) struct Tones {
    pub ai: Color32,
    pub done: Color32,
    pub warn: Color32,
    pub error: Color32,
    pub muted: Color32,
}

impl Tones {
    /// The tone of a state, for the bar and the end mark.
    fn of(self, status: &str) -> Color32 {
        match status {
            "running" => self.ai,
            "completed" => self.done,
            "incomplete" => self.warn,
            "failed" => self.error,
            _ => self.muted,
        }
    }

    /// The worker's own color, by its place in the swarm: the same worker keeps it.
    fn identity(self, at: usize, link: Color32) -> Color32 {
        let colors = [
            self.ai,
            link,
            self.done,
            self.warn,
            mix(self.ai, self.error, 0.5),
            mix(link, self.done, 0.5),
        ];
        colors[at % colors.len()]
    }
}

/// The height of the stacked state bar, the side of a dot, a figure column's width.
const BAR: f32 = 3.0;
const DOT: f32 = 6.0;
/// The widths of the figure columns, right-aligned: calls, time, tokens; each holds its
/// widest figure (`24 calls`, `2m 05s`, `190k`) with a gap before it. Rounds are in the
/// row's tooltip.
const FIGURES: [f32; 3] = [
    15.0 * design::UNIT,
    12.0 * design::UNIT,
    10.0 * design::UNIT,
];
/// Below this many characters of room, the last action leaves the row (it stays in the
/// tooltip): two letters and an ellipsis say nothing.
const ACTION_CHARS: f32 = 8.0;
/// The states in the order the summary names them and the bar stacks them, with the word
/// the summary uses.
const STATES: [(&str, &str); 6] = [
    ("running", "running"),
    ("queued", "waiting"),
    ("completed", "done"),
    ("incomplete", "incomplete"),
    ("failed", "failed"),
    ("stopped", "stopped"),
];

/// Where a state stands in [`STATES`]; an unknown one goes last.
fn state_rank(status: &str) -> usize {
    STATES
        .iter()
        .position(|(state, _)| *state == status)
        .unwrap_or(STATES.len())
}

/// A figure or a dash when the worker reported none.
fn figure(value: Option<String>) -> String {
    value.unwrap_or_else(|| "—".to_owned())
}

fn tokens_of(worker: &SwarmWorker) -> Option<u64> {
    match (worker.input_tokens, worker.output_tokens) {
        (None, None) => None,
        (input, output) => Some(input.unwrap_or(0) + output.unwrap_or(0)),
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "milliseconds of a worker, far below f64's exact range"
)]
fn seconds(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

/// A running worker's milliseconds now: its last report plus the time since that report came,
/// kept under `id`. A finished worker's time is the one it reported.
fn live_ms(ui: &Ui, id: egui::Id, worker: &SwarmWorker) -> u64 {
    if worker.status != "running" {
        return worker.elapsed_ms;
    }
    let now = ui.input(|input| input.time);
    let key = id.with(("worker-clock", &worker.id));
    let seen = ui.data(|d| d.get_temp::<(u64, f64)>(key));
    let since = match seen {
        Some((ms, at)) if ms == worker.elapsed_ms => at,
        _ => {
            ui.data_mut(|d| d.insert_temp(key, (worker.elapsed_ms, now)));
            now
        }
    };
    // One frame a second keeps the clock moving; nothing else here needs more.
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(1));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "seconds since a report, positive and small"
    )]
    let extra = ((now - since).max(0.0) * 1000.0) as u64;
    worker.elapsed_ms + extra
}

/// The live summary: how many run and how many are done, the longest time, all tokens.
fn summary(workers: &[SwarmWorker], longest_ms: u64) -> String {
    let count = |status: &str| workers.iter().filter(|w| w.status == status).count();
    let mut parts = Vec::new();
    for (status, label) in STATES {
        let n = count(status);
        if n > 0 {
            parts.push(format!("{n} {label}"));
        }
    }
    if longest_ms > 0 {
        parts.push(super::super::clock::label(seconds(longest_ms)));
    }
    let reported: Vec<u64> = workers.iter().filter_map(tokens_of).collect();
    if !reported.is_empty() {
        let total = reported.iter().sum();
        parts.push(format!("{} tok", super::super::footer::tokens(total)));
    }
    parts.join(" · ")
}

pub(in super::super) fn show(
    ui: &mut Ui,
    (id, tool_call): (egui::Id, &str),
    workers: &[SwarmWorker],
    tones: Tones,
) {
    let can_stop = super::super::stop_allowed(ui.ctx());
    if workers.is_empty() {
        return;
    }
    let times: Vec<u64> = workers.iter().map(|w| live_ms(ui, id, w)).collect();
    let longest = times.iter().copied().max().unwrap_or(0);
    ui.label(
        egui::RichText::new(summary(workers, longest))
            .small()
            .color(tones.muted),
    );
    state_bar(ui, workers, tones);
    ui.add_space(design::UNIT);
    let link = ui.visuals().hyperlink_color;
    let second = ui.input(|input| input.time).floor();
    for (at, (worker, ms)) in workers.iter().zip(times).enumerate() {
        let open_key = id.with(("worker-open", &worker.id));
        let open = ui.data(|d| d.get_temp::<bool>(open_key)).unwrap_or(false);
        let color = tones.identity(at, link);
        // A running worker's dot breathes once a second: no frame is drawn for it alone.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole seconds, parity only"
        )]
        let lit = worker.status != "running" || (second as i64) % 2 == 0;
        let dot = if lit {
            color
        } else {
            mix(color, ui.visuals().panel_fill, 0.55)
        };
        let worker_row = row(ui, worker, (dot, tones), ms);
        // Under the pointer, a running worker offers to stop it alone, where its end mark
        // will stand; the row settles to "stopped" when the agent has done it.
        let mut stopped = false;
        if can_stop && worker.status == "running" && ui.rect_contains_pointer(worker_row.rect) {
            let place = Rect::from_center_size(
                egui::pos2(
                    worker_row.rect.right() - design::ICON / 2.0,
                    worker_row.rect.center().y,
                ),
                vec2(design::ICON_BUTTON, design::ICON_BUTTON),
            );
            let stop = ui.put(
                place,
                design::IconButton::new(icons::CLOSE, "Stop this worker"),
            );
            crate::shell::smoke::publish_button(
                ui.ctx(),
                &format!("swarm-stop:{}", worker.id),
                stop.rect,
            );
            if stop.clicked() {
                super::super::request_stop(ui.ctx(), tool_call, &worker.id);
                stopped = true;
            }
        }
        if worker_row.clicked() && !stopped {
            ui.data_mut(|d| d.insert_temp(open_key, !open));
        }
        if open {
            ui.indent(("worker-detail", &worker.id), |ui| {
                drill::show(ui, worker, tones);
            });
        }
    }
}

/// A bar across the card, one segment per worker in its state's tone.
fn state_bar(ui: &mut Ui, workers: &[SwarmWorker], tones: Tones) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let width = rect.width() / design::points(workers.len());
    // Stacked in the summary's order, so the words above read the bar left to right.
    let mut stacked: Vec<&SwarmWorker> = workers.iter().collect();
    stacked.sort_by_key(|worker| state_rank(&worker.status));
    for (at, worker) in stacked.into_iter().enumerate() {
        let left = rect.left() + width * design::points(at);
        // A point of panel between segments parts them.
        let size = vec2((width - 1.0).max(1.0), BAR);
        let segment = Rect::from_min_size(egui::pos2(left, rect.top()), size);
        ui.painter()
            .rect_filled(segment, 1.0, tones.of(&worker.status));
    }
}

/// How a finished worker ended, as a glyph in its tone; none while it runs.
fn end_mark(status: &str) -> Option<&'static str> {
    match status {
        "completed" => Some(icons::CHECK),
        "incomplete" => Some(icons::WARNING),
        "failed" => Some(icons::ERROR),
        "stopped" => Some(icons::DISCARD),
        _ => None,
    }
}

fn row(
    ui: &mut Ui,
    worker: &SwarmWorker,
    (dot, tones): (Color32, Tones),
    ms: u64,
) -> egui::Response {
    let height = design::ROW;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    crate::shell::smoke::publish_button(ui.ctx(), &format!("swarm-worker:{}", worker.id), rect);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, design::RADIUS, design::hover_fill(ui));
    }
    let (ink, muted) = (ui.visuals().text_color(), tones.muted);
    ui.painter().circle_filled(
        egui::pos2(rect.left() + DOT, rect.center().y),
        DOT / 2.0,
        dot,
    );
    let started = worker.status != "queued";
    let figures = [
        format!("{} calls", worker.tool_calls),
        figure(started.then(|| super::super::clock::label(seconds(ms)))),
        figure(tokens_of(worker).map(super::super::footer::tokens)),
    ];
    let figures_width = FIGURES.iter().sum::<f32>() + 2.0 * design::ICON;
    let words = Rect::from_min_max(
        egui::pos2(rect.left() + 2.0 * DOT, rect.top()),
        egui::pos2(rect.right() - figures_width, rect.bottom()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(words)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 1.5 * design::UNIT;
    child.label(egui::RichText::new(&worker.role).small().color(ink));
    if !worker.mode.is_empty() {
        let fill = design::tag_fill(&child, muted);
        design::tag_label(&mut child, &worker.mode, (fill, ink));
    }
    let quiet = [worker.model.as_deref(), worker.last_action.as_deref()];
    let detail: Vec<&str> = quiet.into_iter().flatten().collect();
    let room = child.available_width();
    let char_width =
        child.fonts_mut(|f| f.glyph_width(&egui::FontId::proportional(design::SMALL), 'n'));
    if !detail.is_empty() && room >= ACTION_CHARS * char_width {
        let text = egui::RichText::new(detail.join(" · ")).small().color(muted);
        child.add(egui::Label::new(text).truncate());
    }
    let font = egui::FontId::monospace(design::SMALL);
    // The end mark keeps a column of its own at the right, clear of the last figure.
    let mut right = rect.right() - 1.5 * design::ICON;
    for (text, width) in figures.iter().zip(FIGURES).rev() {
        let cell = Rect::from_min_size(egui::pos2(right - width, rect.top()), vec2(width, height));
        right -= width;
        let galley = ui
            .painter()
            .layout_no_wrap(text.clone(), font.clone(), muted);
        let pos = egui::pos2(
            cell.right() - galley.size().x,
            cell.center().y - galley.size().y / 2.0,
        );
        ui.painter().with_clip_rect(cell).galley(pos, galley, muted);
    }
    if let Some(glyph) = end_mark(&worker.status) {
        let tone = tones.of(&worker.status);
        let galley = design::label_galley(ui, glyph, design::SMALL + 1.0, tone, design::ICON);
        let center = egui::pos2(rect.right() - design::ICON / 2.0, rect.center().y);
        design::paint_centered(ui, center, galley, tone);
    }
    let mut tip = format!("{} · {} rounds", worker.role, worker.rounds);
    for part in [worker.model.as_deref(), worker.last_action.as_deref()]
        .into_iter()
        .flatten()
    {
        tip.push_str(" · ");
        tip.push_str(part);
    }
    tip.push_str("\nClick for its brief and latest calls");
    response.on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_counts_states_the_longest_time_and_only_reported_tokens() {
        let worker = |status: &str, input: Option<u64>| SwarmWorker {
            status: status.into(),
            input_tokens: input,
            output_tokens: input.map(|_| 100),
            ..SwarmWorker::default()
        };
        let workers = [
            worker("running", Some(9_000)),
            worker("completed", Some(9_000)),
            worker("queued", None),
        ];
        assert_eq!(
            summary(&workers, 42_000),
            "1 running · 1 waiting · 1 done · 42s · 18k tok"
        );
        assert_eq!(summary(&[worker("queued", None)], 0), "1 waiting");
        assert_eq!(
            figure(tokens_of(&worker("queued", None)).map(|n| n.to_string())),
            "—"
        );
    }
}
