//! SC4: Comment-preserving three-way structural merge driver.
//!
//! Merges disjoint property/declaration edits key-by-key while keeping comments/trivia
//! intact, and reports true value conflicts with exact key paths.
mod world;

use crate::diff::{extract_values, same_value, walk_values};
use hidl_syntax::{ParseOptions, parse};
use std::collections::{BTreeMap, BTreeSet};

/// One unresolvable conflict on a single key path (SC4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeConflict {
    pub path: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
}

/// Output of a three-way structural merge (SC4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeOutcome {
    pub merged: String,
    pub conflicts: Vec<MergeConflict>,
}

impl MergeOutcome {
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }
}

/// Merge `ours` and `theirs` against `base` key-by-key, keeping comments from `ours`.
pub fn merge_three_way(base: &str, ours: &str, theirs: &str) -> MergeOutcome {
    if let Some(outcome) = world::merge(base, ours, theirs) {
        return outcome;
    }
    let base_vals = extract_values(base);
    let ours_vals = extract_values(ours);
    let theirs_vals = extract_values(theirs);

    let mut all_keys = BTreeSet::new();
    all_keys.extend(base_vals.keys().cloned());
    all_keys.extend(ours_vals.keys().cloned());
    all_keys.extend(theirs_vals.keys().cloned());

    let mut updates: BTreeMap<String, String> = BTreeMap::new();
    let mut additions: Vec<(String, String)> = Vec::new();
    let mut conflicts = Vec::new();

    for key in all_keys {
        let b = base_vals.get(&key);
        let o = ours_vals.get(&key);
        let t = theirs_vals.get(&key);

        let same = |x: Option<&String>, y: Option<&String>| match (x, y) {
            (Some(x), Some(y)) => same_value(x, y),
            (None, None) => true,
            _ => false,
        };
        if same(o, t) {
            continue;
        }
        if same(o, b) {
            // Only theirs changed (or added/removed).
            match t {
                Some(new_val) => {
                    if o.is_some() {
                        updates.insert(key, new_val.clone());
                    } else {
                        additions.push((key, new_val.clone()));
                    }
                }
                None => {
                    conflicts.push(MergeConflict {
                        path: key,
                        base: b.cloned(),
                        ours: o.cloned(),
                        theirs: None,
                    });
                }
            }
        } else if same(t, b) {
            // Only ours changed; keep our text and comments as-is.
        } else {
            // Both sides modified the same key differently.
            conflicts.push(MergeConflict {
                path: key,
                base: b.cloned(),
                ours: o.cloned(),
                theirs: t.cloned(),
            });
        }
    }

    // Apply value updates directly onto `ours` preserving all surrounding comments and formatting.
    let mut merged = ours.to_owned();
    if !updates.is_empty() {
        let parsed = parse(
            &merged,
            ParseOptions {
                retain_trivia: true,
            },
        );
        let ast = &parsed.ast;
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        // Replace by exact path: two shapes may both have a `damage` field.
        walk_values(ast, &mut |key, span| {
            if let Some(new_val) = updates.get(&key) {
                edits.push((span.start, span.end, new_val.clone()));
            }
        });
        edits.sort_by_key(|(s, e, _)| (*s, *e));
        let mut out = String::with_capacity(merged.len());
        let mut cursor = 0usize;
        for (start, end, text) in edits {
            if start < cursor || end > merged.len() {
                continue;
            }
            out.push_str(&merged[cursor..start]);
            out.push_str(&text);
            cursor = end;
        }
        out.push_str(&merged[cursor..]);
        merged = out;
    }

    if !additions.is_empty() {
        if !merged.is_empty() && !merged.ends_with('\n') {
            merged.push('\n');
        }
        for (key, val) in additions {
            merged.push_str(&format!(
                "// merged from theirs: {key}\nlet {key} = {val};\n"
            ));
        }
    }

    MergeOutcome { merged, conflicts }
}
