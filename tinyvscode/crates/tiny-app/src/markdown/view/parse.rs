//! Markdown to blocks: parser events become text, code and rule blocks, ready to lay out.

use std::ops::Range;
use std::sync::Arc;

use eframe::egui::text::LayoutJob;
use eframe::egui::{FontFamily, FontId, Stroke, TextFormat};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::{Block, CODE_CHUNK, GAP, ITEM_GAP, Kind, Look, MAX_TEXT};
use crate::editor::highlight::{self, Language, State};
use crate::look::design::TITLE;

/// The blocks of `markdown`, of at most [`MAX_TEXT`] of it.
pub(super) fn parse(
    markdown: &str,
    look: &Look,
    language_of: &dyn Fn(&str) -> Option<Arc<Language>>,
) -> Vec<Block> {
    let mut builder = Builder {
        look,
        language_of,
        blocks: Vec::new(),
        job: LayoutJob::default(),
        chars: 0,
        links: Vec::new(),
        link: None,
        strong: 0,
        emphasis: 0,
        strike: 0,
        heading: None,
        table_head: false,
        cell: 0,
        quote: 0,
        lists: Vec::new(),
        list_count: 0,
        in_list: false,
        marker: None,
        code: None,
        html_break: false,
    };
    let (markdown, left_out) = shown_part(markdown);
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        match event {
            Event::Start(tag) => builder.start(tag),
            Event::End(TagEnd::CodeBlock) => {
                let diagram = builder.code.as_ref().and_then(|(tag, text)| {
                    super::diagram::Diagram::from_fence(tag, text, &markdown[range])
                });
                builder.end_code();
                if let Some(block) = builder.blocks.last_mut() {
                    block.diagram = diagram;
                }
            }
            Event::End(tag) => builder.end(tag),
            Event::Text(text) => match &mut builder.code {
                Some((_, code)) => code.push_str(&text),
                None => builder.text(&text),
            },
            // Raw HTML is shown as the text it is. A block comes a line per event, each
            // ending in a line break: keep the breaks between lines, not the last one.
            Event::Html(text) => {
                if builder.html_break {
                    builder.text("\n");
                }
                let line = text.strip_suffix('\n');
                builder.text(line.unwrap_or(&text));
                builder.html_break = line.is_some();
            }
            Event::InlineHtml(text) => builder.text(&text),
            Event::Code(text) => builder.inline_code(&text),
            Event::SoftBreak => builder.text(" "),
            Event::HardBreak => builder.text("\n"),
            Event::Rule => {
                builder.flush();
                builder.add(Kind::Rule, Vec::new(), Vec::new());
            }
            _ => {}
        }
    }
    builder.flush();
    if left_out > 0 {
        let mut format = TextFormat::simple(look.body.clone(), look.weak);
        format.italics = true;
        let note = format!("{} KiB more not shown.", left_out.div_ceil(1024));
        builder.append(&note, format);
        builder.flush();
    }
    builder.blocks
}

/// The part of `markdown` that is drawn, ending at a line break within [`MAX_TEXT`] bytes
/// when it can, and how many bytes are left out.
fn shown_part(markdown: &str) -> (&str, usize) {
    if markdown.len() <= MAX_TEXT {
        return (markdown, 0);
    }
    let mut end = MAX_TEXT;
    while !markdown.is_char_boundary(end) {
        end -= 1;
    }
    let end = markdown[..end].rfind('\n').map_or(end, |at| at + 1);
    (&markdown[..end], markdown.len() - end)
}

/// Turns parser events into blocks: inline events add to the open text, block events close
/// it.
struct Builder<'a> {
    look: &'a Look,
    language_of: &'a dyn Fn(&str) -> Option<Arc<Language>>,
    blocks: Vec<Block>,
    /// The open text, and how many characters it has.
    job: LayoutJob,
    chars: usize,
    links: Vec<(Range<usize>, String)>,
    /// The open link: the character it starts at and where it goes.
    link: Option<(usize, String)>,
    strong: u32,
    emphasis: u32,
    strike: u32,
    heading: Option<HeadingLevel>,
    table_head: bool,
    cell: usize,
    quote: u16,
    /// The open lists, each with its number in the text and its next item number (`None`
    /// for bullets).
    lists: Vec<(usize, Option<u64>)>,
    /// How many lists have started.
    list_count: usize,
    /// Whether the last block was in a list, so the next one there sits closer.
    in_list: bool,
    marker: Option<String>,
    /// The open code block: its fence tag and its text.
    code: Option<(String, String)>,
    /// Whether the last line of raw HTML ended in a line break.
    html_break: bool,
}

