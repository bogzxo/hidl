//! Deterministic, atomic tick-boundary snapshots for Horizon worlds hosting HIDL v1 (WP-4.2).
//!
//! # In-memory typed snapshot vs. byte deserialization
//!
//! [`WorldCheckpoint`] is an **owned, immutable, in-memory typed snapshot** for same-world
//! rollback and time travel. It holds no reference to any live mutable [`World`], [`Vm`], or
//! [`InputState`], and can be restored repeatedly into its originating [`World`].
//!
//! - **Decoded directly from canonical bytes:** the complete Horizon ECS [`WorldSnapshot`]
//!   (world identity, pass, sequence counter, slots, generations, visited flags, transform
//!   samples, entities, hierarchy, free list, roots, waiting queue, and sorted resources),
//!   plus each [`HidlSystem`]'s `entry`, `tick`, `inputs`, and `paints`.
//! - **Reconstructed from owned in-memory typed state:** each [`HidlSystem`]'s [`Vm`] is
//!   restored independently via [`Checkpoint::restore`] matched strictly by exact full-byte
//!   equality of the canonical [`HidlSystem`] payload (zero opaque side-table indices appear
//!   in [`WorldSnapshot`] bytes). [`InputState`] is managed faithfully outside [`World`] at
//!   tick boundaries so raw pressed/held/released/repeated edges and gamepad transitions
//!   survive intact.
use crate::{Button, HidlSystem, InputRecorder, LiveInput, Paint};
use hidl_compiler::mir::FnId;
use hidl_runtime::vm::Checkpoint;
use horizon_core::{Color, Rect, Vec2};
use horizon_input::{
    ButtonState, GamepadInput, GamepadKind, InputEvent, InputState, Key, MOUSE_BUTTON_SLOTS,
    Modifiers, MouseButton, Phase, Pointer, PointerKind, Scroll, ScrollPhase, ScrollUnit,
};
use horizon_scene::{SnapshotCodecs, SnapshotError, World, WorldSnapshot};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

/// Stable component codec tag registered with [`SnapshotCodecs`] for [`HidlSystem`].
pub const HIDL_SYSTEM_CODEC_TAG: &str = "horizon.hidl.system.v1";

const SYSTEM_MAGIC: &[u8; 8] = b"HZHSYS\x01\x00";
const HOST_MAGIC: &[u8; 8] = b"HZHOST\x01\x00";
const INPUT_MAGIC: &[u8; 8] = b"HZHINP\x01\x00";

const MAX_ACTIONS: usize = 128;
const MAX_ACTION_BYTES: usize = 128;
const MAX_PAINTS: usize = 1024;
const MAX_NAME_BYTES: usize = 256;

/// Owned, immutable in-memory checkpoint of a Horizon [`World`], all hosted [`HidlSystem`]
/// VMs, and the externally managed [`InputState`] at a clean tick boundary.
///
/// Restoring is same-world only (enforced by [`horizon_scene::World::restore`] with
/// [`SnapshotError::WorldMismatch`]) and atomic: any validation or decode failure leaves
/// the live [`World`], its [`InputState`], and all live [`HidlSystem`] components untouched.
#[derive(Clone)]
pub struct WorldCheckpoint {
    world: WorldSnapshot,
    input: Option<InputState>,
    systems: BTreeMap<Vec<u8>, Checkpoint>,
}

struct InputCaptureGuard<'a> {
    world: &'a mut World,
    input: Option<InputState>,
}
impl Drop for InputCaptureGuard<'_> {
    fn drop(&mut self) {
        if let Some(input) = self.input.take() {
            self.world.resources.insert(input);
        }
    }
}

struct InputRestoreGuard<'a> {
    world: &'a mut World,
    previous: Option<InputState>,
}
impl InputRestoreGuard<'_> {
    fn commit(mut self, restored: Option<InputState>) {
        self.previous = None;
        let _ = self.world.resources.remove::<InputState>();
        if let Some(input) = restored {
            self.world.resources.insert(input);
        }
    }
}
impl Drop for InputRestoreGuard<'_> {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.take() {
            self.world.resources.insert(previous);
        }
    }
}

