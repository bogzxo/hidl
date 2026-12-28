//! Mistakes about types in the scripts of packages. Finding them takes compiling all of them, so that happens on
//! another thread with a copy of the texts, while the editor goes on. What was found stays where it is until the
//! next time, unless its own source changes.
use super::{
    Analysis, Diagnostic, DiagnosticFix, LAYOUT, Location, OF_LAYOUT,
    queries::{self, Source},
};
use hidl_compiler::{
    Module, Resolution, Site, TypingMode,
    layouts::{self, Home},
    build::{self, Recipe, Target},
    packages::{extension::LIBRARY, written, Package, Purpose, resolve_packages_with_effects, typing_in},
    types::all_errors,
};
use hidl_syntax::Span;
use std::collections::{BTreeMap, BTreeSet};

/// The scripts of a workspace at one moment.
pub(crate) struct Scripts {
    packages: Vec<Scripted>,
    names: &'static [&'static str],
}
#[derive(Clone)]
struct Scripted {
    name: String,
    /// What it has in common with those it has to do with. Nothing for a library, which goes with every project that needs it.
    group: Option<usize>,
    /// The path and the text of its `project.hor`.
    manifest: (String, String),
    scripts: Vec<Script>,
}
#[derive(Clone)]
struct Script {
    /// In its package.
    path: String,
    /// In the workspace.
    place: String,
    text: String,
}
/// What is wrong with them, by the projects that have to do with each other.
#[derive(Default)]
pub(crate) struct Mistakes(Vec<Group>);
struct Group {
    /// Where the `project.hor` of each one is.
    projects: Vec<String>,
    seen: Seen,
    /// The scripts that something is wrong with, or that something wrong elsewhere has to do with.
    files: BTreeMap<usize, Text>,
    found: Vec<hidl_compiler::Diagnostic>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    All,
    /// Some names aren't known, so there may be more.
    Partly,
    /// The parser can't read all of them. That is reported there, and the others say that they weren't looked at.
    Nothing,
}

impl Mistakes {
    /// Keeps the projects of which `newer` has seen no more than `most`.
    fn keep(&mut self, newer: &Mistakes, most: &[Seen]) {
        let is_same = |new: &Group, old: &Group| new.projects.iter().any(|path| old.projects.contains(path));
        self.0.retain(|old| newer.0.iter().any(|new| most.contains(&new.seen) && is_same(new, old)));
    }
}
struct Text {
    path: String,
    text: String,
}

impl Scripted {
    /// Nothing if something is wrong with the project, which is reported there.
    fn recipe(&self) -> Option<Recipe> {
        let (path, source) = &self.manifest;
        Recipe::read(Module { path, source }).ok()
    }
    /// This computer, with the options as the project has them when it is played, or as another one gets them that is
    /// here too and uses it.
    fn target(&self, used: &BTreeSet<String>) -> Target {
        let target = self.recipe().map(|recipe| match used.contains(&self.name) {
            true => recipe.target_of_dependency(Target::default()),
            false => recipe.target(Purpose::Run, &[], Target::default()),
        });
        target.and_then(Result::ok).unwrap_or_default()
    }
}

impl Scripts {
    pub(crate) fn check(self) -> Mistakes {
        let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for package in self.packages {
            groups.entry(package.group).or_default().push(package);
        }
        let library = groups.remove(&None).unwrap_or_default();
        let of = |mut packages: Vec<Scripted>| {
            let projects = packages.iter().map(|package| package.manifest.0.clone()).collect();
            let is_extension = |recipe: Recipe| recipe.manifest.dependencies.contains_key(LIBRARY.name);
            let has_hex = packages.iter().filter_map(Scripted::recipe).any(is_extension);
            let is_wanted = |written: &written::Written| {
                let has_own = packages.iter().any(|package| {
                    package.name == written.name() || package.recipe().is_some_and(|recipe| recipe.manifest.namespace == written.name())
                });
                !has_own && packages.iter().flat_map(|package| &package.scripts).any(|script| (written.is_in)(&script.text))
            };
            let wanted = |one: &&Scripted| written::named(&one.name).map_or(has_hex, is_wanted);
            let more: Vec<_> = library.iter().filter(wanted).cloned().collect();
            packages.extend(more);
            let (seen, files, found) = Self { packages, names: self.names }
                .check_group()
                .unwrap_or_else(|| (Seen::Nothing, BTreeMap::new(), vec![]));
            Group { projects, seen, files, found }
        };
        Mistakes(groups.into_values().map(of).collect())
    }

