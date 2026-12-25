//! Standalone Horizon.UI desktop application API (`std/ui`) for HIDL apps.
//!
//! Aligns with Horizon.UI's component model (`direction`, `spacing`, `color`,
//! `size`, `children`, `layout`) as used by `hosts/horizon-v1`.
//! Runs headless/scripted mode when `HIDL_UI_HEADLESS=1` so CI and tests can
//! inspect the computed layout tree, dispatch events, and verify exit codes.

use super::*;
use hidl_runtime::Text;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
};

#[derive(Default)]
struct UiRuntime {
    next_id: i64,
    states: BTreeMap<i64, V>,
    events: Vec<(i64, String)>,
    focused_id: Option<String>,
    accent_index: usize,
}

const ACCENT_CYCLE: &[[f32; 4]] = &[
    [0.663, 0.608, 1.0, 1.0],  // lavender #a99bff
    [0.369, 0.918, 0.831, 1.0], // teal #5eead4
    [0.984, 0.573, 0.235, 1.0], // amber #fb923c
    [0.957, 0.447, 0.714, 1.0], // rose #f472b6
];

/// `value` between `min` and `max`, which are what a script wrote, the wrong way round or no numbers as they may be.
fn within(value: f64, min: f64, max: f64) -> f64 {
    value.max(min).min(max)
}

fn find_node_by_id(heap: &Heap, root: &V, target_id: &str) -> Option<hidl_runtime::Handle<hidl_runtime::Object>> {
    let V::Object(h) = root else { return None };
    let f = heap.object(*h).ok()?;
    let id = match f.get("id") {
        Some(V::Text(t)) => t.as_str().to_owned(),
        Some(V::Int(n)) => n.to_string(),
        _ => String::new(),
    };
    if id == target_id {
        return Some(*h);
    }
    if let Some(V::List(lh)) = f.get("children")
        && let Ok(list) = heap.list(*lh)
    {
        for child in list {
            if let Some(found) = find_node_by_id(heap, child, target_id) {
                return Some(found);
            }
        }
    }
    None
}

fn read_binding_ref(heap: &Heap, binding: Option<&V>) -> Option<(i64, String)> {
    let V::Object(bh) = binding? else { return None };
    let bf = heap.object(*bh).ok()?;
    let V::Int(state_id) = bf.get("state_id")? else { return None };
    let V::Text(key) = bf.get("key")? else { return None };
    Some((*state_id, key.as_str().to_owned()))
}

fn write_state_field(heap: &mut Heap, state_id: i64, key: &str, value: V) {
    let state_val = UI_RT.with(|rt| rt.borrow().states.get(&state_id).cloned());
    match state_val {
        Some(V::Object(sh)) => {
            let _ = heap.set_field(sh, key, value);
        }
        Some(V::Map(mh)) => {
            let _ = heap.map_insert(mh, key, value);
        }
        _ => {
            UI_RT.with(|rt| rt.borrow_mut().states.insert(state_id, value));
        }
    }
}

fn read_state_field(heap: &Heap, state_id: i64, key: &str) -> Option<V> {
    let state_val = UI_RT.with(|rt| rt.borrow().states.get(&state_id).cloned())?;
    match state_val {
        V::Object(sh) => heap.object(sh).ok()?.get(key).cloned(),
        V::Map(mh) => heap.map(mh).ok()?.get(key).cloned(),
        other => Some(other),
    }
}

fn first_state_with_int_key(heap: &Heap, key: &str) -> Option<(i64, i64)> {
    let ids: Vec<(i64, V)> = UI_RT.with(|rt| {
        rt.borrow()
            .states
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect()
    });
    for (id, val) in ids {
        if let V::Object(sh) = val
            && let Ok(f) = heap.object(sh)
            && let Some(V::Int(n)) = f.get(key)
        {
            return Some((id, *n));
        }
    }
    None
}

enum UiEvent {
    Click { x: u32, y: u32 },
    ClickId(String),
    DragSlider { id: String, value: f64 },
    TypeText { id: Option<String>, text: String },
    Backspace { id: Option<String> },
}