impl WorldCheckpoint {
    /// Capture a tick-boundary snapshot of `world` hosting [`HidlSystem`] components and an
    /// optional [`InputState`] resource (managed outside `World::snapshot`).
    pub fn capture(world: &mut World) -> Result<Self, SnapshotError> {
        Self::capture_with(world, |_| Ok(()))
    }

    /// Capture a tick-boundary snapshot of `world`, allowing the caller to register codecs
    /// for additional custom components and resources on the same [`SnapshotCodecs`].
    ///
    /// Any live [`InputState`] resource is removed prior to [`World::snapshot`] and always
    /// returned to `world.resources` before this call returns, even on error.
    pub fn capture_with(
        world: &mut World,
        register: impl FnOnce(&mut SnapshotCodecs) -> Result<(), SnapshotError>,
    ) -> Result<Self, SnapshotError> {
        let taken = world.resources.remove::<InputState>();
        let input = taken.clone();
        let guard = InputCaptureGuard {
            world,
            input: taken,
        };

        let captured: Rc<RefCell<BTreeMap<Vec<u8>, Checkpoint>>> =
            Rc::new(RefCell::new(BTreeMap::new()));
        let sink = Rc::clone(&captured);

        let mut codecs = SnapshotCodecs::new();
        codecs.component::<HidlSystem>(
            HIDL_SYSTEM_CODEC_TAG,
            move |sys| {
                let (payload, checkpoint) = encode_system(sys)?;
                sink.borrow_mut().entry(payload.clone()).or_insert(checkpoint);
                Ok(payload)
            },
            |_| Err("capture codec does not support decode".into()),
        )?;
        register(&mut codecs)?;

        let world_snapshot = guard.world.snapshot(&codecs)?;
        drop(codecs);
        let systems = Rc::try_unwrap(captured)
            .ok()
            .expect("capture codec dropped before unwrap")
            .into_inner();
        drop(guard);

        Ok(Self {
            world: world_snapshot,
            input,
            systems,
        })
    }

    /// Atomically restore `world` using [`LiveInput`] as the recorder for each restored
    /// [`HidlSystem`].
    pub fn restore_live(&self, world: &mut World) -> Result<(), SnapshotError> {
        self.restore(world, || Box::new(LiveInput))
    }

    /// Atomically restore `world`, attaching a fresh [`InputRecorder`] from `make_recorder`
    /// to each reconstructed [`HidlSystem`].
    pub fn restore(
        &self,
        world: &mut World,
        make_recorder: impl Fn() -> Box<dyn InputRecorder> + 'static,
    ) -> Result<(), SnapshotError> {
        self.restore_with(world, make_recorder, |_| Ok(()))
    }

    /// Atomically restore `world` and any custom components/resources registered by `register`.
    ///
    /// Rejects foreign worlds ([`SnapshotError::WorldMismatch`]), corrupted or mismatched
    /// [`HidlSystem`] bytes, active passes, and pending commands without mutating `world`
    /// or its [`InputState`].
    pub fn restore_with(
        &self,
        world: &mut World,
        make_recorder: impl Fn() -> Box<dyn InputRecorder> + 'static,
        register: impl FnOnce(&mut SnapshotCodecs) -> Result<(), SnapshotError>,
    ) -> Result<(), SnapshotError> {
        let systems = Rc::new(self.systems.clone());
        let mut codecs = SnapshotCodecs::new();
        codecs.component::<HidlSystem>(
            HIDL_SYSTEM_CODEC_TAG,
            |_| Err("restore codec does not support encode".into()),
            move |payload| decode_system(payload, &systems, &make_recorder),
        )?;
        register(&mut codecs)?;

        let previous = world.resources.remove::<InputState>();
        let guard = InputRestoreGuard { world, previous };
        guard.world.restore(&self.world, &codecs)?;
        guard.commit(self.input.clone());
        Ok(())
    }

    /// The underlying deterministic Horizon [`WorldSnapshot`].
    pub fn world_snapshot(&self) -> &WorldSnapshot {
        &self.world
    }

    /// Canonical bytes of the Horizon [`WorldSnapshot`] (including full canonical
    /// [`HidlSystem`] + VM bytes, with no opaque side-table identities).
    pub fn world_bytes(&self) -> &[u8] {
        self.world.as_bytes()
    }

    /// Externally captured [`InputState`], if present at the snapshot boundary.
    pub fn input(&self) -> Option<&InputState> {
        self.input.as_ref()
    }

