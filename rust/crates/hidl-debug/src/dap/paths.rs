//! Which file of the program an editor means. The editor names it by its place
//! on the disk, in the way of its system, and the program by its place in the
//! project.
use super::launch;

/// The places in `files` of those that `query` may mean: one, unless two are
/// equally good. The path that says most of the query wins, so
/// `/game/scripts/Hero.hor` is `scripts/Hero.hor` even if there is a
/// `Hero.hor` as well.
pub(super) fn find<'a>(query: &str, files: impl Iterator<Item = &'a str>) -> Vec<usize> {
    let query = plain(query);
    let files: Vec<String> = files.map(plain).collect();
    let best = |query: &str, files: &[String]| {
        let within = files.iter().enumerate().filter(|(_, file)| ends(query, file));
        let longest = within.max_by_key(|(_, file)| file.len());
        if let Some((_, longest)) = longest {
            return places(files, |file| file == longest);
        }
        places(files, |file| ends(file, query))
    };
    let found = best(&query, &files);
    if !found.is_empty() {
        return found;
    }
    // Windows and most Macs do not tell `D:/Game` from `d:/game`.
    let files: Vec<String> = files.iter().map(|file| file.to_lowercase()).collect();
    best(&query.to_lowercase(), &files)
}

/// The places in `files` of those that are the same file on the disk as `query`. The editor may have come to it through a link: on
/// macOS `/var/game` is `/private/var/game`.
pub(super) fn find_on_disk(query: &str, files: &[String]) -> Vec<usize> {
    let real = |path: &str| std::fs::canonicalize(launch::program_path(path, None)).ok();
    let Some(query) = real(query) else { return vec![] };
    places(files, |file| real(file).as_ref() == Some(&query))
}

fn places(files: &[String], is: impl Fn(&String) -> bool) -> Vec<usize> {
    let all = files.iter().enumerate();
    all.filter(|(_, file)| is(file)).map(|(place, _)| place).collect()
}

/// Whether the last parts of `path` are `end`.
fn ends(path: &str, end: &str) -> bool {
    path.strip_suffix(end).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'))
}

pub(super) fn plain(raw: &str) -> String {
    let path = launch::program_path(raw, None).replace('\\', "/");
    // `\\?\C:\game` is what Windows makes of a path when asked for the full one.
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let parts = path.split('/').enumerate();
    let kept = parts.filter(|(place, part)| *part != "." && (*place == 0 || !part.is_empty()));
    kept.map(|(_, part)| part).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::find;

    const FILES: [&str; 4] = ["Hero.hor", "horizon.hor", "scripts/Hero.hor", "scripts/ui/Menu.hor"];

    #[test]
    fn an_editor_of_any_system_names_a_script() {
        for (query, is) in [
            ("/games/one/scripts/Hero.hor", 2),
            ("/games/one/Hero.hor", 0),
            ("scripts/Hero.hor", 2),
            ("./scripts/./Hero.hor", 2),
            ("Menu.hor", 3),
            (r"C:\games\one\scripts\Hero.hor", 2),
            (r"\\?\C:\games\one\scripts\ui\Menu.hor", 3),
            (r"\\server\games\one\scripts\Hero.hor", 2),
            (r"c:\Games\One\Scripts\hero.hor", 2),
            ("file:///c%3A/games/one/scripts/Hero.hor", 2),
            ("C:/games/one//scripts/Hero.hor", 2),
        ] {
            assert_eq!(find(query, FILES.into_iter()), [is], "{query}");
        }
        for query in ["/games/one/scripts/Other.hor", "/games/one/SuperHero.hor", ""] {
            assert!(find(query, FILES.into_iter()).is_empty(), "{query}");
        }
        let windows = [r"scripts\Hero.hor", "Hero.hor"];
        assert_eq!(find("D:/one/scripts/Hero.hor", windows.into_iter()), [0]);
        assert_eq!(find("Hero.hor", ["a/Hero.hor", "b/Hero.hor"].into_iter()), [0, 1]);
    }
}