fn apply_interaction(
    heap: &mut Heap,
    root: &V,
    theme_val: Option<&V>,
    hitboxes: &[super::ui_render::HitBox],
    event: &UiEvent,
) -> bool {
    match event {
        UiEvent::Click { x, y } => {
            let hit = hitboxes.iter().rev().find(|hb| hb.contains(*x, *y)).cloned();
            let Some(hb) = hit else { return false };
            if hb.kind == "slider" {
                if let Some(nh) = find_node_by_id(heap, root, &hb.id) {
                    let (min, max, binding) = {
                        let Ok(f) = heap.object(nh) else { return false };
                        let min = match f.get("min") {
                            Some(V::Int(n)) => *n as f64,
                            Some(V::F64(n)) => *n,
                            _ => 0.0,
                        };
                        let max = match f.get("max") {
                            Some(V::Int(n)) => *n as f64,
                            Some(V::F64(n)) => *n,
                            _ => 100.0,
                        };
                        (min, max, read_binding_ref(heap, f.get("binding")))
                    };
                    let t = ((*x as f64 - hb.x as f64) / hb.w.max(1) as f64).clamp(0.0, 1.0);
                    let val = (min + (max - min) * t).round();
                    let _ = heap.set_field(nh, "value", V::F64(val));
                    if let Some((sid, key)) = binding {
                        write_state_field(heap, sid, &key, V::Int(val as i64));
                    }
                    UI_RT.with(|rt| rt.borrow_mut().events.push((0, format!("slider:{}", hb.id))));
                    return true;
                }
                return false;
            }
            apply_interaction(heap, root, theme_val, hitboxes, &UiEvent::ClickId(hb.id))
        }
        UiEvent::ClickId(id) => {
            let Some(nh) = find_node_by_id(heap, root, id) else {
                return false;
            };
            let (kind, action, binding, checked) = {
                let Ok(f) = heap.object(nh) else { return false };
                let kind = match f.get("kind") {
                    Some(V::Text(t)) => t.as_str().to_owned(),
                    _ => String::new(),
                };
                let action = match f.get("action") {
                    Some(V::Text(t)) => Some(t.as_str().to_owned()),
                    _ => None,
                };
                let binding = read_binding_ref(heap, f.get("binding"));
                let checked = matches!(f.get("checked"), Some(V::Bool(true)));
                (kind, action, binding, checked)
            };
            match kind.as_str() {
                "button" => {
                    let act = action.as_deref().unwrap_or(match id.as_str() {
                        "inc_btn" => "inc",
                        "dec_btn" => "dec",
                        "reset_btn" => "reset",
                        "apply_btn" | "theme_btn" => "toggle_theme",
                        _ => "",
                    });
                    match act {
                        "inc" | "dec" | "reset" => {
                            let target = binding.or_else(|| {
                                first_state_with_int_key(heap, "count").map(|(sid, _)| (sid, "count".to_owned()))
                            });
                            if let Some((sid, key)) = target {
                                let cur = match read_state_field(heap, sid, &key) {
                                    Some(V::Int(n)) => n,
                                    _ => 0,
                                };
                                let next = match act {
                                    "inc" => cur.wrapping_add(1),
                                    "dec" => cur.wrapping_sub(1),
                                    _ => 0,
                                };
                                write_state_field(heap, sid, &key, V::Int(next));
                            }
                        }
                        "toggle_theme" => {
                            if let Some(V::Object(th)) = theme_val {
                                let idx = UI_RT.with(|rt| {
                                    let mut r = rt.borrow_mut();
                                    r.accent_index = (r.accent_index + 1) % ACCENT_CYCLE.len();
                                    r.accent_index
                                });
                                let _ = heap.set_field(*th, "accent", V::Vec4(Rc::new(ACCENT_CYCLE[idx])));
                            }
                        }
                        _ => {}
                    }
                    UI_RT.with(|rt| rt.borrow_mut().events.push((0, format!("click:{id}"))));
                    true
                }
                "checkbox" => {
                    let next = !checked;
                    let _ = heap.set_field(nh, "checked", V::Bool(next));
                    if let Some((sid, key)) = binding {
                        write_state_field(heap, sid, &key, V::Bool(next));
                    }
                    UI_RT.with(|rt| rt.borrow_mut().events.push((0, format!("toggle:{id}"))));
                    true
                }
                "textbox" => {
                    UI_RT.with(|rt| {
                        let mut r = rt.borrow_mut();
                        r.focused_id = Some(id.clone());
                        r.events.push((0, format!("focus:{id}")));
                    });
                    true
                }
                _ => false,
            }
        }
        UiEvent::DragSlider { id, value } => {
            let Some(nh) = find_node_by_id(heap, root, id) else {
                return false;
            };
            let (min, max, binding) = {
                let Ok(f) = heap.object(nh) else { return false };
                let min = match f.get("min") {
                    Some(V::Int(n)) => *n as f64,
                    Some(V::F64(n)) => *n,
                    _ => 0.0,
                };
                let max = match f.get("max") {
                    Some(V::Int(n)) => *n as f64,
                    Some(V::F64(n)) => *n,
                    _ => 100.0,
                };
                (min, max, read_binding_ref(heap, f.get("binding")))
            };
            let clamped = within(*value, min, max);
            let _ = heap.set_field(nh, "value", V::F64(clamped));
            if let Some((sid, key)) = binding {
                write_state_field(heap, sid, &key, V::Int(clamped as i64));
            }
            UI_RT.with(|rt| rt.borrow_mut().events.push((0, format!("drag:{id}"))));
            true
        }
        UiEvent::TypeText { id, text } => {
            let target_id = id
                .clone()
                .or_else(|| UI_RT.with(|rt| rt.borrow().focused_id.clone()));
            let Some(tid) = target_id else { return false };
            UI_RT.with(|rt| rt.borrow_mut().focused_id = Some(tid.clone()));
            let Some(nh) = find_node_by_id(heap, root, &tid) else {
                return false;
            };
            let (binding, cur_node_val) = {
                let Ok(f) = heap.object(nh) else { return false };
                let val = match f.get("value") {
                    Some(V::Text(t)) => t.as_str().to_owned(),
                    _ => String::new(),
                };
                (read_binding_ref(heap, f.get("binding")), val)
            };
            if let Some((sid, key)) = binding {
                let mut cur = match read_state_field(heap, sid, &key) {
                    Some(V::Text(t)) => t.as_str().to_owned(),
                    _ => cur_node_val,
                };
                cur.push_str(text);
                write_state_field(heap, sid, &key, V::Text(cur.clone().into()));
                let _ = heap.set_field(nh, "value", V::Text(cur.into()));
            } else {
                let mut cur = cur_node_val;
                cur.push_str(text);
                let _ = heap.set_field(nh, "value", V::Text(cur.into()));
            }
            UI_RT.with(|rt| rt.borrow_mut().events.push((0, format!("type:{tid}"))));
            true
        }
        UiEvent::Backspace { id } => {
            let target_id = id
                .clone()
                .or_else(|| UI_RT.with(|rt| rt.borrow().focused_id.clone()));
            let Some(tid) = target_id else { return false };
            let Some(nh) = find_node_by_id(heap, root, &tid) else {
                return false;
            };
            let (binding, cur_node_val) = {
                let Ok(f) = heap.object(nh) else { return false };
                let val = match f.get("value") {
                    Some(V::Text(t)) => t.as_str().to_owned(),
                    _ => String::new(),
                };
                (read_binding_ref(heap, f.get("binding")), val)
            };
            if let Some((sid, key)) = binding {
                let mut cur = match read_state_field(heap, sid, &key) {
                    Some(V::Text(t)) => t.as_str().to_owned(),
                    _ => cur_node_val,
                };
                cur.pop();
                write_state_field(heap, sid, &key, V::Text(cur.clone().into()));
                let _ = heap.set_field(nh, "value", V::Text(cur.into()));
            } else {
                let mut cur = cur_node_val;
                cur.pop();
                let _ = heap.set_field(nh, "value", V::Text(cur.into()));
            }
            UI_RT.with(|rt| rt.borrow_mut().events.push((0, format!("backspace:{tid}"))));
            true
        }
    }
}

