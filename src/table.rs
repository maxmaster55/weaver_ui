//! Tables: columns, rows of cells, and sorting.
//!
//! A `table` node carries its data in props:
//!
//! - `columns`: header names, such as `["Service", "Region", "p95 ms"]`;
//! - `rows`: one array of cells per row (strings, numbers, booleans);
//! - `sort_by` / `sort_desc`: the column the rows are sorted by;
//! - `align`: optional, `"left"` or `"right"` per column;
//! - `empty`: optional text shown when there are no rows (default "No rows").
//!
//! A column whose cells are all numbers is right-aligned (unless `align`
//! says otherwise) and sorts numerically. Pressing a header (or Left/Right and Enter with
//! [`Focus`](crate::Focus)) sorts by that column, and pressing it again
//! flips the direction. Update the data with a patch that sets `rows`.
//!
//! ```
//! use weaver_genui::prelude::*;
//!
//! let mut doc = Document::new(
//!     "d",
//!     Node::new("svc", "table")
//!         .prop("columns", vec!["Service", "p95 ms"])
//!         .prop("rows", Json::from(vec![
//!             Json::from(vec![Json::from("api"), Json::from(112)]),
//!             Json::from(vec![Json::from("auth"), Json::from(48)]),
//!         ])),
//! );
//! doc.sort_table("svc", "p95 ms")?;
//! assert_eq!(weaver_genui::table::display_order(doc.node("svc").unwrap()), [1, 0]);
//! # Ok::<(), weaver_genui::Error>(())
//! ```

use std::cmp::Ordering;

use crate::{Activation, Document, Error, Json, Node, Result};

/// Height of the header row, in layout units.
pub const HEADER_HEIGHT: f64 = 32.0;
/// Height of each data row, in layout units.
pub const ROW_HEIGHT: f64 = 30.0;
/// The most columns a table may have.
pub const MAX_COLUMNS: usize = 16;
/// The most rows a table may carry.
pub const MAX_ROWS: usize = 200;

/// The header names.
pub fn columns(node: &Node) -> Vec<&str> {
    node.get("columns")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(Json::as_str)
        .collect()
}

/// The rows, each a slice of cells (rows that are not arrays are skipped).
pub fn rows(node: &Node) -> Vec<&[Json]> {
    node.get("rows")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(Json::as_arr)
        .collect()
}

/// Whether every non-null cell in `column` is a number.
pub fn is_numeric(rows: &[&[Json]], column: usize) -> bool {
    let mut any = false;
    for row in rows {
        match row.get(column) {
            Some(Json::Num(_)) => any = true,
            None | Some(Json::Null) => {}
            Some(_) => return false,
        }
    }
    any
}

/// Whether each column is right-aligned: as `align` says, else when all
/// its cells are numbers.
pub fn right_aligned(node: &Node) -> Vec<bool> {
    let rows = rows(node);
    let align = node.get("align").and_then(Json::as_arr).unwrap_or(&[]);
    (0..columns(node).len())
        .map(|c| match align.get(c).and_then(Json::as_str) {
            Some("right") => true,
            Some("left") => false,
            _ => is_numeric(&rows, c),
        })
        .collect()
}

/// The text shown in place of rows when there are none.
pub fn empty_text(node: &Node) -> &str {
    node.str_prop("empty").unwrap_or("No rows")
}

/// A cell as display text.
pub fn cell_text(cell: Option<&Json>) -> String {
    match cell {
        Some(Json::Str(s)) => s.clone(),
        Some(Json::Num(n)) => crate::format_number(*n),
        Some(Json::Bool(b)) => if *b { "yes" } else { "no" }.to_owned(),
        _ => String::new(),
    }
}

/// The index of the sort column, if `sort_by` names one.
pub fn sort_column(node: &Node) -> Option<usize> {
    let by = node.str_prop("sort_by")?;
    columns(node).iter().position(|c| *c == by)
}

