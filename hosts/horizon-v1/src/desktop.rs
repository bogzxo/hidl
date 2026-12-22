//! Standalone Horizon.UI desktop application host (`DesktopAppHost`).
//!
//! Drives a compiled HIDL layout + optional code-behind without requiring a game entity
//! loop (`horizon_scene::World`). Routes desktop pointer, keyboard, text, and resize events
//! to `on click` / `on change` / `<=>` two-way bindings, maps `expects` contracts to typed
//! component handles, and emits [`LayoutFrame`] / [`PaintCommand`] output each frame.
use crate::Fault;
use hidl_compiler::{Module, Profile, mir::FnId, try_compile};
use hidl_runtime::{Value as V, Vm};
use horizon_core::{Color, Origin, Rect, Vec2};
use horizon_graphics::draw_list::{Draw2D, DrawList};
use horizon_layout::{Direction, Item, Layout, Style, arrange, measure};
use std::collections::BTreeMap;

/// Window configuration for a standalone Horizon.UI desktop app.
#[derive(Clone, Debug, PartialEq)]
pub struct DesktopWindowConfig {
    pub title: String,
    pub width: f32,
    pub height: f32,
    pub resizable: bool,
    pub theme: String,
}

impl Default for DesktopWindowConfig {
    fn default() -> Self {
        Self {
            title: "HIDL Desktop App".into(),
            width: 1280.0,
            height: 720.0,
            resizable: true,
            theme: "dark".into(),
        }
    }
}

/// Supported standalone Horizon.UI component kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentKind {
    Stack,
    Row,
    Column,
    Panel,
    Scroll,
    Label,
    Button,
    Textbox,
    Checkbox,
    Slider,
    Image,
}

impl ComponentKind {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "stack" => Self::Stack,
            "row" => Self::Row,
            "column" => Self::Column,
            "panel" => Self::Panel,
            "scroll" => Self::Scroll,
            "label" => Self::Label,
            "button" => Self::Button,
            "textbox" => Self::Textbox,
            "checkbox" => Self::Checkbox,
            "slider" => Self::Slider,
            "image" => Self::Image,
            _ => return None,
        })
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stack => "stack",
            Self::Row => "row",
            Self::Column => "column",
            Self::Panel => "panel",
            Self::Scroll => "scroll",
            Self::Label => "label",
            Self::Button => "button",
            Self::Textbox => "textbox",
            Self::Checkbox => "checkbox",
            Self::Slider => "slider",
            Self::Image => "image",
        }
    }
}

/// Typed handle generated for an entry in a layout's `expects { ... }` contract (F2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentHandle {
    pub name: String,
    pub kind: ComponentKind,
}

/// One node in the desktop app's Horizon.UI component tree.
#[derive(Clone, Debug, PartialEq)]
pub struct UiNode {
    pub id: String,
    pub kind: ComponentKind,
    pub text: Option<String>,
    pub color: Color,
    pub size: Vec2,
    pub spacing: f32,
    pub visible: bool,
    pub checked: bool,
    pub value: f32,
    pub binding: Option<String>,
    pub on_click: Option<String>,
    pub on_change: Option<String>,
    pub children: Vec<UiNode>,
}

impl UiNode {
    pub fn new(id: impl Into<String>, kind: ComponentKind) -> Self {
        Self {
            id: id.into(),
            kind,
            text: None,
            color: Color::WHITE,
            size: Vec2::new(120.0, 32.0),
            spacing: 4.0,
            visible: true,
            checked: false,
            value: 0.0,
            binding: None,
            on_click: None,
            on_change: None,
            children: Vec::new(),
        }
    }
}

/// One desktop UI event routed into [`DesktopAppHost::handle_event`].
#[derive(Clone, Debug, PartialEq)]
pub enum DesktopEvent {
    PointerDown { x: f32, y: f32, button: u8 },
    PointerUp { x: f32, y: f32, button: u8 },
    PointerMove { x: f32, y: f32 },
    KeyDown { key: String },
    KeyUp { key: String },
    TextInput { text: String },
    Resize { width: f32, height: f32 },
}

/// One paint command produced by laying out the desktop component tree.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintCommand {
    pub id: String,
    pub kind: ComponentKind,
    pub rect: Rect,
    pub color: Color,
    pub text: Option<String>,
    pub checked: bool,
    pub value: f32,
}

/// Complete rendered frame of a [`DesktopAppHost`].
#[derive(Default)]
pub struct LayoutFrame {
    pub commands: Vec<PaintCommand>,
    pub list: DrawList,
}

impl LayoutFrame {
    pub fn clear(&mut self) {
        self.commands.clear();
        self.list.clear();
    }
}

