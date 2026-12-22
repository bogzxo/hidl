use hidl_compiler::Module;
use horizon_core::{Color, Rect, Vec2};
use horizon_graphics::Canvas;
use horizon_hidl_v1::{Button, Frame, HidlSystem, InputRecorder, Sample};
use horizon_input::{ButtonState, GamepadInput, GamepadSnapshot, InputEvent, InputState, Key};
use horizon_scene::World;
use std::{cell::RefCell, rc::Rc};

const SRC: &str = r##"
var count=0;
func tick(frame:dynamic) {
    if (frame.input.jump.pressed) count+=1;
    let movement=frame.input.right.down ? vec(4,0) : vec(0,0);
    return new {
        position:frame.position + movement,
        layout:new {
            direction:"horizontal",spacing:3,
            children:[
                new {name:"base",size:vec(20,10),color:"#FF0000"},
                new {name:"value",size:vec(3+count,10),color:"#00FF00"}
            ]
        }
    };
}
"##;
#[derive(Clone, Default)]
struct Journal(Rc<RefCell<Vec<(u64, String, ButtonState)>>>);
impl InputRecorder for Journal {
    fn sample(&mut self, s: Sample<'_>) -> ButtonState {
        self.0.borrow_mut().push((s.tick, s.action.into(), s.value));
        s.value
    }
}
fn system(source: &str, log: Journal) -> HidlSystem {
    HidlSystem::new(
        &[Module {
            path: "example.hor",
            source,
        }],
        "example.hor",
        log,
    )
    .unwrap()
}
#[test]
fn fixed_ticks_read_edges_once_move_child_and_emit_real_quads() {
    let mut world = World::new();
    let root = world.spawn("root");
    world.set_world_position(root, Vec2::new(15., 4.));
    let child = world.spawn_child(root, "track").unwrap();
    let log = Journal::default();
    let mut host = system(SRC, log.clone());
    host.bind("right", Button::Key(Key::D)).unwrap();
    host.bind("jump", Button::Pad(GamepadInput::A)).unwrap();
    world.add(child, host).unwrap();
    let input = world.resources.get_or_default::<InputState>();
    input.push(InputEvent::key(Key::D, true));
    input.push(InputEvent::GamepadConnected {
        id: 42,
        name: "virtual".into(),
    });
    input.push(InputEvent::GamepadState {
        id: 42,
        state: GamepadSnapshot::holding(&[GamepadInput::A]),
    });
    for _ in 0..2 {
        world.fixed_update(1. / 60.);
        let host = world.get::<HidlSystem>(child).unwrap();
        assert!(
            host.fault().is_none(),
            "{:?} {:?}",
            host.fault(),
            host.vm().fault()
        );
        world.resources.get_mut::<InputState>().unwrap().end_frame();
    }
    let input = world.resources.get_mut::<InputState>().unwrap();
    input.push(InputEvent::key(Key::D, false));
    input.push(InputEvent::GamepadState {
        id: 42,
        state: GamepadSnapshot::default(),
    });
    world.fixed_update(1. / 60.);
    let log = log.0.borrow();
    assert_eq!(log.len(), 6);
    assert_eq!(log[0].1, "jump");
    assert!(log[0].2.pressed && !log[2].2.pressed && log[4].2.released);
    assert!(log[1].2.pressed && log[3].2.down && log[5].2.released);
    assert_eq!(world.world_position(child), Some(Vec2::new(23., 4.)));
    assert_eq!(world.get::<HidlSystem>(child).unwrap().ticks(), 3);
    let mut frame = Frame::default();
    world.draw(&mut frame);
    assert_eq!(frame.list.len(), 2);
    assert_eq!(frame.commands[0].0, child);
    assert_eq!(frame.commands[0].1.color, Color::RED);
    assert_eq!(frame.commands[1].1.name, "value");
    let mut canvas = Canvas::new();
    frame.replay(&mut canvas);
    let quads = canvas
        .quad_geometry()
        .map(|(_, rect)| rect)
        .collect::<Vec<_>>();
    assert_eq!(
        quads,
        [Rect::new(23., 4., 20., 10.), Rect::new(46., 4., 4., 10.)]
    );
    assert!(world.destroy(child));
    let replacement = world.spawn("other");
    assert_ne!(child, replacement);
    assert!(world.get::<HidlSystem>(child).is_none());
    frame.clear();
    world.draw(&mut frame);
    assert!(frame.list.is_empty());
}
#[test]
fn failed_tick_publishes_no_partial_entity_changes() {
    let mut world = World::new();
    let id = world.spawn("test");
    let source = r#"func tick(frame:dynamic)=>new {position:vec(44,55),layout:new {direction:"horizontal",spacing:4,children:[new {name:"bad",size:vec(10,10),color:"?"}]}};"#;
    world.add(id, system(source, Journal::default())).unwrap();
    for _ in 0..2 {
        world.fixed_update(1. / 60.);
    }
    assert_eq!(world.world_position(id), Some(Vec2::ZERO));
    let host = world.get::<HidlSystem>(id).unwrap();
    assert_eq!(host.ticks(), 0);
    assert!(host.fault().is_some());
    let mut out = Frame::default();
    world.draw(&mut out);
    assert!(out.commands.is_empty());
}
