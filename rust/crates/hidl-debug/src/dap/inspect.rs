use super::*;
use std::collections::BTreeSet;
use hidl_compiler::{bytecode::Local, mir::Source};

/// The variables of a frame that exist where it is, and where they are.
fn locals(vm: &Vm, index: usize) -> BTreeMap<Slot, &Local> {
    let (Some(frame), Some(symbols)) = (vm.frames().get(index), vm.program().symbols()) else {
        return BTreeMap::new();
    };
    symbols.locals(frame.function, frame.pc)
}
fn visible(vm: &Vm, index: usize) -> BTreeMap<String, Location> {
    let mut out = BTreeMap::new();
    let Some(frame) = vm.frames().get(index) else {
        return out;
    };
    let site = vm.program().entry(frame.function).unwrap().debug_info[frame.pc as usize];
    for (slot, local) in locals(vm, index) {
        if local.scope.start <= site.span.start && site.span.start < local.scope.end {
            out.insert(local.name.clone(), Location::Local(index, slot));
        }
    }
    out
}
/// What is known of the globals. A program from before the debugger came has the
/// same ones.
fn global_names(vm: &Vm) -> Option<&BTreeMap<Global, (usize, String)>> {
    let newest = vm.newest_program();
    let own = vm.program();
    let symbols = own.symbols().or_else(|| {
        let mut files = own.mir().files.values().zip(newest.mir().files.values());
        let same = files.all(|(a, b)| a.path == b.path && a.text == b.text);
        newest.symbols().filter(|_| same)
    })?;
    Some(&symbols.globals)
}
fn globals(vm: &Vm, file: usize) -> BTreeMap<String, Location> {
    let mut out = BTreeMap::new();
    if let Some(map) = global_names(vm) {
        for (&id, (owner, name)) in map {
            if file == *owner && vm.global(id).is_ok() {
                out.insert(name.clone(), Location::Global(id));
            }
        }
    }
    out
}
pub(super) fn fetch(vm: &Vm, loc: &Location) -> Option<V> {
    let value = match loc {
        Location::Local(index, slot) => {
            let local = *locals(vm, *index).get(slot)?;
            let value = vm.registers(*index)?.get(local.reg as usize)?;
            if let V::Cell(h) = value {
                vm.heap().cell(*h).ok()?.clone()
            } else {
                value.clone()
            }
        }
        Location::Global(id) => vm.global(*id).ok()?.clone(),
        Location::Field(v, k) => eval::field(vm, v, k)?,
    };
    vm.heap().validate(&value).ok()?;
    Some(value)
}
/// What a variable shows that is in scope but has no value where the frame is.
pub(super) const UNSET: &str = "not set yet";
/// The variables of a frame that get their first value further down.
fn unset(vm: &Vm, index: usize) -> BTreeSet<String> {
    let (Some(frame), Some(symbols)) = (vm.frames().get(index), vm.program().symbols()) else {
        return BTreeSet::new();
    };
    let site = vm.program().entry(frame.function).unwrap().debug_info[frame.pc as usize];
    let known = visible(vm, index);
    let of = symbols.of(frame.function);
    of.filter(|l| l.scope.start <= site.span.start && site.span.start < l.scope.end)
        .filter(|l| !known.contains_key(&l.name))
        .map(|l| l.name.clone())
        .collect()
}
/// The variables of a file that its first lines have yet to set.
fn unset_globals(vm: &Vm, file: usize) -> BTreeSet<String> {
    let of = global_names(vm).into_iter().flatten();
    of.filter(|&(&id, &(owner, _))| owner == file && vm.global(id).is_err())
        .map(|(_, (_, name))| name.clone())
        .collect()
}
/// Why there is no such variable: it has no value yet, or nobody knows it.
pub(super) fn missing(vm: &Vm, index: usize, name: &str) -> String {
    let file = vm.frames().get(index);
    let file = file.map(|f| vm.program().mir().functions[f.function].source.0 as usize);
    match unset(vm, index).contains(name)
        || file.is_some_and(|file| unset_globals(vm, file).contains(name))
    {
        true => UNSET.into(),
        false => format!("unknown variable {name}"),
    }
}
/// A variable of the frame itself, as [`variable`].
pub(super) fn variable_of_frame(vm: &Vm, index: usize, name: &str) -> Result<Option<V>> {
    if let Some(loc) = visible(vm, index).get(name) {
        return Ok(fetch(vm, loc));
    }
    match unset(vm, index).contains(name) {
        true => Err(UNSET.into()),
        false => Ok(None),
    }
}
pub(super) fn variable(vm: &Vm, index: usize, name: &str) -> Option<V> {
    let frame = vm.frames().get(index)?;
    let file = vm.program().mir().functions[frame.function].source.0 as usize;
    if let Some(loc) = visible(vm, index).get(name) {
        return fetch(vm, loc);
    }
    // It hides a global of the same name already.
    if unset(vm, index).contains(name) {
        return None;
    }
    globals(vm, file).get(name).and_then(|loc| fetch(vm, loc))
}

