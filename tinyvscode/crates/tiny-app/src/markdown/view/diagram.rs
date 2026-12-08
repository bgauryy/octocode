//! Lay out Mermaid locally with the same egui fonts used to paint the chat.
use eframe::egui::{Align, Id, Layout, Pos2, Rect, Ui, UiBuilder, Vec2};

pub(super) struct Diagram {
    source: String,
    pub(super) source_visible: bool,
    pub(super) valid: Option<bool>,
}

impl Diagram {
    pub(super) fn from_fence(tag: &str, source: &str, markdown: &str) -> Option<Self> {
        // Large graphs can require quadratic layout. Their complete fenced source stays readable.
        if !tag.eq_ignore_ascii_case("mermaid")
            || source.len() > 8 * 1024
            || source.lines().count() > 128
        {
            return None;
        }
        let mut lines = markdown.lines();
        let opener = lines.next()?.trim_start();
        let delimiter = opener.chars().next()?;
        let n = opener.chars().take_while(|c| *c == delimiter).count();
        let end = lines.next_back()?.trim().trim_start_matches('>').trim();
        if !matches!(delimiter, '`' | '~')
            || n < 3
            || end.len() < n
            || !end.chars().all(|c| c == delimiter)
        {
            return None;
        }
        Some(Self {
            source: source.to_owned(),
            source_visible: false,
            valid: None,
        })
    }

    pub(super) fn measure(&mut self, ui: &mut Ui, index: usize, width: f32) -> Option<Vec2> {
        use egui_mermaid::layout::Diagram as Parsed;
        let source = &self.source;
        let valid = self
            .valid
            .get_or_insert_with(|| match egui_mermaid::parse(ui, source) {
                Parsed::Unsupported(_) => false,
                Parsed::Flow(g) => !g.nodes.is_empty(),
                Parsed::Sequence(s) => !s.lanes.is_empty(),
                Parsed::Pie(p) => {
                    !p.slices.is_empty() && p.slices.iter().all(|(_, n)| n.is_finite() && *n > 0.0)
                }
                _ => true,
            });
        if !*valid {
            return None;
        }
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, ui.clip_rect().height()));
        let mut measuring = ui.new_child(
            UiBuilder::new()
                .id_salt(("measure-diagram", index))
                .max_rect(bounds)
                .layout(Layout::top_down(Align::Min))
                .invisible(),
        );
        egui_mermaid::diagram(&mut measuring, &self.source).ok()?;
        let size = measuring.min_rect().size();
        *valid = size.is_finite() && size.y > 0.0;
        valid.then_some(Vec2::new(size.x.min(width), size.y))
    }

    pub(super) fn toggle(&mut self, ui: &mut Ui, id: Id, area: &mut Rect) -> bool {
        let bar = area.top() + ui.spacing().interact_size.y;
        let mut toolbar = ui.new_child(
            UiBuilder::new()
                .scope_id(id)
                .max_rect(Rect::from_min_max(area.min, Pos2::new(area.right(), bar))),
        );
        area.min.y = bar;
        if toolbar
            .small_button(if self.source_visible {
                "Show diagram"
            } else {
                "Show source"
            })
            .clicked()
        {
            self.source_visible = !self.source_visible;
            ui.ctx().request_repaint();
            return true;
        }
        false
    }

    pub(super) fn paint(&self, ui: &mut Ui, id: Id, area: Rect) {
        let mut region = ui.new_child(
            UiBuilder::new()
                .scope_id(id)
                .max_rect(area)
                .layout(Layout::top_down(Align::Min)),
        );
        region.set_clip_rect(region.clip_rect().intersect(area));
        let _ = egui_mermaid::diagram(&mut region, &self.source);
    }
}
