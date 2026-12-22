//! Use the exact same bounded controller comparison as the standalone host.
#[path = "../../fighter2d-v1/test/session.rs"]
mod session;
use hidl_compiler::Module;
use horizon_core::{Color, Vec2};
use horizon_graphics::Canvas;
use horizon_hidl_v1::{Button, Frame, HidlSystem, InputRecorder, Sample};
use horizon_input::{ButtonState, GamepadInput as Pad, GamepadSnapshot, InputEvent, InputState};
use horizon_scene::{Component, Context, World};
use serde_json::Value;
use session::{Result, Session};
use std::{cell::RefCell, rc::Rc};

struct Training(Session);
struct Current(Value);
struct Output(Result<Vec<String>>);
const BUTTONS: [(&str, Pad); 4] = [
    ("left", Pad::DPadLeft),
    ("right", Pad::DPadRight),
    ("guard", Pad::RightBumper),
    ("strike", Pad::X),
];
impl Training {
    fn run(&mut self, ctx: &mut Context<'_>) -> Result<Vec<String>> {
        let view = ctx.resources.remove::<Current>().ok_or("missing tick")?.0;
        let buttons = self.0.tick(&view)?;
        let facing_left = view["dx"].as_f64().ok_or("missing dx")? < 0.;
        let mut pad = GamepadSnapshot::default();
        for button in &buttons {
            pad.hold(match button.as_str() {
                "towards" if facing_left => Pad::DPadLeft,
                "towards" => Pad::DPadRight,
                "block" => Pad::RightBumper,
                "crouch" => Pad::DPadDown,
                "none" => continue,
                name => Pad::parse(name).ok_or("unknown button")?,
            });
        }
        ctx.resources
            .get_or_default::<InputState>()
            .push(InputEvent::GamepadState { id: 1, state: pad });
        Ok(buttons)
    }
}
impl Component for Training {
    fn fixed_update(&mut self, ctx: &mut Context<'_>, _: f32) {
        let response = self.run(ctx);
        ctx.resources.insert(Output(response));
    }
}
#[derive(Clone, Default)]
struct Record(Rc<RefCell<Vec<(u64, String, ButtonState)>>>);
impl InputRecorder for Record {
    fn sample(&mut self, input: Sample<'_>) -> ButtonState {
        self.0
            .borrow_mut()
            .push((input.tick, input.action.into(), input.value));
        input.value
    }
}
fn main() -> Result<()> {
    let mut world = World::new();
    let dummy = world.spawn("Turtle");
    world.add(dummy, Training(Session::new()?)).unwrap();
    let hud = world.spawn_child(dummy, "indicators").unwrap();
    let log = Record::default();
    let mut component = HidlSystem::new(
        &[Module {
            path: "buttons.hor",
            source: include_str!("buttons.hor"),
        }],
        "buttons.hor",
        log.clone(),
    )?;
    for (name, key) in BUTTONS {
        component.bind(name, Button::Pad(key))?;
    }
    world.add(hud, component).unwrap();
    world.set_world_position(hud, Vec2::new(64., 8.));
    world
        .resources
        .get_or_default::<InputState>()
        .push(InputEvent::GamepadConnected {
            id: 1,
            name: "training".into(),
        });
    let mut frame = Frame::default();
    let mut x = 64.;
    session::compare(|view| {
        world.resources.insert(Current(view.clone()));
        world.fixed_update(1. / 60.);
        let buttons = world
            .resources
            .remove::<Output>()
            .ok_or("no gameplay output")?
            .0?;
        let host = world.get::<HidlSystem>(hud).unwrap();
        if let Some(e) = host.fault() {
            return Err(format!("{e} {:?}", host.vm().fault()).into());
        }
        let tick = host.ticks();
        assert_eq!(tick, view["tick"].as_u64().unwrap());
        frame.clear();
        world.draw(&mut frame);
        let pad = world
            .resources
            .get::<InputState>()
            .unwrap()
            .gamepads
            .first()
            .ok_or("missing pad")?;
        x += i32::from(pad.is_down(Pad::DPadRight)) as f32
            - i32::from(pad.is_down(Pad::DPadLeft)) as f32;
        assert_eq!(world.world_position(hud), Some(Vec2::new(x, 8.)));
        assert_eq!(frame.list.len(), 4);
        let mut canvas = Canvas::new();
        frame.replay(&mut canvas);
        let rects = canvas.quad_geometry().map(|(_, r)| r).collect::<Vec<_>>();
        assert_eq!(rects.len(), 4);
        for (i, (name, key)) in BUTTONS.iter().enumerate() {
            let (id, paint) = &frame.commands[i];
            assert_eq!(*id, hud);
            assert_eq!(paint.name, *name);
            assert_eq!(
                paint.rect,
                horizon_core::Rect::new(x + i as f32 * 20., 8., 16., 12.)
            );
            assert_eq!(paint.rect, rects[i]);
            let hex = if pad.is_down(*key) {
                "#F7C441"
            } else {
                "#273545"
            };
            assert_eq!(paint.color, Color::from_hex(hex).unwrap());
        }
        println!(
            "scene {} x={} quads={} held={}",
            tick,
            x,
            rects.len(),
            pad.held_mask()
        );
        world.resources.get_mut::<InputState>().unwrap().end_frame();
        Ok(buttons)
    })?;
    assert_eq!(log.0.borrow().len(), 480);
    world.get_mut::<Training>(dummy).unwrap().0.finish()
}
