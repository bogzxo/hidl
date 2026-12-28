//! Web sockets, the part of the library that is written in HIDL. A program that names them has the file as one more of its own.
use super::extension::Library;
use super::written::{self, Written};
use crate::{Access, Diagnostic, File, Module, Resolution};
use std::collections::BTreeSet;

pub const SOCKETS: Library = Library {
    name: "ws",
    version: [1, 0, 0],
    manifest: Module { path: "ws/project.hor", source: include_str!("sockets/project.hor") },
    script: Module { path: "ws.hor", source: include_str!("sockets/ws.hor") },
};

pub const WRITTEN: Written = Written {
    library: SOCKETS,
    beside: "~ws/ws.hor",
    folder: "<ws>",
    types: &[
        ("WebSocket", "A two-way connection to a server."),
        ("WebSocketState", "State of a `WebSocket`: `open`, `closed`, `lost` or `failed`."),
    ],
    is_in: are_in,
};

/// Whether this is the file of the library.
pub fn is_ours(file: &File<'_>) -> bool {
    file.source == SOCKETS.script.source
}

/// Whether a script may have to do with web sockets. That it names something like it is enough.
pub fn are_in(source: &str) -> bool {
    source.contains("WebSocket") || source.contains("\"WS ") || written::calls(source, "ws.")
}

/// What a host names among its functions if the game may use the network.
pub const NETWORK: &str = "$network";

/// Calls of `ws.connect` in a game that may not use the network. A program may, unless its manifest says otherwise, and hears of
/// that as it runs.
pub(crate) fn not_allowed(out: &Resolution<'_>) -> Vec<Diagnostic> {
    let Some(own) = out.files.iter().position(is_ours) else { return vec![] };
    let is_game = |file: usize| crate::gameplay::words::is_game(&out.files[file].ast);
    let is_engine = out.project.as_ref().is_none_or(|project| project.manifests.is_empty());
    let games: BTreeSet<&str> = match &out.project {
        // Scripts that name their namespaces and belong to no project have one without a manifest.
        Some(project) if !project.manifests.is_empty() => {
            let nets = |uses: &Vec<String>| uses.iter().any(|name| name == "net");
            let mut manifests = project.manifests.iter().filter(|(name, _)| written::named(name).is_none());
            if manifests.any(|(_, manifest)| manifest.uses.as_ref().is_some_and(nets)) {
                return vec![];
            }
            // A project with a syntax error has no packages yet.
            let files = project.packages.iter().enumerate().filter(|&(file, _)| is_game(file));
            files.map(|(_, package)| package.as_str()).collect()
        }
        // Only an engine names functions of its own.
        _ if out.effects.is_empty() || out.effects.contains(&NETWORK) => return vec![],
        _ => BTreeSet::new(),
    };
    let connects = |reference: &&crate::Reference| {
        let Access::Global(slot) = reference.access else { return false };
        let binding = out.binding(slot);
        let package = |file: usize| out.project.as_ref().and_then(|project| project.packages.get(file));
        let is_in_game = || is_engine || package(reference.site.file).is_some_and(|package| games.contains(package.as_str()));
        binding.site.file == own && binding.name == "connect" && reference.site.file != own && is_in_game()
    };
    let message = "This project has no network access. Add `uses: [net]` to project.hor";
    out.references.iter().filter(connects).map(|reference| reference.site.error("R001", message)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_that_names_them_has_the_file() {
        for source in [
            "let a = await ws.connect(\"ws://a\");",
            "func chat(socket: WebSocket) { }",
            "http.serve(\"a\", new { \"WS /chat\": socket => 1 });",
        ] {
            assert!(are_in(source), "{source}");
        }
        for source in ["rows.push(1);", "let ws = 1;", "news.ws.x();", "my_ws.connect();", ""] {
            assert!(!are_in(source), "{source}");
        }
        assert!(!WRITTEN.is_wanted(["ws.connect", SOCKETS.script.source]));
    }
}
