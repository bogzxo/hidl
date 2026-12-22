use hidl_runtime::{
    Heap, Trap, Value,
    bindings::{Bindings, Bound, Error, HostType, Kind},
};
use std::sync::atomic::{AtomicUsize, Ordering};

static CALLED: AtomicUsize = AtomicUsize::new(0);

#[hidl::export(effect)]
fn read_setting(index: i64, name: String) -> bool {
    CALLED.fetch_add(1, Ordering::Relaxed);
    index == 3 && name == "test"
}
#[hidl::export(engine)]
struct Label;

#[hidl::export(engine)]
struct TextBox;
#[hidl::contract]
struct Panel {
    title: Label,
    filter: TextBox,
}

#[hidl::export(engine)]
fn pass_through(component: Bound<Label>) -> Bound<Label> {
    component
}

#[test]
fn routes_are_explicit_and_mistakes_do_not_run_the_host() {
    let mut host = Bindings::default();
    let heap = Heap::with_limit(4096).unwrap();
    let args = [Value::Int(3), Value::Text("test".into())];
    assert_eq!(
        host.invoke(&heap, Kind::Effect, "read_setting", &args),
        Err(Error::Denied)
    );
    host.install(read_setting::EXPORT).unwrap();
    assert_eq!(host.install(read_setting::EXPORT), Err(Error::Duplicate));
    let f = host.lookup("read_setting").unwrap();
    assert_eq!(f.kind(), Kind::Effect);
    assert_eq!(f.name(), "read_setting");
    assert_eq!(f.params(), &[("index", "int"), ("name", "text")]);
    assert_eq!(f.result(), "bool");
    assert_eq!(
        host.invoke(&heap, Kind::Engine, "read_setting", &args),
        Err(Error::Denied)
    );
    assert_eq!(
        host.invoke(&heap, Kind::Effect, "read_setting", &args[..1]),
        Err(Error::Arity {
            expected: 2,
            actual: 1
        })
    );
    assert_eq!(
        host.invoke(
            &heap,
            Kind::Effect,
            "read_setting",
            &[Value::Int(3), Value::Null]
        ),
        Err(Error::Argument(1))
    );
    assert_eq!(CALLED.load(Ordering::Relaxed), 0);
    assert_eq!(
        host.invoke(&heap, Kind::Effect, "read_setting", &args),
        Ok(Value::Bool(true))
    );
    assert_eq!(CALLED.load(Ordering::Relaxed), 1);
}

#[test]
fn contract_keeps_roots_and_checks_kind_world_and_generation() {
    let mut host = Bindings::default();
    let mut heap = Heap::with_limit(4096).unwrap();
    let other = Heap::with_limit(4096).unwrap();
    heap.set_gc_interval(1.try_into().unwrap());
    let title = heap.alloc_object().unwrap();
    let filter = heap.alloc_object().unwrap();
    assert_eq!(Label::KIND, Kind::Engine);
    assert_eq!(
        Panel::EXPECTS,
        &[("title", "label"), ("filter", "text_box")]
    );
    assert!(matches!(
        Panel::resolve(&host, &heap),
        Err(Error::Missing("title"))
    ));
    host.bind::<Label>(&mut heap, "title", title).unwrap();
    assert_eq!(
        host.bind::<Label>(&mut heap, "title", title),
        Err(Error::Duplicate)
    );
    assert_eq!(
        host.bind::<TextBox>(&mut heap, "filter", title),
        Err(Error::WrongKind)
    );
    host.bind::<Label>(&mut heap, "filter", filter).unwrap();
    assert!(matches!(
        Panel::resolve(&host, &heap),
        Err(Error::WrongKind)
    ));
    assert!(host.unbind("filter"));
    host.bind::<TextBox>(&mut heap, "filter", filter).unwrap();
    let panel = Panel::resolve(&host, &heap).unwrap();
    assert_eq!(panel.filter.handle(), filter);
    assert!(matches!(
        panel.title.fields(&other),
        Err(Error::Heap(Trap::StaleHandle))
    ));
    assert_eq!(heap.finish_tick().unwrap().unwrap().survivors, 2);
    host.install(pass_through::EXPORT).unwrap();
    assert_eq!(
        host.invoke(&heap, Kind::Engine, "pass_through", &[Value::Object(title)]),
        Ok(Value::Object(title))
    );
    assert_eq!(
        host.invoke(
            &heap,
            Kind::Engine,
            "pass_through",
            &[Value::Object(filter)]
        ),
        Err(Error::WrongKind)
    );
    assert!(host.unbind("title"));
    heap.alloc_list().unwrap();
    heap.finish_tick().unwrap();
    let replacement = heap.alloc_object().unwrap();
    assert_ne!(replacement, title);
    assert!(matches!(
        panel.title.fields(&heap),
        Err(Error::Heap(Trap::StaleHandle))
    ));
    assert_eq!(
        host.invoke(&heap, Kind::Engine, "pass_through", &[Value::Object(title)]),
        Err(Error::Heap(Trap::StaleHandle))
    );
    assert_eq!(
        host.invoke(
            &heap,
            Kind::Engine,
            "pass_through",
            &[Value::Object(replacement)]
        ),
        Err(Error::WrongKind)
    );
}

#[hidl::export(effect)]
fn ping() {}
#[hidl::export(engine)]
fn identity(input: Value) -> Value {
    input
}
#[test]
fn unit_and_dynamic_calls_reject_private_or_invalid_values() {
    let mut heap = Heap::with_limit(4096).unwrap();
    let mut host = Bindings::default();
    host.install(ping::EXPORT).unwrap();
    host.install(identity::EXPORT).unwrap();
    assert_eq!(
        host.invoke(&heap, Kind::Effect, "ping", &[]),
        Ok(Value::Null)
    );
    let cell = heap.alloc_cell(Value::Int(4)).unwrap();
    assert_eq!(
        host.invoke(&heap, Kind::Engine, "identity", &[Value::Cell(cell)]),
        Err(Error::Argument(0))
    );
    let obj = Value::Object(heap.alloc_object().unwrap());
    heap.release(&obj).unwrap();
    assert_eq!(
        host.invoke(&heap, Kind::Engine, "identity", &[obj]),
        Err(Error::Heap(Trap::StaleHandle))
    );
}
