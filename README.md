# sheetpatch

sheetpatch is a Rust library and command-line tool for lossless cell edits in
existing Excel workbooks. It sets text, number, boolean, and error values and
clears cells, and it preserves charts, pivot tables, macros, formatting,
relationships, and unfamiliar XML.

The crate patches worksheet XML at byte offsets. It retains all untouched ZIP
entries, including their compressed bytes, local headers, extra fields, and comments.
When changed records move later entries, it adjusts their central-directory offsets.
It never rebuilds the workbook from a spreadsheet object model.

## Use from Rust

Requires Rust 1.88 or later. Add the crate dependency:

```toml
[dependencies]
sheetpatch = "1.2"
```

To use a local checkout instead, use `sheetpatch = { path = "/path/to/sheetpatch" }`.

```rust,no_run
use sheetpatch::{CellEdit, CellRange, CellRef, CellValue, Workbook};

fn main() -> sheetpatch::Result<()> {
    let mut book = Workbook::open("report.xlsm")?;

    for sheet in book.sheets() {
        println!("{} ({:?})", sheet.name(), sheet.visibility());
    }

    book.set_cell("Summary", "B2", "Updated & reviewed")?;
    book.set_cell("Summary", "C2", 42.5)?;
    book.set_cell("Summary", "D2", true)?;
    book.set_cell("Summary", "E2", CellValue::Blank)?;

    // Typed addresses use one-based row and column numbers.
    let target = CellRef::try_new(5, 3)?;
    book.set_cell_at("Summary", target, 37.5)?;

    // A batch parses each affected worksheet once.
    book.set_cells("Summary", [("C3", 12.5), ("C4", 25.0)])?;

    // Ranges visit their cells row by row, pairing with the typed batches.
    let block: CellRange = "B6:D7".parse()?;
    book.set_cells_at("Summary", block.cells().zip([1, 2, 3, 4, 5, 6]))?;
    let block_values = book.get_cells_at("Summary", block)?;
    let total: f64 = block_values.iter().filter_map(|cell| cell.value.as_number()).sum();
    println!("block total: {total}");

    // A transaction across worksheets commits only after all edits succeed.
    book.apply_edits([
        CellEdit::try_new("Summary", "B3", "Reviewed")?,
        CellEdit::try_new("Summary", "B4", "Approved")?,
    ])?;

    let cell = book.get_cell_at("Summary", target)?;
    println!("{} {:?}", cell.value, cell.formula);

    book.save("report-edited.xlsm")?;
    Ok(())
}
```

`Workbook::from_bytes(Vec<u8>)` and `Workbook::to_bytes()` support in-memory
workflows, and `Workbook::from_reader` reads a workbook from any `std::io::Read`,
such as standard input. Addresses use A1 notation, accept lowercase letters, and
must fit Excel's row and column limits (`CellRef::MAX_ROW`, `CellRef::MAX_COLUMN`).
`CellRange` parses `"A1:C3"` with corners in any order, or a single cell, and
provides `first`, `last`, `height`, `width`, `cell_count`, `contains`, and
`cells`. A range is itself iterable, row by row, so it can be passed to
`get_cells_at`. That method returns one result per cell and reads at most
16,777,216 (2^24) cells per call. A larger request returns `Error::Unsupported`
before any cell is read. Ranges are ordered by their top-left and then
bottom-right cell, so they can be used as sorted keys.

### Values

