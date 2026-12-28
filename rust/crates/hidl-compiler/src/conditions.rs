//! Conditions on the values of a component, as in `@when(kind == ranged && !jumps)`: names of its other values, `==`, `!=`,
//! `<`, `<=`, `>`, `>=`, `!`, `&&`, `||` and brackets. The rules of the engine's components are written in the same words, and
//! an editor asks here too, so that all of them say the same.

/// What a value is now, as a document writes it, and the cases if it is one of an enum.
pub type Now<'a> = (&'a str, Option<&'a [&'a str]>);

/// Whether `condition` is so with the values that `value` has for the names. `None` where that can't be told, as with a name
/// or a word that isn't there, or a value that nobody knows.
pub fn holds<'a>(condition: &str, value: &dyn Fn(&str) -> Option<Now<'a>>) -> Option<bool> {
    let mut reader = Reader { rest: condition, value };
    let result = reader.either()?;
    reader.rest.trim().is_empty().then_some(result)
}

/// The names that a condition asks for, in its order.
pub fn names(condition: &str) -> Vec<&str> {
    let mut reader = Reader { rest: condition, value: &|_| None };
    let mut names = vec![];
    loop {
        while ["(", ")", "!", "&&", "||"].iter().any(|sign| reader.takes(sign)) {}
        let Some(name) = reader.word() else { return names };
        names.push(name);
        if SIGNS.iter().any(|sign| reader.takes(sign)) {
            reader.word();
        }
    }
}

/// The longer ones come first, since `<=` begins like `<`.
const SIGNS: [&str; 6] = ["==", "!=", "<=", ">=", "<", ">"];

struct Reader<'c, 'v, 'a> {
    rest: &'c str,
    value: &'v dyn Fn(&str) -> Option<Now<'a>>,
}

impl<'c> Reader<'c, '_, '_> {
    fn takes(&mut self, sign: &str) -> bool {
        let rest = self.rest.trim_start().strip_prefix(sign);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    /// A name, a number or a text in its quotes.
    fn word(&mut self) -> Option<&'c str> {
        let rest = self.rest.trim_start();
        let end = if rest.starts_with('"') {
            let mut escaped = false;
            let closes = |(_, ch): &(usize, char)| {
                let closes = *ch == '"' && !escaped;
                escaped = *ch == '\\' && !escaped;
                closes
            };
            rest.char_indices().skip(1).find(closes)?.0 + 1
        } else {
            let sign = usize::from(rest.starts_with('-'));
            let more = |ch: char| !(ch.is_alphanumeric() || matches!(ch, '_' | '.'));
            rest[sign..].find(more).map_or(rest.len(), |at| sign + at)
        };
        let word = &rest[..end];
        self.rest = &rest[end..];
        (!word.is_empty()).then_some(word)
    }

    /// Both sides are read even if the first decides, since one that can't be told makes all of it unknown.
    fn either(&mut self) -> Option<bool> {
        let mut result = self.both()?;
        while self.takes("||") {
            result |= self.both()?;
        }
        Some(result)
    }

    fn both(&mut self) -> Option<bool> {
        let mut result = self.one()?;
        while self.takes("&&") {
            result &= self.one()?;
        }
        Some(result)
    }

    fn one(&mut self) -> Option<bool> {
        let mut turned = false;
        while self.takes("!") {
            turned = !turned;
        }
        if self.takes("(") {
            let result = self.either()?;
            return self.takes(")").then_some(result != turned);
        }
        let name = self.word()?;
        let now = (self.value)(name)?;
        let sign = if turned { None } else { SIGNS.into_iter().find(|sign| self.takes(sign)) };
        let Some(sign) = sign else { return Some(is_true(now.0)? != turned) };
        let wanted = self.word()?;
        match sign {
            "==" | "!=" => Some(is_same(now, wanted)? == (sign == "==")),
            _ => {
                let (now, wanted) = numbers(now.0, wanted)?;
                Some(match sign {
                    "<" => now < wanted,
                    "<=" => now <= wanted,
                    ">" => now > wanted,
                    _ => now >= wanted,
                })
            }
        }
    }
}

fn is_true(value: &str) -> Option<bool> {
    value.trim().parse().ok()
}

