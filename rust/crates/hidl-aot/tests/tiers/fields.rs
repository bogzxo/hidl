//! What goes into a field gets the type of the field, also where the program doesn't know whose field it is: `me.data.z = 1080`,
//! `scene.Door.lock.codes = [1, 2]`. On every machine the value that comes out again is the same.
use super::apart::machines;
use super::exits::Development;
use super::*;
use hidl_runtime::vm::{Limits, closed::close};
use hidl_runtime::{Handle, Object, Root};

const SOURCE: &str = include_str!("../fixtures/fields.hor");

/// An entity with a component of the scripts, a behaviour, a light and an object of a class.
struct Entity {
    vm: Vm,
    one: Handle<Object>,
    reader: Handle<Object>,
    _held: Vec<Root<Object>>,
}

impl Entity {
    /// `component` is the function that makes the one in `data`.
    fn new(program: &Program, mut vm: Vm, component: &str) -> Self {
        let mut held = vec![];
        let mut hold = |vm: &mut Vm, object| held.push(vm.heap_mut().root(object).unwrap());
        let [one, light, world] = [(); 3].map(|()| {
            let object = vm.heap_mut().alloc_object().unwrap();
            hold(&mut vm, object);
            object
        });
        vm.heap_mut().set_field(light, "intensity", Value::F32(1.0)).unwrap();
        close(vm.heap_mut(), light, "Light2D").unwrap();

        // As a host does it: the struct can't be changed, and a copy of it lives in the game.
        let made = made_by(&mut vm, component);
        hold(&mut vm, made);
        let fields: Vec<_> = vm.heap().object(made).unwrap().iter().map(|(name, value)| (name.to_string(), value.clone())).collect();
        let data = vm.heap_mut().alloc_object().unwrap();
        hold(&mut vm, data);
        for (name, value) in fields {
            vm.heap_mut().set_field(data, &name, value).unwrap();
        }
        vm.close_component(data, made).unwrap();

        vm.heap_mut().set_field(world, "me", Value::Object(one)).unwrap();
        // An image doesn't say what a behaviour is, so this calls its constructor: a parameter left to its default, and the world.
        let constructor = program.gameplay().behaviours[0].constructor;
        let Ok(Value::Object(reader)) = vm.call(constructor, &[Value::Null, Value::Bool(false), Value::Object(world)]) else {
            panic!("{:?}", vm.fault())
        };
        hold(&mut vm, reader);
        let plain = made_by(&mut vm, "make_plain");
        let parts = [("data", data), ("light", light), ("reader", reader), ("plain", plain)];
        for (name, part) in parts {
            vm.heap_mut().set_field(one, name, Value::Object(part)).unwrap();
        }
        vm.heap_mut().set_field(one, "position", Value::Vec2([0.0, 0.0])).unwrap();
        close(vm.heap_mut(), one, "me").unwrap();
        Self { vm, one, reader, _held: held }
    }

    /// Calls a method of the behaviour, or a function with the entity in front.
    fn call(&mut self, name: &str, args: &[Arg]) -> String {
        let mut args = pass(&mut self.vm, args);
        let method = self.vm.heap().object(self.reader).unwrap().get(name).cloned();
        let result = match method {
            Some(Value::Closure(method)) => self.vm.call_closure(method, &args),
            _ => {
                let id = self.vm.program().lookup(PATH, name).unwrap_or_else(|| panic!("there is no {name}"));
                args.insert(0, Value::Object(self.one));
                self.vm.call(id, &args)
            }
        };
        match (self.vm.fault(), result) {
            (Some(fault), _) => format!("{}", fault.reason),
            (None, Ok(value)) => show(&self.vm, &value),
            (None, Err(trap)) => format!("{trap:?}"),
        }
    }
}

fn made_by(vm: &mut Vm, function: &str) -> Handle<Object> {
    let id = vm.program().lookup(PATH, function).unwrap();
    match vm.call(id, &[]) {
        Ok(Value::Object(made)) => made,
        other => panic!("{function} gives {other:?}, {:?}", vm.fault()),
    }
}

/// What `name` gives on every machine, each time with a new entity.
fn runs(all: &[Development], component: &str, name: &str, args: &[Arg]) -> String {
    let mut told = vec![];
    for one in all {
        for (at, vm) in one.vms(Limits::default()).into_iter().enumerate() {
            told.push((format!("{:?} {at}", one.profile), Entity::new(&one.program, vm, component).call(name, args)));
        }
    }
    let first = told[0].1.clone();
    for (which, other) in told {
        assert_eq!(other, first, "{name} {which}");
    }
    first
}