    /// The owned VM checkpoints of every captured [`HidlSystem`].
    pub fn vm_checkpoints(&self) -> impl Iterator<Item = &Checkpoint> {
        self.systems.values()
    }

    /// Number of distinct canonical [`HidlSystem`] VM images stored in this checkpoint.
    pub fn system_count(&self) -> usize {
        self.systems.len()
    }

    /// Canonical same-build bytes covering both [`WorldSnapshot`] and the externally
    /// preserved [`InputState`] for byte-for-byte straight-run vs. restored comparison.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = HOST_MAGIC.to_vec();
        let world = self.world.as_bytes();
        push_len(&mut out, world.len());
        out.extend_from_slice(world);
        match &self.input {
            None => out.push(0),
            Some(input) => {
                out.push(1);
                encode_input_state(input, &mut out);
            }
        }
        out
    }
}

pub(crate) fn encode_system(sys: &HidlSystem) -> Result<(Vec<u8>, Checkpoint), String> {
    if let Some(fault) = &sys.fault {
        return Err(format!("cannot snapshot faulted HidlSystem: {fault}"));
    }
    let checkpoint = sys
        .vm
        .checkpoint()
        .map_err(|e| format!("VM not quiescent for snapshot: {e}"))?;
    let vm_bytes = checkpoint.to_bytes();
    let vm_len = u32::try_from(vm_bytes.len())
        .map_err(|_| "VM checkpoint payload exceeds u32::MAX bytes".to_owned())?;

    let mut out = Vec::with_capacity(64 + vm_bytes.len());
    out.extend_from_slice(SYSTEM_MAGIC);
    out.extend_from_slice(&sys.entry.0.to_le_bytes());
    out.extend_from_slice(&sys.tick.to_le_bytes());

    let input_count = u32::try_from(sys.inputs.len())
        .map_err(|_| "input binding count exceeds u32::MAX".to_owned())?;
    out.extend_from_slice(&input_count.to_le_bytes());
    for (action, &button) in &sys.inputs {
        push_str_u32(&mut out, action)?;
        match button {
            Button::Key(key) => {
                out.push(0);
                out.extend_from_slice(&key.value().to_le_bytes());
            }
            Button::Pad(pad) => {
                out.push(1);
                out.push(pad as u8);
            }
        }
    }

    let paint_count = u32::try_from(sys.paints.len())
        .map_err(|_| "paint count exceeds u32::MAX".to_owned())?;
    out.extend_from_slice(&paint_count.to_le_bytes());
    for paint in &sys.paints {
        push_str_u32(&mut out, &paint.name)?;
        for f in [
            paint.rect.x,
            paint.rect.y,
            paint.rect.width,
            paint.rect.height,
            paint.color.r,
            paint.color.g,
            paint.color.b,
            paint.color.a,
        ] {
            out.extend_from_slice(&f.to_bits().to_le_bytes());
        }
    }

    out.extend_from_slice(&vm_len.to_le_bytes());
    out.extend_from_slice(&vm_bytes);
    Ok((out, checkpoint))
}

