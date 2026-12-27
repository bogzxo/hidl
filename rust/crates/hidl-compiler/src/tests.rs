//! Tests, `test "the door opens" { … }`, whose sentence is their name. One is good when no `assert` in it fails and nothing else
//! goes wrong. With `@scene(scenes.Level, limit: 90s)` in front the engine starts the scene, and then the test runs in it as a
//! function of a behaviour does.
use crate::{Diagnostic, Resolution, Site, gameplay::Finding, nulls::parts};
pub use hidl_syntax::sentence;
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span};
use std::time::Duration;

/// The code of an `assert` that isn't so. Its text says all there is to say, so a test leaves the code out.
pub const NOT_SO: &str = "V013";

/// How a test gets a scene, in the messages about one that has none.
pub const A_SCENE: &str = "@scene(scenes.Level)";

/// What is said about `name` in a test without a scene.
pub(crate) fn needs_scene(name: &str) -> String {
    match name {
        "me" | "nodes" | "this" => format!(
            "A test is on no entity, so it has no `{name}`. Write in front of it which scene it runs in, as in `{A_SCENE}`, and ask \
             for an entity by the name it has there, as in `scene.Hero`"
        ),
        _ => format!("Only a test in a scene has `{name}`. Write in front of this one which scene it runs in, as in `{A_SCENE}`"),
    }
}

const FORM: &str = "Write the scene it runs in, as in `@scene(scenes.Level)`, and behind it how long it may take if that is more \
                    than usual, as in `@scene(scenes.Level, limit: 90s)`";

/// What stands in the brackets of a test in a scene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneTest {
    /// The name of the scene, as behind `scenes.`.
    pub scene: String,
    /// Where `scenes.Level` stands.
    pub at: Span,
    /// How long the test may take, if that isn't what the project says.
    pub limit: Option<Duration>,
}

impl SceneTest {
    /// What the class of a [test](Ast::scene_test) says, or where it is wrong and why.
    pub fn of(ast: &Ast, class: NodeId) -> Result<Self, (Span, String)> {
        let node = &ast.nodes[class];
        let text = |span: Span| span.text(ast.source()).unwrap_or("").trim();
        let is_it = |id: &&NodeId| ast.nodes[**id].kind == N::Annotation && ast.nodes[**id].name == node.operator;
        let note = node.children.iter().find(is_it).map_or(node, |&id| &ast.nodes[id]);
        let wrong = |span| (span, format!("{FORM}."));
        let mut test: Option<Self> = None;
        for given in note.children.iter().map(|&id| &ast.nodes[id]) {
            let &[value] = &given.children[..] else { return Err(wrong(given.span)) };
            let value = &ast.nodes[value];
            match (&mut test, given.name.map(text)) {
                (None, None) => {
                    let of = value.children.first().map(|&of| text(ast.nodes[of].span));
                    let name = value.name.filter(|_| value.kind == N::Member && of == Some("scenes"));
                    let name = name.ok_or_else(|| wrong(value.span))?;
                    test = Some(Self { scene: text(name).to_owned(), at: value.span, limit: None });
                }
                (Some(test), Some("limit")) if test.limit.is_none() => {
                    let limit = crate::packages::test_limit(text(value.span));
                    test.limit = Some(limit.map_err(|why| (value.span, format!("The limit of a test {why}.")))?);
                }
                _ => return Err(wrong(given.span)),
            }
        }
        test.ok_or_else(|| wrong(note.span))
    }
}

/// What is wrong with the `@scene(…)` in a file, without knowing the project.
pub fn check(ast: &Ast) -> Vec<Finding> {
    let mut findings = vec![];
    let mut finding = |span, code, message| findings.push(Finding { span, code, message, suggestion: None });
    for (class, function) in (0..ast.nodes.len()).filter_map(|id| Some((id, ast.scene_test(id)?))) {
        if let Err((span, message)) = SceneTest::of(ast, class) {
            finding(span, "T010", message);
        }
        let node = &ast.nodes[function];
        if ast.test_name(function).is_none() {
            let sentence = sentence_of(node.name.and_then(|span| span.text(ast.source())).unwrap_or_default());
            let message = format!("`@scene(…)` stands in front of a test, as in `test \"{sentence}\" {{ … }}`.");
            finding(node.name.unwrap_or(node.span), "T007", message);
        } else if let Some(&first) = node.children.iter().find(|&&child| ast.nodes[child].kind == N::Parameter) {
            let message = "A test in a scene has no parameters, because every round would have to start the scene anew.".to_owned();
            finding(ast.nodes[first].span, "T007", message);
        }
    }
    findings
}

/// The sentence for a test that has the name of a function, `test_the_door_opens`.
fn sentence_of(name: &str) -> String {
    name.trim_start_matches("test_").replace('_', " ").trim().to_owned()
}

/// Whether `span` is a part of a test.
pub(crate) fn is_in_one(ast: &Ast, span: Span) -> bool {
    let is_around = |id: usize| {
        let node = &ast.nodes[id];
        node.kind == N::Function && node.span.start <= span.start && span.end <= node.span.end && ast.test_name(id).is_some()
    };
    (0..ast.nodes.len()).any(is_around)
}

