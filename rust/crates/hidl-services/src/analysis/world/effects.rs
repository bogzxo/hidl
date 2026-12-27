//! Components, values and calls that have no effect where they stand: an `Animator3D` without a model, `wind` for particles
//! without `drag`, `on_contact` on an entity that nothing can touch. The game runs with them and says nothing, so it is told
//! here. What each needs is in the table of the engine, and a component of a game says it with `@when`.
//!
//! None of it is told where somebody can't be sure: in a prefab that others complete, or of a value that a script sets.
use super::*;
use hidl_compiler::conditions::{self, Now};
use hidl_compiler::gameplay::schema::rules::{self, CALLED_WITH, Needs, RULES, USES};

/// `me.body.apply_impulse` in a behaviour, for one of [`USES`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Used {
    component: String,
    member: &'static str,
    span: Span,
}

fn text(ast: &Ast, span: Option<Span>) -> &str {
    span.and_then(|span| span.text(ast.source())).unwrap_or("")
}

/// The names of the fields that a script gives a value, whatever they are of.
pub(super) fn sets(ast: &Ast) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for node in &ast.nodes {
        let to = match (node.kind, &node.children[..]) {
            (N::Assignment, [to, ..]) => *to,
            // The first argument of a `tween` is what it changes.
            (N::Call, [callee, first, ..]) if text(ast, Some(ast.nodes[*callee].span)) == "tween" => *first,
            _ => continue,
        };
        let mut to = Some(to);
        while let Some(id) = to {
            let node = &ast.nodes[id];
            if node.kind == N::Member {
                found.insert(text(ast, node.name).to_owned());
            }
            to = matches!(node.kind, N::Member | N::Index | N::Argument).then(|| node.children.first().copied()).flatten();
        }
    }
    found
}

/// What the behaviour `id` asks its own components for that has an effect only under a condition.
pub(super) fn uses(ast: &Ast, id: NodeId) -> Vec<Used> {
    if !USES.iter().any(|one| ast.source().contains(one.member)) {
        return vec![];
    }
    let (mut found, mut open) = (vec![], vec![id]);
    while let Some(id) = open.pop() {
        let node = &ast.nodes[id];
        open.extend(&node.children);
        let member = USES.iter().find(|one| node.kind == N::Member && one.member == text(ast, node.name));
        let (Some(member), Some(&of)) = (member, node.children.first()) else { continue };
        let of = &ast.nodes[of];
        let is_own = of.kind == N::Member && of.children.first().is_some_and(|&me| text(ast, Some(ast.nodes[me].span)) == "me");
        if let (true, Some(span)) = (is_own, node.name) {
            found.push(Used { component: text(ast, of.name).to_owned(), member: member.member, span });
        }
    }
    found.sort_by_key(|used| used.span.start);
    found
}

pub(super) fn type_of(component: &Member) -> &str {
    component.ty.rsplit('.').next().unwrap_or("")
}

/// The component of the engine that this is, unless the project has one of that name.
fn of_engine(project: &Project, component: &Member) -> Option<&'static schema::Component> {
    let name = type_of(component);
    let is_own = project.types.get(name).is_some_and(|own| own.origin.is_some());
    D3.component(name).or_else(|| D2.component(name)).filter(|_| !is_own)
}

impl Project {
    /// Whether the condition of a `@when` or a `@fixed` is so for the component `name` of an entity, or nothing if that
    /// isn't sure. `own` is what its type says of itself.
    pub(super) fn is_so(&self, condition: &str, own: &Conditional, entity: &ResolvedEntity, name: &str) -> Option<bool> {
        let cases = own.values.iter().filter_map(|(field, (ty, _))| {
            let cases = self.declared.enums.get(ty.trim_end_matches('?'))?;
            Some((field.as_str(), cases.iter().map(String::as_str).collect::<Vec<_>>()))
        });
        let cases: BTreeMap<_, _> = cases.collect();
        let value = |field: &str| {
            let written = entity.value(name, field).or_else(|| own.values.get(field).map(|(_, value)| value.as_str()));
            let is_sure = !self.sets.contains(field);
            Some((written.filter(|written| is_sure && !written.is_empty())?, cases.get(field).map(Vec::as_slice)))
        };
        conditions::holds(condition, &value)
    }
}

impl ResolvedEntity {
    /// What a document gives the field of a component, if it says it.
    pub(super) fn value(&self, component: &str, field: &str) -> Option<&str> {
        let of = |of: Option<&str>| self.given.get(&(of.map(str::to_owned), field.to_owned()));
        of(Some(component)).or_else(|| of(None)).map(String::as_str)
    }