    /// Nothing if they can't be put together at all.
    fn check_group(&self) -> Option<(Seen, BTreeMap<usize, Text>, Vec<hidl_compiler::Diagnostic>)> {
        // What stands behind an `@if(…)` that isn't so here is no part of the game. No place moves.
        let mut unknown = BTreeMap::new();
        let mut chosen: Vec<Vec<_>> = vec![];
        let recipes = self.packages.iter().filter_map(Scripted::recipe);
        let used = recipes.flat_map(|recipe| recipe.manifest.dependencies.into_keys()).collect();
        for package in &self.packages {
            let target = package.target(&used);
            let mut choose = |script: &Script| {
                build::choose(&script.text, &target).unwrap_or_else(|wrong| {
                    unknown.insert(format!("{}/{}", package.name, script.path), wrong);
                    None
                })
            };
            chosen.push(package.scripts.iter().map(&mut choose).collect());
        }
        let modules: Vec<Vec<_>> = (self.packages.iter().zip(&chosen))
            .map(|(package, chosen)| {
                let module = |(script, chosen)| {
                    let (script, chosen): (&Script, &Option<_>) = (script, chosen);
                    Module {
                        path: &script.path,
                        source: chosen.as_deref().unwrap_or(&script.text),
                    }
                };
                package.scripts.iter().zip(chosen).map(module).collect()
            })
            .collect();
        let packages: Vec<_> = (self.packages.iter().zip(&modules))
            .map(|(package, modules)| {
                let (path, source) = &package.manifest;
                Package {
                    manifest: Module { path, source },
                    modules,
                }
            })
            .collect();
        let res = resolve_packages_with_effects(&packages, self.names).ok()?;
        let early = || res.errors.iter().filter(|d| d.severity.is_error());
        let seen = if early().next().is_some() { Seen::Partly } else { Seen::All };
        let unread: BTreeSet<_> = early().filter(|d| d.code.starts_with(['L', 'P'])).map(|d| d.site.file).collect();
        if !unread.is_empty() {
            let (files, found) = self.held_up(&res, &unread);
            return Some((Seen::Nothing, files, found));
        }
        // A script with a condition that nobody can answer still has what stands behind it. That it has both of two
        // constants and the like is no mistake of its own, so only the condition is told of.
        let mut found = by_typing(&res);
        found.retain(|d| !unknown.contains_key(&res.files[d.site.file].path));
        for (file, of) in res.files.iter().enumerate() {
            let wrong = unknown.get(&of.path).into_iter().flatten();
            found.extend(wrong.map(|wrong| Site { file, span: wrong.span }.error("C005", &wrong.message)));
        }
        // What is wrong in the script of a layout is wrong in the layout.
        let made = res.files.iter().enumerate().filter(|(_, file)| layouts::is_made(file.source));
        let homes: BTreeMap<usize, Home> = made.filter_map(|(file, of)| Some((file, layouts::home(of.source)?))).collect();
        found.retain(|d| !homes.contains_key(&d.site.file) || d.severity.is_error());
        found.iter_mut().for_each(|d| show(d, &homes));
        let mut files = BTreeMap::new();
        for Site { file, .. } in found.iter().flat_map(sites) {
            if !files.contains_key(&file)
                && let Some(text) = self.text_of(&res.files[file].path)
            {
                files.insert(file, text);
            }
        }
        Some((seen, files, found))
    }

    /// The text of a script, by its path with the name of its package in front.
    fn text_of(&self, path: &str) -> Option<Text> {
        self.packages.iter().find_map(|package| {
            let path = path.strip_prefix(&package.name)?.strip_prefix('/')?;
            let script = package.scripts.iter().find(|script| script.path == path)?;
            // For the script of a layout it is the layout.
            Some(match layouts::is_made(&script.text).then(|| layouts::home(&script.text)).flatten() {
                Some(home) => Text { path: format!("{}{LAYOUT}", script.place.strip_suffix(OF_LAYOUT)?), text: home.text },
                None => Text { path: script.place.clone(), text: script.text.clone() },
            })
        })
    }

