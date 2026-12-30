//! The old fields of a `Material3D`, written the way they are since they have groups: `emissive: 0xff0000, emissive_strength: 3` is
//! `emission: { color: 0xff0000, strength: 3 }`, and `triplanar: true, uv_scale: (0.5, 0.5)` is `tile_size: 2`.

use super::*;
use hidl_compiler::gameplay::schema;
use hidl_syntax::Token;

const OF: &str = "Material3D";

/// A field in the block of a component.
struct Written<'a> {
    name: &'a str,
    value: Span,
    /// With its comma and the space up to what follows.
    whole: Span,
    /// Behind the brace, if the value is a block.
    inside: Option<usize>,
}

/// The fields between the braces of which `tokens` begins with the first.
fn fields<'a>(source: &'a str, tokens: &[Token]) -> Vec<Written<'a>> {
    let text = |token: &Token| token.span.text(source).unwrap_or_default();
    let mut found = vec![];
    let mut at = 1;
    while at + 2 < tokens.len() && tokens[at].kind == TokenKind::Word && text(&tokens[at + 1]) == ":" {
        let first = at + 2;
        let (mut depth, mut end) = (0, first);
        while end < tokens.len() {
            match text(&tokens[end]) {
                "," | "}" if depth == 0 => break,
                "{" | "(" | "[" => depth += 1,
                "}" | ")" | "]" => depth -= 1,
                _ => {}
            }
            end += 1;
        }
        if end == first || end >= tokens.len() {
            break;
        }
        let has_comma = text(&tokens[end]) == ",";
        let next = end + usize::from(has_comma);
        let behind = tokens[next - 1].span.end;
        // A remark behind a field stays.
        let gap = source[behind..].len() - source[behind..].trim_start().len();
        found.push(Written {
            name: text(&tokens[at]),
            value: Span { start: tokens[first].span.start, end: tokens[end - 1].span.end },
            whole: Span { start: tokens[at].span.start, end: behind + gap },
            inside: (text(&tokens[first]) == "{").then_some(tokens[first].span.end),
        });
        at = next;
    }
    found
}

/// The size of a repeat for a `uv_scale` that is the same in both directions.
fn size_of_a_repeat(scale: Option<&str>) -> Option<String> {
    let Some(scale) = scale else { return Some("1".to_owned()) };
    let both = scale.trim_start_matches("vec2").trim().strip_prefix('(')?.strip_suffix(')')?;
    let (x, y) = both.split_once(',')?;
    let (x, y): (f64, f64) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
    if x != y || x <= 0.0 {
        return None;
    }
    let size = format!("{:.4}", 1.0 / x);
    Some(size.trim_end_matches('0').trim_end_matches('.').to_owned())
}

/// What to write where in the block of a material.
fn edits(source: &str, tokens: &[Token]) -> Vec<(Span, String)> {
    let written = fields(source, tokens);
    let members = schema::members(OF);
    let text = |span: Span| span.text(source).unwrap_or_default();
    let mut edits = vec![];
    // The groups in the order in which their first old field stands, with that field.
    let mut groups: Vec<(&str, usize, Vec<String>)> = vec![];
    for (index, field) in written.iter().enumerate() {
        if field.name == "triplanar" {
            let scale = written.iter().find(|other| other.name == "uv_scale");
            if text(field.value) == "false" {
                edits.push((field.whole, String::new()));
            } else if let Some(size) = size_of_a_repeat(scale.map(|scale| text(scale.value))) {
                edits.push((Span { end: field.value.end, ..field.whole }, format!("tile_size: {size}")));
                edits.extend(scale.map(|scale| (scale.whole, String::new())));
            }
            continue;
        }
        if members.iter().any(|member| member.name == field.name) {
            continue;
        }
        let Some((group, new)) = schema::in_a_group(members, field.name) else { continue };
        let entry = format!("{}: {}", new.name, text(field.value));
        match groups.iter_mut().find(|(name, ..)| *name == group.name) {
            Some((.., entries)) => entries.push(entry),
            None => groups.push((group.name, index, vec![entry])),
        }
        let there = written.iter().any(|other| other.name == group.name && other.inside.is_some());
        let is_first = groups.iter().any(|(_, first, _)| *first == index);
        if there || !is_first {
            edits.push((field.whole, String::new()));
        }
    }
    for (name, first, entries) in groups {
        let entries = entries.join(", ");
        edits.push(match written.iter().find(|field| field.name == name).and_then(|field| field.inside) {
            Some(inside) => (Span { start: inside, end: inside }, format!(" {entries},")),
            None => (Span { end: written[first].value.end, ..written[first].whole }, format!("{name}: {{ {entries} }}")),
        });
    }
    edits.sort_by_key(|(span, _)| (span.start, span.end));
    edits
}

