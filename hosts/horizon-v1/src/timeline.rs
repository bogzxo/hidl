//! Replay, snapshot ring, time travel and fix-and-resume for Horizon worlds
//! hosting HIDL v1 (WP-5.2 to WP-5.5). Enabled by the `timeline` feature.
//!
//! [`WorldHost`] is a [`TickHost`]: one tick is one `World::fixed_update`.
//! Its snapshot is a [`WorldCheckpoint`] (ECS world, every [`HidlSystem`]
//! VM and the input state). [`RecordedInput`] routes every mapped input
//! sample through the session's [`Recorder`], so a replay feeds scripts the
//! recorded samples while engine state re-runs for real (I3).
use crate::{
    Button, HidlSystem, InputRecorder, Paint, Sample, WorldCheckpoint, field, layout,
    pack_button_state, pair,
};
use hidl_compiler::mir::FnId;
use hidl_debug::{PumpHost, Recorder, TickHost, dap::Pump, reload, ring::Pages};
use hidl_runtime::{Value as V, vm::Checkpoint};
use horizon_input::{ButtonState, InputState};
use horizon_scene::{EntityId, World};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

type Slot = Rc<RefCell<Option<Recorder>>>;
type Failure = Rc<RefCell<Option<String>>>;

/// Input recorder for [`HidlSystem`]s inside a [`WorldHost`]. Each sample
/// is recorded, or replayed from the recording, through the recorder of
/// the tick being run. Outside a tick it passes live values through.
#[derive(Clone)]
pub struct RecordedInput {
    slot: Slot,
    failure: Failure,
}

impl InputRecorder for RecordedInput {
    fn sample(&mut self, input: Sample<'_>) -> ButtonState {
        let Some(recorder) = self.slot.borrow().clone() else {
            return input.value;
        };
        let index = u32::try_from(input.entity.index()).unwrap_or(u32::MAX);
        match recorder.record_input(
            index,
            input.entity.generation(),
            input.tick,
            input.action,
            pack_button_state(input.value),
        ) {
            Ok(bits) => crate::unpack_button_state(bits),
            Err(e) => {
                self.failure.borrow_mut().get_or_insert(e.to_string());
                input.value
            }
        }
    }
    fn snapshot_clone(&self) -> Option<Box<dyn InputRecorder>> {
        Some(Box::new(self.clone()))
    }
}

impl Pages for WorldCheckpoint {
    fn visit_pages(&self, visit: &mut dyn FnMut(usize, usize)) {
        for checkpoint in self.vm_checkpoints() {
            checkpoint.visit_pages(visit);
        }
    }
    fn private_bytes(&self) -> usize {
        self.world_bytes().len()
            + self
                .vm_checkpoints()
                .map(|c| c.private_bytes())
                .sum::<usize>()
    }
}

type Feed = Box<dyn FnMut(u64, &mut World)>;

/// A Horizon world driven one fixed update per tick.
pub struct WorldHost {
    world: World,
    dt: f32,
    slot: Slot,
    failure: Failure,
    feed: Option<Feed>,
}

impl WorldHost {
    /// Wrap `world`, stepped by `dt` seconds per tick. Build its
    /// [`HidlSystem`]s with [`WorldHost::input`] as their input recorder.
    pub fn new(world: World, dt: f32) -> Self {
        Self {
            world,
            dt,
            slot: Rc::default(),
            failure: Rc::default(),
            feed: None,
        }
    }