impl Builder<'_> {
    fn format(&self) -> TextFormat {
        let look = self.look;
        let font = match self.heading {
            Some(HeadingLevel::H1 | HeadingLevel::H2) => {
                FontId::new(TITLE, look.body.family.clone())
            }
            _ => look.body.clone(),
        };
        let color = if self.link.is_some() {
            look.link
        } else if self.strong > 0 || self.heading.is_some() || self.table_head {
            look.strong
        } else if self.quote > 0 {
            look.weak
        } else {
            look.text
        };
        let mut format = TextFormat::simple(font, color);
        format.italics = self.emphasis > 0;
        if self.strike > 0 {
            format.strikethrough = Stroke::new(1.0, color);
        }
        if self.link.is_some() {
            format.underline = Stroke::new(1.0, color);
        }
        format
    }

    fn append(&mut self, text: &str, format: TextFormat) {
        self.chars += text.chars().count();
        self.job.append(text, 0.0, format);
    }

    fn text(&mut self, text: &str) {
        let format = self.format();
        self.append(text, format);
    }

    fn inline_code(&mut self, text: &str) {
        let mut format = self.format();
        format.font_id = FontId::new(format.font_id.size, FontFamily::Monospace);
        format.background = self.look.code_fill;
        self.append(text, format);
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level);
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_add(1);
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let tag = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split(|c: char| c == ',' || c.is_whitespace())
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((tag, String::new()));
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push((self.list_count, first));
                self.list_count += 1;
            }
            Tag::Item => {
                self.flush();
                self.marker = Some(match self.lists.last_mut() {
                    Some((_, Some(number))) => {
                        let marker = format!("{number}.");
                        *number += 1;
                        marker
                    }
                    _ => "•".to_owned(),
                });
            }
            Tag::Table(_) => self.flush(),
            Tag::TableHead => {
                self.table_head = true;
                self.cell = 0;
            }
            Tag::TableRow => self.cell = 0,
            Tag::TableCell => {
                if self.cell > 0 {
                    let format = TextFormat::simple(self.look.body.clone(), self.look.weak);
                    self.append(" | ", format);
                }
                self.cell += 1;
            }
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => self.link = Some((self.chars, dest_url.into_string())),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::TableRow | TagEnd::HtmlBlock | TagEnd::Table => {
                self.flush();
            }
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = None;
            }
            TagEnd::TableHead => {
                self.flush();
                self.table_head = false;
            }
            TagEnd::Item => {
                self.flush();
                self.marker = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                self.in_list &= !self.lists.is_empty();
            }

            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                if let Some((start, url)) = self.link.take() {
                    self.links.push((start..self.chars, url));
                }
            }
            _ => {}
        }
    }

    /// Closes the open code block, colored by its fence's language.
    fn end_code(&mut self) {
        let Some((tag, text)) = self.code.take() else {
            return;
        };
        let look = self.look;
        let language = (self.language_of)(&tag);
        let mut jobs = Vec::new();
        let mut job = LayoutJob::default();
        let mut state = State::default();
        let text = text.strip_suffix('\n').unwrap_or(&text);
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 && index % CODE_CHUNK == 0 {
                jobs.push(std::mem::take(&mut job));
            } else if index > 0 {
                let format = TextFormat::simple(look.code.clone(), look.colors.plain);
                job.append("\n", 0.0, format);
            }
            state = highlight::append_line(
                &mut job,
                language.as_deref(),
                line,
                state,
                &look.code,
                &look.colors,
            );
        }
        jobs.push(job);
        self.add(Kind::Code, jobs, Vec::new());
    }

    /// Closes the open text as a block, if it has any.
    fn flush(&mut self) {
        if self.job.is_empty() {
            return;
        }
        let job = std::mem::take(&mut self.job);
        let links = std::mem::take(&mut self.links);
        self.chars = 0;
        self.html_break = false;
        self.add(Kind::Text, vec![job], links);
    }

    fn add(&mut self, kind: Kind, jobs: Vec<LayoutJob>, links: Vec<(Range<usize>, String)>) {
        let gap = if self.in_list { ITEM_GAP } else { GAP };
        self.in_list = !self.lists.is_empty();
        let marker = self.marker.take().map(|marker| {
            LayoutJob::simple_singleline(marker, self.look.body.clone(), self.look.text)
        });
        self.blocks.push(Block {
            kind,
            diagram: None,
            jobs,
            marker,
            links,
            lists: self.lists.iter().map(|&(list, _)| list).collect(),
            quote: self.quote,
            gap,
        });
    }
}