thread_local! {
    static UI_RT: RefCell<UiRuntime> = RefCell::new(UiRuntime::default());
}

fn next_id() -> i64 {
    UI_RT.with(|rt| {
        let mut r = rt.borrow_mut();
        r.next_id += 1;
        r.next_id
    })
}

fn make_node(
    heap: &mut Heap,
    kind: &str,
    direction: Option<&str>,
    props: &[(&str, V)],
    children: Option<V>,
) -> Result<V> {
    let obj = heap.alloc_object()?;
    heap.set_field(obj, "id", V::Int(next_id()))?;
    heap.set_field(obj, "kind", V::Text(kind.into()))?;
    if let Some(dir) = direction {
        heap.set_field(obj, "direction", V::Text(dir.into()))?;
    }
    heap.set_field(obj, "spacing", V::Int(0))?;
    for (k, v) in props {
        heap.set_field(obj, k, v.clone())?;
    }
    let kids = match children {
        Some(V::List(h)) => V::List(h),
        Some(other) => {
            return Err(Error::Data(if matches!(other, V::Null) {
                "expected list of children"
            } else {
                "children must be a list"
            }));
        }
        None => V::List(heap.alloc_list()?),
    };
    heap.set_field(obj, "children", kids)?;
    Ok(V::Object(obj))
}

fn make_node_from_spec(
    heap: &mut Heap,
    kind: &str,
    default_direction: Option<&str>,
    default_props: &[(&str, V)],
    spec_handle: hidl_runtime::Handle<hidl_runtime::Object>,
) -> Result<V> {
    let pairs: Vec<(Text, V)> = heap
        .object(spec_handle)?
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let has_key = |name: &str| pairs.iter().any(|(k, _)| k.as_str() == name);
    let obj = heap.alloc_object()?;
    if !has_key("id") {
        heap.set_field(obj, "id", V::Int(next_id()))?;
    }
    if !has_key("kind") {
        heap.set_field(obj, "kind", V::Text(kind.into()))?;
    }
    if let Some(dir) = default_direction
        && !has_key("direction")
    {
        heap.set_field(obj, "direction", V::Text(dir.into()))?;
    }
    if !has_key("spacing") {
        heap.set_field(obj, "spacing", V::Int(0))?;
    }
    let has_children = has_key("children");
    for (k, v) in default_props {
        if !has_key(k) {
            heap.set_field(obj, k, v.clone())?;
        }
    }
    for (k, v) in pairs {
        heap.set_field(obj, k.as_str(), v)?;
    }
    if !has_children {
        let kids = heap.alloc_list()?;
        heap.set_field(obj, "children", V::List(kids))?;
    }
    Ok(V::Object(obj))
}

fn make_container(
    heap: &mut Heap,
    kind: &str,
    direction: &str,
    default_props: &[(&str, V)],
    arg: &V,
) -> Result<V> {
    match arg {
        V::Object(sh) => make_node_from_spec(heap, kind, Some(direction), default_props, *sh),
        V::List(_) => make_node(heap, kind, Some(direction), default_props, Some(arg.clone())),
        _ => Err(Error::Argument(0)),
    }
}

