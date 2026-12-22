//! A HIDL fixed-update component for Horizon's production scene and draw list.
pub mod desktop;
#[doc = include_str!("../../../docs/agent/runtime/snapshots.md")]
pub mod snapshot;
#[cfg(feature = "timeline")]
pub mod timeline;
pub use desktop::{
    ComponentHandle, ComponentKind, DesktopAppHost, DesktopEvent, DesktopWindowConfig, LayoutFrame,
    PaintCommand, UiNode,
};
pub use horizon_scene::{SnapshotCodecs, SnapshotError, WorldSnapshot};
pub use snapshot::{HIDL_SYSTEM_CODEC_TAG, WorldCheckpoint, encode_input_state};
#[cfg(feature = "timeline")]
pub use timeline::{PumpWorldSnapshot, RecordedInput, WorldHost, WorldPumpHost};
use hidl_compiler::{Module, Profile, mir::FnId, try_compile};
use hidl_runtime::{Heap, Value as V, Vm, bindings::EffectInterceptor, vm::Checkpoint};
use horizon_core::{Color, Origin, Rect, Vec2};
use horizon_graphics::{
    Canvas,
    draw_list::{Draw2D, DrawList, Replay},
};
use horizon_input::{ButtonState, GamepadInput, InputState, Key};
use horizon_layout::{Direction, Item, Layout, Style, arrange, measure};
use horizon_scene::{Component, Context, DrawContext, EntityId};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub enum Button {
    Key(Key),
    Pad(GamepadInput),
}
impl Button {
    fn state(self, input: &InputState) -> ButtonState {
        match self {
            Self::Key(k) => input.key(k),
            Self::Pad(k) => input
                .gamepads
                .first()
                .map(|p| p.button(k))
                .unwrap_or_default(),
        }
    }
}

/// One logical sample per mapped action. A recorder can substitute the
/// previously observed value before any script sees it.
#[derive(Clone, Debug)]
pub struct Sample<'a> {
    pub entity: EntityId,
    pub tick: u64,
    pub action: &'a str,
    pub value: ButtonState,
}
pub trait InputRecorder: 'static {
    fn sample(&mut self, input: Sample<'_>) -> ButtonState;
    /// Optional owned clone for restoring a snapshotted [`HidlSystem`].
    /// Returns `None` by default so stateful host recorders are never silently dropped.
    fn snapshot_clone(&self) -> Option<Box<dyn InputRecorder>> {
        None
    }
}

/// Pack a [`ButtonState`] into canonical 4-bit flags (`down | pressed<<1 | released<<2 | repeated<<3`)
/// for deterministic input recording and replay (`hidl_debug::Recorder::record_input`).
pub const fn pack_button_state(b: ButtonState) -> u8 {
    (b.down as u8)
        | ((b.pressed as u8) << 1)
        | ((b.released as u8) << 2)
        | ((b.repeated as u8) << 3)
}

/// Unpack canonical 4-bit input flags back into a [`ButtonState`].
pub const fn unpack_button_state(bits: u8) -> ButtonState {
    ButtonState {
        down: bits & 1 != 0,
        pressed: bits & 2 != 0,
        released: bits & 4 != 0,
        repeated: bits & 8 != 0,
    }
}