Editing methods accept any `impl Into<CellValue>`. Strings (`&str`, `String`,
`&String`, `Cow<str>`) and `char` become text, and remain text even when they
start with `=`. `f64` and the exactly convertible integers (`i8`, `i16`, `i32`,
`u8`, `u16`, `u32`) become numbers, `bool` becomes a boolean, and `Option<T>`
maps `None` to `CellValue::Blank`, which clears the value. `i64`, `u64`, `isize`,
and `usize` convert with `CellValue::try_from`, which returns
`Error::InvalidValue` above 2^53 in magnitude, where `f64` stops representing
every integer; write longer identifiers as text. The crate omits an `f32`
conversion. Error values must be Excel error codes, such as `#N/A` or `#DIV/0!`
(see [Supported scope](#supported-scope)). `as_text`, `as_number`, `as_bool`,
`as_error`, and `is_blank` return typed views; `Display` prints a value as the
CLI's `get` does, without applying number formats. A precision such as `{:.2}`
rounds numbers and never truncates other values.

To edit dates, write the Excel numeric serial into a cell that already has a date
format, or a new cell whose row or column style supplies one. Serials depend on
the workbook's date system: `uses_1904_dates()` reports whether serials count
from 1904-01-01 (serial 0) instead of the 1900 system, in which 1900-01-01 is
serial 1. For example, 2024-01-15 is 45306 in the 1900 system and 43844 in the
1904 system. ISO 8601 date cells (`t="d"`) read as serials in the workbook's
system. In the 1900 system, Excel's day zero, 1899-12-31, is serial 0; a time
without a date reads as a fraction of serial 0 in either system.

### Batches and transactions

Use `set_cells` for many edits on one sheet and `apply_edits` for transactions
across sheets. Duplicate addresses use the last value, and both methods validate
every input. Failed transactions leave previous pending edits intact. A refused
batch or transaction reports one refused edit, which need not be the first in
input order; the `set_cells` and `apply_edits` documentation gives the order of the
checks. `has_changes()` reports pending changes and `reset_changes()` restores
the original archive.
`get_cell_at`, `get_cells_at`, `set_cell_at`, `set_cells_at`, and
`CellEdit::try_new_at` accept typed `CellRef` addresses and skip the conversion
through A1 strings.
Typed batches preserve input order for reads and use the last value for duplicate
edits, with the same transaction and value validation rules as A1 batches.
Saving does not clear pending changes or replace the in-memory original archive.
Reopen the saved file to use it as the new baseline.

### Workbooks and reads

`sheets()` lists editable worksheets in workbook order, hidden ones included;
chart sheets are retained as opaque parts. `sheet(name)` finds one worksheet,
`Sheet::visibility()` reports hidden and very hidden tabs, and `is_signed()`
reports digitally signed packages, whose edits are refused.
`SheetVisibility::as_str` returns the spelling that `list --json` uses.
Worksheet names match exactly, including case. Package discovery resolves URI-escaped relationship targets and compares part paths
without ASCII case, retaining the actual ZIP member names. Ambiguous equivalent
names for an accessed part are rejected. Relationship IDs must be valid XML
NCNames and unique within their relationships part after trimming surrounding
XML whitespace. Relationship types and targets ignore
surrounding XML whitespace. Within a target, a run of XML whitespace represents
one space. Each explicit `%20` in the target represents a separate space.

`get_cell` returns a `CellContent` with a scalar `value`, stored `formula` text,
and `style_index`. Its fields are public for reading; it is `#[non_exhaustive]`,
so it is not constructed outside the crate and destructuring needs `..`.
`get_cells` reads multiple addresses with one worksheet parse, preserving input
order. Both string-address and typed batches return at most 16,777,216 cells.
An oversized iterator is rejected before any cell is read, and address-buffer
growth uses fallible allocation. Reads decode shared strings and rich text
without changing the workbook. Formula values are cached results.
Shared-formula follower cells may contain empty stored formula text.

For repeated reads from one worksheet, `prepare_sheet` returns a `WorksheetView`
that parses and validates the worksheet once:

```rust,no_run
let book = sheetpatch::Workbook::open("report.xlsx")?;
let sheet = book.prepare_sheet("Summary")?;
let total = sheet.get_cell("C2")?;
let details = sheet.get_cells(["C3", "C4", "C3"])?;
let everything = sheet.get_cells_at(sheet.cells())?;
// Stream existing cells directly, without collecting addresses or results.
for cell in sheet.cell_contents() {
    let (address, content) = cell?;
    println!("{address}: {}", content.value);
}
# Ok::<(), sheetpatch::Error>(())
```

The view includes pending edits, preserves read order and duplicates, and loads
shared strings only when requested values need them. `cells()` lists every
cell in row-major order as an `ExactSizeIterator`, and `used_range()` returns the
smallest range containing them, style-only cells included. Both come from the
cells themselves, not the stored `<dimension>`. A single style-only cell far
from the data, such as one at XFD1048576, can make that range cover all
17,179,869,184 cells of the grid, so check `CellRange::cell_count` before
reading a range, or read `cells()` as above. The view borrows the workbook;
drop it before making edits. Dropping the view releases the parsed index.
Ordinary reads release their index after each call. They cache decompressed
worksheet XML for Deflate members and read Stored members directly from the
archive. Both workbooks and prepared views can be shared across threads.

`cell_contents()` visits existing cells through the prepared index, including
style-only cells. `cell_contents_in(Some(range))` filters addresses before
decoding and never expands missing cells. It uses the row index to skip
unrelated rows, and also unrelated columns where that costs less than
filtering. Each item returns its own read result. Starting another iterator
replays the view. Use these methods for whole-sheet processing with bounded
result memory, and `get_cells_at` when a specific request order or duplicate
addresses are needed. To stream every address in a rectangle, including
blank positions, use `sheet.range_contents("A1:C20".parse()?)`. It yields
one `(CellRef, CellContent)` result at a time in row-major order, so consumers
can stop early without allocating the full rectangle.

An edit of a protected cell (see [Supported scope](#supported-scope)) returns
`Error::ProtectedCell { sheet, cell, reason }`, displayed as
`protected cell: worksheet "Summary": D2 contains a formula`. Other errors raised
inside a worksheet name it and, where one applies, the cell. Errors in another
part, such as the shared-string table or a worksheet's relationships and table
parts, name that part instead, as in `part "xl/sharedStrings.xml": …`. An
`Error::Io`, such as a refused allocation while the table loads, names neither.
An invalid value in a `set_cells` or `set_cells_at` batch names its cell but not
its worksheet, as in `invalid cell value: B7: numbers must be finite`.
Malformed or ambiguous content, such as a numeric cell whose value is not a
number, a cell reference that is not an address, rows out of order, or a cell
with two values, returns `Error::InvalidWorkbook` in worksheets and shared
strings, as it does in workbook and table parts. `Error::Unsupported` is for
valid input and edits outside the supported scope, such as rows without explicit
row numbers or cells inside a markup-compatibility branch. `SheetNotFound` and
`InvalidCellReference` quote their input, as in `worksheet not found: "Summary"`.
Messages are for people and their wording may change, so match on variants and
fields. `Error` is non-exhaustive, so matches need a fallback arm. The
`ProtectedCell` variant is also non-exhaustive, so its patterns need `..`.

`write_to` streams a workbook to any `std::io::Write` implementation and flushes
it before returning. An error after output has started, such as a failing writer,
may leave a partial archive in it. File saves use the same streaming code, so they
do not allocate a second complete ZIP. Worksheets are decompressed on first access
and cached. Shared strings are loaded only when a requested cell needs them.

## Use from the command line

Install with `cargo install sheetpatch --locked`. From a checkout, use
`cargo install --path . --locked`, or run `cargo build --release --locked` and
use `./target/release/sheetpatch` in place of `sheetpatch` below.

```sh
sheetpatch --version
sheetpatch list report.xlsm
sheetpatch list --json report.xlsm
sheetpatch get report.xlsm Summary B2
sheetpatch get report.xlsm Summary B2 C2 D2
sheetpatch get report.xlsm Summary B2:D4
sheetpatch get --json report.xlsm Summary B2 C2:D3
sheetpatch cells report.xlsm Summary
sheetpatch cells --json report.xlsm Summary A1:F20
sheetpatch set report.xlsm edited.xlsm Summary B2 text 'Revised total'
sheetpatch set report.xlsm edited.xlsm Summary C2 number 42.5
sheetpatch set report.xlsm edited.xlsm Summary D2 bool true
sheetpatch set report.xlsm edited.xlsm Summary E2 blank
sheetpatch patch report.xlsm edited.xlsm edits.tsv
sheetpatch patch report.xlsm edited.xlsm - < edits.tsv
sheetpatch patch --check report.xlsm edits.tsv
sheetpatch patch --check report.xlsm - < edits.tsv
sheetpatch compact edited.xlsm compact.xlsm
sheetpatch help patch
```

### Reading

`get` accepts one or more addresses or ranges such as `B2:D4` (corners in any
order) and prints each current scalar value in argument order, with ranges
expanded row by row, or an empty line for a blank cell. One `get` reads at most
1,048,576 cells. It stores one range per argument and generates addresses as
needed. The worksheet is parsed once and all reads must succeed before any
values are printed. Text can include embedded newlines or tabs. Use `get --json`
for unambiguous machine-readable output: a JSON array of objects with `sheet`,
normalized A1 `cell`, `type`, `value`, `formula`, and `style_index` fields. Types
are `text`, `number`, `bool`, `error`, and `blank`. Blank values and absent
formula and style fields use `null`. Formula values are stored caches, and
shared-formula followers may have an empty formula string.

`cells` lists the cells that hold a value or formula, row by row, skipping cells
that hold only formatting. An optional RANGE limits the list. The command does
not expand the range into addresses, so a whole-sheet range does not generate
one address per cell. Plain output has one `CELL<TAB>TYPE<TAB>VALUE` line per
cell. Prefixing each line with the sheet name and a tab gives patch rows for
single-line values, with these exceptions:

- Wherever the rows are applied, `patch` refuses rows for error tokens outside
  Excel's writable codes (see [Supported scope](#supported-scope)) and for text
  longer than 32,767 UTF-16 code units.
- When the rows are applied back to the cells they were listed from, `patch`
  also refuses rows for formula cells and for the other cells of a shared,
  array, or data-table formula range, including a dynamic-array spill. It refuses rows for merged
  cells other than their range's top-left cell. It refuses rows for cells whose
  stored value holds markup that sheetpatch does not recognize, such as
  unfamiliar elements or attributes inside `<v>` or `<is>`, even though the
  value is unchanged.
- `patch` refuses every row for a worksheet with a shared, array, or data-table
  formula group that has no reference range, and every row for a digitally
  signed workbook.

`cells --json` returns the same objects as `get --json`. In that output, spill
and other formula-range cells without a formula of their own have a `null`
formula. An empty worksheet prints nothing, or `[]` with `--json`.

Both commands validate all requested values before printing anything. While
validating they buffer up to 4 MiB of formatted output, including escaping and
repeated sheet names, so a read whose output fits decodes each cell once.
Cells after that prefix are read again, one at a time, for output. A value whose
stored text would overflow the buffer ends the prefix before it is copied,
and a cell whose formatting exceeds the remaining budget is streamed after
validation instead. Buffer growth uses fallible allocation.

`list` prints worksheet names in workbook order, hidden ones included.
`list --json` returns objects with `name`, package `path`, and `visibility`
(`visible`, `hidden`, or `veryHidden`).

### Editing and patch files

Each `set` invocation starts from its input workbook. To accumulate CLI edits,
use the previous output as the next input, or use the same input and output path.
The Rust API can apply many edits before one save. Keep the appropriate workbook
extension, especially `.xlsm` for VBA workbooks.

A patch file contains tab-separated `sheet`, `cell`, `type`, and `value` fields, one edit
per line. Types are `text`, `number`, `bool`, `error`, and `blank`; `blank` may omit
its value. Text keeps trailing whitespace and additional tabs. Fields are raw.
Patch files have no quoting or escaping, so quotes are stored as written, and a
quoted sheet name names a different worksheet. Patch files must use UTF-8,
optionally with a BOM, and LF or CRLF line endings. Any other carriage return is
rejected, including one before a CRLF ending, so classic Mac lines are never
merged into one value and no stray carriage return is stored. The one exception
is a final line without a line feed, which may end with a carriage return that
stays in the value. Tab-free lines that contain only whitespace or begin with
`#` are ignored. A line containing a tab is validated as a patch row, even if
its fields are empty. To write a value that spans lines, use the Rust API.
Invalid rows and rows naming a missing worksheet report their line number. An
edit refused for a protected cell names the last line for that cell, as in
`Patch line 5: protected cell: worksheet "Summary": D2 contains a formula`.
Each physical row is limited to 1 MiB, including any BOM and line ending.
This limit also applies to comments and empty-looking rows. Oversized input is
rejected while reading, before buffering the whole row. Text length is checked
before copying its value, and long diagnostic tokens are abbreviated.
Every input row is validated, but only the final value for each cell is retained,
so repeated edits do not accumulate discarded text in memory. Any error leaves
the destination unchanged.

To generate a patch, join each row's fields with tabs and end the row with a line
feed, as in Python's `'\t'.join(fields) + '\n'`. Tabs inside the value, which is
the last field, are kept. Python's `csv` module also works with
`csv.writer(f, delimiter='\t', lineterminator='\n', quoting=csv.QUOTE_NONE, quotechar=None)`,
but raises `csv.Error` for values containing tabs or line breaks.
The default `csv` dialect quotes fields, and those quotes would be stored.

`patch --check` validates the complete transaction and output generation,
including worksheet names, formula and table-header protection, merged ranges,
cell and value metadata, and ZIP size limits, without saving. It reports the
number of input edit rows, including duplicates. The same patch can then be
applied with `patch INPUT OUTPUT PATCH.tsv`. Check mode returns the same
validation errors as an actual edit, reporting one refused edit per run.
Generated ZIP bytes are streamed to a sink; no complete output archive is
allocated or written to disk. An empty patch succeeds for a supported workbook.

### Arguments, streams, and exit codes

Options (`--json`, `--check`, `--help`/`-h`) must come right after the command.
Unknown or repeated options, and option-like arguments where a path belongs,
are usage errors, so a misplaced flag never becomes a file name. Write a file
whose name starts with `-` as `./-name`. Sheet names and values may start with `-`.

Use `-` as INPUT to read the workbook from standard input, and as OUTPUT to write
it to standard output. Each is refused on a terminal, and INPUT and PATCH cannot
both be `-`. As with `Workbook::from_reader`, standard input is read only up to
the largest possible ZIP32 archive. Output to standard output is streamed, not atomic:

```sh
sheetpatch set - - Summary B2 number 5 < report.xlsm > edited.xlsm
sheetpatch patch report.xlsm - edits.tsv > edited.xlsm
```

`--help` (`-h`) and `--version` (`-V`) exit with code 0. `help COMMAND` and
`COMMAND --help` show the instructions for that command, and `help` shows the
full command list. Invalid command syntax, addresses, ranges or values, patch
syntax, or non-Unicode text arguments exit with code 2. Syntax errors print the
usage, and other invalid input prints one line pointing to
`sheetpatch help COMMAND`.
Workbook errors, missing worksheets, and I/O errors exit with code 1; I/O
messages name the path or stream, as in `cannot save 'edited.xlsm': …`.
Native filesystem paths are accepted even when they cannot be represented as Unicode.
Diagnostics written to a terminal escape control characters other than tab and
line feed, so paths and workbook metadata cannot send terminal-control commands.
Redirected diagnostics retain their original text.

Text output from `list`, `get`, `cells`, help, and `patch --check` ends quietly
with code 0 when its reader, such as `head`, closes the pipe. Other write
failures, such as a full disk, exit with code 1. A workbook written to standard
output must be complete, so any failure to write it, including a closed pipe, exits with code 1
and `cannot write workbook to standard output`. On a terminal, plain `get` and
`cells` output shows control characters other than tab and line feed (C0, DEL,
and C1) as `\u{..}` escapes, and `list` escapes every control character in sheet
names. Pipes and files receive the exact text. `--json` strings decode to the
exact text and escape every control character, including DEL and C1 as `\u00XX`.

## Saving

`save`, `save_compact`, and CLI file outputs write a temporary file beside the
destination and rename it into place after a successful write. The original
destination is retained if generation or writing fails, and the input path can be
the destination. The path must have a file name and cannot end in a separator
or a `.` component. An existing destination must resolve to a regular file.
Directories, FIFOs, devices, sockets, and dangling symlinks return `Error::Io`
of kind `InvalidInput` before any output is generated.

Existing destination permission bits are applied to the temporary file before
workbook contents are written. On Unix the replacement also keeps the
destination's group when the user may assign it; otherwise its group bits are
cleared, and its other bits are limited to those shared by the original group
and others. On Unix, a new destination saved from a workbook
opened with `Workbook::open`, including CLI outputs from an input file, is created
using the input's permission bits as its creation mode, subject to the operating
system's umask or default ACL rules. It uses the same group rule.
`from_bytes`, `from_reader`, and standard input use the default mode.

Owner, ACLs, and extended attributes are not copied. Both new and replacement
files can inherit the destination directory's default ACL, which can grant
access to additional users even when the permission bits match the original.
On Linux, a default ACL takes precedence over the umask; see
[`umask(2)`](https://man7.org/linux/man-pages/man2/umask.2.html).

On Linux, a file with an access ACL keeps the ACL's mask in its group
permission bits. A new or replacement file that inherits an access ACL from the
destination directory's default ACL gets that mask as its own. Any other new or
replacement file gets the permissions of the owning group's own entry
(`group::`), as limited by the mask, so saving a workbook shared with
`chmod 600; setfacl -m u:bob:rw` does not give its owning group `rw-` access.
An ACL that cannot be read or parsed leaves only the owner's permission bits.
Other platforms, including FreeBSD with POSIX.1e ACLs, use the mode bits as
they are.

Setuid, setgid, and sticky bits are never kept, on new or replaced files.
Saves replace the destination's directory entry. An output symlink to a regular
file is replaced rather than written through, and hard links to the old file
keep the old contents. On Unix, like `sed -i`, a save replaces a read-only
destination as long as its directory is writable. Windows refuses to replace a
read-only destination, so such a save returns an `Error::Io` of kind
`PermissionDenied` before generating any output. After the rename, Unix saves
try to sync the directory so a completed save survives a crash. A failed
directory sync does not fail the save.

If a save is interrupted, for example by Ctrl-C, SIGTERM, SIGKILL, or power loss,
the destination is untouched, but a hidden temporary file can remain beside it.
It is named `.{name}.sheetpatch-{pid}-{n}.tmp`, where `{name}` is the
destination's file name up to any colon, cut to at most 32 bytes. It is an
incomplete copy and safe to delete.

## What lossless means

| Content | Behavior |
| --- | --- |
| Untouched package parts | Original payload, compressed bytes, local headers, extra fields, and comments are retained byte for byte; directory offsets may change. |
| Edited worksheet | Original XML outside the necessary edits is retained byte for byte. |
| Existing cell formatting | Style, other attributes, and unfamiliar sibling content are retained; a change to a cell whose style index is not an unsigned 32-bit integer is refused, as reads refuse that cell. |
| New cells and rows | Inserted in coordinate order. A new cell takes its row's style when the row has a custom format, otherwise its column's style; existing cells are never restyled. Existing dimension and row-span hints are widened as needed. |
| Text | Written as inline strings; shared strings stay untouched. Whitespace, XML characters, and literal Excel escape sequences are preserved. Characters XML 1.0 forbids, such as NUL and other control characters, are stored as Excel's `_xHHHH_` escapes and read back exactly. |
| Unchanged values | Writing the value a cell already stores, including a shared string's own text or an ISO 8601 date cell's serial, leaves the worksheet unchanged; edits may load the shared-string table to compare, and an entry that cannot be decoded counts as changed. Protections still apply. |
| Blank values | Value and type are cleared; the cell and its formatting remain. Clearing a missing cell changes nothing. |
| Save without edits | The entire original archive is returned unchanged. |

The ZIP writer replaces changed worksheet records in their original physical
order, without adding obsolete copies or gaps to a contiguous archive. Untouched
local records and any pre-existing opaque prefixes or gaps are retained. Repeated
saves do not accumulate old worksheet copies; the file size varies with the new
payloads. This API does not securely erase old values from shared strings, caches,
other package parts, copies, or filesystem history.

Explicit `save_compact`, `to_bytes_compact`, and `write_compact_to` remove obsolete
ZIP records. Untouched active local headers, compressed bytes, and descriptors
remain unchanged; their central-directory offsets are adjusted. Compaction
refuses, with `Error::Unsupported`, opaque ZIP prefixes or gaps and obsolete
records it cannot recognize or verify. It produces a smaller workbook when
obsolete records are present. Use it to remove the unused records left by
sheetpatch 0.2's append writer before opening those files in applications that
reject ZIP gaps. It does not securely erase copies or filesystem history.

Charts, pivot tables, VBA projects, and other parts are preserved as opaque data.
sheetpatch does not calculate formula results or refresh chart and pivot caches.
Recalculate formulas and refresh charts and pivot tables in Excel when cached
results must reflect changed inputs. The original workbook's calculation
settings are retained.

## Supported scope

- Existing `.xlsx`, `.xlsm`, `.xltx`, and `.xltm` OOXML packages, including strict
  and transitional SpreadsheetML and namespace-prefixed worksheets.
- ZIP32 archives. Accessed XML parts must use Stored or Deflate compression,
  be UTF-8 XML 1.0, and be at most 64 MiB, as must saved replacements. Edits
  that would exceed that limit are rejected before committing any worksheet
  changes or allocating the final replacement XML. Only
  XML's five predefined entities and character references are resolved,
  whatever features other dependencies enable in `quick-xml`. Other untouched
  compression methods are retained without decoding. ZIP patched-data entries can
  only be preserved untouched. Workbooks are held in memory. `Workbook::open`,
  `Workbook::from_reader`, and CLI standard input refuse input larger than the
  largest possible ZIP32 archive, about 8 GiB.
- ZIP member names must be UTF-8, and non-ASCII names also require the ZIP UTF-8
  flag in both headers. Without that flag, readers can interpret the same bytes
  as different names. Legacy filename encodings are unsupported; see the
  [ZIP encoding specification, Appendix D](https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT).
- sheetpatch rejects archives that other ZIP readers could interpret
  differently. These include archives with:
  - an end-of-central-directory signature after the real record with room for
    a complete end record before the end of the file, for example inside the
    archive comment
  - an earlier complete end record near the end of the file, for example in the
    last central entry's comment, whose directory starts at a central-directory
    header; libzip before 1.11 can select that record instead
  - duplicate member names, or names that are empty or contain NUL or a
    backslash, which some readers treat as `/`
  - Info-ZIP Unicode Path extra fields of any version that rename a member
  - conflicting local and central headers
  - overlapping records

  A save that would itself produce such an archive is refused with
  `Error::Unsupported`, as are compaction and `patch --check`. This case is
  rare. New offsets, checksums, or sizes, or records that the save moves to a
  new distance from the end of the file, can form another end record that a
  reader such as libzip before 1.11 could select. They can also form a ZIP64
  locator signature just before the end record. `write_to` and
  `write_compact_to` may already have written the local records when they
  refuse. `[Content_Types].xml` is found regardless of ASCII case, so
  case-variant duplicates are ambiguous.
- Explicit, sorted row and cell coordinates. Rows and cells without explicit
  coordinates return `Error::Unsupported`; duplicate, unsorted, or malformed
  coordinates return `Error::InvalidWorkbook`, as does other malformed or
  ambiguous worksheet structure, such as a cell with two values or a merge
  range that is not a range. Either error is returned before any change is
  applied.
- Unambiguous workbook metadata. Invalid sheet `state` or `date1904` values, more
  than one `workbookPr`, and duplicate worksheet targets are rejected when
  opening. `workbookPr` inside a markup-compatibility branch or a matching
  `mc:ProcessContent` wrapper is unsupported, since processing that content
  could change the date system. `sheets` and `sheet` elements inside a branch
  are also unsupported, since the sheets a reader lists would depend on the
  branch it selects. Mixed strict and transitional SpreadsheetML in
  workbook metadata, worksheets, or shared strings is unsupported, since
  ignoring the other dialect could omit data or bypass edit protections.
  XML nested deeper than 256 elements is unsupported. So is XML with more than
  128 namespace declarations on the elements open at once. The count includes
  declarations that a nested declaration of the same prefix overrides, but not
  declarations of the reserved `xml` prefix.
- Formula cells and shared, array, or data-table formula ranges are protected
  against overwriting. Existing formulas remain untouched. Formula creation,
  structural edits, style creation, and calculation are outside this version's scope.
- Excel table header cells are protected. An edit may rewrite a header's current
  value but not change it, since Excel requires header text to match the table's
  column names. Table bodies stay editable. Sheetpatch finds tables through
  the worksheet's table relationships. A malformed relationships part, or a
  table relationship pointing to a missing or malformed table, prevents changes
  to that worksheet. A sheet with no table relationships has no protected table
  headers.
- Written error values must be one of Excel's error codes: `#NULL!`, `#DIV/0!`,
  `#VALUE!`, `#REF!`, `#NAME?`, `#NUM!`, `#N/A`, `#GETTING_DATA`, `#SPILL!`,
  `#CALC!`, `#FIELD!`, `#BLOCKED!`, `#CONNECT!`, `#BUSY!`, `#UNKNOWN!`,
  `#PYTHON!`, or `#EXTERNAL!`. Reads return any stored error token.
- ISO 8601 date cells (`t="d"`) read as numeric serials. Rewriting one with its
  current serial leaves it unchanged; a different number is stored as a plain
  number. Valid values without a serial, with a UTC offset other than `Z` or a
  date before the workbook's epoch, return `Error::Unsupported` on read;
  malformed values return `Error::InvalidWorkbook`.
- Cells with value metadata (`vm`, including linked and rich data types) are
  preserved; edits that would change their scalar value or representation are
  refused so metadata cannot remain attached to a replacement value.
- Cells with cell metadata (`cm`) are also protected against changes, since
  their metadata can require removal when values are edited or cleared.
  Metadata-specific edit rules are not interpreted. Reads and exact no-op
  writes remain available.
- Merged cells can be edited through their top-left anchor. Other cells in a
  merged range are protected.
- Cell values, formulas, and merged ranges inside unsupported XML containers,
  and a worksheet whose only `sheetData` is inside one, are refused with
  `Error::Unsupported` when accessing that worksheet, so hidden content cannot
  bypass these protections.
- Unfamiliar XML inside a value payload is protected against replacement;
  unfamiliar cell attributes and sibling elements are preserved.
- String reads refuse hidden text in unsupported XML containers, which would
  otherwise produce partial values. They also refuse multiple text elements
  within a single rich-text run, since spreadsheet readers can interpret them
  differently. In the shared-string table such an entry fails only reads of the
  cells that use it. An `si` hidden in another element fails every
  shared-string read, since it could shift later indices. Edits also refuse
  inline strings with hidden rich text, so content that sheetpatch cannot
  interpret is preserved.
- Text with an unpaired UTF-16 surrogate escape, such as `_xD83D_` alone, is
  valid but cannot be returned as a Rust string, so reading it returns
  `Error::Unsupported`; it is never replaced with U+FFFD. In the shared-string
  table only that entry is refused, with a message naming the part and the
  entry's index (`part "xl/sharedStrings.xml": string 1: …`). Rewriting a cell
  that uses it counts as a change, and an edit of a table header cell that uses
  it fails with the same error. A sheet name with such an escape makes opening
  the workbook return `Error::Unsupported`, naming the sheet's position.
- Legacy `.xls` and password-encrypted workbooks (OLE compound files) are
  detected and return `Error::Unsupported`, as do binary `.xlsb`, encrypted ZIP
  entries, ZIP64, multi-disk ZIP, and XML DTDs. Digitally signed OOXML packages
  can be opened and copied unchanged, but editing is refused to avoid
  invalidating signatures.

## Dependencies and checks

The crate has four direct dependencies and a fifth on Linux. XML parsing,
compression, and `rustix` disable default features.

- [`quick-xml`](https://docs.rs/quick-xml/0.42.0/quick_xml/) parses XML with namespace support.
- [`flate2`](https://docs.rs/flate2/1.1.10/flate2/) compresses and decompresses Deflate data in pure Rust.
- [`crc32fast`](https://docs.rs/crc32fast/1.5.4/crc32fast/) computes ZIP CRC-32 checksums.
- [`memchr`](https://docs.rs/memchr/2.8.3/memchr/) searches ZIP records, worksheet text, and patch rows.
- [`rustix`](https://docs.rs/rustix/1.1.6/rustix/), on Linux only with its `fs`
  and `std` features, reads a file's access ACL for saves, so the crate can keep
  `forbid(unsafe_code)`.

The CLI and tests add no Rust dependencies. The crate handles ZIP records itself
so untouched records can stay unchanged.

The code follows the
[Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html).
`rustfmt.toml` and the Clippy lints configured in `Cargo.toml` and `src/lib.rs`
check the rules those tools can detect; the guide's import grouping needs a
nightly rustfmt.

```sh
cargo fmt --check
cargo +nightly fmt --all -- --check --config imports_granularity=Module,format_macro_matchers=true
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets --all-features
cargo test --locked --lib --features quick-xml/escape-html
cargo test --locked --doc --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --locked --all-features --no-deps
cargo build --locked --release --all-targets --all-features
cargo package --locked
```

GitHub CI runs for pull requests, pushes to `main` and `v*` tags, manual
dispatch, and a weekly schedule. A newer push to a pull request cancels its
superseded run, and other runs always complete. CI treats warnings as errors.
Runs other than the weekly schedule include these checks:

- Formatting, including import grouping with a pinned nightly rustfmt, Clippy
  for the host and the Windows MSVC target, and documentation.
- Tests on Linux, macOS, and Windows with stable Rust, and on Linux with the
  minimum supported Rust 1.88.0. Each run repeats the library tests with
  `quick-xml`'s `escape-html` feature, which another dependency could enable.
- A package job that builds release targets, runs the benchmark's correctness
  checks with one sample of a fast operation subset, and verifies
  `cargo package` and a publishing dry run. It then tests, installs, and
  inspects the extracted package.
- An independent LibreOffice export, edit, and reopen check on Linux.

Every run, including the weekly one, checks Cargo.lock and fuzz/Cargo.lock
against the RustSec database with `cargo audit` and fails on vulnerable,
unsound, or yanked dependencies. Every run also exercises fresh, recorded property-test seeds and
bounded coverage-guided fuzzing. Scheduled runs extend those checks, and
scheduled and manual runs record performance and peak memory. The aggregate
`CI` check requires every job to succeed. Actions are pinned to full commit
hashes, and workflow permissions are read-only. Dependabot checks Cargo
dependencies in both the crate and fuzz workspaces, plus GitHub Actions, weekly.

The independent `fuzz/` workspace contains seeded `workbook`, `worksheet`,
`text`, `shared_strings`, and `package_parts` targets. They exercise malformed
ZIP and XML, scalar text round trips, streaming-read equivalence, successful-save
readability, and preservation of untouched parts. Structured targets put mutated
shared strings and package metadata inside valid ZIPs, so mutation reaches those
parsers without first repairing ZIP checksums. Fuzzing has its own lockfile and
development dependencies; these do not enter the library or published crate.
`cargo test --locked --manifest-path fuzz/Cargo.toml --lib` checks that these
fixtures reach the intended parsers. To reproduce a local run:

```sh
cargo install cargo-fuzz --version 0.13.2 --locked
cargo +nightly-2026-10-22 fuzz run worksheet -- -seed=20261101 -max_total_time=60 -max_len=65536 -rss_limit_mb=2048 -timeout=15
```

CI retains the seed, evolved corpora, and any failure artifacts. Rerun a
failure with `cargo +nightly-2026-10-22 fuzz run TARGET PATH_TO_ARTIFACT`.

Preservation tests build workbook archives and use a separate test ZIP reader to
compare decompressed payloads, compressed streams, and central-directory metadata
for charts, pivot caches, macros, styles, shared strings, and custom parts. They also
cover unknown XML within edited worksheets, formula protection, namespace handling,
invalid inputs, and atomic saves. Deterministic randomized property tests check
reads after writes, saved archives, and protection guards against an independent
model of each generated workbook. Set `SHEETPATCH_PROPERTY_SEED` and
`SHEETPATCH_PROPERTY_CASES` to explore other inputs. These checks verify byte
preservation. They do not launch Excel or execute VBA. A checked-in
LibreOffice-exported workbook adds coverage for real worksheet layouts, styles,
shared strings, and cached formulas. An optional independent round-trip check
requires installed LibreOfficeKit:

```sh
cargo test --test libreoffice -- --ignored
```

The ignored test exports a workbook, applies CLI edits, and verifies both normal
and compacted files through LibreOffice. It runs on Unix and adds no Rust
dependency.

## Performance

Batch edits with `set_cells` or `apply_edits` so each affected worksheet is
parsed once. For repeated reads, retain a `WorksheetView`; `cell_contents`
streams existing cells without building an address list or a result vector.
Range iteration skips unrelated rows and most unrelated columns, and ordered
batch reads reuse the index position while preserving duplicate addresses and
blank results.

Read batches limit the cell count, not the total text bytes. Each repeated
request holds its own copy of the value and formula. Result slots and text
copies use fallible allocations, but parsing and dependencies may still allocate
infallibly. Consume streaming results as they arrive, or use smaller batches
when values are large.

Saves stream unchanged ZIP records and compress one changed part at a time.
A changed Deflate part larger than 2 MiB is compressed on up to eight threads by
default, including the calling thread. `set_compression_threads` lets
applications limit those threads when saving several workbooks concurrently.

See the [performance guide](https://github.com/Cameron-Lyons/sheetpatch/blob/main/PERFORMANCE.md)
for implementation details, reproducible benchmark commands, and measurement
history. The published crate also includes the guide.

sheetpatch is available under the MIT license.