fn make_leaf_text(
    heap: &mut Heap,
    kind: &str,
    text_key: &str,
    default_props: &[(&str, V)],
    arg: &V,
) -> Result<V> {
    match arg {
        V::Object(sh) => make_node_from_spec(heap, kind, None, default_props, *sh),
        V::Text(s) => {
            let mut props = Vec::with_capacity(default_props.len() + 1);
            props.push((text_key, V::Text(s.clone())));
            props.extend_from_slice(default_props);
            make_node(heap, kind, None, &props, None)
        }
        _ => Err(Error::Argument(0)),
    }
}

fn compute_layout(heap: &mut Heap, node: &V, x: f64, y: f64) -> Result<V> {
    let V::Object(h) = node else {
        return Err(Error::Argument(0));
    };
    let fields = heap.object(*h)?;
    let id = match fields.get("id") {
        Some(V::Int(n)) => *n,
        _ => 0,
    };
    let kind = match fields.get("kind") {
        Some(V::Text(t)) => t.clone(),
        _ => Text::from("node"),
    };
    let direction = match fields.get("direction") {
        Some(V::Text(t)) => t.as_str().to_owned(),
        _ => String::from("vertical"),
    };
    let spacing = match fields.get("spacing") {
        Some(V::Int(n)) => (*n).max(0) as f64,
        Some(V::F64(n)) if n.is_finite() => n.max(0.0),
        _ => 0.0,
    };
    let (mut w, mut hgt) = match fields.get("size") {
        Some(V::Vec2(v)) => (v[0] as f64, v[1] as f64),
        _ => (0.0, 0.0),
    };
    let child_vals: Vec<V> = match fields.get("children") {
        Some(V::List(lh)) => heap.list(*lh)?.to_vec(),
        _ => vec![],
    };
    let horizontal = direction == "horizontal";
    let mut cx = x;
    let mut cy = y;
    let mut laid_children = Vec::with_capacity(child_vals.len());
    let mut span_main = 0.0f64;
    let mut span_cross = 0.0f64;
    for (i, child) in child_vals.iter().enumerate() {
        let laid = compute_layout(heap, child, cx, cy)?;
        let V::Object(ch) = laid else { continue };
        let cf = heap.object(ch)?;
        let cw = match cf.get("width") {
            Some(V::F64(n)) => *n,
            _ => 0.0,
        };
        let chgt = match cf.get("height") {
            Some(V::F64(n)) => *n,
            _ => 0.0,
        };
        if i > 0 {
            span_main += spacing;
            if horizontal {
                cx += spacing;
            } else {
                cy += spacing;
            }
        }
        if horizontal {
            span_main += cw;
            span_cross = span_cross.max(chgt);
            cx += cw;
        } else {
            span_main += chgt;
            span_cross = span_cross.max(cw);
            cy += chgt;
        }
        laid_children.push(laid);
    }
    if w <= 0.0 {
        w = if horizontal { span_main } else { span_cross }.max(100.0);
    }
    if hgt <= 0.0 {
        hgt = if horizontal { span_cross } else { span_main }.max(24.0);
    }
    let out = heap.alloc_object()?;
    heap.set_field(out, "id", V::Int(id))?;
    heap.set_field(out, "kind", V::Text(kind))?;
    heap.set_field(out, "x", V::F64(x))?;
    heap.set_field(out, "y", V::F64(y))?;
    heap.set_field(out, "width", V::F64(w))?;
    heap.set_field(out, "height", V::F64(hgt))?;
    let list = heap.list_from(laid_children)?;
    heap.set_field(out, "children", V::List(list))?;
    Ok(V::Object(out))
}

fn node_count(heap: &Heap, node: &V) -> usize {
    let V::Object(h) = node else { return 0 };
    let Ok(fields) = heap.object(*h) else { return 0 };
    let mut total = 1usize;
    if let Some(V::List(lh)) = fields.get("children")
        && let Ok(kids) = heap.list(*lh)
    {
        for kid in kids {
            total += node_count(heap, kid);
        }
    }
    total
}

fn default_theme(heap: &mut Heap, name: &str) -> Result<V> {
    let obj = heap.alloc_object()?;
    heap.set_field(obj, "name", V::Text(name.into()))?;
    let is_light = name == "light";
    let (bg, surface, fg, accent) = if is_light {
        (
            [0.97f32, 0.97, 0.98, 1.0],
            [1.0f32, 1.0, 1.0, 1.0],
            [0.10f32, 0.11, 0.14, 1.0],
            [0.36f32, 0.30, 0.85, 1.0],
        )
    } else {
        (
            [0.09f32, 0.10, 0.13, 1.0],
            [0.14f32, 0.15, 0.19, 1.0],
            [0.93f32, 0.94, 0.97, 1.0],
            [0.66f32, 0.61, 1.0, 1.0],
        )
    };
    heap.set_field(obj, "background", V::Vec4(Rc::new(bg)))?;
    heap.set_field(obj, "surface", V::Vec4(Rc::new(surface)))?;
    heap.set_field(obj, "foreground", V::Vec4(Rc::new(fg)))?;
    heap.set_field(obj, "accent", V::Vec4(Rc::new(accent)))?;
    Ok(V::Object(obj))
}

