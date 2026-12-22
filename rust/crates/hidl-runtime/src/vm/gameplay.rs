//! Host entry points for gameplay classes.
use super::*;
use crate::Object;
use hidl_compiler::gameplay::{Lifecycle, WORLD_BINDINGS};

impl Vm {
    /// Instantiate a behaviour with positional Inspector values and world bindings.
    /// Trailing omitted parameters use their authored defaults.
    pub fn spawn_behaviour(
        &mut self,
        constructor: FnId,
        values: &[Value],
        bindings: &[(&str, Value)],
    ) -> Host<Handle<Object>> {
        self.ready()?;
        let data = self
            .program
            .gameplay()
            .behaviours
            .iter()
            .find(|info| info.constructor == constructor)
            .ok_or(Trap::OutOfBounds)?;
        if values.len() > data.parameters.len()
            || data.parameters[values.len()..]
                .iter()
                .any(|param| param.default.is_none())
            || bindings
                .iter()
                .any(|(root, _)| !WORLD_BINDINGS.contains(root))
        {
            return Err(Trap::OutOfBounds);
        }
        for value in values.iter().chain(bindings.iter().map(|(_, value)| value)) {
            self.heap.validate(value)?;
        }
        let mut params = values.to_vec();
        params.resize(data.parameters.len(), Value::Null);
        params.extend(
            data.parameters
                .iter()
                .enumerate()
                .filter_map(|(index, param)| {
                    param
                        .default
                        .as_ref()
                        .map(|_| Value::Bool(index < values.len()))
                }),
        );
        let world = self.heap.alloc_object()?;
        for (name, value) in bindings {
            self.heap.set_field(world, name, value.clone())?;
        }
        params.push(Value::Object(world));
        match self.call(constructor, &params)? {
            Value::Object(instance) => Ok(instance),
            _ => Err(Trap::ExpectedReference),
        }
    }

    /// Invoke the lifecycle slot cached on this instance. An omitted hook returns null.
    pub fn call_lifecycle(
        &mut self,
        instance: Handle<Object>,
        hook: Lifecycle,
        args: &[Value],
    ) -> Host<Value> {
        let table = self.heap.hinted_field(instance, "$hidl.lifecycle", &self.lifecycle);
        let Some(Value::List(table)) = table else {
            self.heap.object(instance)?;
            return Err(Trap::ExpectedReference);
        };
        match self.heap.list(*table)?.get(hook as usize) {
            Some(Value::Closure(closure)) => self.call_closure(*closure, args),
            Some(Value::Null) => Ok(Value::Null),
            _ => Err(Trap::ExpectedReference),
        }
    }
}
