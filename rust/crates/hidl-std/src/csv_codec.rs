//! `std.csv`: comma-separated text to lists of rows and back.
//!
//! Parsed cells are always text. With a header row each record is a map keyed
//! by the header, otherwise a list of cells.

use crate::json::{TOO_LARGE, class_id, data_field, field_limit};
use crate::support::*;

#[derive(Clone, Copy)]
struct Dialect {
    headers: bool,
    delimiter: u8,
    trim: bool,
}

// Another name here has to go into `library::OPTIONS` of the compiler, or the check refuses it.
fn dialect(h: &Heap, a: &[V], context: &str) -> Result<Dialect> {
    let mut out = Dialect {
        headers: true,
        delimiter: b',',
        trim: false,
    };
    if !present(a, 1) {
        return Ok(out);
    }
    for (key, value) in pairs(h, &a[1])? {
        match (key.as_str(), &value) {
            ("headers", V::Bool(b)) => out.headers = *b,
            ("trim", V::Bool(b)) => out.trim = *b,
            ("delimiter", V::Text(s)) => match s.as_str().as_bytes() {
                &[d] if d.is_ascii() && !matches!(d, b'"' | b'\r' | b'\n') => out.delimiter = d,
                _ => return Err(fail(context, "the delimiter must be one ASCII character")),
            },
            _ => return Err(fail(context, format!("unsupported option `{key}`"))),
        }
    }
    Ok(out)
}

fn parse(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "csv.parse";
    arity(a, 1, 2)?;
    let options = dialect(h, a, CONTEXT)?;
    let source = text(a, 0)?;
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut reader = ::csv::ReaderBuilder::new()
        .delimiter(options.delimiter)
        .has_headers(false)
        // With a header every record must match its width.
        .flexible(!options.headers)
        .trim(if options.trim {
            ::csv::Trim::All
        } else {
            ::csv::Trim::None
        })
        .from_reader(source.as_bytes());
    let limits = limits();
    let mut count = 0usize;
    let mut header: Option<Vec<String>> = None;
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|e| fail(CONTEXT, e))?;
        count = count.saturating_add(record.len() + 1);
        if count > limits.items {
            return Err(TOO_LARGE);
        }
        if options.headers && header.is_none() {
            if record.len() > field_limit(limits) {
                return Err(TOO_LARGE);
            }
            let mut names = Vec::new();
            for name in record.iter() {
                let name = name.to_owned();
                if names.contains(&name) {
                    return Err(fail(CONTEXT, format!("duplicate column `{name}`")));
                }
                names.push(name);
            }
            header = Some(names);
            continue;
        }
        let row = match &header {
            Some(names) => {
                let mut entries = Vec::new();
                for (name, cell) in names.iter().zip(record.iter()) {
                    entries.push((name.clone(), string(cell)?));
                }
                map_of(h, entries)?
            }
            None => {
                let mut cells = Vec::new();
                for cell in record.iter() {
                    cells.push(string(cell)?);
                }
                list_of(h, cells)?
            }
        };
        rows.push(row);
    }
    list_of(h, rows)
}

fn cell(value: &V) -> Result<String> {
    const CONTEXT: &str = "csv.stringify";
    Ok(match value {
        V::Null => String::new(),
        V::Bool(b) => b.to_string(),
        V::Int(n) => n.to_string(),
        V::F32(n) if n.is_finite() => format!("{n:?}"),
        V::F64(n) if n.is_finite() => format!("{n:?}"),
        V::Text(s) => s.as_str().to_owned(),
        V::Frames(n) => format!("{n}fr"),
        V::Px(n) => format!("{n}px"),
        V::Pt(n) => format!("{n}pt"),
        V::Em(n) => format!("{n}em"),
        V::Percent(n) => format!("{n}%"),
        V::Degrees(n) => format!("{n}deg"),
        V::Milliseconds(n) => format!("{n}ms"),
        V::Seconds(n) => format!("{n}s"),
        V::Version([x, y, z]) => format!("{x}.{y}.{z}"),
        _ => return Err(fail(CONTEXT, "a cell can only contain a single scalar value")),
    })
}

/// The data fields of a map, object or class instance row.
fn columns(h: &Heap, row: &V) -> Result<Vec<(String, V)>> {
    let instance = match row {
        V::Object(o) => class_id(h.object(*o)?).is_some(),
        V::Map(_) => false,
        _ => {
            return Err(fail(
                "csv.stringify",
                "rows must be all maps or all lists",
            ));
        }
    };
    let is_object = matches!(row, V::Object(_));
    let mut entries = pairs(h, row)?;
    entries.retain(|(key, value)| !is_object || data_field(h, instance, key, value));
    Ok(entries)
}

fn stringify(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "csv.stringify";
    arity(a, 1, 2)?;
    let options = dialect(h, a, CONTEXT)?;
    let rows = list(h, &a[0])?;
    let mut writer = ::csv::WriterBuilder::new()
        .delimiter(options.delimiter)
        .flexible(true)
        .from_writer(Vec::new());
    let limits = limits();
    if rows.len() > limits.items {
        return Err(TOO_LARGE);
    }
    let mut written = 0usize;
    let mut write = |record: Vec<String>| -> Result<()> {
        written = record
            .iter()
            .fold(written, |n, cell| n.saturating_add(cell.len() + 1));
        if written > limits.text_bytes {
            return Err(TOO_LARGE);
        }
        writer
            .write_record(&record)
            .map_err(|e| fail(CONTEXT, e))
    };
    if matches!(rows.first(), Some(V::Object(_) | V::Map(_))) {
        let header: Vec<String> = columns(h, &rows[0])?
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        if options.headers {
            write(header.clone())?;
        }
        for row in rows {
            let entries = columns(h, row)?;
            if let Some((key, _)) = entries.iter().find(|(key, _)| !header.contains(key)) {
                return Err(fail(
                    CONTEXT,
                    format!("column `{key}` isn't in the first row"),
                ));
            }
            let mut record = Vec::with_capacity(header.len());
            for name in &header {
                record.push(match entries.iter().find(|(key, _)| key == name) {
                    Some((_, value)) => cell(value)?,
                    None => String::new(),
                });
            }
            write(record)?;
        }
    } else {
        for row in rows {
            let record = list(h, row)?
                .iter()
                .map(cell)
                .collect::<Result<Vec<_>>>()?;
            write(record)?;
        }
    }
    let bytes = writer.into_inner().map_err(|e| fail(CONTEXT, e.error()))?;
    let out = String::from_utf8(bytes).map_err(|e| fail(CONTEXT, e))?;
    string(out)
}

const PURE: &[Export] = &[
    export_opt!("csv.parse"(source: "text", options: "map?") -> "list" => parse),
    export_opt!("csv.stringify"(rows: "list", options: "map?") -> "text" => stringify),
];

pub(crate) const GROUPS: &[Group] = &[(&[], PURE)];

pub(crate) const DOCS: &[Doc] = &[
    (
        "csv.parse",
        "Parse CSV text to a list. With a type, `let sales: list<Sale> = csv.parse(text)`, each row becomes a struct, otherwise a map with the header names or a list. Options: `headers` (`false` if there is no header row), `delimiter`, `trim` (remove spaces around values).",
    ),
    ("csv.stringify", "Encode a list of maps or lists as CSV text. Options: `headers`, `delimiter`, `trim`."),
];