/// Core + UI export table matching Horizon.UI components, layout, state, and lifecycle.
pub(super) const VARIADIC_FUNCTIONS: &[Export] = &[
    Export::allocating_variadic(
        "core.ui.checkbox",
        &[("checked_or_spec", "dynamic")],
        "dynamic",
        |heap, a| {
            let Some(first) = a.first() else {
                return Err(Error::Arity { expected: 1, actual: 0 });
            };
            match first {
                V::Object(sh) => make_node_from_spec(
                    heap,
                    "checkbox",
                    None,
                    &[("interactive", V::Bool(true))],
                    *sh,
                ),
                V::Bool(checked) => {
                    if a.len() < 2 {
                        return Err(Error::Arity { expected: 2, actual: a.len() });
                    }
                    let s = text(a, 1)?.to_owned();
                    make_node(
                        heap,
                        "checkbox",
                        None,
                        &[
                            ("checked", V::Bool(*checked)),
                            ("label", V::Text(s.into())),
                            ("interactive", V::Bool(true)),
                        ],
                        None,
                    )
                }
                _ => Err(Error::Argument(0)),
            }
        },
    ),
    Export::allocating_variadic(
        "core.ui.slider",
        &[("value_or_spec", "dynamic")],
        "dynamic",
        |heap, a| {
            let Some(first) = a.first() else {
                return Err(Error::Arity { expected: 1, actual: 0 });
            };
            match first {
                V::Object(sh) => make_node_from_spec(
                    heap,
                    "slider",
                    None,
                    &[("interactive", V::Bool(true))],
                    *sh,
                ),
                _ => {
                    if a.len() < 3 {
                        return Err(Error::Arity { expected: 3, actual: a.len() });
                    }
                    make_node(
                        heap,
                        "slider",
                        None,
                        &[
                            ("value", a[0].clone()),
                            ("min", a[1].clone()),
                            ("max", a[2].clone()),
                            ("interactive", V::Bool(true)),
                        ],
                        None,
                    )
                }
            }
        },
    ),
];