fn agree(component: &str, cases: &[(&str, &[Arg], Value)]) {
    let all = machines(SOURCE);
    let mut wrong = vec![];
    for (name, args, expected) in cases {
        let expected = match expected {
            Value::Text(message) => message.to_string(),
            value => show(&Vm::load(program("")).unwrap(), value),
        };
        let seen = runs(&all, component, name, args);
        if seen != expected {
            wrong.push(format!("{name}{args:?} gives {seen} and not {expected}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
const fn short(x: f32) -> Value {
    Value::F32(x)
}
fn says(x: &str) -> Value {
    Value::Text(x.into())
}
fn both(items: [f32; 2]) -> Value {
    says(&format!("{:?}", items.map(|x| format!("f32 {:08x}", x.to_bits()))))
}
fn word(x: &str) -> Arg {
    V(Value::Text(x.into()))
}

#[test]
fn a_component_keeps_its_types() {
    agree("make_data", &[
        ("literal", &[], short(1080.0)),
        ("fraction", &[], short(1080.5)),
        ("from_whole", &[], short(3.0)),
        ("from_wide", &[], short(0.5)),
        ("from_choice", &[V(Value::Bool(true))], short(7.0)),
        ("from_choice", &[V(Value::Bool(false))], short(7.5)),
        ("from_anything", &[int(4)], short(4.0)),
        ("from_anything", &[f64(4.5)], short(4.5)),
        ("added", &[], short(11.0)),
        ("added_anything", &[int(1)], short(3.0)),
        ("added_anything", &[f64(0.5)], short(2.5)),
        ("wide", &[], Value::F64(6.0)),
        ("count", &[], Value::Int(6)),
        ("maybe_literal", &[], short(5.0)),
        ("maybe_nothing", &[], Value::Null),
        ("list_literal", &[], short(7.0)),
        ("rows_literal", &[], short(2.0)),
        ("map_literal", &[], short(3.0)),
        ("vector", &[], Value::Vec2([1.0, 2.0])),
        ("pair_literal", &[], short(2.0)),
        ("point_literal", &[], short(2.0)),
        ("spot_literal", &[], short(2.0)),
        ("spots_literal", &[], short(2.0)),
    ]);
}

#[test]
fn a_component_is_changed_from_outside() {
    agree("make_data", &[
        ("number", &[], short(5.0)),
        ("number_added", &[], short(6.0)),
        ("number_anything", &[int(4)], short(4.0)),
        ("items", &[], both([1.0, 2.0])),
        ("two", &[], both([1.0, 2.0])),
        ("names", &[], short(1.0)),
        ("spot", &[], short(2.0)),
        ("spots", &[], short(2.0)),
        ("chosen", &[V(Value::Bool(false))], both([2.0, 3.0])),
    ]);
}

/// Two components have fields of the same names, and each keeps its own types.
#[test]
fn the_object_says_which_types_its_fields_have() {
    let ints = says(&format!("{:?}", ["Int(1)", "Int(2)"]));
    agree("make_whole", &[
        ("number", &[], Value::Int(5)),
        ("number_added", &[], Value::Int(6)),
        ("items", &[], ints.clone()),
        ("two", &[], ints),
    ]);
}

#[test]
fn a_behaviour_and_a_class_are_changed_from_outside() {
    agree("make_data", &[
        ("of_reader", &[], short(6.0)),
        ("reader_anything", &[int(4)], short(4.0)),
        ("reader_anything", &[f64(4.5)], short(4.5)),
        ("reader_parameter", &[], short(6.0)),
        ("reader_maybe", &[], short(5.0)),
        ("reader_items", &[], both([1.0, 2.0])),
        ("reader_names", &[], short(1.0)),
        ("reader_vector", &[], Value::Vec2([1.0, 2.0])),
        ("reader_spot", &[], short(2.0)),
        ("of_plain", &[], short(5.0)),
        ("plain_maybe", &[], short(5.0)),
        ("plain_items", &[], both([1.0, 2.0])),
        ("plain_vector", &[], Value::Vec2([1.0, 2.0])),
    ]);
}

/// The name of a case alone is the case, also where only the running game knows what has the field.
#[test]
fn a_field_is_compared_with_a_case() {
    let is = |yes| Value::Bool(yes);
    let outside = [
        ("kind_is", &[][..], is(true)),
        ("kind_is_turned", &[], is(true)),
        ("kind_is_not", &[], is(false)),
        ("kind_is_other", &[], is(false)),
        ("kind_and", &[], is(true)),
        ("kind_in", &[], is(true)),
        ("kind_not_in", &[], is(false)),
        ("kind_passed", &[], is(false)),
    ];
    agree("make_data", &outside);
    // The same field of another object holds a word, as those of the engine do.
    agree("make_whole", &outside);
    agree("make_data", &[
        ("kind_here", &[], is(true)),
        ("kind_changed", &[], is(true)),
        ("kind_inside", &[], is(true)),
        ("kind_changed_outside", &[], is(true)),
        ("kind_of_method", &[], is(true)),
        ("kind_known", &[], is(true)),
    ]);
}

#[test]
fn what_the_engine_made_keeps_its_types() {
    agree("make_data", &[
        ("engine_number", &[], short(5.0)),
        ("engine_whole", &[], short(3.0)),
        ("engine_wide", &[], short(0.5)),
        ("engine_added", &[], short(2.0)),
        ("engine_vector", &[], Value::Vec2([1.0, 2.0])),
        ("engine_outside", &[], short(5.0)),
        ("engine_vector_outside", &[], Value::Vec2([1.0, 2.0])),
    ]);
}

/// It fails where the value is stored, and not in whatever reads it next. Where the program knows the component, the check of the
/// type is in the line itself. Otherwise the field is looked up while the game runs, and the message names it.
#[test]
fn what_does_not_fit_is_refused_where_it_is_stored() {
    let all = machines(SOURCE);
    let refused = |name: &str, args: &[Arg], field: &str, declared: &str| {
        let seen = runs(&all, "make_data", name, args);
        let is_known = !name.starts_with("number_") && seen.contains(&format!("expected {declared}"));
        assert!((is_known || seen.contains(&format!("'{field}' of Data"))) && seen.contains(declared), "{name} says: {seen}");
    };
    refused("from_anything", &[word("a")], "z", "f32");
    refused("from_anything", &[V(Value::Null)], "z", "f32");
    refused("count_anything", &[f64(1.5)], "count", "int");
    refused("word_anything", &[int(1)], "word", "text");
    refused("vector_anything", &[int(1)], "at", "vec2");
    refused("list_anything", &[List(vec![Value::Int(1)])], "points", "list<f32>");
    refused("number_anything", &[word("a")], "z", "f32");
}