/// Row indices in the order they are shown (sorted when `sort_by` is set;
/// ties keep their original order).
pub fn display_order(node: &Node) -> Vec<usize> {
    let rows = rows(node);
    let mut order: Vec<usize> = (0..rows.len()).collect();
    let Some(column) = sort_column(node) else {
        return order;
    };
    let desc = node
        .get("sort_desc")
        .and_then(Json::as_bool)
        .unwrap_or(false);
    order.sort_by(|&a, &b| {
        let ordering = compare(rows[a].get(column), rows[b].get(column));
        if desc {
            ordering.reverse()
        } else {
            ordering
        }
    });
    order
}

/// Numbers before text, text compared case-insensitively, blanks last.
fn compare(a: Option<&Json>, b: Option<&Json>) -> Ordering {
    let rank = |cell: Option<&Json>| match cell {
        Some(Json::Num(_)) => 0,
        Some(Json::Str(_) | Json::Bool(_)) => 1,
        _ => 2,
    };
    match (a, b) {
        (Some(Json::Num(x)), Some(Json::Num(y))) => x.total_cmp(y),
        _ if rank(a) != rank(b) => rank(a).cmp(&rank(b)),
        _ => cell_text(a)
            .to_lowercase()
            .cmp(&cell_text(b).to_lowercase()),
    }
}

/// A stable identity for each row, used to animate rows that move: the
/// first cell's text, numbered when it repeats.
pub fn row_keys(node: &Node) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    rows(node)
        .iter()
        .map(|row| {
            let base = cell_text(row.first());
            let n = seen.iter().filter(|s| **s == base).count();
            seen.push(base.clone());
            format!("{base}#{n}")
        })
        .collect()
}

pub(crate) fn validate(node: &Node) -> std::result::Result<(), String> {
    let columns = node
        .get("columns")
        .and_then(Json::as_arr)
        .ok_or("columns must be an array of strings")?;
    if columns.len() > MAX_COLUMNS || columns.iter().any(|c| c.as_str().is_none()) {
        return Err(format!("columns must be at most {MAX_COLUMNS} strings"));
    }
    if let Some(align) = node.get("align") {
        let ok = align.as_arr().is_some_and(|a| {
            a.len() <= MAX_COLUMNS
                && a.iter()
                    .all(|v| matches!(v.as_str(), Some("left" | "right")))
        });
        if !ok {
            return Err("align must be an array of \"left\" or \"right\"".into());
        }
    }
    if let Some(rows) = node.get("rows") {
        let rows = rows.as_arr().ok_or("rows must be an array of arrays")?;
        if rows.len() > MAX_ROWS {
            return Err(format!("a table holds at most {MAX_ROWS} rows"));
        }
        for row in rows {
            let cells = row.as_arr().ok_or("each row must be an array of cells")?;
            if cells.len() > MAX_COLUMNS
                || cells
                    .iter()
                    .any(|c| matches!(c, Json::Arr(_) | Json::Obj(_)))
            {
                return Err("cells must be strings, numbers, booleans or null".into());
            }
        }
    }
    Ok(())
}

impl Document {
    /// Sort table `id` by `column` (a header name). Sorting by the column it
    /// is already sorted by flips the direction. A table whose sort is
    /// bound to a source is left alone.
    pub fn sort_table(&mut self, id: &str, column: &str) -> Result<Activation> {
        let node = self
            .node(id)
            .ok_or_else(|| Error::BadPatch(format!("no table {id:?}")))?;
        if !columns(node).contains(&column) {
            return Err(Error::BadPatch(format!(
                "table {id:?} has no column {column:?}"
            )));
        }
        if node.is_bound("sort_by") || node.is_bound("sort_desc") {
            return Ok(Activation::None);
        }
        let same = node.str_prop("sort_by") == Some(column);
        let desc = same
            && !node
                .get("sort_desc")
                .and_then(Json::as_bool)
                .unwrap_or(false);
        let patch = self
            .patch(format!("sort-{}", self.revision))
            .set(id, "sort_by", column)
            .set(id, "sort_desc", desc);
        self.apply(patch)?;
        Ok(Activation::Changed)
    }
}