pub(super) const FUNCTIONS: &[Export] = exports! {
    // --- App & Window Lifecycle ---
    "ui.app"(title:"text")->"dynamic"=>|heap,a|{
        let title = text(a, 0)?.to_owned();
        let app = heap.alloc_object()?;
        heap.set_field(app, "kind", V::Text("app".into()))?;
        heap.set_field(app, "title", V::Text(title.into()))?;
        let windows = heap.alloc_list()?;
        heap.set_field(app, "windows", V::List(windows))?;
        let theme = default_theme(heap, "dark")?;
        heap.set_field(app, "theme", theme)?;
        Ok(V::Object(app))
    },
    "ui.window"(spec:"dynamic")->"dynamic"=>|heap,a|{
        let V::Object(sh) = a[0] else { return Err(Error::Argument(0)); };
        let spec = heap.object(sh)?;
        let title = spec.get("title").cloned().unwrap_or_else(|| V::Text("HIDL App".into()));
        let width = spec.get("width").cloned().unwrap_or(V::Int(1280));
        let height = spec.get("height").cloned().unwrap_or(V::Int(720));
        let resizable = spec.get("resizable").cloned().unwrap_or(V::Bool(true));
        let theme_spec = spec.get("theme").cloned();
        let root = spec.get("root").cloned().unwrap_or(V::Null);
        let theme = match theme_spec {
            Some(V::Object(t)) => V::Object(t),
            Some(V::Text(t)) => default_theme(heap, t.as_str())?,
            _ => default_theme(heap, "dark")?,
        };
        let win = heap.alloc_object()?;
        heap.set_field(win, "id", V::Int(next_id()))?;
        heap.set_field(win, "kind", V::Text("window".into()))?;
        heap.set_field(win, "title", title)?;
        heap.set_field(win, "width", width)?;
        heap.set_field(win, "height", height)?;
        heap.set_field(win, "resizable", resizable)?;
        heap.set_field(win, "theme", theme)?;
        heap.set_field(win, "root", root)?;
        Ok(V::Object(win))
    },
    "ui.run"(window:"dynamic")->"int"=>|heap,a|{
        let V::Object(wh) = a[0] else { return Err(Error::Argument(0)); };
        let win = heap.object(wh)?;
        let title = match win.get("title") {
            Some(V::Text(t)) => t.as_str().to_owned(),
            _ => String::from("HIDL App"),
        };
        let width = match win.get("width") {
            Some(V::Int(n)) => *n,
            Some(V::F64(n)) => *n as i64,
            _ => 1280,
        };
        let height = match win.get("height") {
            Some(V::Int(n)) => *n,
            Some(V::F64(n)) => *n as i64,
            _ => 720,
        };
        let resizable = matches!(win.get("resizable"), Some(V::Bool(true)) | None);
        let theme_val = win.get("theme").cloned();
        let root = win.get("root").cloned().unwrap_or(V::Null);
        let count = if matches!(root, V::Object(_)) {
            let layout = compute_layout(heap, &root, 0.0, 0.0)?;
            node_count(heap, &layout)
        } else {
            0
        };
        let snapshot_path = std::env::var("HIDL_UI_SNAPSHOT").ok().filter(|s| !s.is_empty());
        let headless = std::env::var("HIDL_UI_HEADLESS")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let scripted_events = std::env::var("HIDL_UI_EVENTS").ok().filter(|s| !s.is_empty());
        let states_snapshot = || {
            UI_RT.with(|rt| {
                let r = rt.borrow();
                (r.states.clone(), r.focused_id.clone())
            })
        };
        if snapshot_path.is_some() || !headless || scripted_events.is_some() {
            let (states, focused) = states_snapshot();
            let mut rendered = super::ui_render::render_window(
                heap,
                &states,
                width.max(240) as u32,
                height.max(160) as u32,
                theme_val.as_ref(),
                &root,
                focused.as_deref(),
            );
            // Apply any scripted headless events (HIDL_UI_EVENTS).
            if let Some(script) = scripted_events {
                for raw in script.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                    let ev = if let Some(id) = raw.strip_prefix("click:") {
                        Some(UiEvent::ClickId(id.to_owned()))
                    } else if let Some(xy) = raw.strip_prefix("click_xy:") {
                        xy.split_once(',').and_then(|(xs, ys)| {
                            Some(UiEvent::Click {
                                x: xs.parse().ok()?,
                                y: ys.parse().ok()?,
                            })
                        })
                    } else if let Some(rest) = raw.strip_prefix("drag:") {
                        rest.split_once(':').and_then(|(id, vs)| {
                            Some(UiEvent::DragSlider {
                                id: id.to_owned(),
                                value: vs.parse().ok()?,
                            })
                        })
                    } else if let Some(rest) = raw.strip_prefix("type:") {
                        if let Some((id, txt)) = rest.split_once(':') {
                            Some(UiEvent::TypeText {
                                id: Some(id.to_owned()),
                                text: txt.to_owned(),
                            })
                        } else {
                            Some(UiEvent::TypeText {
                                id: None,
                                text: rest.to_owned(),
                            })
                        }
                    } else if let Some(id) = raw.strip_prefix("backspace:") {
                        Some(UiEvent::Backspace {
                            id: Some(id.to_owned()),
                        })
                    } else if raw == "backspace" {
                        Some(UiEvent::Backspace { id: None })
                    } else {
                        None
                    };
                    if let Some(ev) = ev
                        && apply_interaction(heap, &root, theme_val.as_ref(), &rendered.hitboxes, &ev)
                    {
                        let (states, focused) = states_snapshot();
                        rendered = super::ui_render::render_window(
                            heap,
                            &states,
                            width.max(240) as u32,
                            height.max(160) as u32,
                            theme_val.as_ref(),
                            &root,
                            focused.as_deref(),
                        );
                    }
                }
            }
            if let Some(ref snap) = snapshot_path {
                super::ui_render::write_png(
                    std::path::Path::new(snap),
                    rendered.width,
                    rendered.height,
                    &rendered.rgba,
                )
                .map_err(|_| Error::Data("failed to write UI snapshot PNG"))?;
            }
            if !headless {
                run_native_window(
                    heap,
                    &title,
                    width.max(240) as u32,
                    height.max(160) as u32,
                    resizable,
                    theme_val.as_ref(),
                    &root,
                    rendered.hitboxes.clone(),
                )?;
            }
        }
        let pending_events = UI_RT.with(|rt| rt.borrow().events.len());
        // Through the host's output sink: raw stdout would corrupt a DAP
        // session (`hidl debug`) that speaks the protocol on stdout.
        heap.write_output(&if headless {
            format!("HORIZON_UI headless title={title:?} size={width}x{height} nodes={count} events={pending_events}\n")
        } else {
            format!("[horizon-ui] window={title:?} size={width}x{height} nodes={count} events={pending_events}\n")
        });
        Ok(V::Int(0))
    },

    // --- Layout & Container Components ---
    "ui.stack"(spec:"dynamic")->"dynamic"=>|heap,a|{
        make_container(heap, "stack", "vertical", &[], &a[0])
    },
    "ui.row"(spec:"dynamic")->"dynamic"=>|heap,a|{
        make_container(heap, "row", "horizontal", &[], &a[0])
    },
    "ui.column"(spec:"dynamic")->"dynamic"=>|heap,a|{
        make_container(heap, "column", "vertical", &[], &a[0])
    },
    "ui.panel"(spec:"dynamic")->"dynamic"=>|heap,a|{
        make_container(heap, "panel", "vertical", &[], &a[0])
    },
    "ui.scroll"(spec:"dynamic")->"dynamic"=>|heap,a|{
        make_container(heap, "scroll", "vertical", &[("scrollable", V::Bool(true))], &a[0])
    },

    // --- Leaf & Interactive Components ---
    "ui.label"(spec:"dynamic")->"dynamic"=>|heap,a|{
        make_leaf_text(heap, "label", "text", &[], &a[0])
    },
    "ui.button"(spec:"dynamic")->"dynamic"=>|heap,a|{
        make_leaf_text(heap, "button", "label", &[("interactive", V::Bool(true))], &a[0])
    },
    "ui.textbox"(spec:"dynamic")->"dynamic"=>|heap,a|{
        make_leaf_text(heap, "textbox", "value", &[("interactive", V::Bool(true))], &a[0])
    },
    "ui.image"(spec:"dynamic")->"dynamic"=>|heap,a|{
        make_leaf_text(heap, "image", "src", &[], &a[0])
    },
    "ui.style"(node:"dynamic",styles:"dynamic")->"dynamic"=>|heap,a|{
        let (V::Object(nh), V::Object(sh)) = (&a[0], &a[1]) else {
            return Err(Error::Argument(0));
        };
        let pairs: Vec<(Text, V)> = heap.object(*sh)?.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (k, v) in pairs {
            heap.set_field(*nh, k.as_str(), v)?;
        }
        Ok(a[0].clone())
    },
    "ui.theme"(spec:"dynamic")->"dynamic"=>|heap,a|{
        match &a[0] {
            V::Text(t) => default_theme(heap, t.as_str()),
            V::Object(sh) => {
                let pairs: Vec<(Text, V)> = heap
                    .object(*sh)?
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                let preset = pairs
                    .iter()
                    .find(|(k, _)| k.as_str() == "name")
                    .and_then(|(_, v)| match v {
                        V::Text(t) => Some(t.as_str().to_owned()),
                        _ => None,
                    })
                    .unwrap_or_else(|| String::from("dark"));
                let theme_val = default_theme(heap, &preset)?;
                let V::Object(th) = theme_val else {
                    return Ok(theme_val);
                };
                for (k, v) in pairs {
                    let normalized = match (&k, &v) {
                        (key, V::Int(hex))
                            if matches!(
                                key.as_str(),
                                "background" | "surface" | "foreground" | "accent"
                            ) =>
                        {
                            let raw = *hex as u64;
                            let rgba = if raw > 0x00ff_ffff {
                                [
                                    ((raw >> 24) & 0xff) as f32 / 255.0,
                                    ((raw >> 16) & 0xff) as f32 / 255.0,
                                    ((raw >> 8) & 0xff) as f32 / 255.0,
                                    (raw & 0xff) as f32 / 255.0,
                                ]
                            } else {
                                [
                                    ((raw >> 16) & 0xff) as f32 / 255.0,
                                    ((raw >> 8) & 0xff) as f32 / 255.0,
                                    (raw & 0xff) as f32 / 255.0,
                                    1.0,
                                ]
                            };
                            V::Vec4(Rc::new(rgba))
                        }
                        _ => v,
                    };
                    heap.set_field(th, k.as_str(), normalized)?;
                }
                Ok(V::Object(th))
            }
            _ => Err(Error::Argument(0)),
        }
    },

    // --- Reactive State, Bindings, Events & Layout Inspection ---
    "ui.state"(initial:"dynamic")->"dynamic"=>|heap,a|{
        let id = next_id();
        UI_RT.with(|rt| rt.borrow_mut().states.insert(id, a[0].clone()));
        let obj = heap.alloc_object()?;
        heap.set_field(obj, "id", V::Int(id))?;
        heap.set_field(obj, "kind", V::Text("state".into()))?;
        heap.set_field(obj, "value", a[0].clone())?;
        Ok(V::Object(obj))
    },
    "ui.bind"(state:"dynamic",key:"text")->"dynamic"=>|heap,a|{
        let V::Object(sh) = a[0] else { return Err(Error::Argument(0)); };
        let key = text(a, 1)?.to_owned();
        let state_id = heap.object(sh)?.get("id").cloned().unwrap_or(V::Int(0));
        let obj = heap.alloc_object()?;
        heap.set_field(obj, "kind", V::Text("binding".into()))?;
        heap.set_field(obj, "state_id", state_id)?;
        heap.set_field(obj, "key", V::Text(key.into()))?;
        Ok(V::Object(obj))
    },
    "ui.dispatch"(node_id:"int",event:"text")->"int"=>|_,a|{
        let id = int(a, 0)?;
        let ev = text(a, 1)?.to_owned();
        let len = UI_RT.with(|rt| {
            let mut r = rt.borrow_mut();
            r.events.push((id, ev));
            r.events.len() as i64
        });
        Ok(V::Int(len))
    },
    "ui.layout_tree"(root:"dynamic")->"dynamic"=>|heap,a|{
        compute_layout(heap, &a[0], 0.0, 0.0)
    },
};

