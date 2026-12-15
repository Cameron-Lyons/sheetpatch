use super::parse::Element;
use super::{errors, protection, read};
use crate::xml::{Attributes, NamespaceId};
use crate::{CellRange, CellRef, CellValue, Result};
use std::collections::BTreeMap;
use std::mem;

// Known rich text is the old value and may be replaced. Unfamiliar markup
// within that value could carry other meaning: refuse to discard it.
pub(super) fn validate_payload(
    source: &str,
    elements: &[Element],
    attributes: &Attributes,
    index: usize,
    namespace: NamespaceId,
) -> Result<()> {
    let element = &elements[index];
    if element.namespace != namespace || element.opaque_markup {
        return Err(errors::unsupported(
            "unfamiliar XML inside the cell value payload",
        ));
    }
    if element.local_name(source) == "is" {
        // The same hidden text that makes a scalar read ambiguous must not be
        // discarded by an edit, even when each individual tag is familiar.
        read::validate_rich_text_structure(source, elements, index, namespace)?;
    }
    validate_payload_element(source, elements, attributes, index, namespace)
}

fn validate_payload_element(
    source: &str,
    elements: &[Element],
    attributes: &Attributes,
    index: usize,
    namespace: NamespaceId,
) -> Result<()> {
    let element = &elements[index];
    if element.namespace != namespace || element.opaque_markup {
        return Err(errors::unsupported(
            "unfamiliar XML inside the cell value payload",
        ));
    }
    let allowed_attributes: &[&str] = match element.local_name(source) {
        "is" | "r" | "rPr" => &[],
        // SheetJS marks `<v>` text with surrounding spaces or a line break,
        // as Excel marks `<t>`. Reads already take either text verbatim.
        "v" | "t" => &["xml:space"],
        "rPh" => &["sb", "eb"],
        "phoneticPr" => &["fontId", "type", "alignment"],
        "color" => &["auto", "indexed", "rgb", "theme", "tint"],
        "rFont" | "charset" | "family" | "b" | "i" | "strike" | "outline" | "shadow"
        | "condense" | "extend" | "sz" | "u" | "vertAlign" | "scheme" => &["val"],
        _ => {
            return Err(errors::unsupported(
                "unfamiliar XML inside the cell value payload",
            ));
        }
    };
    if element.attributes(attributes).any(|attribute| {
        attribute.name != "xmlns"
            && !attribute.name.starts_with("xmlns:")
            && !allowed_attributes.contains(&attribute.name)
    }) {
        return Err(errors::unsupported(
            "unfamiliar attributes inside the cell value payload",
        ));
    }
    if matches!(element.local_name(source), "v" | "t") && element.has_children() {
        return Err(errors::unsupported(
            "elements inside a simple cell value payload",
        ));
    }
    for child in element.children(elements) {
        validate_payload_element(source, elements, attributes, child, namespace)?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct SweepEvent {
    row: u32,
    first_column: u16,
    last_column: u16,
    delta: i32,
}

// Sorting integer row coordinates with a radix pass keeps large collections of
// ranges linear in the worksheet size. A small Fenwick tree then tests each
// edited column against active ranges in at most 15 steps.
fn sort_sweep_events(events: &mut Vec<SweepEvent>) {
    if events.len() < 2 {
        return;
    }
    // Three byte-wide passes cover every event row, up to one past the last.
    const _: () = assert!(
        CellRef::MAX_ROW < 1 << 24,
        "an event row, at most one past the last row, must fit in the three radix bytes"
    );
    let mut scratch = events.clone();
    for shift in [0, 8, 16] {
        let mut counts = [0usize; 256];
        for event in events.iter() {
            counts[((event.row >> shift) & 255) as usize] += 1;
        }
        let mut total = 0;
        for count in &mut counts {
            let size = *count;
            *count = total;
            total += size;
        }
        for &event in events.iter() {
            let bucket = ((event.row >> shift) & 255) as usize;
            scratch[counts[bucket]] = event;
            counts[bucket] += 1;
        }
        mem::swap(events, &mut scratch);
    }
}

/// Sweeps axis-aligned cell rectangles with a Fenwick tree over one-based
/// columns so row-major queries test membership in at most 15 steps.
pub(crate) struct RangeSweep {
    events: Vec<SweepEvent>,
    active: Vec<i32>,
    position: usize,
}

impl RangeSweep {
    pub(crate) fn with_capacity(rectangles: usize) -> Self {
        Self {
            events: Vec::with_capacity(rectangles * 2),
            active: Vec::new(),
            position: 0,
        }
    }

    pub(crate) fn add_range(
        &mut self,
        first_row: u32,
        last_row: u32,
        first_column: u16,
        last_column: u16,
    ) {
        if first_row <= last_row && first_column <= last_column {
            self.events.push(SweepEvent {
                row: first_row,
                first_column,
                last_column,
                delta: 1,
            });
            self.events.push(SweepEvent {
                row: last_row + 1,
                first_column,
                last_column,
                delta: -1,
            });
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub(crate) fn finish(&mut self) {
        sort_sweep_events(&mut self.events);
        // Fenwick indexes are one-based columns. A range also updates the slot
        // after its last column, which is one past the grid's final column.
        self.active = vec![0i32; usize::from(CellRef::MAX_COLUMN) + 2];
        self.position = 0;
    }

    pub(crate) fn contains(&mut self, cell: CellRef) -> bool {
        while self.position < self.events.len() && self.events[self.position].row <= cell.row {
            let event = self.events[self.position];
            for (column, delta) in [
                (usize::from(event.first_column), event.delta),
                (usize::from(event.last_column) + 1, -event.delta),
            ] {
                let mut index = column;
                while index < self.active.len() {
                    self.active[index] += delta;
                    index += index & index.wrapping_neg();
                }
            }
            self.position += 1;
        }
        let mut count = 0;
        let mut index = usize::from(cell.column);
        while index > 0 {
            count += self.active[index];
            index &= index - 1;
        }
        count > 0
    }
}

// What a worksheet range protects from edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RangeKind {
    // Every cell of a formula group's reference range.
    Formula,
    // Every cell of a merged range except its anchor, the first cell.
    Merged,
}

pub(super) fn validate_ranges(
    cells: &BTreeMap<CellRef, CellValue>,
    ranges: &[CellRange],
    kind: RangeKind,
) -> Result<()> {
    if cells.is_empty() || ranges.is_empty() {
        return Ok(());
    }
    let merged = kind == RangeKind::Merged;
    let violation = |cell: CellRef| {
        let reason = match kind {
            RangeKind::Formula => protection::FORMULA_RANGE,
            RangeKind::Merged => protection::MERGED,
        };
        errors::protected(cell, reason)
    };
    // With either dimension small, direct membership checks cost less than
    // sorting events and allocating a column index. Large batches still use
    // the sweep so their work does not grow as cells times ranges.
    if cells.len() <= 8 || ranges.len() <= 8 || cells.len().saturating_mul(ranges.len()) <= 256 {
        for &cell in cells.keys() {
            if ranges
                .iter()
                .any(|range| range.contains(cell) && (!merged || cell != range.first()))
            {
                return Err(violation(cell));
            }
        }
        return Ok(());
    }
    // The batch is not empty, as checked above.
    let (Some((first_cell, _)), Some((last_cell, _))) =
        (cells.first_key_value(), cells.last_key_value())
    else {
        return Ok(());
    };
    let (first_row, last_row) = (first_cell.row, last_cell.row);
    let (first_column, last_column) = cells.keys().fold((u16::MAX, 0), |(first, last), cell| {
        (first.min(cell.column), last.max(cell.column))
    });
    // A rectangle outside the edited envelope cannot contain a requested
    // cell. Count relevant ranges before reserving event storage, so unrelated
    // worksheet ranges add no memory overhead to a batch.
    let relevant_ranges = ranges.iter().filter(|range| {
        range.first().row <= last_row
            && range.last().row >= first_row
            && range.first().column <= last_column
            && range.last().column >= first_column
    });
    let relevant_count = relevant_ranges.clone().count();
    if relevant_count == 0 {
        return Ok(());
    }
    let mut sweep = RangeSweep::with_capacity(relevant_count * if merged { 2 } else { 1 });
    for range in relevant_ranges {
        let (first, last) = (range.first(), range.last());
        if merged {
            // The anchor remains editable; the rest of its rectangle does not.
            sweep.add_range(first.row, first.row, first.column + 1, last.column);
            sweep.add_range(first.row + 1, last.row, first.column, last.column);
        } else {
            sweep.add_range(first.row, last.row, first.column, last.column);
        }
    }
    if sweep.is_empty() {
        return Ok(());
    }
    sweep.finish();
    for &cell in cells.keys() {
        if sweep.contains(cell) {
            return Err(violation(cell));
        }
    }
    Ok(())
}
