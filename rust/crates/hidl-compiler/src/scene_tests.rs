//! Tests in a scene, `@scene(scenes.Level, limit: 90s) func test_door(): bool { … }`. The engine starts the scene, and then the
//! function runs in it as one of a behaviour does.
use crate::gameplay::{Finding, type_of};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span};
use std::time::Duration;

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

/// What is wrong with the tests in scenes of a file, without knowing the project.
pub fn check(ast: &Ast) -> Vec<Finding> {
    let mut findings = vec![];
    let mut finding = |span, code, message| findings.push(Finding { span, code, message, suggestion: None });
    for (class, function) in (0..ast.nodes.len()).filter_map(|id| Some((id, ast.scene_test(id)?))) {
        if let Err((span, message)) = SceneTest::of(ast, class) {
            finding(span, "T010", message);
        }
        let node = &ast.nodes[function];
        let Some((name, at)) = node.name.and_then(|span| Some((span.text(ast.source())?, span))) else { continue };
        let takes = node.children.iter().any(|&child| ast.nodes[child].kind == N::Parameter);
        if !name.starts_with("test_") {
            finding(at, "T007", format!("The name of a test begins with `test_`. Write `test_{name}`."));
        } else if takes || type_of(ast, function).as_deref() != Some("bool") {
            finding(at, "T007", format!("A test takes nothing and says whether it went well. Write `func {name}(): bool`."));
        }
    }
    findings
}