fn decode_system(
    payload: &[u8],
    systems: &BTreeMap<Vec<u8>, Checkpoint>,
    make_recorder: &(impl Fn() -> Box<dyn InputRecorder> + 'static),
) -> Result<HidlSystem, String> {
    let mut r = Reader::new(payload);
    let magic = r.take(8)?;
    if magic != SYSTEM_MAGIC {
        return Err("invalid HidlSystem snapshot header".into());
    }
    let entry = FnId(r.u32()?);
    let tick = r.u64()?;

    let input_count = r.u32()? as usize;
    if input_count > MAX_ACTIONS {
        return Err(format!("input binding count {input_count} exceeds {MAX_ACTIONS}"));
    }
    let mut inputs = BTreeMap::new();
    let mut prev_action: Option<String> = None;
    for _ in 0..input_count {
        let action = r.string(MAX_ACTION_BYTES)?;
        if action.is_empty() {
            return Err("empty input action name".into());
        }
        if let Some(prev) = &prev_action
            && &action <= prev
        {
            return Err(format!(
                "input actions are not strictly sorted/unique: '{prev}' then '{action}'"
            ));
        }
        let button = match r.u8()? {
            0 => {
                let raw = r.i32()?;
                let key = Key::from_value(raw);
                if raw != Key::Unknown.value() && key == Key::Unknown {
                    return Err(format!("unknown key code {raw}"));
                }
                Button::Key(key)
            }
            1 => {
                let raw = r.u8()?;
                let pad = GamepadInput::ALL
                    .get(raw as usize)
                    .copied()
                    .ok_or_else(|| format!("unknown gamepad input discriminant {raw}"))?;
                Button::Pad(pad)
            }
            tag => return Err(format!("unknown Button tag {tag}")),
        };
        prev_action = Some(action.clone());
        inputs.insert(action, button);
    }

    let paint_count = r.u32()? as usize;
    if paint_count > MAX_PAINTS {
        return Err(format!("paint count {paint_count} exceeds {MAX_PAINTS}"));
    }
    let mut paints = Vec::with_capacity(paint_count);
    for _ in 0..paint_count {
        let name = r.string(MAX_NAME_BYTES)?;
        let x = r.f32()?;
        let y = r.f32()?;
        let width = r.f32()?;
        let height = r.f32()?;
        let red = r.f32()?;
        let green = r.f32()?;
        let blue = r.f32()?;
        let alpha = r.f32()?;
        paints.push(Paint {
            name,
            rect: Rect::new(x, y, width, height),
            color: Color::rgba(red, green, blue, alpha),
        });
    }

    let vm_len = r.u32()? as usize;
    let _vm_bytes = r.take(vm_len)?;
    if !r.is_eof() {
        return Err(format!("{} trailing bytes in HidlSystem payload", r.remaining()));
    }

    let checkpoint = systems.get(payload).ok_or_else(|| {
        "missing or mismatched in-memory VM checkpoint for HidlSystem payload".to_owned()
    })?;
    let vm = checkpoint
        .restore()
        .map_err(|e| format!("VM checkpoint restore failed: {e}"))?;
    if vm.program().entry(entry).is_none() {
        return Err(format!("restored VM program missing entry {entry:?}"));
    }

    Ok(HidlSystem {
        vm,
        entry,
        inputs,
        recorder: make_recorder(),
        tick,
        paints,
        fault: None,
    })
}

/// Append a deterministic, canonical byte representation of `input`'s full observable state
/// (keys, mouse buttons, modifiers, pointer/scroll/touch/pen/gesture state, queued events,
/// and all gamepad slots including pressed/held/released edges).
pub fn encode_input_state(input: &InputState, out: &mut Vec<u8>) {
    out.extend_from_slice(INPUT_MAGIC);

    push_len(out, Key::ALL.len());
    for &key in Key::ALL {
        out.extend_from_slice(&key.value().to_le_bytes());
        out.push(pack_button(input.key(key)));
    }

    push_len(out, MOUSE_BUTTON_SLOTS);
    for idx in 0..MOUSE_BUTTON_SLOTS {
        let b = MouseButton::from_value(idx as i32);
        out.push(pack_button(input.button(b)));
    }

    out.push(pack_modifiers(input.modifiers));
    push_vec2(out, input.mouse);
    push_vec2(out, input.mouse_delta);
    push_vec2(out, input.relative_motion);
    push_vec2(out, input.scroll);
    push_vec2(out, input.page_scroll());
    push_str_u64(out, &input.text);
    match &input.composition {
        None => out.push(0),
        Some((text, cursor)) => {
            out.push(1);
            push_str_u64(out, text);
            match cursor {
                None => out.push(0),
                Some(range) => {
                    out.push(1);
                    push_len(out, range.start);
                    push_len(out, range.end);
                }
            }
        }
    }
    out.push(u8::from(input.focused));

    let pen = input.pen();
    push_vec2(out, pen.tilt);
    out.push(u8::from(pen.eraser));
    push_f32(out, pen.pressure);

    let scroll = input.scroll_gesture();
    out.push(u8::from(scroll.interrupted()));
    out.push(u8::from(scroll.precise()));
    push_vec2(out, scroll.glide());
    out.push(u8::from(scroll.native_glide_observed()));
    out.push(u8::from(scroll.glide_ended()));
    match scroll.released_at() {
        None => out.push(0),
        Some(t) => {
            out.push(1);
            push_f64(out, t);
        }
    }
    out.push(scroll_phase_tag(scroll.phase()));

    let gestures = input.gestures();
    push_f32(out, gestures.magnify());
    push_f32(out, gestures.pinch_factor());
    out.push(u8::from(gestures.smart_magnify()));
    push_vec2(out, gestures.swipe());
    push_f32(out, gestures.rotation());
    out.push(u8::from(gestures.force_click()));
    push_f32(out, gestures.pressure());
    out.push(gestures.pressure_stage());

    let contacts: Vec<&Pointer> = input.contacts().collect();
    push_len(out, contacts.len());
    for p in contacts {
        push_pointer(out, p);
    }

    let touches = input.touches();
    push_len(out, touches.len());
    for t in touches {
        out.extend_from_slice(&t.id.to_le_bytes());
        out.push(pointer_kind_tag(t.kind));
        push_vec2(out, t.position);
        push_f32(out, t.pressure);
        push_vec2(out, t.tilt);
        out.push(u8::from(t.eraser));
        out.push(
            u8::from(t.was_pressed)
                | (u8::from(t.was_released) << 1)
                | (u8::from(t.was_cancelled) << 2),
        );
    }

    let events = input.events();
    push_len(out, events.len());
    for ev in events {
        push_f64(out, ev.time);
        out.push(pack_modifiers(ev.modifiers));
        push_vec2(out, ev.mouse);
        push_input_event(out, &ev.event);
    }

    let mut pad_count = 0usize;
    while input.gamepads.slot(pad_count).is_some() {
        pad_count += 1;
    }
    push_len(out, pad_count);
    for idx in 0..pad_count {
        let pad = input.gamepads.slot(idx).expect("slot within pad_count");
        out.extend_from_slice(&pad.id.to_le_bytes());
        push_str_u64(out, &pad.name);
        out.push(gamepad_kind_tag(pad.kind));
        out.push(u8::from(pad.is_connected()));
        out.extend_from_slice(&pad.held_mask().to_le_bytes());
        for &b in GamepadInput::ALL {
            out.push(pack_button(pad.button(b)));
        }
        out.extend_from_slice(&pad.state.buttons.to_le_bytes());
        push_vec2(out, pad.state.left_stick);
        push_vec2(out, pad.state.right_stick);
        push_f32(out, pad.state.left_trigger);
        push_f32(out, pad.state.right_trigger);
        push_vec2(out, pad.motors());
        push_f32(out, pad.vibration_remaining());
    }
}

fn pack_button(b: ButtonState) -> u8 {
    crate::pack_button_state(b)
}

fn pack_modifiers(m: Modifiers) -> u8 {
    u8::from(m.shift)
        | (u8::from(m.control) << 1)
        | (u8::from(m.alt) << 2)
        | (u8::from(m.super_key) << 3)
}

fn pointer_kind_tag(k: PointerKind) -> u8 {
    match k {
        PointerKind::Mouse => 0,
        PointerKind::Touch => 1,
        PointerKind::Pen => 2,
    }
}

fn phase_tag(p: Phase) -> u8 {
    match p {
        Phase::Down => 0,
        Phase::Move => 1,
        Phase::Up => 2,
        Phase::Cancel => 3,
    }
}

fn scroll_unit_tag(u: ScrollUnit) -> u8 {
    match u {
        ScrollUnit::Lines => 0,
        ScrollUnit::Pixels => 1,
        ScrollUnit::Pages => 2,
    }
}

fn scroll_phase_tag(p: ScrollPhase) -> u8 {
    match p {
        ScrollPhase::None => 0,
        ScrollPhase::Touching => 1,
        ScrollPhase::Released => 2,
        ScrollPhase::Momentum => 3,
        ScrollPhase::MomentumEnded => 4,
        ScrollPhase::MayBegin => 5,
    }
}

fn gamepad_kind_tag(k: GamepadKind) -> u8 {
    match k {
        GamepadKind::Xbox => 0,
        GamepadKind::PlayStation => 1,
        GamepadKind::Keyboard => 2,
    }
}

fn push_pointer(out: &mut Vec<u8>, p: &Pointer) {
    out.extend_from_slice(&p.id.to_le_bytes());
    out.push(pointer_kind_tag(p.kind));
    out.push(phase_tag(p.phase));
    push_vec2(out, p.position);
    out.extend_from_slice(&p.button.value().to_le_bytes());
    push_f32(out, p.pressure);
    push_vec2(out, p.tilt);
    out.push(u8::from(p.eraser));
}

fn push_scroll(out: &mut Vec<u8>, s: &Scroll) {
    push_vec2(out, s.delta);
    out.push(scroll_unit_tag(s.unit));
    out.push(scroll_phase_tag(s.phase));
}

fn push_input_event(out: &mut Vec<u8>, ev: &InputEvent) {
    match ev {
        InputEvent::Key { key, down, repeat } => {
            out.push(0);
            out.extend_from_slice(&key.value().to_le_bytes());
            out.push(u8::from(*down) | (u8::from(*repeat) << 1));
        }
        InputEvent::Modifiers(m) => {
            out.push(1);
            out.push(pack_modifiers(*m));
        }
        InputEvent::Text(s) => {
            out.push(2);
            push_str_u64(out, s);
        }
        InputEvent::Composition { text, cursor } => {
            out.push(3);
            push_str_u64(out, text);
            match cursor {
                None => out.push(0),
                Some(r) => {
                    out.push(1);
                    push_len(out, r.start);
                    push_len(out, r.end);
                }
            }
        }
        InputEvent::Paste(s) => {
            out.push(4);
            push_str_u64(out, s);
        }
        InputEvent::Pointer(p) => {
            out.push(5);
            push_pointer(out, p);
        }
        InputEvent::MouseMotion(d) => {
            out.push(6);
            push_vec2(out, *d);
        }
        InputEvent::Scroll(s) => {
            out.push(7);
            push_scroll(out, s);
        }
        InputEvent::Magnify(v) => {
            out.push(8);
            push_f32(out, *v);
        }
        InputEvent::SmartMagnify => out.push(9),
        InputEvent::Swipe(d) => {
            out.push(10);
            push_vec2(out, *d);
        }
        InputEvent::Rotate(v) => {
            out.push(11);
            push_f32(out, *v);
        }
        InputEvent::Pressure { stage, pressure } => {
            out.push(12);
            out.push(*stage);
            push_f32(out, *pressure);
        }
        InputEvent::ForceClick => out.push(13),
        InputEvent::Focus(f) => {
            out.push(14);
            out.push(u8::from(*f));
        }
        InputEvent::GamepadConnected { id, name } => {
            out.push(15);
            out.extend_from_slice(&id.to_le_bytes());
            push_str_u64(out, name);
        }
        InputEvent::GamepadDisconnected(id) => {
            out.push(16);
            out.extend_from_slice(&id.to_le_bytes());
        }
        InputEvent::GamepadState { id, state } => {
            out.push(17);
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&state.buttons.to_le_bytes());
            push_vec2(out, state.left_stick);
            push_vec2(out, state.right_stick);
            push_f32(out, state.left_trigger);
            push_f32(out, state.right_trigger);
        }
    }
}

fn push_len(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n as u64).to_le_bytes());
}

fn push_str_u64(out: &mut Vec<u8>, s: &str) {
    push_len(out, s.len());
    out.extend_from_slice(s.as_bytes());
}

fn push_str_u32(out: &mut Vec<u8>, s: &str) -> Result<(), String> {
    let len = u32::try_from(s.len()).map_err(|_| "string length exceeds u32::MAX".to_owned())?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

fn push_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_bits().to_le_bytes());
}

fn push_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_bits().to_le_bytes());
}

fn push_vec2(out: &mut Vec<u8>, v: Vec2) {
    push_f32(out, v.x);
    push_f32(out, v.y);
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }
    fn is_eof(&self) -> bool {
        self.pos == self.bytes.len()
    }
    fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "length overflow".to_owned())?;
        if end > self.bytes.len() {
            return Err(format!("unexpected EOF: need {n} bytes, have {}", self.remaining()));
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn string(&mut self, max_len: usize) -> Result<String, String> {
        let len = self.u32()? as usize;
        if len > max_len {
            return Err(format!("string length {len} exceeds bound {max_len}"));
        }
        let raw = self.take(len)?;
        std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|e| format!("invalid UTF-8: {e}"))
    }
}