/// `value` as a variable can have it that has `before` now. Its type is not
/// known here, so it stays what it is.
fn fitting(vm: &Vm, before: Option<&V>, value: V) -> Result<V> {
    use std::mem::discriminant;
    let number = |v: &V| match *v {
        V::Int(n) => Some(n as f64),
        V::F64(n) => Some(n),
        _ => None,
    };
    match (before, &value) {
        (None | Some(V::Null), _) | (_, V::Null) => Ok(value),
        (Some(before), _) if discriminant(before) == discriminant(&value) => Ok(value),
        (Some(V::F64(_)), V::Int(_)) => Ok(V::F64(number(&value).unwrap_or_default())),
        (Some(V::F32(_)), V::Int(_) | V::F64(_)) => Ok(V::F32(number(&value).unwrap_or_default() as f32)),
        (Some(before), _) => {
            let [before, now] = [before, &value].map(|v| eval::render(vm, v).1);
            Err(format!("the variable has a value of type {before}, not {now}"))
        }
    }
}

/// The name of a function without what only tells it from others:
/// `Walker.tick` for `Walker::tick@1168`, and `Animal` for what makes the part
/// of an object that a `Dog` has from there.
pub(super) fn readable(name: &str) -> String {
    let name = name.strip_prefix("<begin:").and_then(|name| name.strip_suffix('>')).unwrap_or(name);
    let name = name.strip_suffix(hidl_compiler::bytecode::RUNS).unwrap_or(name);
    let parts = name.split("::").map(|part| {
        let name = match part.split_once('@') {
            Some((name, at)) if at.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => part,
        };
        hidl_compiler::mir::filled(name).unwrap_or(name)
    });
    parts.collect::<Vec<_>>().join(".")
}

/// Whether a frame only waits for the function it has worked default values out for, or for the one it starts as a task,
/// which stands above it.
fn passes_on(vm: &Vm, index: usize) -> bool {
    let frame = &vm.frames()[index];
    let program = vm.program();
    let f = &program.mir().functions[frame.function];
    let site = program.entry(frame.function).and_then(|entry| entry.debug_info.get(frame.pc as usize));
    index + 1 < vm.frames().len()
        && (hidl_compiler::mir::filled(&f.name).is_some() || program.mir().starts.contains_key(&frame.function))
        && site.is_some_and(|site| site.span == f.span)
}

fn without_value(name: &str) -> Json {
    json!({"name":name,"type":"","value":UNSET,"variablesReference":0})
}

