//! What a test with parameters is given. It asks for one value after the other, see `hidl_compiler::made_up`, and each answer
//! comes from choices: the third of five cases, the seventh size. So a round is no more than the list of its choices. It can be
//! done again, be made smaller, or lead to the next one.
use fastrand::Rng;
use hidl_runtime::{Value, bindings::Error};

/// So many choices make up a round. Behind them everything is as simple as it can be, so that a tree of trees has an end.
const MOST: usize = 256;
/// So far a number goes that has no range.
const FAR: i64 = 1_000_000_000;
/// So long a text or a list gets.
const LONGEST: u64 = 16;
/// The simple ones stand in front.
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 _-.,:;!?'\"\\/|()[]{}<>&%$#@*+=~^`\t\näöüßéñЖ中🙂";

/// Where the choices of a round come from.
pub(crate) enum How {
    /// They are given, and what they don't say is as simple as it can be.
    Kept(Vec<u64>),
    /// Each number is the first of its range.
    First,
    /// Each number is the last of its range.
    Last,
    Any(Rng),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    chosen: u64,
    of: u64,
}

pub(crate) struct Round {
    how: How,
    pub choices: Vec<Choice>,
    /// Whether there are more values than anybody could go through.
    pub is_endless: bool,
    /// Whether the test goes on once it has its values.
    runs: bool,
    /// Whether all values were there, so that whatever fails from then on is the fault of the test.
    pub has_begun: bool,
    /// Each parameter and its value, as people read them.
    pub told: Vec<String>,
}

fn nothing_fits() -> Error {
    Error::Failed("Nothing lies in the range".into())
}

/// One of so many, and the first ones more often.
fn small(rng: &mut Rng, of: u64) -> u64 {
    match of {
        0..=20 => rng.u64(..of.max(1)),
        _ if rng.bool() => rng.u64(..of),
        _ => ((of as f64).powf(rng.f64()) - 1.0) as u64,
    }
}

impl Round {
    pub(super) fn new(how: How, runs: bool) -> Self {
        Self { how, choices: vec![], is_endless: false, runs, has_begun: false, told: vec![] }
    }

    /// What was chosen.
    pub(super) fn chosen(&self) -> Vec<u64> {
        self.choices.iter().map(|choice| choice.chosen).collect()
    }

    /// The choices of the round behind this one, if all of them are gone through in turn.
    pub(super) fn next(&self) -> Option<Vec<u64>> {
        let at = self.choices.iter().rposition(|choice| choice.chosen + 1 < choice.of)?;
        let mut next = self.chosen();
        next.truncate(at + 1);
        next[at] += 1;
        Some(next)
    }

    /// Chooses one of so many. `end` is the one that stands for the end of a range, if that is wanted now.
    fn choose(&mut self, of: u64, end: Option<u64>, any: impl FnOnce(&mut Rng) -> u64) -> u64 {
        let at = self.choices.len();
        if at >= MOST {
            self.is_endless = true;
            return 0;
        }
        let chosen = match (&mut self.how, end) {
            (How::Kept(kept), _) => kept.get(at).copied().unwrap_or(0),
            (_, Some(end)) => end,
            (How::First, None) => 0,
            (How::Last, None) => of - 1,
            (How::Any(rng), None) => any(rng),
        };
        let chosen = chosen.min(of - 1);
        self.choices.push(Choice { chosen, of });
        chosen
    }

    /// Whether an end of a range is wanted now, and then whether it is the last one.
    fn at_end(&mut self) -> Option<bool> {
        match &mut self.how {
            How::Kept(_) => None,
            How::First => Some(false),
            How::Last => Some(true),
            How::Any(rng) => (rng.u8(..8) == 0).then(|| rng.bool()),
        }
    }