    /// The input recorder to pass to [`HidlSystem::new`].
    pub fn input(&self) -> RecordedInput {
        RecordedInput {
            slot: self.slot.clone(),
            failure: self.failure.clone(),
        }
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    pub fn into_world(self) -> World {
        self.world
    }

    /// Feed live platform input before each tick that runs live. Replayed
    /// ticks are not fed: scripts receive recorded samples instead.
    pub fn set_live_input(&mut self, feed: impl FnMut(u64, &mut World) + 'static) {
        self.feed = Some(Box::new(feed));
    }

    fn systems(&self) -> Vec<EntityId> {
        self.world.query::<HidlSystem>().map(|(id, _)| id).collect()
    }

    /// Swap `source` in for `path` in every [`HidlSystem`] whose program
    /// contains it, at this tick boundary. Use it as the `apply` step of
    /// [`hidl_debug::replay::fix_and_resume`]. Each system's fault is
    /// cleared. Fails without changing a system that cannot compile it.
    pub fn reload(&mut self, path: &str, source: &str) -> Result<String, String> {
        let ids = self.systems();
        let mut prepared = Vec::new();
        for id in &ids {
            let system = self.world.get::<HidlSystem>(*id).ok_or("system vanished")?;
            if system
                .vm()
                .program()
                .mir()
                .files
                .values()
                .all(|f| f.path != path)
            {
                continue;
            }
            let change = reload::prepare(system.vm(), path, source)
                .map_err(|e| format!("{path} does not compile for entity {id:?}: {e:?}"))?;
            prepared.push((*id, change));
        }
        if prepared.is_empty() {
            return Err(format!("no HidlSystem loads {path}"));
        }
        let mut summary = Vec::new();
        for (id, change) in prepared {
            let system = self
                .world
                .get_mut::<HidlSystem>(id)
                .ok_or("system vanished")?;
            let report = system.reload(change)?;
            summary.push(format!(
                "entity {}: {} migrated, {} retained",
                id.index(),
                report.migrated,
                report.retained
            ));
        }
        Ok(format!("{path}: {}", summary.join("; ")))
    }
}

impl HidlSystem {
    /// Apply a prepared hot reload at a tick boundary and clear the fault.
    /// The tick entry is looked up again by name in its module.
    pub fn reload(&mut self, change: reload::Prepared) -> Result<reload::Report, String> {
        let path = self
            .vm
            .program()
            .entry(self.entry)
            .map(|e| e.path.clone())
            .ok_or("tick entry missing")?;
        let report = self
            .vm
            .apply_reload(change)
            .map_err(|e| format!("reload refused: {e:?}"))?;
        self.entry = self
            .vm
            .program()
            .lookup(&path, "tick")
            .ok_or("reloaded module has no tick function")?;
        self.fault = None;
        Ok(report)
    }
}

impl TickHost for WorldHost {
    type Snapshot = WorldCheckpoint;

    fn capture(&mut self) -> Result<WorldCheckpoint, String> {
        WorldCheckpoint::capture(&mut self.world).map_err(|e| e.to_string())
    }

    fn restore(&mut self, snapshot: &WorldCheckpoint) -> Result<(), String> {
        let input = self.input();
        snapshot
            .restore(&mut self.world, move || {
                Box::new(input.clone()) as Box<dyn InputRecorder>
            })
            .map_err(|e| e.to_string())
    }

    /// The ECS world with every system's canonical VM bytes. The input
    /// state is left out: replayed ticks are not fed live input.
    fn state_bytes(&self, snapshot: &WorldCheckpoint) -> Vec<u8> {
        snapshot.world_bytes().to_vec()
    }