/// Pass-through recorder for live runs that inspect no recorded samples.
#[derive(Clone, Copy, Default, Debug)]
pub struct LiveInput;
impl InputRecorder for LiveInput {
    fn sample(&mut self, input: Sample<'_>) -> ButtonState {
        input.value
    }
    fn snapshot_clone(&self) -> Option<Box<dyn InputRecorder>> {
        Some(Box::new(*self))
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub name: String,
    pub rect: Rect,
    pub color: Color,
}
#[derive(Default)]
pub struct Frame {
    pub commands: Vec<(EntityId, Paint)>,
    pub list: DrawList,
}
impl Frame {
    pub fn replay(&self, canvas: &mut Canvas) {
        self.list.replay(canvas, &Replay::default());
    }
    pub fn clear(&mut self) {
        self.commands.clear();
        self.list.clear();
    }
}
#[derive(Debug)]
pub enum Fault {
    Trap(hidl_runtime::Trap),
    Invalid(&'static str),
    Compile(String),
}
impl From<hidl_runtime::Trap> for Fault {
    fn from(e: hidl_runtime::Trap) -> Self {
        Self::Trap(e)
    }
}
impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Fault {}
type Result<T> = std::result::Result<T, Fault>;
use Fault::Invalid;
fn object(heap: &Heap, v: &V) -> Result<hidl_runtime::Handle<hidl_runtime::Object>> {
    if let V::Object(h) = v {
        heap.object(*h)?;
        Ok(*h)
    } else {
        Err(Invalid("expected object"))
    }
}
pub(crate) fn field<'a>(heap: &'a Heap, v: &V, name: &'static str) -> Result<&'a V> {
    heap.object(object(heap, v)?)?
        .get(name)
        .ok_or(Invalid(name))
}
fn text(v: &V) -> Result<&str> {
    match v {
        V::Text(s) if s.as_str().len() <= 256 => Ok(s.as_str()),
        _ => Err(Invalid("expected short text")),
    }
}
pub(crate) fn pair(v: &V) -> Result<Vec2> {
    match v {
        V::Vec2(a) if a.iter().all(|n| n.is_finite() && n.abs() <= 1e6) => Ok(Vec2::from_array(*a)),
        _ => Err(Invalid("expected bounded vec2")),
    }
}
pub(crate) fn layout(heap: &Heap, panel: &V) -> Result<Vec<Paint>> {
    let direction = match text(field(heap, panel, "direction")?)? {
        "horizontal" => Direction::Horizontal,
        "vertical" => Direction::Vertical,
        _ => return Err(Invalid("direction")),
    };
    let V::Int(spacing @ 0..=16384) = field(heap, panel, "spacing")? else {
        return Err(Invalid("spacing"));
    };
    let V::List(children) = field(heap, panel, "children")? else {
        return Err(Invalid("children"));
    };
    let children = heap.list(*children)?;
    if children.len() > 1024 {
        return Err(Invalid("child limit"));
    }
    let root = Style {
        layout: Layout::Stack {
            direction,
            spacing: *spacing as f32,
            stretch: false,
        },
        ..Default::default()
    };
    let mut items = Vec::with_capacity(children.len());
    let mut paints = Vec::with_capacity(children.len());
    let available = Vec2::splat(1e6);
    for child in children {
        let size = pair(field(heap, child, "size")?)?;
        if size.min_element() <= 0. {
            return Err(Invalid("size"));
        }
        let style = Style {
            size,
            anchor: Origin::TopLeft,
            ..Default::default()
        };
        items.push(Item {
            style,
            desired: measure(&style, Vec2::ZERO, &[], available),
            visible: true,
        });
        let color =
            Color::from_hex(text(field(heap, child, "color")?)?).map_err(|_| Invalid("color"))?;
        paints.push(Paint {
            name: text(field(heap, child, "name")?)?.into(),
            rect: Rect::ZERO,
            color,
        });
    }
    let bounds = Rect::from_min_size(Vec2::ZERO, measure(&root, Vec2::ZERO, &items, available));
    if bounds.width > available.x || bounds.height > available.y {
        return Err(Invalid("panel size"));
    }
    for (p, rect) in paints.iter_mut().zip(arrange(&root, bounds, &items)) {
        p.rect = rect;
    }
    Ok(paints)
}

/// Script writes are confined to the owner entity and its draw output.
/// Inputs are sampled once, in declared-name order, before execution.
pub struct HidlSystem {
    pub(crate) vm: Vm,
    pub(crate) entry: FnId,
    pub(crate) inputs: BTreeMap<String, Button>,
    pub(crate) recorder: Box<dyn InputRecorder>,
    pub(crate) tick: u64,
    pub(crate) paints: Vec<Paint>,
    pub(crate) fault: Option<Fault>,
}
impl HidlSystem {
    pub fn new(modules: &[Module<'_>], path: &str, recorder: impl InputRecorder) -> Result<Self> {
        let program =
            try_compile(modules, Profile::Debug).map_err(|e| Fault::Compile(format!("{e:?}")))?;
        let entry = program
            .lookup(path, "tick")
            .ok_or(Invalid("missing tick"))?;
        let mut vm = Vm::load(program)?;
        hidl_std::install(&mut vm, Default::default())
            .map_err(|e| Fault::Compile(format!("{e:?}")))?;
        vm.initialize()?;
        vm.finish_tick()?;
        Ok(Self {
            vm,
            entry,
            inputs: BTreeMap::new(),
            recorder: Box::new(recorder),
            tick: 0,
            paints: vec![],
            fault: None,
        })
    }
    pub fn bind(&mut self, action: &str, button: Button) -> Result<()> {
        if action.is_empty()
            || action.len() > 128
            || self.inputs.len() >= 128
            || self.inputs.contains_key(action)
        {
            return Err(Invalid("invalid or duplicate input action"));
        }
        self.inputs.insert(action.into(), button);
        Ok(())
    }
    pub fn fault(&self) -> Option<&Fault> {
        self.fault.as_ref()
    }
    pub fn vm(&self) -> &Vm {
        &self.vm
    }
    pub fn ticks(&self) -> u64 {
        self.tick
    }
    /// Capture an owned checkpoint of the component's quiescent VM at a tick boundary.
    pub fn checkpoint_vm(&self) -> Result<Checkpoint> {
        if self.fault.is_some() {
            return Err(Invalid("cannot snapshot faulted HidlSystem"));
        }
        Ok(self.vm.checkpoint()?)
    }
    /// Canonical same-build payload bytes describing this component and its VM checkpoint.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>> {
        let (bytes, _) = snapshot::encode_system(self)
            .map_err(|_| Invalid("cannot encode non-quiescent or faulted HidlSystem"))?;
        Ok(bytes)
    }
    /// Attach an [`EffectInterceptor`] (such as `hidl_debug::Recorder::vm_interceptor`)
    /// to record or replay `Kind::Effect` calls on this component's VM.
    pub fn set_effect_interceptor(&mut self, interceptor: impl EffectInterceptor) {
        self.vm.bindings.set_effect_interceptor(interceptor);
    }
    /// Detach the active effect interceptor (required before [`WorldCheckpoint::capture`]).
    pub fn take_effect_interceptor(&mut self) -> Option<Box<dyn EffectInterceptor>> {
        self.vm.bindings.take_effect_interceptor()
    }
    /// Whether an effect interceptor is currently attached to this component's VM.
    pub fn has_effect_interceptor(&self) -> bool {
        self.vm.bindings.has_effect_interceptor()
    }
    fn step(&mut self, ctx: &mut Context<'_>, dt: f32) -> Result<()> {
        if !dt.is_finite() || dt < 0. {
            return Err(Invalid("invalid delta"));
        }
        let tick = self.tick.checked_add(1).ok_or(Invalid("tick overflow"))?;
        let pos = ctx.world_position();
        let h = self.vm.heap_mut();
        let frame = h.alloc_object()?;
        let actions = h.alloc_object()?;
        if !self.inputs.is_empty() {
            let input = ctx
                .resources
                .get::<InputState>()
                .ok_or(Invalid("missing InputState"))?;
            for (name, &button) in &self.inputs {
                let state = self.recorder.sample(Sample {
                    entity: ctx.entity,
                    tick,
                    action: name,
                    value: button.state(input),
                });
                let row = h.alloc_object()?;
                for (k, v) in [
                    ("down", state.down),
                    ("pressed", state.pressed),
                    ("released", state.released),
                    ("repeated", state.repeated),
                ] {
                    h.set_field(row, k, V::Bool(v))?;
                }
                h.set_field(actions, name, V::Object(row))?;
            }
        }
        h.set_field(frame, "input", V::Object(actions))?;
        h.set_field(
            frame,
            "tick",
            V::Int(tick.try_into().map_err(|_| Invalid("tick overflow"))?),
        )?;
        h.set_field(frame, "dt", V::F32(dt))?;
        h.set_field(frame, "position", V::Vec2(pos.to_array()))?;
        h.set_field(frame, "index", V::Int(ctx.entity.index() as i64))?;
        h.set_field(frame, "generation", V::Int(ctx.entity.generation().into()))?;
        let result = self.vm.call(self.entry, &[V::Object(frame)])?;
        let position = pair(field(self.vm.heap(), &result, "position")?)?;
        let commands = layout(self.vm.heap(), field(self.vm.heap(), &result, "layout")?)?;
        self.vm.finish_tick()?;
        // No entity writes or partial paint on malformed script output.
        if pos != position {
            ctx.set_world_position(position);
        }
        self.paints = commands;
        self.tick = tick;
        Ok(())
    }
}
impl Component for HidlSystem {
    fn fixed_update(&mut self, ctx: &mut Context<'_>, dt: f32) {
        if self.fault.is_none()
            && let Err(e) = self.step(ctx, dt)
        {
            self.fault = Some(e);
        }
    }
    fn draw(&self, ctx: &mut DrawContext<'_>) {
        let Some(frame) = ctx.frame.downcast_mut::<Frame>() else {
            return;
        };
        for paint in &self.paints {
            let mut command = paint.clone();
            command.rect.x += ctx.transform.position.x;
            command.rect.y += ctx.transform.position.y;
            frame.list.fill_rect(command.rect, command.color);
            frame.commands.push((ctx.entity, command));
        }
    }
}
