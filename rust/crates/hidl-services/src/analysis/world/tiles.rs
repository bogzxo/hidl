//! What can be written in a painted map, `cave.tiles.hor`. What there is stands in [`hidl_compiler::tiles`].
use super::documents::{self, Offer, Offers, Spot, row};
use super::*;
use hidl_compiler::tiles::{Field, KIND, LAYER, MAP, SET, TILE, is_tiles};

/// Something new with a name, whose fields that it needs are there already.
fn new(label: &str, doc: &str, text: &str) -> Offer {
    row(label, CompletionKind::Keyword, "", doc).snippet(text)
}

fn whole_map() -> Offer {
    let text = "tiles {\n    size: (${1:16}, ${2:16}),\n    sets: {\n        ${3:ground}: {\n            image: \"$4\",\n            \
                kinds: {\n                \"#\": { tile: (0, 0), solid: true },\n            },\n        },\n    },\n    \
                layers: {\n        ${3:ground}: {\n            rows: [\n                \"$0\",\n            ],\n        },\n    },\n}";
    new(KIND, "A map that is painted with the tiles of pictures.", text)
}

impl Analysis {
    pub(in crate::analysis) fn tiles_offers(&self, path: &str, byte: usize, start: usize) -> Option<Offers> {
        if !is_tiles(path) {
            return None;
        }
        let ast = &queries::parse(&self.db, self.source(path).ok()?).ast;
        let (quoted, start, end) =
            documents::between_quotes(ast, byte).map_or((false, start, byte), |(from, to)| (true, from, to));
        let spot = Spot::read(ast, if quoted { start - 1 } else { start });
        // The names of the blocks around the caret, from the outside.
        let blocks = spot.frames.iter().filter(|frame| frame.opener == b'{');
        let around: Vec<_> = blocks.map(|frame| spot.words(frame.header.clone()).first().copied().unwrap_or("")).collect();
        let fields: &[Field] = match around[1.min(around.len())..] {
            [] if !around.is_empty() => MAP,
            ["sets", _] => SET,
            ["sets", _, "kinds", _] => TILE,
            ["layers", _] => LAYER,
            _ => &[],
        };
        let entry = spot.entry();
        let in_block = spot.frame().opener == b'{';
        let offers = match entry.as_slice() {
            ["image", ":"] if quoted => self.pictures(path),
            _ if quoted => vec![],
            [] if around.is_empty() && spot.tokens.is_empty() => vec![whole_map()],
            [] if in_block => match around[1..] {
                ["sets"] => vec![new("set", "A picture with tiles.", "${1:name}: { image: \"$2\", kinds: { $0 } },")],
                ["sets", _, "kinds"] => {
                    vec![new("\"#\"", "A tile, behind the sign that stands for it in the rows.", "\"${1:#}\": { tile: ($2, $3)$0 },")]
                }
                ["layers"] => {
                    vec![new("layer", "Something to paint on, in front of the ones before it.", "${1:name}: { rows: [\"$0\"] },")]
                }
                _ => {
                    let used = spot.used(ast, byte);
                    let free = fields.iter().filter(|field| !used.contains(field.name));
                    let offer = |field: &Field| {
                        let offer = row(field.name, CompletionKind::Field, field.form, field.doc);
                        offer.inserts(format!("{}: ", field.name))
                    };
                    free.map(offer).collect()
                }
            },
            [name, ":"] if in_block && fields.iter().any(|field| field.name == *name) => match *name {
                "solid" | "flip_x" | "flip_y" | "front" | "visible" => {
                    ["true", "false"].map(|word| row(word, CompletionKind::Keyword, "", "")).into()
                }
                "turn" => ["90deg", "180deg", "270deg"].map(|turn| row(turn, CompletionKind::Value, "", "To the left.")).into(),
                _ => vec![],
            },
            _ => vec![],
        };
        Some(Offers { start, end, offers })
    }

    fn pictures(&self, path: &str) -> Vec<Offer> {
        let folder = queries::package_root(&self.db, self.workspace, path);
        let assets = self.workspace.assets(&self.db).iter();
        let pictures = assets.filter(|file| asset_kind(file) == Some("sprites"));
        let inside = pictures.filter_map(|file| Some(file.strip_prefix(folder)?.trim_start_matches('/')));
        inside.map(|file| row(file, CompletionKind::File, "", "")).collect()
    }
}