    fn run_tick(&mut self, tick: u64, recorder: &Recorder) -> Result<(), String> {
        self.failure.borrow_mut().take();
        if recorder.is_live()
            && let Some(feed) = &mut self.feed
        {
            feed(tick, &mut self.world);
        }
        *self.slot.borrow_mut() = Some(recorder.clone());
        self.world.fixed_update(self.dt);
        *self.slot.borrow_mut() = None;
        if let Some(e) = self.failure.borrow_mut().take() {
            return Err(e);
        }
        for (id, system) in self.world.query::<HidlSystem>() {
            if let Some(fault) = system.fault() {
                let detail = system
                    .vm()
                    .fault()
                    .map(|f| format!(" at line {} ({})", f.line, f.reason.code()))
                    .unwrap_or_default();
                return Err(format!("entity {}: {fault}{detail}", id.index()));
            }
        }
        Ok(())
    }
}

/// Snapshot captured by [`WorldPumpHost`] at a clean tick boundary.
/// Holds the Horizon ECS [`WorldCheckpoint`] alongside the live DAP [`Pump`]'s
/// VM checkpoint and the primary scripted entity's metadata.
#[derive(Clone)]
pub struct PumpWorldSnapshot {
    pub world: WorldCheckpoint,
    pub vm: Checkpoint,
    pub entry: FnId,
    pub tick: u64,
    pub paints: Vec<Paint>,
}

impl Pages for PumpWorldSnapshot {
    fn visit_pages(&self, visit: &mut dyn FnMut(usize, usize)) {
        self.world.visit_pages(visit);
        self.vm.visit_pages(visit);
    }
    fn private_bytes(&self) -> usize {
        self.world.private_bytes() + self.vm.private_bytes()
    }
}

/// A Horizon [`World`] whose primary scripted entity is driven by a live DAP
/// [`Pump`], enabling instruction-level breakpoints, cross-tick time travel
/// (WP-5.4), tick-boundary hot reload (I10), and fix-and-resume (D8, I3).
pub struct WorldPumpHost {
    world: World,
    pump: Pump,
    entity: EntityId,
    entry: FnId,
    entry_module: String,
    inputs: BTreeMap<String, Button>,
    paints: Vec<Paint>,
    dt: f32,
    tick: u64,
    slot: Slot,
    failure: Failure,
    feed: Option<Feed>,
}

impl WorldPumpHost {
    /// Construct a [`WorldPumpHost`] wrapping `world` and a [`Pump`] loaded with
    /// the script module at `entry_module` exposing `tick`.
    pub fn new(
        world: World,
        entity: EntityId,
        pump: Pump,
        entry_module: impl Into<String>,
        dt: f32,
    ) -> Result<Self, String> {
        let entry_module = entry_module.into();
        let entry = pump
            .vm()
            .program()
            .lookup(&entry_module, "tick")
            .ok_or_else(|| format!("missing tick entry in {entry_module}"))?;
        Ok(Self {
            world,
            pump,
            entity,
            entry,
            entry_module,
            inputs: BTreeMap::new(),
            paints: Vec::new(),
            dt,
            tick: 0,
            slot: Rc::default(),
            failure: Rc::default(),
            feed: None,
        })
    }

    pub fn bind(&mut self, action: &str, button: Button) -> Result<(), String> {
        if action.is_empty()
            || action.len() > 128
            || self.inputs.len() >= 128
            || self.inputs.contains_key(action)
        {
            return Err("invalid or duplicate input action".into());
        }
        self.inputs.insert(action.into(), button);
        Ok(())
    }

    pub fn set_live_input(&mut self, feed: impl FnMut(u64, &mut World) + 'static) {
        self.feed = Some(Box::new(feed));
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    pub fn entity(&self) -> EntityId {
        self.entity
    }

    pub fn paints(&self) -> &[Paint] {
        &self.paints
    }

    pub fn ticks(&self) -> u64 {
        self.tick
    }

    pub fn input(&self) -> RecordedInput {
        RecordedInput {
            slot: self.slot.clone(),
            failure: self.failure.clone(),
        }
    }
}

impl PumpHost for WorldPumpHost {
    type Snapshot = PumpWorldSnapshot;

    fn pump(&mut self) -> &mut Pump {
        &mut self.pump
    }

    fn capture(&mut self) -> Result<PumpWorldSnapshot, String> {
        let world = WorldCheckpoint::capture(&mut self.world).map_err(|e| e.to_string())?;
        let vm = self.pump.vm_checkpoint().map_err(|e| format!("{e:?}"))?;
        Ok(PumpWorldSnapshot {
            world,
            vm,
            entry: self.entry,
            tick: self.tick,
            paints: self.paints.clone(),
        })
    }

    fn restore(&mut self, snapshot: &PumpWorldSnapshot) -> Result<(), String> {
        let input = self.input();
        snapshot
            .world
            .restore(&mut self.world, move || {
                Box::new(input.clone()) as Box<dyn InputRecorder>
            })
            .map_err(|e| e.to_string())?;
        self.pump
            .restore_vm(&snapshot.vm)
            .map_err(|e| format!("{e:?}"))?;
        self.entry = snapshot.entry;
        self.tick = snapshot.tick;
        self.paints = snapshot.paints.clone();
        Ok(())
    }

