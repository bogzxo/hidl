//! What `cutscene.play` can be given.
use super::*;

impl Fits<'_, '_> {
    /// The type of `cutscene.play(…)`, or `None` if `call` is another one. The task comes first or by its name, and a value
    /// that is none would only be found once the cutscene is to begin.
    pub(super) fn plays(&mut self, call: NodeId) -> Option<Ty> {
        let (&callee, given) = self.node(call).children.split_first()?;
        let below = *self.node(callee).children.first()?;
        let is_it = self.spelled(below) == "cutscene" && self.text(self.node(callee).name) == "play" && self.target(below).is_none();
        if !is_it {
            return None;
        }
        for (at, &argument) in given.iter().enumerate() {
            let name = self.text(self.node(argument).name);
            let Some(value) = self.value_of(argument).filter(|_| name == "task" || at == 0 && name.is_empty()) else {
                self.arguments(&[argument]);
                continue;
            };
            let got = self.expr(value, None);
            if let Some(message) = self.is_no_task(value, &got) {
                self.found.push(self.site(value).error("T010", message));
            }
        }
        Some(Task(BOOL.into()))
    }

    /// Whether `value` is a function that nobody calls, such as `this.crossing`. As a member it has no type of its own.
    fn is_uncalled(&mut self, value: NodeId) -> bool {
        let value = self.bare(value);
        if self.node(value).kind != N::Member {
            return false;
        }
        let name = self.text(self.node(value).name);
        let mut found = None;
        // Whatever is wrong with what stands in front of the point is told already.
        self.quietly(self.file, |fits| {
            let of = fits.receiver(value).0;
            found = fits.member(&of, name);
            None
        });
        found.is_some_and(|((file, member), _)| {
            let of = self.of(file);
            let node = &of.ast.nodes[member];
            node.kind == N::Function && !node.is_computed(of.source)
        })
    }

    fn is_no_task(&mut self, value: NodeId, got: &Ty) -> Option<String> {
        let is_uncalled = matches!(got, Any) && self.is_uncalled(value);
        let what = self.spelled(value);
        let called = self.calls.get(&(self.file, self.bare(value)));
        let is_plain = called.is_some_and(|&(file, function)| {
            let ast = &self.of(file).ast;
            ast.nodes[function].kind == N::Function && !matches!(bases::text(ast, ast.nodes[function].operator), "async" | "thread")
        });
        // Without a type behind its brackets a function may give anything, unless its body shows that nothing comes out.
        let is_empty = is_plain && called.is_some_and(|&(file, function)| gives_nothing(&self.of(file).ast, function));
        Some(match got {
            Any if !is_empty && !is_uncalled => return None,
            Task(_) | Param(_) => return None,
            Maybe(some) if matches!(**some, Any | Task(_)) => format!("`{what}` may be `null`, and then there is nothing to play."),
            _ if is_uncalled || matches!(got, Func(..)) => format!("`cutscene.play` takes the task of a call. Write `{what}()`."),
            _ if is_plain => {
                let name = self.spelled(self.node(self.bare(value)).children[0]);
                let name = name.rsplit('.').next().unwrap_or(name);
                format!("`{name}` is a plain `func`, so the script would wait for its end here. Write `async func {name}`, which gives a task.")
            }
            _ => "`cutscene.play` takes a task, as an `async func` gives one.".into(),
        })
    }
}