struct NativeApp<'a> {
    heap: &'a mut Heap,
    title: String,
    width: u32,
    height: u32,
    resizable: bool,
    theme_val: Option<V>,
    root: V,
    hitboxes: Vec<super::ui_render::HitBox>,
    cursor_x: u32,
    cursor_y: u32,
    window: Option<Rc<winit::window::Window>>,
    context: Option<softbuffer::Context<Rc<winit::window::Window>>>,
    surface: Option<softbuffer::Surface<Rc<winit::window::Window>, Rc<winit::window::Window>>>,
}

impl winit::application::ApplicationHandler for NativeApp<'_> {
    fn resumed(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = winit::window::Window::default_attributes()
            .with_title(&self.title)
            .with_inner_size(winit::dpi::PhysicalSize::new(self.width, self.height))
            .with_resizable(self.resizable);
        let Ok(win) = event_loop.create_window(attrs) else {
            event_loop.exit();
            return;
        };
        let window = Rc::new(win);
        let Ok(context) = softbuffer::Context::new(Rc::clone(&window)) else {
            event_loop.exit();
            return;
        };
        let Ok(surface) = softbuffer::Surface::new(&context, Rc::clone(&window)) else {
            event_loop.exit();
            return;
        };
        window.request_redraw();
        self.window = Some(window);
        self.context = Some(context);
        self.surface = Some(surface);
    }

    fn window_event(
        &mut self,
        event_loop: &winit::event_loop::ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        use winit::event::{ElementState, MouseButton, WindowEvent};
        use winit::keyboard::{Key, NamedKey};
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    self.width = size.width;
                    self.height = size.height;
                    if let Some(ref win) = self.window {
                        win.request_redraw();
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_x = position.x.max(0.0) as u32;
                self.cursor_y = position.y.max(0.0) as u32;
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let ev = UiEvent::Click {
                    x: self.cursor_x,
                    y: self.cursor_y,
                };
                if apply_interaction(
                    self.heap,
                    &self.root,
                    self.theme_val.as_ref(),
                    &self.hitboxes,
                    &ev,
                ) && let Some(ref win) = self.window
                {
                    win.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event: key_ev, .. }
                if key_ev.state == ElementState::Pressed =>
            {
                let mut changed = false;
                if matches!(key_ev.logical_key, Key::Named(NamedKey::Backspace)) {
                    changed = apply_interaction(
                        self.heap,
                        &self.root,
                        self.theme_val.as_ref(),
                        &self.hitboxes,
                        &UiEvent::Backspace { id: None },
                    );
                } else if let Some(ref txt) = key_ev.text {
                    let printable: String = txt.chars().filter(|c| !c.is_control()).collect();
                    if !printable.is_empty() {
                        changed = apply_interaction(
                            self.heap,
                            &self.root,
                            self.theme_val.as_ref(),
                            &self.hitboxes,
                            &UiEvent::TypeText {
                                id: None,
                                text: printable,
                            },
                        );
                    }
                }
                if changed && let Some(ref win) = self.window {
                    win.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                let (states, focused) = UI_RT.with(|rt| {
                    let r = rt.borrow();
                    (r.states.clone(), r.focused_id.clone())
                });
                let rendered = super::ui_render::render_window(
                    self.heap,
                    &states,
                    self.width.max(240),
                    self.height.max(160),
                    self.theme_val.as_ref(),
                    &self.root,
                    focused.as_deref(),
                );
                self.hitboxes = rendered.hitboxes;
                if let (Some(surface), Some(w), Some(h)) = (
                    self.surface.as_mut(),
                    std::num::NonZeroU32::new(rendered.width),
                    std::num::NonZeroU32::new(rendered.height),
                ) && surface.resize(w, h).is_ok()
                    && let Ok(mut buf) = surface.buffer_mut()
                {
                    for (dst, px) in buf.iter_mut().zip(rendered.rgba.chunks_exact(4)) {
                        *dst = ((px[0] as u32) << 16) | ((px[1] as u32) << 8) | (px[2] as u32);
                    }
                    let _ = buf.present();
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_native_window(
    heap: &mut Heap,
    title: &str,
    width: u32,
    height: u32,
    resizable: bool,
    theme_val: Option<&V>,
    root: &V,
    hitboxes: Vec<super::ui_render::HitBox>,
) -> Result<()> {
    let event_loop = winit::event_loop::EventLoop::new()
        .map_err(|_| Error::Data("failed to initialize native window event loop"))?;
    let mut app = NativeApp {
        heap,
        title: title.to_owned(),
        width,
        height,
        resizable,
        theme_val: theme_val.cloned(),
        root: root.clone(),
        hitboxes,
        cursor_x: 0,
        cursor_y: 0,
        window: None,
        context: None,
        surface: None,
    };
    event_loop
        .run_app(&mut app)
        .map_err(|_| Error::Data("native window event loop error"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::within;

    #[test]
    fn a_slider_takes_any_ends() {
        assert_eq!(within(5.0, 0.0, 10.0), 5.0);
        assert_eq!(within(-1.0, 0.0, 10.0), 0.0);
        assert_eq!(within(11.0, 0.0, 10.0), 10.0);
        assert_eq!(within(5.0, 10.0, 0.0), 0.0);
        assert_eq!(within(5.0, f64::NAN, 10.0), 5.0);
        assert_eq!(within(f64::NAN, 0.0, f64::NAN), 0.0);
    }
}