/// Standalone Horizon.UI desktop application host backed by a HIDL [`Vm`].
pub struct DesktopAppHost {
    config: DesktopWindowConfig,
    vm: Vm,
    entry: Option<FnId>,
    root: UiNode,
    contracts: BTreeMap<String, ComponentHandle>,
    bindings: BTreeMap<String, V>,
    focused: Option<String>,
    last_rects: Vec<(String, Rect)>,
}

impl DesktopAppHost {
    /// Load a compiled HIDL desktop app (layout + optional code-behind) with `config`.
    pub fn new(
        modules: &[Module<'_>],
        entry_module: &str,
        config: DesktopWindowConfig,
    ) -> Result<Self, Fault> {
        let program =
            try_compile(modules, Profile::Debug).map_err(|e| Fault::Compile(format!("{e:?}")))?;
        let entry = program
            .lookup(entry_module, "render")
            .or_else(|| program.lookup(entry_module, "main"));
        let mut vm = Vm::load(program)?;
        hidl_std::install(&mut vm, Default::default())
            .map_err(|e| Fault::Compile(format!("{e:?}")))?;
        vm.initialize()?;
        vm.finish_tick()?;
        Ok(Self {
            root: UiNode::new("root", ComponentKind::Column),
            config,
            vm,
            entry,
            contracts: BTreeMap::new(),
            bindings: BTreeMap::new(),
            focused: None,
            last_rects: Vec::new(),
        })
    }

    pub fn config(&self) -> &DesktopWindowConfig {
        &self.config
    }

    pub fn vm(&self) -> &Vm {
        &self.vm
    }

    pub fn root(&self) -> &UiNode {
        &self.root
    }

    pub fn set_root(&mut self, root: UiNode) {
        self.root = root;
    }

    /// Register a typed `expects` contract handle (F2).
    pub fn register_contract(&mut self, name: impl Into<String>, kind: ComponentKind) {
        let name = name.into();
        self.contracts
            .insert(name.clone(), ComponentHandle { name, kind });
    }

    pub fn contract(&self, name: &str) -> Option<&ComponentHandle> {
        self.contracts.get(name)
    }

    pub fn contracts(&self) -> impl Iterator<Item = &ComponentHandle> {
        self.contracts.values()
    }

    /// Read the current value of a `<=>` two-way binding target.
    pub fn binding(&self, name: &str) -> Option<&V> {
        self.bindings.get(name)
    }

    /// Set the value of a `<=>` two-way binding target and reflect it in matching controls.
    pub fn set_binding(&mut self, name: impl Into<String>, value: V) {
        let key = name.into();
        self.bindings.insert(key.clone(), value.clone());
        apply_binding(&mut self.root, &key, &value);
    }

    /// Route a desktop event to hit-tested controls, `on click` / `on change` handlers,
    /// and `<=>` two-way bindings. Returns names of triggered handler callbacks.
    pub fn handle_event(&mut self, event: DesktopEvent) -> Vec<String> {
        let mut triggered = Vec::new();
        match event {
            DesktopEvent::Resize { width, height } => {
                if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
                    self.config.width = width;
                    self.config.height = height;
                }
            }
            DesktopEvent::PointerDown { x, y, .. } => {
                if let Some((id, _)) = self
                    .last_rects
                    .iter()
                    .rev()
                    .find(|(_, r)| x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height)
                    .cloned()
                {
                    self.focused = Some(id.clone());
                    let mut pending_binding: Option<(String, V)> = None;
                    if let Some(node) = find_node_mut(&mut self.root, &id) {
                        if let Some(cb) = &node.on_click {
                            triggered.push(cb.clone());
                        }
                        if node.kind == ComponentKind::Checkbox {
                            node.checked = !node.checked;
                            if let Some(cb) = &node.on_change {
                                triggered.push(cb.clone());
                            }
                            if let Some(b) = &node.binding {
                                pending_binding = Some((b.clone(), V::Bool(node.checked)));
                            }
                        }
                    }
                    if let Some((k, v)) = pending_binding {
                        self.bindings.insert(k, v);
                    }
                }
            }
            DesktopEvent::TextInput { text } => {
                if let Some(focused_id) = self.focused.clone() {
                    let mut pending_binding: Option<(String, V)> = None;
                    if let Some(node) = find_node_mut(&mut self.root, &focused_id)
                        && node.kind == ComponentKind::Textbox
                    {
                        let buf = node.text.get_or_insert_with(String::new);
                        buf.push_str(&text);
                        if let Some(cb) = &node.on_change {
                            triggered.push(cb.clone());
                        }
                        if let Some(b) = &node.binding {
                            pending_binding = Some((b.clone(), V::Text(buf.clone().into())));
                        }
                    }
                    if let Some((k, v)) = pending_binding {
                        self.bindings.insert(k, v);
                    }
                }
            }
            DesktopEvent::KeyDown { key } if key == "Backspace" => {
                if let Some(focused_id) = self.focused.clone() {
                    let mut pending_binding: Option<(String, V)> = None;
                    if let Some(node) = find_node_mut(&mut self.root, &focused_id)
                        && node.kind == ComponentKind::Textbox
                        && let Some(buf) = &mut node.text
                    {
                        buf.pop();
                        if let Some(cb) = &node.on_change {
                            triggered.push(cb.clone());
                        }
                        if let Some(b) = &node.binding {
                            pending_binding = Some((b.clone(), V::Text(buf.clone().into())));
                        }
                    }
                    if let Some((k, v)) = pending_binding {
                        self.bindings.insert(k, v);
                    }
                }
            }
            DesktopEvent::PointerUp { .. }
            | DesktopEvent::PointerMove { .. }
            | DesktopEvent::KeyDown { .. }
            | DesktopEvent::KeyUp { .. } => {}
        }
        triggered
    }