    /// A whole number, first the size and then the sign, so that those near 0 are the simple ones.
    fn whole(&mut self, first: Option<i64>, last: Option<i64>) -> Result<i64, Error> {
        let (low, high) = match (first, last) {
            (None, None) => (-FAR, FAR),
            (Some(first), None) => (first, first.max(0).saturating_add(FAR)),
            (None, Some(last)) => (last.min(0).saturating_sub(FAR), last),
            (Some(first), Some(last)) => (first, last),
        };
        if low > high {
            return Err(nothing_fits());
        }
        let nearest = if low > 0 || high < 0 { low.unsigned_abs().min(high.unsigned_abs()) } else { 0 };
        let farthest = low.unsigned_abs().max(high.unsigned_abs());
        let end = self.at_end().map(|is_last| match (is_last, first, last) {
            (true, ..) => high,
            // Without a first one there is nothing to stay in, and then it is the simplest.
            (false, None, _) => high.min(0),
            (false, ..) => low,
        });
        let of = (farthest - nearest).saturating_add(1);
        let size = i128::from(nearest + self.choose(of, end.map(|end| end.unsigned_abs() - nearest), |rng| small(rng, of)));
        let fits = |number: i128| (i128::from(low)..=i128::from(high)).contains(&number);
        let is_below = match (fits(size), size != 0 && fits(-size)) {
            (true, true) => self.choose(2, end.map(|end| u64::from(end < 0)), |rng| rng.u64(..2)) == 1,
            (is_above, _) => {
                // There is always a second choice, so that those behind it stay where they are when the size changes.
                self.choose(1, None, |_| 0);
                !is_above
            }
        };
        Ok(if is_below { -size } else { size } as i64)
    }

    /// Any other number. A `f32` is one that such a number can be.
    fn real(&mut self, first: Option<f64>, last: Option<f64>, takes_last: bool, is_short: bool) -> Result<f64, Error> {
        let near = |number: f64| if is_short { f64::from(number as f32) } else { number };
        let before = |number: f64| if is_short { f64::from((number as f32).next_down()) } else { number.next_down() };
        let [first, last] = [first, last].map(|end| end.filter(|end| !end.is_infinite()).map(near));
        let last = if takes_last { last } else { last.map(before) };
        let (low, high) = match (first, last) {
            (None, None) => (-FAR as f64, FAR as f64),
            (Some(first), None) => (first, first.max(0.0) + FAR as f64),
            (None, Some(last)) => (last.min(0.0) - FAR as f64, last),
            (Some(first), Some(last)) => (first, last),
        };
        // An end that is no number has nothing beside it either.
        if !(low <= high) {
            return Err(nothing_fits());
        }
        if low == high {
            return Ok(low);
        }
        self.is_endless = true;
        let ends: Vec<f64> = [first, last].into_iter().flatten().collect();
        let (from, to) = (low.ceil() as i64, high.floor() as i64);
        let whole = if from <= to { Some((first.map(|_| from), last.map(|_| to))) } else { None };
        let end = self.at_end();
        // A whole number, one between two of them, or an end of the range.
        let way = match end {
            Some(_) if !ends.is_empty() => Some(2),
            Some(_) => Some(0),
            None => None,
        };
        let number = match self.choose(if ends.is_empty() { 2 } else { 3 }, way, |rng| rng.u64(..2)) {
            2 => {
                let last = ends.len() as u64 - 1;
                ends[self.choose(last + 1, end.map(|is_last| if is_last { last } else { 0 }), |rng| rng.u64(..=last)) as usize]
            }
            0 if let Some((from, to)) = whole => self.whole(from, to)? as f64,
            _ if high - low < 1.0 => low + (high - low) * self.part(),
            _ => self.whole(first.map(|_| low.floor() as i64), last.map(|_| to))? as f64 + self.part(),
        };
        Ok(near(number.clamp(low, high)).clamp(low, high))
    }

    /// Something from 0 to less than 1.
    fn part(&mut self) -> f64 {
        self.choose(1000, None, |rng| rng.u64(..1000)) as f64 / 1000.0
    }

    /// How long a text or a list is.
    fn length(&mut self) -> u64 {
        self.is_endless = true;
        self.choose(LONGEST + 1, None, |rng| if rng.u8(..4) == 0 { rng.u64(..=LONGEST) } else { rng.u64(..=4) })
    }

    fn text(&mut self) -> String {
        let all = LETTERS.chars().count() as u64;
        let length = self.length();
        let letters = (0..length).map(|_| self.choose(all, None, |rng| if rng.bool() { rng.u64(..26) } else { rng.u64(..all) }));
        letters.filter_map(|at| LETTERS.chars().nth(at as usize)).collect()
    }