fn is_same((now, cases): Now<'_>, wanted: &str) -> Option<bool> {
    let now = now.trim();
    if let Some(cases) = cases {
        // A scene may have a case in quotes, or behind the name of its enum.
        let now = now.trim_matches('"').rsplit('.').next()?;
        return (cases.contains(&wanted) && cases.contains(&now)).then(|| now == wanted);
    }
    if wanted == "null" || now == "null" {
        return Some(now == wanted);
    }
    if wanted.starts_with('"') {
        return now.starts_with('"').then(|| now == wanted);
    }
    if let (Some(now), Some(wanted)) = (is_true(now), is_true(wanted)) {
        return Some(now == wanted);
    }
    let (now, wanted) = numbers(now, wanted)?;
    Some((now - wanted).abs() <= f64::from(f32::EPSILON) * now.abs())
}

/// Two numbers of the same kind.
fn numbers(now: &str, wanted: &str) -> Option<(f64, f64)> {
    let ((now, unit), (wanted, other)) = (measure(now)?, measure(wanted)?);
    (unit == other).then_some((now, wanted))
}

/// A number with its unit, a duration in thousandths of a second.
fn measure(value: &str) -> Option<(f64, &str)> {
    let value = value.trim();
    let end = value.rfind(|c: char| c.is_ascii_digit() || c == '.').map_or(0, |at| at + 1);
    let (digits, unit) = value.split_at(end);
    let number: f64 = digits.replace('_', "").parse().ok()?;
    match unit {
        "" | "deg" | "ms" | "fr" => Some((number, unit)),
        "s" => Some((number * 1000.0, "ms")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same list goes to the check of `@when`, and what that refuses has no answer here. Only `<` and its like do, since
    /// the rules of the engine's components are written with them.
    #[test]
    fn a_condition_is_worked_out_as_the_check_reads_it() {
        let rows = include_str!("../tests/conditions.tsv").lines().filter(|line| !line.is_empty() && !line.starts_with('#'));
        let rows: Vec<Vec<&str>> = rows.map(|line| line.split('\t').collect()).collect();
        let cases = |kind: &'static str| -> Option<Vec<&'static str>> {
            let (_, cases) = kind.strip_suffix('}')?.split_once('{')?;
            Some(cases.split(',').map(str::trim).collect())
        };
        let mut values = vec![("wait", None, "0.3s"), ("mass", None, "null")];
        let mut conditions = 0;
        for row in &rows {
            match row[..] {
                ["value", name, kind, now] => values.push((name, cases(kind), now)),
                [condition, "wrong"] if condition.contains(['<', '>']) => {
                    assert!(holds(condition, &|name| value(&values, name)).is_some(), "{condition}");
                }
                [condition, wanted] => {
                    let wanted = match wanted {
                        "yes" => Some(true),
                        "no" => Some(false),
                        "wrong" => None,
                        _ => panic!("{wanted:?} is no response to {condition}"),
                    };
                    assert_eq!(holds(condition, &|name| value(&values, name)), wanted, "{condition}");
                    conditions += 1;
                }
                _ => panic!("a row of another form: {row:?}"),
            }
        }
        assert!(conditions > 30 && values.iter().any(|(_, cases, _)| cases.is_some()), "the list has all of it");

        for (condition, wanted) in [
            ("wait == 300ms && wait != 301ms", Some(true)),
            ("wait == 0.3", None),
            ("wait < 1s", Some(true)),
            ("count < 0 && count >= -2", Some(true)),
            ("speed > 3 || speed <= 2.5", Some(false)),
            ("mass == null", Some(true)),
            ("mass != null", Some(false)),
            ("mass > 0", None),
            ("count == null", Some(false)),
            ("kind < ranged", None),
            ("", None),
        ] {
            assert_eq!(holds(condition, &|name| value(&values, name)), wanted, "{condition}");
        }
        assert_eq!(names("!(kind == melee) && speed >= 2 || flies"), ["kind", "speed", "flies"]);
    }

    fn value<'a>(values: &'a [(&str, Option<Vec<&'a str>>, &'a str)], name: &str) -> Option<Now<'a>> {
        values.iter().find(|(known, ..)| *known == name).map(|(_, cases, now)| (*now, cases.as_deref()))
    }
}
