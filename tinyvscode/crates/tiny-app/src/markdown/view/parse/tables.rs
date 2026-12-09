//! Keep cell jobs in chat; documentation still consumes the existing plain row blocks.
use pulldown_cmark::{Alignment, TagEnd};

use super::{Builder, TextFormat};
use crate::markdown::view::{
    Kind,
    table::{Cell, Table},
};

pub(super) struct TableBuilder {
    columns: Vec<Alignment>,
    rows: Vec<Vec<Cell>>,
    row: Vec<Cell>,
}

impl Builder<'_> {
    pub(super) fn start_table(&mut self, columns: Vec<Alignment>) {
        self.flush();
        if self.look.chat {
            self.table = Some(TableBuilder {
                columns,
                rows: Vec::new(),
                row: Vec::new(),
            });
        }
    }

    pub(super) fn start_table_row(&mut self, header: bool) {
        self.table_head = header;
        self.cell = 0;
    }

    pub(super) fn start_table_cell(&mut self) {
        if self.table.is_none() && self.cell > 0 {
            self.append(
                " | ",
                TextFormat::simple(self.look.body.clone(), self.look.weak),
            );
        }
        self.cell += 1;
    }

    pub(super) fn end_table(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::TableCell => {
                if let Some(table) = &mut self.table {
                    table.row.push(Cell {
                        job: std::mem::take(&mut self.job),
                        links: std::mem::take(&mut self.links),
                    });
                    self.chars = 0;
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    table.rows.push(std::mem::take(&mut table.row));
                } else {
                    self.flush();
                }
                self.table_head = false;
            }
            TagEnd::Table => {
                self.cell = 0;
                if let Some(table) = self.table.take() {
                    self.add(Kind::Table, Vec::new(), Vec::new());
                    if let Some(block) = self.blocks.last_mut() {
                        block.table = Some(Table {
                            columns: table.columns,
                            rows: table.rows,
                        });
                    }
                } else {
                    self.flush();
                }
            }
            _ => unreachable!("only table tags are routed here"),
        }
    }
}