    /// The answer to what the test asks for.
    pub(super) fn answer(&mut self, asked: &[Value]) -> Result<Value, Error> {
        let [Value::Text(what), first, last, Value::Bool(takes_last)] = asked else { return Err(Error::WrongKind) };
        let takes_last = *takes_last;
        let real = |round: &mut Self, scale: f64, is_short: bool| {
            let [first, last] = [first, last].map(|end| number(end).map(|number| number / scale));
            round.real(first, last, takes_last, is_short).map(|number| number * scale)
        };
        let whole = |round: &mut Self| {
            let first = match first {
                &Value::Int(first) => Some(first),
                first => number(first).map(|first| first.ceil() as i64),
            };
            let last = match (last, takes_last) {
                (&Value::Int(last), true) => Some(last),
                (&Value::Int(last), false) => Some(last.checked_sub(1).ok_or_else(nothing_fits)?),
                (last, true) => number(last).map(|last| last.floor() as i64),
                (last, false) => number(last).map(|last| last.ceil() as i64 - 1),
            };
            round.whole(first, last)
        };
        let lane = |round: &mut Self| round.real(None, None, true, true).map(|number| number as f32);
        Ok(match what.as_str() {
            "int" => Value::Int(whole(self)?),
            "f32" => Value::F32(real(self, 1.0, true)? as f32),
            "float" => Value::F64(real(self, 1.0, false)?),
            "bool" => Value::Bool(self.choose(2, None, |rng| rng.u64(..2)) == 1),
            "text" => Value::Text(self.text().into()),
            "vec2" => Value::Vec2([lane(self)?, lane(self)?]),
            "vec3" => Value::Vec3([lane(self)?, lane(self)?, lane(self)?]),
            "vec4" => Value::Vec4([lane(self)?, lane(self)?, lane(self)?, lane(self)?].into()),
            "px" => Value::Px(real(self, 1.0, false)?),
            "pt" => Value::Pt(real(self, 1.0, false)?),
            "em" => Value::Em(real(self, 1.0, false)?),
            "%" => Value::Percent(real(self, 1.0, false)?),
            "deg" => Value::Degrees(real(self, 1.0, false)?),
            "fr" => Value::Frames(whole(self)?),
            // Whole seconds are simpler than whole milliseconds.
            "ms" | "s" => Value::Milliseconds(real(self, 1000.0, false)?),
            "case" => {
                let &Value::Int(of) = last else { return Err(Error::Argument(2)) };
                let of = of.max(1) as u64;
                Value::Int(self.choose(of, None, |rng| rng.u64(..of)) as i64)
            }
            "length" => Value::Int(self.length() as i64),
            "begin" => {
                self.has_begun = true;
                Value::Bool(self.runs)
            }
            "tell" => {
                let (Value::Text(name), Value::Text(value)) = (first, last) else { return Err(Error::Argument(1)) };
                self.told.push(format!("{name}: {value}"));
                Value::Null
            }
            _ => return Err(Error::Argument(0)),
        })
    }
}