/// Whether this asks for something that is so or isn't, by its form alone.
pub(crate) fn is_question(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    let operator = node.operator.and_then(|op| op.text(ast.source())).unwrap_or("");
    match node.kind {
        N::Is | N::CompareChain => true,
        N::Binary => matches!(operator, "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" | "in"),
        N::Unary => operator == "!",
        N::Literal => matches!(node.span.text(ast.source()).map(str::trim), Some("true" | "false")),
        N::Group => node.children.first().is_some_and(|&inner| is_question(ast, inner)),
        _ => false,
    }
}

/// What is wrong in the tests of a script, and which functions somebody could take for one.
pub(crate) fn mistakes(res: &Resolution<'_>, file: usize) -> Vec<Diagnostic> {
    let ast = &res.files[file].ast;
    let mut found = vec![];
    for (id, node) in ast.nodes.iter().enumerate().filter(|(_, node)| node.kind == N::Function) {
        if ast.test_name(id).is_none() {
            if ast.is_top(id) {
                found.extend(only_named_like_one(res, file, id));
            }
            continue;
        }
        let Some(&body) = node.children.last().filter(|&&body| ast.nodes[body].kind == N::Block) else { continue };
        if ast.is_top(id) {
            found.extend(crate::made_up::mistakes(res, file, id));
        }
        let before = found.len();
        gives(ast, file, body, &mut found);
        unasked(ast, file, body, &mut found);
        if found.len() == before && !can_fail(ast, body) {
            let site = Site { file, span: node.name.unwrap_or(node.span) };
            let message = "Nothing in this test can fail. What has to be so stands behind `assert`, as in `assert stack.length == 3;`.";
            found.push(site.warning("W024", message));
        }
    }
    found
}

/// A `return` with a value, which nobody gets.
fn gives(ast: &Ast, file: usize, id: NodeId, found: &mut Vec<Diagnostic>) {
    let node = &ast.nodes[id];
    match (node.kind, parts(ast, id)) {
        (N::Function | N::Lambda | N::Class, _) => {}
        (N::Return, &[value]) => {
            let value = ast.nodes[value].span.text(ast.source()).unwrap_or("").trim();
            let (message, instead) = match value {
                "true" => ("A test gives nothing. `return;` alone leaves it, and it is good when no `assert` has failed.".to_owned(), "return;".to_owned()),
                _ => (format!("A test gives nothing. What has to be so stands behind `assert`, as in `assert {value};`."), format!("assert {value};")),
            };
            found.push(Site { file, span: node.span }.error("T010", message).instead(instead));
        }
        _ => node.children.iter().for_each(|&child| gives(ast, file, child, found)),
    }
}

/// A question at a line of its own or at the end of the test, which nobody asks for the answer.
fn unasked(ast: &Ast, file: usize, id: NodeId, found: &mut Vec<Diagnostic>) {
    let node = &ast.nodes[id];
    let c = parts(ast, id);
    match node.kind {
        N::Block => c.iter().for_each(|&line| unasked(ast, file, line, found)),
        N::If | N::While | N::For => c.iter().skip(1).for_each(|&way| unasked(ast, file, way, found)),
        N::Statement | N::Tail if let &[value] = c => {
            if ast.nodes[value].kind == N::If {
                return unasked(ast, file, value, found);
            }
            if !is_question(ast, value) {
                return;
            }
            let asked = ast.nodes[value].span.text(ast.source()).unwrap_or("").trim();
            let message = format!("Nothing asks for the answer here, so the test can't fail with it. `assert {asked};` does.");
            let end = if node.kind == N::Tail { ";" } else { "" };
            let error = Site { file, span: ast.nodes[value].span }.error("T010", message);
            found.push(error.instead(format!("assert {asked}{end}")));
        }
        _ => {}
    }
}

/// Whether there is anything in it that could go wrong: an `assert`, a `throw` or a call.
fn can_fail(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    matches!(node.kind, N::Assert | N::Throw | N::Call | N::Index | N::Construction) || node.children.iter().any(|&child| can_fail(ast, child))
}

/// A function that is called as other languages call their tests, and that nothing calls.
fn only_named_like_one(res: &Resolution<'_>, file: usize, id: NodeId) -> Option<Diagnostic> {
    let ast = &res.files[file].ast;
    let node = &ast.nodes[id];
    let name = node.name?.text(ast.source()).filter(|name| name.starts_with("test_") && name.len() > 5)?;
    // What stands in the other files isn't read again after every key.
    if res.part.is_some() || node.children.iter().any(|&child| ast.nodes[child].kind == N::Parameter) {
        return None;
    }
    let is_it = |reference: &crate::Reference| {
        res.target(reference).is_some_and(|slot| slot.frame == file && res.binding(slot).node == id)
    };
    if res.references.iter().any(is_it) {
        return None;
    }
    let sentence = sentence_of(name);
    let message = format!("Nothing runs `{name}`. A test is `test \"{sentence}\" {{ … }}`, with `assert` in front of what has to be so.");
    Some(Site { file, span: node.name? }.warning("W023", message))
}