    /// Each script that can be read names one that can't. Without that it looks as if its types were checked and right.
    fn held_up(&self, res: &Resolution<'_>, unread: &BTreeSet<usize>) -> (BTreeMap<usize, Text>, Vec<hidl_compiler::Diagnostic>) {
        let first = unread.first().and_then(|&file| self.text_of(&res.files[file].path));
        let first = first.map_or_else(|| "each file".to_owned(), |text| text.path);
        let more = match unread.len() - 1 {
            0 => String::new(),
            1 => " and one more file".to_owned(),
            more => format!(" and {more} more files"),
        };
        let says = format!("Types aren't checked until {first}{more} can be read");
        let read = (0..res.files.len()).filter(|&file| !unread.contains(&file) && !layouts::is_made(res.files[file].source));
        let files: BTreeMap<_, _> = read.filter_map(|file| Some((file, self.text_of(&res.files[file].path)?))).collect();
        let top = Span { start: 0, end: 0 };
        let found = files.keys().map(|&file| Site { file, span: top }.info("T026", &says)).collect();
        (files, found)
    }
}

/// The mistakes of each project as it is checked by itself. Most of the time all of them say the same about types.
fn by_typing(res: &Resolution<'_>) -> Vec<hidl_compiler::Diagnostic> {
    let all = || res.project.iter().flat_map(|project| project.manifests.values());
    let typing = |file: usize| {
        let name = res.files[file].path.split_once('/').map(|(name, _)| name);
        all().find(|m| Some(m.name.as_str()) == name).map(|m| typing_in(m, all())).unwrap_or_default()
    };
    let of: Vec<_> = (0..res.files.len()).map(typing).collect();
    let modes = [TypingMode::Loose, TypingMode::Checked, TypingMode::Strict].into_iter().filter(|mode| of.contains(mode));
    let mistakes = |mode| all_errors(res, Some(mode)).into_iter().filter(|d| of[d.site.file] == mode).collect::<Vec<_>>();
    modes.flat_map(mistakes).collect()
}

/// Puts the places in scripts of layouts where they are in the layouts. Nobody can change such a script, so no fix does.
fn show(d: &mut hidl_compiler::Diagnostic, homes: &BTreeMap<usize, Home>) {
    if homes.is_empty() {
        return;
    }
    d.fixes.retain(|fix| fix.edits.iter().all(|(site, _)| !homes.contains_key(&site.file)));
    let related = d.related_messages.iter_mut().map(|(site, _)| site);
    for site in std::iter::once(&mut d.site).chain(&mut d.related).chain(related) {
        if let Some(home) = homes.get(&site.file) {
            site.span = home.span(site.span);
        }
    }
}

/// Every place that a mistake is about.
fn sites(d: &hidl_compiler::Diagnostic) -> impl Iterator<Item = Site> + '_ {
    let related = d.related_messages.iter().map(|(site, _)| *site);
    let edits = d
        .fixes
        .iter()
        .flat_map(|fix| &fix.edits)
        .map(|(site, _)| *site);
    std::iter::once(d.site)
        .chain(d.related.iter().copied())
        .chain(related)
        .chain(edits)
}

/// Where something in the text `before` is in the text `now`. Nothing if something in it or right at it changed.
fn moved(before: &str, now: &str, span: Span) -> Option<Span> {
    let (a, b) = (before.as_bytes(), now.as_bytes());
    let same = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    if a.len() == b.len() && same == a.len() || span.end < same {
        return Some(span);
    }
    let rest = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    if span.start <= a.len() - rest {
        return None;
    }
    let shift = |at: usize| (at + b.len()).checked_sub(a.len());
    Some(Span {
        start: shift(span.start)?,
        end: shift(span.end)?,
    })
}

impl Analysis {
    /// Changes whenever a file does.
    pub(crate) fn revision(&self) -> u64 {
        self.rev
    }

    /// The scripts of all packages, if there are packages.
    pub(crate) fn scripts(&self) -> Option<Scripts> {
        queries::scripts(&self.db, self.workspace, |packages, names| {
            let packages = packages.iter().map(|package| {
                let of = |file: &Source| {
                    (
                        file.path(&self.db).to_owned(),
                        file.text(&self.db).to_owned(),
                    )
                };
                let script = |(path, file): &(String, Source)| {
                    let (place, text) = of(file);
                    Script {
                        path: path.clone(),
                        place,
                        text,
                    }
                };
                Scripted {
                    name: package.name.to_owned(),
                    group: package.group,
                    manifest: of(&package.manifest),
                    scripts: package.scripts.iter().map(script).collect(),
                }
            });
            Scripts {
                packages: packages.collect(),
                names,
            }
        })
    }

