//! `scroll:<x>,<y>,<notches>` as a benchmark: the frame counters restart when the wheel
//! starts turning and print, labelled `scroll:`, once it has stopped and the eased motion
//! has played out. With `TINYEDITOR_TIMING=1` that line is the frame cost of scrolling alone.

use std::sync::atomic::Ordering;

use eframe::egui::{Context, Id, Vec2};

use super::bench::SCRIPTED_BENCH_ACTIVE;
use crate::app::App;
use crate::shell::smoke::Smoke;

fn scroll_id() -> Id {
    Id::unique("scripted-scroll-bench")
}

impl App {
    /// Starts the counters over, so the next print covers the scroll alone.
    pub(super) fn start_scroll_bench(&mut self) {
        if let Some(stats) = &mut self.frames {
            stats.print();
        }
        SCRIPTED_BENCH_ACTIVE.store(true, Ordering::Relaxed);
        self.ctx
            .data_mut(|data| data.insert_temp(scroll_id(), true));
    }

    pub(super) fn tick_scroll_bench(&mut self, ctx: &Context) {
        if ctx.data(|data| data.get_temp::<bool>(scroll_id())) != Some(true) {
            return;
        }
        let turning = self.smoke.as_ref().is_some_and(Smoke::input_pending);
        if turning || ctx.input(|input| input.smooth_scroll_delta != Vec2::ZERO) {
            return;
        }
        ctx.data_mut(|data| data.remove::<bool>(scroll_id()));
        if let Some(stats) = &mut self.frames {
            stats.print_as("scroll: ");
        }
    }
}