    fn begin_tick(&mut self, tick: u64, recorder: &Recorder) -> Result<(), String> {
        if !self.dt.is_finite() || self.dt < 0. {
            return Err("invalid delta".into());
        }
        self.failure.borrow_mut().take();
        if recorder.is_live()
            && let Some(feed) = &mut self.feed
        {
            feed(tick, &mut self.world);
        }
        let next_tick = self.tick.checked_add(1).ok_or("tick overflow")?;
        let pos = self
            .world
            .world_position(self.entity)
            .ok_or("scripted entity missing")?;

        let mut sampled = Vec::with_capacity(self.inputs.len());
        if !self.inputs.is_empty() {
            let input_state = self
                .world
                .resources
                .get::<InputState>()
                .ok_or("missing InputState")?;
            let index = u32::try_from(self.entity.index()).unwrap_or(u32::MAX);
            for (name, &button) in &self.inputs {
                let raw = button.state(input_state);
                let bits = recorder
                    .record_input(
                        index,
                        self.entity.generation(),
                        next_tick,
                        name,
                        pack_button_state(raw),
                    )
                    .map_err(|e| e.to_string())?;
                sampled.push((name.clone(), crate::unpack_button_state(bits)));
            }
        }

        let h = self.pump.heap_mut().map_err(|e| format!("{e:?}"))?;
        let frame = h.alloc_object().map_err(|e| format!("{e:?}"))?;
        let actions = h.alloc_object().map_err(|e| format!("{e:?}"))?;
        for (name, state) in sampled {
            let row = h.alloc_object().map_err(|e| format!("{e:?}"))?;
            for (k, v) in [
                ("down", state.down),
                ("pressed", state.pressed),
                ("released", state.released),
                ("repeated", state.repeated),
            ] {
                h.set_field(row, k, V::Bool(v))
                    .map_err(|e| format!("{e:?}"))?;
            }
            h.set_field(actions, &name, V::Object(row))
                .map_err(|e| format!("{e:?}"))?;
        }
        h.set_field(frame, "input", V::Object(actions))
            .map_err(|e| format!("{e:?}"))?;
        h.set_field(
            frame,
            "tick",
            V::Int(i64::try_from(next_tick).map_err(|_| "tick overflow")?),
        )
        .map_err(|e| format!("{e:?}"))?;
        h.set_field(frame, "dt", V::F32(self.dt))
            .map_err(|e| format!("{e:?}"))?;
        h.set_field(frame, "position", V::Vec2(pos.to_array()))
            .map_err(|e| format!("{e:?}"))?;
        h.set_field(frame, "index", V::Int(self.entity.index() as i64))
            .map_err(|e| format!("{e:?}"))?;
        h.set_field(frame, "generation", V::Int(self.entity.generation().into()))
            .map_err(|e| format!("{e:?}"))?;

        *self.slot.borrow_mut() = Some(recorder.clone());
        let begun = self.pump.begin(self.entry, &[V::Object(frame)]);
        *self.slot.borrow_mut() = None;
        begun.map_err(|e| format!("{e:?}"))
    }

    fn end_tick(&mut self, _tick: u64, _recorder: &Recorder) -> Result<(), String> {
        let Some(result) = self.pump.result().cloned() else {
            return Err("tick entry did not return a value".into());
        };
        let heap = self.pump.vm().heap();
        let position = pair(field(heap, &result, "position").map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let commands = layout(heap, field(heap, &result, "layout").map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        self.pump.finish_tick().map_err(|e| format!("{e:?}"))?;
        self.world.set_world_position(self.entity, position);
        self.paints = commands;
        self.tick = self.tick.checked_add(1).ok_or("tick overflow")?;
        if let Some(e) = self.failure.borrow_mut().take() {
            return Err(e);
        }
        Ok(())
    }

    fn reloaded(&mut self, _report: &reload::Report) -> Result<(), String> {
        self.entry = self
            .pump
            .vm()
            .program()
            .lookup(&self.entry_module, "tick")
            .ok_or_else(|| format!("reloaded module {} has no tick function", self.entry_module))?;
        Ok(())
    }
}
