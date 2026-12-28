//! What stopped a command before there was a program to report on, such as a mistake in `project.hor`, for `--message-format
//! json`. Those errors are texts made for people: `project.hor:3:5: error[C006]: …` with the line of the source below.
use hidl_services::lsp::json::Json;

#[derive(Debug, Default, PartialEq)]
struct Said {
    file: Option<String>,
    line: Option<usize>,
    col: Option<usize>,
    width: usize,
    code: Option<String>,
    message: String,
}

/// One line of JSON for each error in `text`, with the fields that every other diagnostic has.
pub(crate) fn json(text: &str) -> Vec<String> {
    read(text).into_iter().map(|said| {
        let text = |text: Option<&str>| text.map_or(Json::Null, Json::from);
        let number = |number: Option<usize>| number.map_or(Json::Null, Json::from);
        let mut o = Json::object();
        o.insert("code", text(said.code.as_deref()));
        o.insert("severity", Json::from("error"));
        o.insert("file", text(said.file.as_deref()));
        o.insert("line", number(said.line));
        o.insert("col", number(said.col));
        o.insert("end_line", number(said.line));
        o.insert("end_col", number(said.col.map(|col| col + said.width)));
        o.insert("message", Json::from(said.message.as_str()));
        for name in ["suggestion", "help", "cost"] {
            o.insert(name, Json::Null);
        }
        o.insert("hot", Json::Bool(false));
        o.insert("related", Json::array(vec![]));
        o.insert("fixes", Json::array(vec![]));
        String::from_utf8(o.to_bytes()).unwrap_or_default()
    }).collect()
}

fn read(text: &str) -> Vec<Said> {
    let mut all: Vec<Said> = vec![];
    for line in text.lines() {
        if let Some(said) = head(line) {
            all.push(said);
        } else if let Some(last) = all.last_mut().filter(|said| said.line.is_some()) {
            // The line of the source and the mark below it.
            let behind = line.trim_start().trim_start_matches(|c: char| c.is_ascii_digit()).trim_start().strip_prefix('|');
            match behind {
                Some(mark) if !mark.trim().is_empty() && mark.trim().bytes().all(|b| b == b'^') => last.width = mark.trim().len(),
                Some(_) => {}
                None => add(last, line),
            }
        } else {
            match all.last_mut() {
                Some(last) => add(last, line),
                None => all.push(alone(line)),
            }
        }
    }
    all
}

fn add(said: &mut Said, line: &str) {
    if !line.trim().is_empty() {
        said.message.push('\n');
        said.message.push_str(line);
    }
}

/// `scripts/a.hor:1:5: error[T010]: Expected int`.
fn head(line: &str) -> Option<Said> {
    let (place, rest) = line.split_once(": error[")?;
    let (code, message) = rest.split_once("]: ")?;
    let mut parts = place.rsplitn(3, ':');
    let (col, row, file) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?);
    Some(Said { file: Some(file.into()), line: Some(row), col: Some(col), width: 0, code: Some(code.into()), message: message.into() })
}

/// One without a place, as in `C005 options require project.hor`.
fn alone(line: &str) -> Said {
    let is_code = |word: &str| word.len() == 4 && word.starts_with(|c: char| c.is_ascii_uppercase()) && word[1..].bytes().all(|b| b.is_ascii_digit());
    match line.split_once(' ').filter(|(word, _)| word.is_ascii() && is_code(word)) {
        Some((code, message)) => Said { code: Some(code.into()), message: message.into(), ..Said::default() },
        None => Said { message: line.into(), ..Said::default() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_for_people_become_data() {
        let two = "m/project.hor:1:52: error[C006]: No field 'entyr'\n1 | project { entyr: M.main }\n  |           ^^^^^\nC:/m/a.hor:2:3: error[T010]: Expected int\nand more";
        let [first, second] = &read(two)[..] else { panic!("two") };
        assert_eq!((first.file.as_deref(), first.line, first.col, first.width), (Some("m/project.hor"), Some(1), Some(52), 5));
        assert_eq!((first.code.as_deref(), first.message.as_str()), (Some("C006"), "No field 'entyr'"));
        assert_eq!((second.file.as_deref(), second.line, second.message.as_str()), (Some("C:/m/a.hor"), Some(2), "Expected int\nand more"));
        assert_eq!(read("C005 options require project.hor"), [Said { code: Some("C005".into()), message: "options require project.hor".into(), ..Said::default() }]);
        assert_eq!(read("'m' isn't a project"), [Said { message: "'m' isn't a project".into(), ..Said::default() }]);
    }
}