    /// Lay out the current Horizon.UI tree into a [`LayoutFrame`] of [`PaintCommand`]s
    /// and GPU-ready `DrawList` quads.
    pub fn render_frame(&mut self) -> LayoutFrame {
        let mut frame = LayoutFrame::default();
        self.last_rects.clear();
        let bounds = Rect::new(0.0, 0.0, self.config.width, self.config.height);
        layout_node(&self.root, bounds, &mut frame, &mut self.last_rects);
        frame
    }

    /// Hot-reload a layout or code-behind module at a frame boundary (I10).
    #[cfg(feature = "timeline")]
    pub fn reload_module(&mut self, path: &str, source: &str) -> Result<hidl_debug::reload::Report, String> {
        let prepared = hidl_debug::reload::prepare(&self.vm, path, source)
            .map_err(|e| format!("{path} does not compile: {e:?}"))?;
        let report = self
            .vm
            .apply_reload(prepared)
            .map_err(|e| format!("reload refused: {e:?}"))?;
        self.entry = self
            .vm
            .program()
            .lookup(path, "render")
            .or_else(|| self.vm.program().lookup(path, "main"))
            .or(self.entry);
        Ok(report)
    }
}

fn layout_node(
    node: &UiNode,
    bounds: Rect,
    frame: &mut LayoutFrame,
    rects: &mut Vec<(String, Rect)>,
) {
    if !node.visible {
        return;
    }
    rects.push((node.id.clone(), bounds));
    frame.list.fill_rect(bounds, node.color);
    frame.commands.push(PaintCommand {
        id: node.id.clone(),
        kind: node.kind,
        rect: bounds,
        color: node.color,
        text: node.text.clone(),
        checked: node.checked,
        value: node.value,
    });
    if node.children.is_empty() {
        return;
    }
    let direction = match node.kind {
        ComponentKind::Row => Direction::Horizontal,
        _ => Direction::Vertical,
    };
    let root_style = Style {
        layout: Layout::Stack {
            direction,
            spacing: node.spacing,
            stretch: false,
        },
        ..Default::default()
    };
    let available = Vec2::new(bounds.width.max(1.0), bounds.height.max(1.0));
    let items: Vec<Item> = node
        .children
        .iter()
        .map(|child| {
            let style = Style {
                size: child.size,
                anchor: Origin::TopLeft,
                ..Default::default()
            };
            Item {
                style,
                desired: measure(&style, Vec2::ZERO, &[], available),
                visible: child.visible,
            }
        })
        .collect();
    let arranged = arrange(&root_style, bounds, &items);
    for (child, rect) in node.children.iter().zip(arranged) {
        layout_node(child, rect, frame, rects);
    }
}

fn find_node_mut<'a>(node: &'a mut UiNode, id: &str) -> Option<&'a mut UiNode> {
    if node.id == id {
        return Some(node);
    }
    for child in &mut node.children {
        if let Some(found) = find_node_mut(child, id) {
            return Some(found);
        }
    }
    None
}

fn apply_binding(node: &mut UiNode, key: &str, value: &V) {
    if node.binding.as_deref() == Some(key) {
        match value {
            V::Bool(b) => node.checked = *b,
            V::F32(f) => node.value = *f,
            V::F64(f) => node.value = *f as f32,
            V::Int(i) => node.value = *i as f32,
            V::Text(t) => node.text = Some(t.as_str().to_owned()),
            _ => {}
        }
    }
    for child in &mut node.children {
        apply_binding(child, key, value);
    }
}