impl Adapter {
    /// The value of `expr` for the script to have.
    pub(super) fn evaluate(&self, expr: &str, frame: usize) -> Result<V> {
        self.stops.answer(self.vm(), expr, frame)?.known_to(self.vm())
    }
    /// What somebody typed as the new value of a variable.
    fn given(&self, expr: &str, frame: usize) -> Result<V> {
        let answer = self.stops.answer(self.vm(), expr, frame)?;
        answer.as_vector(self.vm()).known_to(self.vm())
    }
    fn locals(&self, index: usize) -> BTreeMap<Slot, &Local> {
        locals(self.vm(), index)
    }
    pub(super) fn visible(&self, index: usize) -> BTreeMap<String, Location> {
        visible(self.vm(), index)
    }
    pub(super) fn globals(&self, file: usize) -> BTreeMap<String, Location> {
        globals(self.vm(), file)
    }
    pub(super) fn fetch(&self, loc: &Location) -> Option<V> {
        fetch(self.vm(), loc)
    }
    fn reference(&mut self, scope: Scope) -> Result<usize> {
        if self.refs.len() >= 4096 {
            return Err("variable reference limit".into());
        }
        let id = self.id();
        self.refs.insert(id, scope);
        Ok(id)
    }
    fn describe(&mut self, name: &str, v: watch::Answer) -> Result<Json> {
        let (value, ty) = eval::render(v.of.as_deref().unwrap_or(self.vm()), &v.value);
        let reference = if matches!(v.value, V::Object(_) | V::List(_) | V::Map(_) | V::Tuple(_)) {
            self.reference(Scope::Children(v))?
        } else {
            0
        };
        Ok(json!({"name":name,"type":ty,"value":value,"variablesReference":reference}))
    }
    pub(super) fn frame_index(&self, a: &Json) -> Result<usize> {
        let id = if a.get("frameId").is_some() {
            number(a, "frameId")?
        } else {
            self.vm().frames().len()
        };
        if id == 0 || id > self.vm().frames().len() {
            return Err("frame ID".into());
        }
        Ok(id - 1)
    }
    fn location(&self, a: &Json) -> Result<Location> {
        let name = a["name"].as_str().ok_or("variable name")?;
        let target = match self
            .refs
            .get(&number(a, "variablesReference")?)
            .ok_or("stale reference")?
        {
            Scope::Locals(i) => self.visible(*i).remove(name),
            Scope::Globals(file) => self.globals(*file).remove(name),
            Scope::Children(v) if v.of.is_some() => None,
            Scope::Children(v) if self.stops.is_worked_out(self.vm(), &v.value, name) => {
                return Err(format!("'{name}' is worked out each time somebody reads it, so nothing writes it"));
            }
            Scope::Children(v) => Some(Location::Field(v.value.clone(), name.to_string())),
        };
        target
            .filter(|t| self.fetch(t).is_some())
            .ok_or("unknown variable".into())
    }
    /// The variables in `scope`, by name. One without a value has none yet.
    fn children(
        &self,
        scope: Scope,
        start: usize,
        count: usize,
    ) -> Result<Vec<(String, Option<watch::Answer>)>> {
        let err = "stale reference";
        let (values, unset) = match scope.clone() {
            Scope::Locals(i) => (self.visible(i), unset(self.vm(), i)),
            Scope::Globals(file) => (self.globals(file), unset_globals(self.vm(), file)),
            Scope::Children(watch::Answer { value: v, of }) => {
                let heap = of.as_deref().unwrap_or(self.vm()).heap();
                let part = |v: &V| Some(watch::Answer { value: v.clone(), of: of.clone() });
                let fields = match v {
                    V::List(h) | V::Tuple(h) => {
                        return Ok(heap
                            .list(h)
                            .map_err(|_| err)?
                            .iter()
                            .enumerate()
                            .skip(start)
                            .take(count)
                            .map(|(i, v)| (i.to_string(), part(v)))
                            .collect());
                    }
                    V::Map(h) => heap.map(h),
                    V::Object(h) => heap.object(h),
                    _ => return Err("not a container".into()),
                }
                .map_err(|_| err)?;
                return Ok(fields
                    .iter()
                    .filter(|(name, value)| eval::shows(name.as_str(), value))
                    .skip(start)
                    .take(count)
                    .map(|(k, v)| (eval::placed(k.as_str()).unwrap_or(k.as_str()).to_owned(), part(v)))
                    .collect());
            }
        };
        let me = match scope {
            Scope::Locals(i) => watch::of_host(self.vm(), i, "me"),
            _ => None,
        };
        let set = values.into_iter().map(|(name, loc)| (name, Some(loc)));
        let all: BTreeMap<_, _> = set.chain(unset.into_iter().map(|name| (name, None))).collect();
        let own = all.into_iter().filter_map(|(name, loc)| match loc {
            Some(loc) => self.fetch(&loc).map(|v| (name, Some(v.into()))),
            None => Some((name, None)),
        });
        let me = me.map(|me| ("me".to_owned(), Some(me.into())));
        Ok(own.chain(me).skip(start).take(count).collect())
    }
    /// `exceptionInfo` for the trapped fault: code, reason, the faulting
    /// source line and a rendered stack.
    pub(super) fn exception_info(&self) -> Result<Json> {
        let vm = self.vm();
        let (reason, site, line) = self.failed().ok_or("no exception")?;
        let files = &vm.program().mir().files;
        let path = files
            .get(Source(site.file as u32))
            .map(|x| x.path.clone())
            .unwrap_or_default();
        let stack: Vec<String> = (0..vm.frames().len())
            .rev()
            .filter(|&i| !passes_on(vm, i))
            .filter_map(|i| vm.paused_frame(i))
            .map(|v| format!("  at {} ({}:{}:{})", readable(v.function), v.path, v.line, v.column))
            .collect();
        let path = self.display_path(site.file).unwrap_or(path);
        let (_, column) = self.line_column(site.file, site.span.start);
        let message = crate::describe_reason(reason);
        Ok(json!({
            "exceptionId": reason.code(),
            "description": format!("{message} ({path}:{line}:{column})"),
            "breakMode": if vm.failing().is_some() { "always" } else { "unhandled" },
            "details": {
                "message": message,
                "typeName": reason.code(),
                "fullTypeName": format!("{reason:?}"),
                "stackTrace": stack.join("\n"),
                "path": path,
                "line": line,
                "column": column,
                "code": reason.code(),
                "tick": self.ticks,
                "step": self.step,
            }
        }))
    }
    /// `hidl/inlineValues { frameId? }`: every visible local and global of
    /// the frame with its value and the line it was declared on, for
    /// inline editor values while paused or time-travelled.
    pub(super) fn inline_values(&mut self, a: &Json) -> Result<Json> {
        let index = self.frame_index(a)?;
        let frame = &self.vm().frames()[index];
        let file = self.vm().program().mir().functions[frame.function].source.0 as usize;
        let path = self.vm().program().mir().files[Source(file as u32)].path.clone();
        let line_of = |offset: usize| self.stops.lines[file].partition_point(|&b| b <= offset);
        let mut values = vec![];
        let visible = self.visible(index);
        let locals = self.locals(index).into_values();
        let locals: Vec<(String, usize)> = locals
            .filter(|local| visible.contains_key(&local.name))
            .map(|local| (local.name.clone(), local.scope.start))
            .collect();
        for (name, start) in locals {
            if let Some(v) = variable(self.vm(), index, &name) {
                let (value, ty) = eval::render(self.vm(), &v);
                values.push(json!({"name":name,"line":line_of(start),"value":value,"type":ty,"scope":"local"}));
            }
        }
        if let Some(map) = global_names(self.vm()) {
            let text = &self.vm().program().mir().files[Source(file as u32)].text;
            // Globals carry no span: find the declaring line.
            let declared = |name: &str| {
                text.lines().position(|l| {
                    let l = l.trim_start();
                    ["let ", "var ", "const "].iter().any(|k| {
                        l.strip_prefix(k).is_some_and(|r| {
                            r.trim_start()
                                .strip_prefix(name)
                                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
                        })
                    })
                })
            };
            let globals: Vec<(String, usize)> = map
                .iter()
                .filter(|(_, (owner, _))| *owner == file)
                .filter_map(|(_, (_, name))| {
                    let line = declared(name)?;
                    Some((name.clone(), self.stops.lines[file][line]))
                })
                .collect();
            for (name, start) in globals {
                if let Some(loc) = self.globals(file).get(&name)
                    && let Some(v) = self.fetch(loc)
                {
                    let (value, ty) = eval::render(self.vm(), &v);
                    values.push(json!({"name":name,"line":line_of(start),"value":value,"type":ty,"scope":"global"}));
                }
            }
        }
        let line = self.position().map(|p| p.line);
        Ok(json!({"path":path,"line":line,"tick":self.ticks,"step":self.step,"values":values}))
    }
    pub(super) fn inspect(&mut self, cmd: &str, a: &Json) -> Result<Json> {
        match cmd {
            "stackTrace" => {
                let vm = self.vm();
                let mut frames = vec![];
                let start = number(a, "startFrame").unwrap_or(0);
                let count = number(a, "levels")
                    .ok()
                    .filter(|&n| n > 0)
                    .unwrap_or(256)
                    .min(256);
                let shown: Vec<usize> = (0..vm.frames().len()).rev().filter(|&i| !passes_on(vm, i)).collect();
                for &i in shown.iter().skip(start).take(count) {
                    let f = vm.paused_frame(i).ok_or("bad frame")?;
                    let file = vm.program().mir().functions[f.frame.function].source;
                    let src = &vm.program().mir().files[file].text;
                    // An older program has other lines.
                    let start: usize = src.split_inclusive('\n').take(f.line - 1).map(str::len).sum();
                    let column = 1 + src[start..start + f.column - 1].encode_utf16().count();
                    let name = std::path::Path::new(f.path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(f.path)
                        .to_owned();
                    let path = self.display_path(file.0 as usize).unwrap_or_else(|| f.path.to_string());
                    frames.push(
                        json!({"id":i+1,"name":readable(f.function),"line":f.line,"column":column,
                        "source":{"name":name,"path":path,"sourceReference":file.0+1}}),
                    );
                }
                Ok(json!({"totalFrames":shown.len(),"stackFrames":frames}))
            }
            "source" => {
                let i = number(a, "sourceReference")?
                    .checked_sub(1)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or("source")?;
                let file = self
                    .vm()
                    .program()
                    .mir()
                    .files
                    .get(Source(i))
                    .ok_or("unknown source")?;
                if file.text.len() > 100000 {
                    return Err("source too large".into());
                }
                Ok(json!({"content":file.text,"mimeType":"text/plain"}))
            }
            "scopes" => {
                let index = self.frame_index(a)?;
                let file = self.vm().program().mir().functions[self.vm().frames()[index].function]
                    .source
                    .0 as usize;
                let locals = self.reference(Scope::Locals(index))?;
                let globals = self.reference(Scope::Globals(file))?;
                Ok(
                    json!({"scopes":[{"name":"Locals","variablesReference":locals,"expensive":false},{"name":"Globals","variablesReference":globals,"expensive":false}]}),
                )
            }
            "variables" => {
                let scope = self
                    .refs
                    .get(&number(a, "variablesReference")?)
                    .cloned()
                    .ok_or("stale reference")?;
                let start = number(a, "start").unwrap_or(0);
                let count = number(a, "count")
                    .ok()
                    .filter(|&n| n > 0)
                    .unwrap_or(128)
                    .min(128);
                // What is worked out comes behind what the value has.
                let object = match &scope {
                    Scope::Children(object) if start == 0 => Some(object.clone()),
                    _ => None,
                };
                let mut vars = vec![];
                for (name, value) in self.children(scope, start, count)? {
                    vars.push(match value {
                        Some(value) => self.describe(&name, value)?,
                        None => without_value(&name),
                    })
                }
                if let Some(object) = object {
                    let vm = object.of.as_deref().unwrap_or(self.vm());
                    let members = self.stops.work_out(vm, &object.value);
                    for (name, value) in members.into_iter().take(count - vars.len()) {
                        let mut shown = match value {
                            Ok(value) => self.describe(&name, value)?,
                            Err(why) => json!({"name":name,"type":"","value":format!("fails, {why}"),"variablesReference":0}),
                        };
                        shown["presentationHint"] = json!({"kind":"property","attributes":["readOnly"]});
                        vars.push(shown);
                    }
                }
                Ok(json!({"variables":vars}))
            }
            "evaluate" => {
                let expr = a["expression"].as_str().ok_or("expression")?;
                let frame = self.frame_index(a)?;
                let mut out = match self.stops.answer(self.vm(), expr, frame) {
                    Ok(value) => self.describe(expr, value)?,
                    // Nothing is wrong with the script.
                    Err(why) if why == UNSET => without_value(expr),
                    Err(why) => return Err(why),
                };
                out["result"] = out["value"].take();
                Ok(out)
            }
            "setVariable" => {
                let scope_ref = number(a, "variablesReference")?;
                let name = a["name"].as_str().ok_or("name")?;
                let raw_value = a["value"].as_str().ok_or("value")?;
                let scope = self
                    .refs
                    .get(&scope_ref)
                    .cloned()
                    .ok_or("stale reference")?;
                match scope {
                    Scope::Locals(_) if name == "this" => {
                        Err("'this' stays the same object, change its fields".into())
                    }
                    Scope::Locals(frame_idx) => {
                        let parsed = self.given(raw_value, frame_idx)?;
                        // What ran up to here cannot run again once this changed.
                        self.follow();
                        let loc = self
                            .visible(frame_idx)
                            .get(name)
                            .cloned()
                            .ok_or_else(|| match missing(self.vm(), frame_idx, name) {
                                why if why == UNSET => format!("'{name}' is {why}"),
                                _ => format!("unknown local variable '{name}'"),
                            })?;
                        let Location::Local(index, slot) = loc else {
                            return Err("variable is not a local".into());
                        };
                        let locals = self.locals(index);
                        let reg_idx = locals.get(&slot).ok_or("stale local")?.reg as usize;
                        let reg_val = self
                            .vm()
                            .registers(index)
                            .and_then(|r| r.get(reg_idx))
                            .cloned()
                            .ok_or("missing register")?;
                        let before = self.fetch(&loc);
                        let parsed = fitting(self.vm(), before.as_ref(), parsed)?;
                        if let V::Cell(handle) = reg_val {
                            self.target
                                .vm
                                .heap_mut()
                                .set_cell(handle, parsed.clone())
                                .map_err(|e| format!("failed to update variable: {e}"))?;
                        } else {
                            self.target
                                .vm
                                .set_frame_register(index, reg_idx, parsed.clone())
                                .map_err(|e| format!("failed to update register: {e}"))?;
                        }
                        self.forked = true;
                        self.describe(name, parsed.into())
                    }
                    Scope::Globals(file) => {
                        let frame_idx = self.vm().frames().len().saturating_sub(1);
                        let parsed = self.given(raw_value, frame_idx)?;
                        // What ran up to here cannot run again once this changed.
                        self.follow();
                        let loc = self
                            .globals(file)
                            .get(name)
                            .cloned()
                            .ok_or_else(|| format!("unknown global variable '{name}'"))?;
                        let Location::Global(id) = loc else {
                            return Err("variable is not a global".into());
                        };
                        let parsed = self
                            .vm()
                            .debug_fit(id, parsed)
                            .map_err(|why| crate::describe_reason(&why))?;
                        self.target
                            .vm
                            .set_global(id, parsed.clone())
                            .map_err(|e| format!("failed to update global: {e}"))?;
                        self.forked = true;
                        self.describe(name, parsed.into())
                    }
                    Scope::Children(watch::Answer { of: Some(_), .. }) => {
                        Err("this value belongs to a watch, not to the script".into())
                    }
                    Scope::Children(watch::Answer { value: target, .. }) => {
                        let parsed = self.given(raw_value, self.vm().frames().len().saturating_sub(1))?;
                        if self.stops.is_worked_out(self.vm(), &target, name) {
                            return Err(format!("'{name}' is worked out each time somebody reads it, so it can't be set"));
                        }
                        self.follow();
                        let sealed = matches!(target, V::Tuple(_))
                            || matches!(target, V::Object(h) if self.vm().heap().object(h).is_ok_and(|f| f.shape().is_some()));
                        if sealed {
                            return Err("a value of this type does not change, set the variable that has it".into());
                        }
                        let place = Location::Field(target.clone(), name.to_owned());
                        self.fetch(&place).ok_or_else(|| format!("unknown field '{name}'"))?;
                        let key = match target {
                            V::List(_) => V::Int(name.parse().map_err(|_| "not an index")?),
                            _ => V::Text(name.into()),
                        };
                        let put = self.target.vm.debug_put(target, key, parsed);
                        put.map_err(|why| crate::describe_reason(&why))?;
                        self.forked = true;
                        let now = self.fetch(&place).ok_or("stale reference")?;
                        self.describe(name, now.into())
                    }
                }
            }
            "dataBreakpointInfo" => {
                if self.data.len() >= 1024 {
                    return Err("data reference limit".into());
                }
                let loc = self.location(a)?;
                let id = format!("watch-{}", self.id());
                self.data.insert(id.clone(), loc);
                Ok(
                    json!({"dataId":id,"description":a["name"],"accessTypes":["write"],"canPersist":false}),
                )
            }
            "setDataBreakpoints" => {
                let reqs = a["breakpoints"].as_array().ok_or("breakpoints")?;
                if reqs.len() > 64 {
                    return Err("watchpoint limit".into());
                }
                let mut watches = vec![];
                let mut reported = vec![];
                for r in reqs {
                    let id = self.id();
                    if let Some(target) =
                        r["dataId"].as_str().and_then(|s| self.data.get(s)).cloned()
                        && r["accessType"].as_str().is_none_or(|s| s == "write")
                        && let Some(previous) = self.fetch(&target)
                    {
                        watches.push(Watch {
                            target,
                            previous: Some(previous),
                            id,
                        });
                        reported.push(json!({"id":id,"verified":true}));
                    } else {
                        reported.push(json!({"id":id,"verified":false}))
                    }
                }
                self.stops.watches = watches;
                Ok(json!({"breakpoints":reported}))
            }
            _ => Err(format!("unsupported request {cmd}")),
        }
    }
}