    /// What the field of a component of the engine is in play, if that is sure.
    fn now(&self, project: &Project, (name, component): (&str, &'static schema::Component), field: &str) -> Option<Now<'_>> {
        let is_sure = !project.sets.contains(field);
        rules::now(component, field, self.value(name, field)).filter(|_| is_sure)
    }

    /// The first entity below this one with one of these components, and that component.
    fn below<'a>(&'a self, one_of: &[&'static str]) -> Option<(&'a str, &'static str)> {
        self.children.iter().find_map(|(name, child)| {
            let own = one_of.iter().find(|one| child.has_itself(one)).map(|one| (name.as_str(), *one));
            own.or_else(|| child.below(one_of))
        })
    }
}

/// Whether the component `name` of an entity is one that somebody switched off, so that it isn't meant to do anything.
fn is_off(entity: &ResolvedEntity, name: &str) -> bool {
    entity.value(name, "enabled") == Some("false")
}

/// Everything that has no effect in a scene or a prefab.
pub(super) fn of_document(path: &str, project: &Project, entities: &[&Entity]) -> Vec<Finding> {
    let mut findings = vec![];
    for raw in entities {
        let Some(entity) = project.effective.get(&Anchor::new(path, raw.name.span)) else { continue };
        if entity.entity.partial {
            continue;
        }
        for (name, component) in &entity.components {
            if is_off(entity, name) {
                continue;
            }
            let here = Here { path, project, raw, entity, name, component };
            if let Some(engine) = of_engine(project, component) {
                findings.extend(here.without_what_it_needs(engine));
            }
            findings.extend(here.without_its_condition());
        }
    }
    findings.extend(suns_beside_the_time(path, project, entities));
    findings
}

/// The lights that shine like the sun in a scene that has a sun of its own, since its environment has a time of the day.
fn suns_beside_the_time(path: &str, project: &Project, entities: &[&Entity]) -> Vec<Finding> {
    let has_time = |entity: &ResolvedEntity| {
        entity.components.iter().any(|(name, component)| {
            let is_it = of_engine(project, component).is_some_and(|engine| engine.name == "Environment3D");
            is_it && !is_off(entity, name) && entity.value(name, "time_of_day").is_some_and(|hours| hours != "null")
        })
    };
    let is_scene = path.ends_with(".scene.hor") && !project.sets.contains("time_of_day");
    if !is_scene || !project.documents.get(path).is_some_and(|roots| roots.values().any(|root| root.any(&has_time))) {
        return vec![];
    }
    let mut findings = vec![];
    for raw in entities {
        let Some(entity) = project.effective.get(&Anchor::new(path, raw.name.span)) else { continue };
        for (name, component) in &entity.components {
            if of_engine(project, component).is_none_or(|engine| engine.name != "DirectionalLight3D") || is_off(entity, name) {
                continue;
            }
            let written = raw.components.iter().find(|written| written.name.name == *name);
            let message = format!(
                "'{}' has a `DirectionalLight3D`, and it doesn't shine, because the `Environment3D` of this scene has a `time_of_day` \
                 and with it a sun of its own. Leave out one of the two.",
                raw.name.name
            );
            findings.push(warning(written.map_or(raw.name.span, |written| written.name.span), message));
        }
    }
    findings
}

/// One component of an entity of a document.
struct Here<'a> {
    path: &'a str,
    project: &'a Project,
    raw: &'a Entity,
    entity: &'a ResolvedEntity,
    name: &'a str,
    component: &'a Member,
}

impl<'a> Here<'a> {
    /// Where to tell that `is_broken` is so here. A prefab may be there to be completed, so it is told in the prefab only if
    /// that is so everywhere, and else at whoever places it and doesn't complete it.
    fn place(&self, is_broken: &dyn Fn(&ResolvedEntity) -> bool) -> Option<Span> {
        if !is_broken(self.entity) {
            return None;
        }
        let written = self.raw.components.iter().find(|written| written.name.name == self.name);
        let home = self.component.origin.as_ref()?;
        let is_home = written.is_some_and(|written| *home == Anchor::new(self.path, written.name.span));
        let is_completed = |entity: &ResolvedEntity| {
            let same = entity.components.get(self.name).is_some_and(|other| other.origin.as_ref() == Some(home));
            same && !entity.entity.partial && !is_broken(entity)
        };
        let mut all = self.project.documents.iter().filter(|(path, _)| **path != self.path || !is_home);
        let is_completed = all.any(|(_, roots)| roots.values().any(|root| root.any(&is_completed)));
        (is_home != is_completed).then(|| written.map_or(self.raw.name.span, |written| written.name.span))
    }

    /// Where the field is written here.
    fn field(&self, field: &str) -> Option<Span> {
        let written = self.raw.components.iter().find(|written| written.name.name == self.name);
        let inside = written.into_iter().flat_map(|written| &written.fields).filter_map(|path| path.first());
        let behind = self.raw.overrides.iter().filter_map(|path| match &path[..] {
            [component, key] if component.name == self.name => Some(key),
            _ => None,
        });
        inside.chain(behind).find(|key| key.name == field).map(|key| key.span)
    }