/// Offers to write all old fields of a material the new way, with each message about one of them.
pub(in crate::analysis) fn offer(db: &dyn Db, file: Source, found: &mut [Diagnostic]) {
    let source = file.text(db);
    let is_old = |found: &Diagnostic| found.code == "P007";
    if !source.contains(OF) || !found.iter().any(is_old) {
        return;
    }
    let tokens: Vec<_> = queries::parse(db, file).ast.tokens.iter().filter(|token| !token.kind.is_trivia()).copied().collect();
    let is = |at: usize, text: &str| tokens.get(at).and_then(|token| token.span.text(source)) == Some(text);
    for start in (0..tokens.len()).filter(|&at| is(at, OF)) {
        // The name in front of the block may be left out.
        let Some(open) = [start + 1, start + 2].into_iter().find(|&at| is(at, "{")) else { continue };
        let edits = edits(source, &tokens[open..]);
        let Some(end) = fields(source, &tokens[open..]).last().map(|field| field.whole.end) else { continue };
        let block = queries::location(db, file, Span { start: tokens[open].span.start, end }).range;
        let inside = found.iter_mut().filter(|one| is_old(one) && block.start <= one.location.range.start && one.location.range.end <= block.end);
        for one in inside {
            one.fixes.push(DiagnosticFix {
                title: ONE.into(),
                edits: edits.iter().map(|(span, text)| (queries::location(db, file, *span), text.clone())).collect(),
                applicability: Applicability::MachineApplicable,
            });
        }
    }
}

const ONE: &str = "Write the old fields of this `Material3D` the new way";

impl Analysis {
    /// What is written the old way in `path`, which has these mistakes: whole materials in a scene or a prefab, and single names in a
    /// script.
    fn regrouped(&self, path: &str, mistakes: &[Diagnostic]) -> Vec<TextEdit> {
        let old = mistakes.iter().filter(|one| one.code == "P007");
        let is_script = !queries::is_document(path);
        let mut edits: Vec<TextEdit> = vec![];
        for one in old {
            if let Some(whole) = one.fixes.iter().find(|fix| fix.title == ONE) {
                edits.extend(whole.edits.iter().map(|(at, text)| TextEdit { range: at.range, new_text: text.clone() }));
            } else if let Some(new) = one.suggestion.as_ref().filter(|_| is_script && one.fixes.is_empty())
                && schema::members(OF).iter().any(|group| new.split_once('.').is_some_and(|(name, _)| name == group.name))
            {
                edits.push(TextEdit { range: one.location.range, new_text: new.clone() });
            }
        }
        // Every message about a material has the whole of its edits.
        edits.sort_by(|a, b| (a.range.start, a.range.end, &a.new_text).cmp(&(b.range.start, b.range.end, &b.new_text)));
        edits.dedup();
        edits
    }

    /// Rewrites the old fields of all materials of the project at once. Offered where one of them is in `range` of `path`.
    pub(in crate::analysis) fn convert_all(&self, path: &str, mistakes: &[Diagnostic], range: Range) -> Option<CodeAction> {
        let here: Vec<_> = mistakes.iter().filter(|one| one.location.range.start <= range.end && range.start <= one.location.range.end).cloned().collect();
        if self.regrouped(path, &here).is_empty() {
            return None;
        }
        let root = queries::package_root(&self.db, self.workspace, path);
        let is_in = |file: &&String| root.is_empty() || file.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'));
        let paths: Vec<String> = self.workspace.files(&self.db).keys().filter(is_in).cloned().collect();
        let changes = paths.into_iter().filter_map(|file| {
            let edits = self.regrouped(&file, &self.all_diagnostics(&file).ok()?);
            (!edits.is_empty()).then_some((file, edits))
        });
        Some(CodeAction {
            title: "Convert All in Project".into(),
            kind: "quickfix.project",
            edit: WorkspaceEdit { changes: changes.collect() },
            is_preferred: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rewritten(block: &str) -> String {
        let tokens: Vec<_> = hidl_syntax::lex(block, Default::default()).tokens.into_iter().filter(|token| !token.kind.is_trivia()).collect();
        let mut text = block.to_owned();
        for (span, new) in edits(block, &tokens).into_iter().rev() {
            text.replace_range(span.start..span.end, &new);
        }
        text
    }

    #[test]
    fn old_fields_of_a_material_go_into_their_groups() {
        for (old, new) in [
            ("{ emissive: 0xff0000, emissive_strength: 3 }", "{ emission: { color: 0xff0000, strength: 3 }, }"),
            ("{ triplanar: true, uv_scale: (0.5, 0.5), roughness: 1 }", "{ tile_size: 2, roughness: 1 }"),
            ("{ roughness: 1, triplanar: true }", "{ roughness: 1, tile_size: 1 }"),
            ("{ triplanar: false, uv_scale: (2, 3) }", "{ uv_scale: (2, 3) }"),
            ("{ triplanar: true, uv_scale: (2, 3) }", "{ triplanar: true, uv_scale: (2, 3) }"),
            ("{ coat: { roughness: 0.1 }, clearcoat: 1 }", "{ coat: { strength: 1, roughness: 0.1 }, }"),
            (
                "{\n    base_color_map: \"a.png\",\n    metallic: 1, // iron\n    normal_map: \"b.png\",\n}",
                "{\n    maps: { base_color: \"a.png\", normal: \"b.png\" },\n    metallic: 1, // iron\n    }",
            ),
            ("{ maps: { orm: \"a.png\" }, roughness: 0.5 }", "{ maps: { orm: \"a.png\" }, roughness: 0.5 }"),
        ] {
            assert_eq!(rewritten(old), new);
        }
    }
}
