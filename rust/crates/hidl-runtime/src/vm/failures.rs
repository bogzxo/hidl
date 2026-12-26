//! `throw`, and what `catch (error)` gets.
use super::*;
use crate::Failure;

const TAKES: &str = "`throw` takes a text that says what went wrong, or an Error to pass one on";

impl Vm {
    /// What a script is told of a failure at `site`. What was passed on is what it was at first.
    pub fn failure(&self, reason: &Reason, site: Site) -> Failure {
        let known = match reason {
            Reason::Thrown(failure) => Some(failure),
            Reason::FailedAwait(why) => why.failure.as_ref(),
            _ => None,
        };
        if let Some(failure) = known.filter(|failure| !failure.file.is_empty()) {
            return Failure::clone(failure);
        }
        let source = &self.program.mir().files[Source(site.file as u32)];
        Failure {
            code: reason.code().to_owned(),
            message: reason.to_string(),
            file: source.path.clone(),
            line: 1 + source.text[..site.span.start].matches('\n').count(),
        }
    }

    /// The object for what unwound last.
    pub(super) fn caught_object(&mut self) -> Result<Value> {
        let (reason, site) = self.caught.take().ok_or(Reason::Invalid)?;
        let failure = self.failure(&reason, site);
        let object = self.heap.alloc_object()?;
        for (name, text) in [("message", failure.message), ("code", failure.code), ("file", failure.file)] {
            self.heap.set_field(object, name, Value::Text(Text::from(text)))?;
        }
        self.heap.set_field(object, "line", Value::Int(failure.line as i64))?;
        Ok(Value::Object(object))
    }

    /// Why a script fails that throws `value`.
    pub(super) fn thrown(&self, value: &Value) -> Reason {
        let failure = match value {
            Value::Text(text) => Some(Failure { message: text.as_str().to_owned(), ..Default::default() }),
            Value::Object(object) => self.passed_on(*object),
            _ => None,
        };
        failure.map_or_else(|| Reason::Unfit(TAKES.into()), |failure| Reason::Thrown(failure.into()))
    }
    fn passed_on(&self, object: Handle<crate::Object>) -> Option<Failure> {
        let object = self.heap.object(object).ok()?;
        let text = |name: &str| match object.get(name)? {
            Value::Text(text) => Some(text.as_str().to_owned()),
            _ => None,
        };
        let &Value::Int(line) = object.get("line")? else { return None };
        let line = usize::try_from(line).ok()?;
        Some(Failure { code: text("code")?, message: text("message")?, file: text("file")?, line })
    }

    /// Where something failed, and in which line. What was passed on failed where it began.
    pub(super) fn placed(&self, reason: &Reason, site: Site) -> (Site, usize) {
        if let Reason::Thrown(failure) = reason
            && let Some(first) = self.place_of(failure)
        {
            return first;
        }
        let source = &self.program.mir().files[Source(site.file as u32)];
        (site, 1 + source.text[..site.span.start].matches('\n').count())
    }

    /// The line where something failed that was passed on.
    pub(super) fn place_of(&self, failure: &Failure) -> Option<(Site, usize)> {
        let files = &self.program.mir().files;
        let (file, source) = files.values().enumerate().find(|(_, source)| source.path == failure.file)?;
        let span = source.line(failure.line)?;
        Some((Site { file, span }, failure.line))
    }
}