    fn without_what_it_needs(&self, engine: &'static schema::Component) -> Vec<Finding> {
        let mut findings: Vec<Finding> = vec![];
        for rule in RULES.iter().filter(|rule| rule.component == engine.name) {
            let is_broken = |entity: &ResolvedEntity| {
                rule.is_broken(&|one| entity.has_itself(one), &|field| entity.now(self.project, (self.name, engine), field))
            };
            // Whoever lacks two of them adds both after the first message.
            if !findings.is_empty() && rule.field.is_none() {
                continue;
            }
            let Some(place) = self.place(&is_broken) else { continue };
            let below = match rule.needs {
                Needs::Beside(one_of) => self.entity.below(one_of),
                Needs::Value(_) => None,
            };
            let span = rule.field.and_then(|field| self.field(field)).unwrap_or(place);
            findings.push(warning(span, rule.says(&self.raw.name.name, below)));
        }
        findings
    }

    /// The values that are written here for a component of the game and hidden by their `@when`.
    fn without_its_condition(&self) -> Vec<Finding> {
        let Some(own) = self.project.conditional.get(type_of(self.component)) else { return vec![] };
        let mut findings = vec![];
        for (field, condition) in &own.when {
            let is_hidden = |entity: &ResolvedEntity| self.project.is_so(condition, own, entity, self.name) == Some(false);
            let Some(span) = self.field(field).filter(|_| self.place(&is_hidden).is_some()) else { continue };
            let others: BTreeSet<_> = conditions::names(condition).into_iter().map(|name| format!("`{name}`")).collect();
            let others = others.into_iter().collect::<Vec<_>>().join(" or ");
            let message = format!("`{field}` counts only while `{condition}`, and that isn't so here. Leave it out, or change {others}.");
            findings.push(warning(span, message));
        }
        findings
    }
}

impl ResolvedEntity {
    /// Whether `is_it` is so of this entity or of one below it.
    pub(super) fn any(&self, is_it: &dyn Fn(&ResolvedEntity) -> bool) -> bool {
        is_it(self) || self.children.values().any(|child| child.any(is_it))
    }
}

/// What a script does that has no effect on any entity it is on.
pub(super) fn of_script(path: &str, project: &Project, behaviours: &[Behaviour]) -> Vec<Finding> {
    let mut findings = vec![];
    for behaviour in behaviours.iter().filter(|behaviour| !behaviour.is_test) {
        let functions = project.types.get(&behaviour.name).map(|ty| &ty.children);
        let called = CALLED_WITH.iter().filter_map(|(name, one_of, so)| {
            let origin = functions?.get(*name).filter(|function| function.kind == WorldKind::Method)?.origin.as_ref()?;
            Some((*name, *one_of, *so, origin.span)).filter(|_| origin.path == path)
        });
        let called: Vec<_> = called.collect();
        if called.is_empty() && behaviour.uses.is_empty() {
            continue;
        }
        let mut sites = vec![];
        for (path, roots) in &project.documents {
            collect_sites(path, roots, &behaviour.name, &mut sites);
        }
        let Some(first) = sites.first().filter(|_| sites.iter().all(|site| !site.entity.entity.partial)) else { continue };
        for (name, one_of, so, span) in called {
            // In 2D a function of this name is one like any other.
            if !first.entity.is_3d || sites.iter().any(|site| one_of.iter().any(|one| site.entity.has_itself(one))) {
                continue;
            }
            let entity = name_in(first.path, first.entity, project);
            let has = format!("has `{name}` in its script");
            let mut message = rules::lacks(&entity, &has, one_of, so, first.entity.below(one_of));
            if sites.len() > 1 {
                message.push_str(&format!(" The same goes for all {} entities with a {}.", sites.len(), behaviour.name));
            }
            findings.push(warning(span, message));
        }
        for used in &behaviour.uses {
            let rule = USES.iter().find(|rule| rule.member == used.member).expect("it is one of them");
            let is_in_vain = |site: &Site| {
                let component = site.entity.components.get(&used.component);
                let engine = component.and_then(|component| of_engine(project, component)).filter(|one| one.name == rule.component);
                engine.is_some_and(|engine| {
                    let value = |field: &str| site.entity.now(project, (&used.component, engine), field);
                    conditions::holds(rule.needs, &value) == Some(false)
                })
            };
            if sites.iter().all(is_in_vain) {
                findings.push(warning(used.span, rule.so.into()));
            }
        }
    }
    findings
}

/// What an entity is called in the document where it stands.
fn name_in(path: &str, entity: &ResolvedEntity, project: &Project) -> String {
    fn find(roots: &BTreeMap<String, ResolvedEntity>, wanted: &ResolvedEntity) -> Option<String> {
        roots.iter().find_map(|(name, one)| if std::ptr::eq(one, wanted) { Some(name.clone()) } else { find(&one.children, wanted) })
    }
    project.documents.get(path).and_then(|roots| find(roots, entity)).unwrap_or_default()
}

fn warning(span: Span, message: String) -> Finding {
    Finding { span, code: "W020", message, suggestion: None }
}