    pub(crate) fn set_mistakes(&mut self, mistakes: Mistakes) {
        // What was found before a name got lost stays beside it.
        self.mistakes.keep(&mistakes, &[Seen::Partly, Seen::Nothing]);
        self.first_mistakes.keep(&mistakes, &[Seen::Nothing]);
        self.held_up.0.clear();
        for group in mistakes.0 {
            match group.seen {
                Seen::All => self.mistakes.0.push(group),
                Seen::Partly => self.first_mistakes.0.push(group),
                Seen::Nothing => self.held_up.0.push(group),
            }
        }
    }

    /// Compiles the scripts of all packages now. An editor that is typed into does that on another thread.
    pub fn check_types(&mut self) {
        if let Some(mistakes) = self.scripts().map(Scripts::check) {
            self.set_mistakes(mistakes);
        }
    }

    /// The mistakes about types in a script that were found last and are still there, and what keeps it from being checked.
    pub fn type_mistakes(&self, path: &str) -> Vec<Diagnostic> {
        let mut all = self.those_of(&self.mistakes, path);
        for one in self.those_of(&self.first_mistakes, path) {
            if !all
                .iter()
                .any(|known| known.location.range == one.location.range)
            {
                all.push(one);
            }
        }
        all.extend(self.those_of(&self.held_up, path));
        all
    }

    fn those_of(&self, mistakes: &Mistakes, path: &str) -> Vec<Diagnostic> {
        mistakes.0.iter().flat_map(|group| self.those_in(group, path)).collect()
    }

    fn those_in(&self, group: &Group, path: &str) -> Vec<Diagnostic> {
        let Group { files, found, .. } = group;
        let place = |site: &Site| -> Option<Location> {
            let Text { path, text } = files.get(&site.file)?;
            let file = self.source(path).ok()?;
            let span = moved(text, file.text(&self.db), site.span)?;
            Some(queries::location(&self.db, file, span))
        };
        let own = |d: &&hidl_compiler::Diagnostic| {
            files
                .get(&d.site.file)
                .is_some_and(|text| text.path == path)
        };
        let found = found.iter().filter(own).filter_map(|d| {
            let edits = |edits: &[(Site, String)]| {
                let edits = edits
                    .iter()
                    .map(|(site, text)| Some((place(site)?, text.clone())));
                edits.collect::<Option<Vec<_>>>()
            };
            let fixes = d.fixes.iter().filter_map(|fix| {
                Some(DiagnosticFix {
                    title: fix.title.clone(),
                    edits: edits(&fix.edits)?,
                    applicability: fix.applicability,
                })
            });
            Some(Diagnostic {
                code: d.code,
                severity: d.severity,
                location: place(&d.site)?,
                message: d.message.clone(),
                related: d.related.iter().filter_map(place).collect(),
                related_messages: edits(&d.related_messages).unwrap_or_default(),
                suggestion: d.suggestion.clone(),
                help: d.help.clone(),
                fixes: fixes.collect(),
                cost: d.cost.clone(),
                hot: d.hot,
            })
        });
        found.collect()
    }

    /// Everything known to be wrong in a file.
    pub(crate) fn all_diagnostics(&self, path: &str) -> super::Result<Vec<Diagnostic>> {
        let mut result = self.diagnostics(path)?.to_vec();
        let known: Vec<_> = result.iter().map(|d| d.location.range).collect();
        let new = self.type_mistakes(path).into_iter();
        result.extend(new.filter(|d| !known.contains(&d.location.range)));
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_moves_with_what_is_written_around_it() {
        let span = |text: &str| {
            let start = text.find("bad").unwrap();
            Span {
                start,
                end: start + 3,
            }
        };
        let of = |before: &str, now: &str| moved(before, now, span(before));
        for now in [
            "let a = bad;",
            "let abc = bad;",
            "l = bad;",
            "let a = bad; more",
            "\nlet a = bad;",
        ] {
            assert_eq!(of("let a = bad;", now), Some(span(now)), "{now}");
        }
        for now in [
            "let a = ba;",
            "let a = badly;",
            "let a = xbad;",
            "let a = ;",
            "",
        ] {
            assert_eq!(of("let a = bad;", now), None, "{now}");
        }
    }
}