/// The number in a value, whatever its unit is.
fn number(value: &Value) -> Option<f64> {
    Some(match *value {
        Value::Int(number) | Value::Frames(number) => number as f64,
        Value::F32(number) => f64::from(number),
        Value::Seconds(number) => number * 1000.0,
        Value::F64(number)
        | Value::Px(number)
        | Value::Pt(number)
        | Value::Em(number)
        | Value::Percent(number)
        | Value::Degrees(number)
        | Value::Milliseconds(number) => number,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All that comes out for one thing asked, in turn.
    fn all(asked: &[Value]) -> Vec<Value> {
        let mut found = vec![];
        let mut kept = Some(vec![]);
        while let Some(choices) = kept {
            let mut round = Round::new(How::Kept(choices), false);
            found.push(round.answer(asked).expect("a value"));
            assert!(!round.is_endless);
            kept = round.next();
        }
        found
    }

    fn asked(what: &str, first: Value, last: Value, takes_last: bool) -> [Value; 4] {
        [Value::Text(what.into()), first, last, Value::Bool(takes_last)]
    }

    fn whole(first: i64, last: i64) -> Vec<i64> {
        let found = all(&asked("int", Value::Int(first), Value::Int(last), true));
        found.into_iter().map(|value| if let Value::Int(number) = value { number } else { panic!("{value:?}") }).collect()
    }

    #[test]
    fn numbers_near_zero_come_first() {
        assert_eq!(whole(-3, 2), [0, 1, -1, 2, -2, -3]);
        assert_eq!(whole(5, 7), [5, 6, 7]);
        assert_eq!(whole(-7, -5), [-5, -6, -7]);
        assert_eq!(whole(4, 4), [4]);
        assert_eq!(all(&asked("int", Value::Int(0), Value::Int(3), false)).len(), 3);
    }

    #[test]
    fn a_range_without_a_number_has_no_value() {
        for (first, last, takes_last) in [(3, 2, true), (0, 0, false), (0, i64::MIN, false)] {
            let mut round = Round::new(How::First, true);
            assert!(round.answer(&asked("int", Value::Int(first), Value::Int(last), takes_last)).is_err());
        }
        let mut round = Round::new(How::First, true);
        assert!(round.answer(&asked("float", Value::F64(f64::NAN), Value::F64(1.0), true)).is_err());
    }

    #[test]
    fn the_ends_of_a_range_are_reached_and_never_passed() {
        let any = |seed: u64| How::Any(Rng::with_seed(seed));
        let ranges = [(-2.5, 7.25), (0.0, 1.0), (0.1, 0.3), (5.0002, 5.0004), (-1e18, 1e18), (f64::from(f32::MAX), f64::MAX)];
        for (what, first, last) in ranges.into_iter().flat_map(|(first, last)| [("float", first, last), ("f32", first, last)]) {
            if what == "f32" && last > f64::from(f32::MAX) {
                continue;
            }
            for takes_last in [true, false] {
                let asked = asked(what, Value::F64(first), Value::F64(last), takes_last);
                let near = |number: f64| if what == "f32" { f64::from(number as f32) } else { number };
                let get = |how| number(&Round::new(how, true).answer(&asked).expect("a value")).expect("a number");
                assert_eq!(get(How::First), near(first));
                assert_eq!(get(How::Last) == near(last), takes_last);
                for number in (0..500).map(|seed| get(any(seed))) {
                    assert!(near(first) <= number && (number < near(last) || takes_last && number == near(last)), "{what} {number}");
                }
            }
        }
        for seed in 0..500 {
            let number = Round::new(any(seed), true).answer(&asked("int", Value::Int(i64::MIN), Value::Int(i64::MAX), true));
            assert!(matches!(number, Ok(Value::Int(_))));
        }
    }

    #[test]
    fn a_round_can_be_done_again() {
        let questions = [
            asked("int", Value::Null, Value::Null, true),
            asked("text", Value::Null, Value::Null, true),
            asked("vec3", Value::Null, Value::Null, true),
            asked("ms", Value::Milliseconds(0.0), Value::Milliseconds(90.0), true),
            asked("case", Value::Null, Value::Int(5), false),
        ];
        let answers = |round: &mut Round| questions.iter().map(|asked| format!("{:?}", round.answer(asked))).collect::<Vec<_>>();
        for seed in 0..100 {
            let mut round = Round::new(How::Any(Rng::with_seed(seed)), true);
            let first = answers(&mut round);
            let again = answers(&mut Round::new(How::Kept(round.chosen()), true));
            assert_eq!(first, again);
        }
    }

    #[test]
    fn what_a_round_does_not_say_is_simple() {
        let mut round = Round::new(How::Kept(vec![]), true);
        assert_eq!(round.answer(&asked("int", Value::Null, Value::Null, true)).ok(), Some(Value::Int(0)));
        assert_eq!(round.answer(&asked("text", Value::Null, Value::Null, true)).ok(), Some(Value::Text("".into())));
        assert_eq!(round.answer(&asked("float", Value::F64(0.5), Value::F64(9.5), true)).ok(), Some(Value::F64(1.0)));
    }

    #[test]
    fn a_round_ends_whatever_the_test_asks_for() {
        let mut round = Round::new(How::Last, true);
        for _ in 0..MOST {
            round.answer(&asked("length", Value::Null, Value::Null, true)).expect("a length");
        }
        assert_eq!(round.answer(&asked("length", Value::Null, Value::Null, true)).ok(), Some(Value::Int(0)));
    }
}
