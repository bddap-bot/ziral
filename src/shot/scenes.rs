//! Deterministic scenes and their scripted actions.

use super::*;
use sim::{Atom, AtomKind, Bond};
use ziral_sim::sim::Direction;

pub const REGRAB_STEP: Vec2 = Vec2::new(-18.0, -6.0);

pub(super) const WARM: u32 = 24;

#[derive(Clone, Copy)]
pub enum Act {
    Window(WindowAct),
    Press(Hex),
    PressPoint(Vec2),
    Drag(Hex),
    DragPoint(Vec2),
    Release(Hex),
    Lift(Machine),
    Paste(&'static str),
    BeginPin(Item, Vec2),
    MoveCard(usize, Vec2),
    WheelCard(usize, f32),
    FocusCard(usize),
}

#[derive(Clone, Copy)]
pub enum WindowAct {
    Down(KeyCode),
    Up(KeyCode),
    CursorOnCard(usize, Vec2),
    PressInventory(Item),
    EndCard,
    Nudge(Vec2),
    Mouse(MouseButton, ButtonState),
    PanBoard(Vec2),
    ZoomBoard(f32),
}

impl Act {
    pub(crate) fn perform(
        self,
        world: &mut Game,
        viewport: &Viewport,
        gestures: &mut Gestures,
    ) -> Option<WindowAct> {
        let input = match self {
            Act::Press(cell) => {
                return Act::PressPoint(px(cell)).perform(world, viewport, gestures);
            }
            Act::Drag(cell) => {
                return Act::DragPoint(px(cell)).perform(world, viewport, gestures);
            }
            Act::PressPoint(point) => {
                world.set_pointer(Some(point));
                Some(gestures.press(world, point, point))
            }
            Act::DragPoint(point) => {
                world.set_pointer(Some(point));
                gestures.drag(point)
            }
            Act::Release(cell) => {
                world.set_pointer(Some(px(cell)));
                Some(gestures.release(world.pointer()))
            }
            Act::Lift(item) => Some(session::Input::Inventory(item.into())),
            Act::Paste(text) => {
                world.edit().paste_text(text);
                None
            }
            Act::BeginPin(item, pointer) => Some(session::Input::Pin(
                item,
                viewport.world(pointer),
                MouseButton::Right,
            )),
            Act::MoveCard(index, delta) => {
                if let Some(card) = world.pinned().get(index) {
                    let cursor = viewport.screen(card.anchor);
                    gestures
                        .card(card.id, cursor, viewport, MouseButton::Left)
                        .apply(world);
                    if let Some(input) = gestures.move_card(world, cursor + delta, viewport) {
                        input.apply(world);
                    }
                    session::Input::EndCard(false).apply(world);
                }
                None
            }
            Act::WheelCard(index, notches) => world.pinned().get(index).and_then(|card| {
                Gestures::resize_card(world, viewport.screen(card.anchor), notches, viewport)
            }),
            Act::FocusCard(index) => {
                world.focus_card(index);
                None
            }
            Act::Window(act) => return Some(act),
        };
        if let Some(input) = input {
            input.apply(world);
        }
        None
    }
}

fn tap(frame: u32, key: KeyCode) -> [(u32, Act); 2] {
    [
        (frame, Act::Window(WindowAct::Down(key))),
        (frame + 1, Act::Window(WindowAct::Up(key))),
    ]
}

fn carry(f0: u32, path: &[(i32, i32)], turn: Option<usize>) -> Vec<(u32, Act)> {
    let cell = |k: usize| Hex::new(path[k].0, path[k].1);
    let mut acts = vec![(f0, Act::Press(cell(0)))];
    for k in 1..path.len() {
        acts.push((f0 + 6 * k as u32, Act::Drag(cell(k))));
    }
    let last = f0 + 6 * (path.len() as u32 - 1);
    if let Some(k) = turn {
        acts.extend(tap(f0 + 6 * k as u32 + 3, KeyCode::KeyD));
    }
    acts.push((last + 6, Act::Release(cell(path.len() - 1))));
    acts
}

pub const SCENES: [&str; 63] = [
    "portal-copy-109",
    "portal",
    "source-upgrade",
    "micro",
    "tab-held",
    "tab-released",
    "texture-micro",
    "texture-wide",
    "wide",
    "board",
    "bonders",
    "focus",
    "write",
    "hand",
    "start",
    "craft",
    "copy",
    "clipboard-103",
    "walk",
    "ghost",
    "hold",
    "select",
    "output",
    "bonding",
    "amber-chain-97",
    "chorus",
    "rotation",
    "delete",
    "overlap",
    "refuse",
    "pivot",
    "twohands",
    "heldeat",
    "heldout",
    "caught",
    "grabnothing",
    "dropfirst",
    "grabfirst",
    "base",
    "converters",
    "resonator",
    "resonator-sheet",
    "fuse-feed",
    "converter-sheet",
    "reification",
    "rig",
    "particles",
    "sound",
    "cards",
    "card-wheel",
    "card-regrab",
    "inventory-drags",
    "instruction-sites",
    "instruction-sites-manual",
    "token-recipes",
    "machine-drag-88",
    "atom-machine-pick-92",
    "atom-card-94",
    "machine-turn-89",
    "pinned-world-93",
    "arm-local-move-81",
    "arm-lengths-102",
    "exponential-pips-83",
];

fn typed(keys: &[(KeyCode, bool)]) -> Vec<(u32, Act)> {
    let mut script = Vec::new();
    let mut frame = 2;
    for (key, shift) in keys {
        if *shift {
            script.push((frame, Act::Window(WindowAct::Down(KeyCode::ShiftLeft))));
            frame += 1;
        }
        script.extend(tap(frame, *key));
        frame += 2;
        if *shift {
            script.push((frame, Act::Window(WindowAct::Up(KeyCode::ShiftLeft))));
            frame += 1;
        }
    }
    script
}

pub(crate) const SHOT_PX: UVec2 = UVec2::new(1280, 720);

#[derive(Clone, Copy)]
pub enum Frame {
    Micro,
    Wide,
}

fn second_bond(extra: &[Hex]) -> (Sim, Vec<usize>) {
    let glyph = Glyph::new(GlyphKind::SecondBond, Hex::new(1, -1), Direction::East);
    let mut sim = Sim::empty();
    sim.glyphs.push(Some(glyph));
    let ids: Vec<usize> = extra
        .iter()
        .copied()
        .chain(glyph.slots())
        .map(|pos| {
            sim.spawn(Atom {
                kind: AtomKind::Base,
                pos,
            })
        })
        .collect();
    let bonded: Vec<usize> = glyph
        .slots()
        .skip(1)
        .map(|at| sim.atom_at(at).unwrap())
        .collect();
    sim.bonds.push(Bond {
        a: bonded[0],
        b: bonded[1],
        kind: BondKind::Single,
    });
    (sim, ids)
}

fn phased(copies: &[(Hex, u64)]) -> Sim {
    let mut world = Sim::empty();
    for (at, ticks) in copies {
        let mut one = sim::fixture(Machine::Glyph(GlyphKind::Bonder)).sim;
        for _ in 0..*ticks {
            one.step();
        }
        world.place(&one, *at);
    }
    world
}

pub fn scene(name: &str, ticks: u64) -> (World, Frame, Vec<(u32, Act)>, u32) {
    use KeyCode::*;
    let mut world = World::new(sim::preloaded());
    world.set_running(false);
    world.set_pointer(Some(px(Hex::new(3, -3))));
    let mut keys = Vec::new();
    let mut script = Vec::new();
    let mut frame = Frame::Micro;
    assert!(
        name.contains(':') || SCENES.contains(&name),
        "unknown scene {name}"
    );
    match name {
        "portal-copy-109" => {
            world.sim = Sim::empty();
            let mut portal = sim::Portal::new(Hex::new(-3, 0));
            portal.sim = "B0,2 A1,2 0,2-1,2\narm 1 0,0 0 FwR 1"
                .parse::<Fragment>()
                .unwrap()
                .into_sim();
            for item in portal.sim.bill() {
                world.sim.receive(item);
            }
            world.sim.portals.push(Some(portal));
            script.push((42, Act::Press(Hex::new(-3, 0))));
            script.push((48, Act::Release(Hex::new(-3, 0))));
            script.extend(tap(96, KeyV));
            script.push((108, Act::Press(Hex::new(1, 0))));
            script.push((114, Act::Release(Hex::new(1, 0))));
        }
        "portal-palette:108" => {
            world.sim = fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Amber))).sim;
            let mut portal = sim::Portal::new(FOCUS);
            portal.sim = fixture(Machine::Arm(ArmLength::One)).sim;
            world.sim.portals.push(Some(portal));
            world.set_period(f32::INFINITY);
            world.set_pointer(None);
            script.push((2, Act::Window(WindowAct::ZoomBoard(20.0))));
        }
        "portal" => {
            world.sim = sim::start();
            world.sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(-6, -3),
                Direction::East,
                vec![Instr::Move(Direction::East), Instr::Wait],
            ));
            world.set_running(true);
            world.set_pointer(None);
            script.push((
                70,
                Act::Window(WindowAct::PanBoard(px(sim::START_PORTAL) - px(FOCUS))),
            ));
            for frame in (80..=132).step_by(2) {
                script.push((frame, Act::Window(WindowAct::ZoomBoard(0.8))));
            }
            script.extend(tap(160, KeyG));
            script.extend(tap(200, KeyG));
            script.extend(tap(230, KeyS));
            for frame in (260..=312).step_by(2) {
                script.push((frame, Act::Window(WindowAct::ZoomBoard(-0.8))));
            }
            script.push((
                322,
                Act::Window(WindowAct::PanBoard(px(FOCUS) - px(sim::START_PORTAL))),
            ));
        }
        name if name.starts_with("housing:") => {
            world.sim = Sim::empty();
            world.set_hover(None);
            match look::named(&name[8..]) {
                Machine::Portal => world.sim.portals.push(Some(sim::Portal::new(FOCUS))),
                Machine::Glyph(kind) => {
                    world
                        .sim
                        .glyphs
                        .push(Some(Glyph::new(kind, FOCUS, Direction::East)))
                }
                Machine::Arm(length) => {
                    world
                        .sim
                        .arms
                        .push(Arm::new(length, FOCUS, Direction::East, Vec::new()))
                }
            }
            world.set_period(f32::INFINITY);
        }
        "source-upgrade" => {
            world.sim = Sim::empty();
            let source = Hex::new(-3, 0);
            world
                .sim
                .glyphs
                .push(Some(Glyph::new(GlyphKind::Source, source, Direction::East)));
            let home = Hex::new(3, -1);
            world.sim.place(&form::source_upgrade().sim(), home);
            let grab = home + form::source_upgrade().atoms()[0].0;
            script.push((24, Act::Press(grab)));
            script.push((36, Act::Drag(Hex::new(1, 0))));
            script.push((48, Act::Drag(source)));
            script.push((60, Act::Release(source)));
            script.extend(tap(100, Space));
        }
        "micro" => world.edit().focus_tape(0),
        "token-recipes" => {
            world.sim = Sim::empty();
            world.set_hover(None);
            let viewport = Viewport {
                cam: px(FOCUS),
                size: SHOT_PX.as_vec2(),
                scale: MICRO_SCALE,
            };
            for (index, key) in KEYS.iter().enumerate() {
                let col = index % 4;
                let row = index / 4;
                let screen = Vec2::new(320.0 + col as f32 * 220.0, 90.0 + row as f32 * 155.0);
                world.pin_world(Item::Token(key.instr), viewport.world(screen));
            }
        }
        "exponential-pips-83" => {
            world.sim = Sim::empty();
            let counts = [0, 1, 2, 3, 4, 5, 7, 8];
            for (item, count) in palette().zip(counts.into_iter().cycle()) {
                world.sim.inventory.set_cap(item, -1);
                for _ in 0..count {
                    world.sim.receive(item);
                }
            }
            world.set_palette_hover(palette().nth(7));
        }
        "pinned-world-93" => {
            world.set_hover(None);
            world.pin_world(
                Machine::Glyph(GlyphKind::Bonder).into(),
                px(Hex::new(-3, 1)),
            );
            world.pin_world(Machine::Arm(ArmLength::One).into(), px(Hex::new(4, -2)));
            for step in 0..20 {
                script.push((
                    28 + step * 2,
                    Act::Window(WindowAct::PanBoard(Vec2::new(2.0, -1.0))),
                ));
            }
            for step in 0..12 {
                script.push((72 + step * 2, Act::Window(WindowAct::ZoomBoard(0.5))));
                script.push((102 + step * 2, Act::Window(WindowAct::ZoomBoard(-0.5))));
            }
        }
        "instruction-sites" | "instruction-sites-manual" => {
            world.sim = Sim::empty();
            world.sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(3, -3),
                Direction::East,
                KEYS.map(|key| key.instr).to_vec(),
            ));
            world.edit().focus_tape(0);
            world.set_hover(Some(Item::Token(Instr::Grab)));
            let viewport = Viewport {
                cam: px(FOCUS),
                size: SHOT_PX.as_vec2(),
                scale: MICRO_SCALE,
            };
            let item = Item::Token(Instr::Rot(Spin::Cw));
            let center = Vec2::new(760.0, 120.0) + card_size(item) / 2.0;
            world.pin_world(item, viewport.world(center));
            world.set_refused(Refused {
                at: Hex::new(8, -3),
                short: vec![Short {
                    item: Item::Token(Instr::Wait),
                    have: 0,
                    need: 1,
                }],
            });
            if name == "instruction-sites-manual" {
                script.push((2, Act::Window(WindowAct::Down(Tab))));
            }
        }
        "card-regrab" => {
            world.set_hover(None);
            let bonder: Item = Machine::Glyph(GlyphKind::Bonder).into();
            script.push((4, Act::BeginPin(bonder, Vec2::new(90.0, 610.0))));
            for step in 0..10 {
                script.push((6 + step * 2, Act::MoveCard(0, Vec2::new(24.0, -22.0))));
            }
            for step in 0..20 {
                script.push((28 + step * 2, Act::WheelCard(0, 0.25)));
            }
            script.push((
                70,
                Act::Window(WindowAct::CursorOnCard(0, Vec2::splat(20.0))),
            ));
            script.push((
                72,
                Act::Window(WindowAct::Mouse(MouseButton::Right, ButtonState::Pressed)),
            ));
            for step in 1..=10 {
                script.push((74 + step * 2, Act::Window(WindowAct::Nudge(REGRAB_STEP))));
            }
            script.push((
                96,
                Act::Window(WindowAct::Mouse(MouseButton::Right, ButtonState::Released)),
            ));
        }
        "atom-card-94" => {
            world.sim = Sim::empty();
            world.sim.spawn(Atom {
                kind: AtomKind::Amber,
                pos: ORIGIN,
            });
            let centre = SHOT_PX.as_vec2() / 2.0;
            let cursor = centre + (px(ORIGIN) - px(FOCUS)) * Vec2::new(1.0, -1.0) / MICRO_SCALE;
            script.push((1, Act::Window(WindowAct::Nudge(cursor))));
            script.push((
                96,
                Act::Window(WindowAct::PressInventory(Item::Atom(AtomKind::Amber))),
            ));
            for step in 1..=10 {
                script.push((
                    96 + step * 2,
                    Act::Window(WindowAct::Nudge(Vec2::new(44.0, -26.0))),
                ));
            }
            script.push((120, Act::Window(WindowAct::EndCard)));
        }
        "inventory-drags" => {
            let empty = Item::from(Machine::Glyph(GlyphKind::Bonder));
            let one = Item::from(Machine::Glyph(GlyphKind::SecondBond));
            world.sim = Sim::empty();
            world.sim.receive(one);
            script.push((26, Act::Window(WindowAct::PressInventory(empty))));
            for step in 1..=10 {
                script.push((
                    26 + step * 2,
                    Act::Window(WindowAct::Nudge(Vec2::new(45.0, -28.0))),
                ));
            }
            script.push((50, Act::Window(WindowAct::EndCard)));
            script.push((70, Act::Window(WindowAct::PressInventory(one))));
            for step in 1..=10 {
                script.push((
                    70 + step * 2,
                    Act::Window(WindowAct::Nudge(Vec2::new(80.0, 25.0))),
                ));
            }
            script.push((94, Act::Window(WindowAct::EndCard)));
        }
        "cards" | "card-wheel" => {
            world.set_hover(None);
            script.push((
                4,
                Act::BeginPin(
                    Machine::Glyph(GlyphKind::Bonder).into(),
                    Vec2::new(90.0, 610.0),
                ),
            ));
            for step in 0..10 {
                script.push((6 + step * 2, Act::MoveCard(0, Vec2::new(24.0, -22.0))));
            }
            if name == "card-wheel" {
                for step in 0..10 {
                    script.push((36 + step * 2, Act::WheelCard(0, 0.25)));
                }
                for step in 0..10 {
                    script.push((76 + step * 2, Act::WheelCard(0, -0.25)));
                }
                return (world, frame, script, WARM);
            }
            script.push((
                32,
                Act::BeginPin(Machine::Arm(ArmLength::One).into(), Vec2::new(90.0, 610.0)),
            ));
            for step in 0..10 {
                script.push((34 + step * 2, Act::MoveCard(1, Vec2::new(38.0, -9.0))));
            }
            for step in 0..10 {
                script.push((62 + step * 2, Act::WheelCard(1, 0.25)));
            }
            script.push((92, Act::FocusCard(0)));
            script.extend(tap(100, KeyZ));
        }
        "tab-held" => script.push((2, Act::Window(WindowAct::Down(Tab)))),
        "tab-released" => keys = vec![(Tab, false)],
        "texture-micro" => {
            let mut sim = Sim::empty();
            let mut arm = Arm::new(ArmLength::One, Hex::new(-1, 0), Direction::East, Vec::new());
            arm.holding = true;
            sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: arm.hand(),
            });
            sim.arms.push(arm);
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Bonder,
                Hex::new(0, 0),
                Direction::East,
            )));
            world.sim = sim;
            world.edit().focus_tape(0);
        }
        "texture-wide" => {
            let mut sim = Sim::empty();
            for (k, pivot) in sim::PLACEMENTS.into_iter().enumerate() {
                let dir = Direction::ALL[k % 6];
                let away = dir.rotated(2).step();
                let mut arm = Arm::new(ArmLength::One, pivot, dir, Vec::new());
                arm.holding = true;
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: arm.hand(),
                });
                sim.arms.push(arm);
                sim.glyphs.push(Some(Glyph {
                    kind: GlyphKind::ALL[k % GlyphKind::ALL.len()],
                    at: pivot + Hex::new(away.q * 5, away.r * 5),
                    dir,
                    energy: sim::ActivationEnergy::default(),
                }));
            }
            world.sim = sim;
            frame = Frame::Wide;
        }
        "source-ring:near" | "source-ring:far" => {
            world.sim = Sim::empty();
            for (dir, at) in Direction::ALL.into_iter().zip(DIRS) {
                world.sim.glyphs.push(Some(Glyph::new(
                    GlyphKind::Bonder,
                    FOCUS + at.scale(if dir == Direction::East { 1 } else { 2 }),
                    dir,
                )));
            }
            world.sim.glyphs.insert(
                3,
                Some(Glyph::new(GlyphKind::Source, FOCUS, Direction::East)),
            );
            world.sim.glyphs.insert(2, None);
            world.set_pointer(None);
            if name == "source-ring:far" {
                frame = Frame::Wide;
            }
        }
        "wide" => frame = Frame::Wide,
        "board" => world.sim = Sim::empty(),
        "bonders" => world.sim = phased(&[(Hex::new(-7, 0), 16), (Hex::new(7, 0), 18)]),
        "focus" => {
            world.sim = Sim::empty();
            world.sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(3, -3),
                Direction::East,
                KEYS.map(|key| key.instr).to_vec(),
            ));
            let arm = world.sim.arms.len() - 1;
            world.edit().focus_tape(arm);
        }
        "write" => {
            let arm = Hex::new(-2, 0);
            world.sim = Sim::empty();
            world
                .sim
                .arms
                .push(Arm::new(ArmLength::One, arm, Direction::East, Vec::new()));
            world.sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: arm + DIRS[0],
            });
            world.sim.receive(Item::Token(Instr::Grab));
            script.extend(tap(30, Space));
            script.push((54, Act::Press(arm)));
            script.push((60, Act::Release(arm)));
            script.extend(tap(96, KeyF));
            script.extend(tap(132, KeyG));
        }
        "hand" => {
            let mut sim = Sim::empty();
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Output(sim::Tier::One),
                ORIGIN,
                Direction::East,
            )));
            let recipe = Item::Machine(Machine::Arm(ArmLength::One))
                .recipe()
                .unwrap();
            let centre = recipe.centre(sim::Tier::One.radius()).unwrap();
            sim.place(&recipe.sim(), Hex::new(-4, 0) - centre);
            world.sim = sim;
            script.extend(carry(
                20,
                &[(-4, 0), (-3, 0), (-2, 0), (-1, 0), (0, 0)],
                None,
            ));
        }
        "start" => world.sim = sim::start(),
        "clipboard-103" => {
            let text = "B0,3 A1,3 0,3-1,3\narm 1 2,0 1 FwR 1\nbonder 0,2 4";
            let set = text.parse::<Fragment>().unwrap().into_sim();
            let mut sim = Sim::empty();
            for item in set.bill() {
                sim.receive(item);
            }
            world.sim = sim;
            world.set_running(false);
            script.push((2, Act::Paste(text)));
            script.push((4, Act::Press(Hex::new(-1, -1))));
        }
        "resonator" => {
            world.sim = sim::fixture(Machine::Glyph(GlyphKind::Resonator)).sim;
            world.sim.atoms[1].as_mut().unwrap().pos = Hex::new(3, 0);
            script.extend(carry(48, &[(3, 0), (2, 0), (1, 0)], None));
        }
        "resonator-sheet" => {
            let mut sim = Sim::empty();
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Resonator,
                Hex::new(-3, 0),
                Direction::East,
            )));
            let input = sim::fixture(Machine::Glyph(GlyphKind::Resonator)).sim;
            sim.place(&input, ORIGIN);
            sim.place(&input.replay(1), Hex::new(3, 0));
            world.sim = sim;
            world.set_period(f32::INFINITY);
        }
        "fuse-feed" => {
            use Instr::{Drop, Grab, Move, Rot, Wait};
            let (cw, ccw) = (Rot(Spin::Cw), Rot(Spin::Ccw));
            let ember = Hex::new(5, 0);
            let mut sim = Sim::empty();
            sim.glyphs
                .push(Some(Glyph::new(GlyphKind::Fuse, ember, Direction::East)));
            let chain: Vec<usize> = (ember.q - sim::FUSE_LENGTH as i32 - 1..ember.q)
                .rev()
                .map(|q| {
                    sim.spawn(Atom {
                        kind: AtomKind::Base,
                        pos: Hex::new(q, 0),
                    })
                })
                .collect();
            for pair in chain.windows(2) {
                sim.bonds.push(sim::Bond {
                    a: pair[0],
                    b: pair[1],
                    kind: sim::BondKind::Single,
                });
            }
            let cradle = ember + DIRS[1];
            for pos in [cradle, cradle + DIRS[2]] {
                sim.spawn(Atom {
                    kind: AtomKind::Cobalt,
                    pos,
                });
            }
            let mut push = vec![
                Grab,
                Move(Direction::SouthEast),
                Drop,
                Move(Direction::NorthWest),
            ];
            push.resize(12, Wait);
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(0, -1),
                Direction::NorthEast,
                push,
            ));
            let mut feed = vec![Wait, Wait, Grab, cw, Drop, ccw, ccw, Grab, cw, Drop];
            feed.resize(64, Wait);
            sim.arms.push(Arm::new(
                ArmLength::One,
                cradle - DIRS[4],
                Direction::NorthWest,
                feed,
            ));
            world.sim = sim;
        }
        "converters" => {
            let mut sim = Sim::empty();
            sim.place(
                &sim::fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Amber))).sim,
                Hex::new(-4, 0),
            );
            sim.place(
                &sim::fixture(Machine::Glyph(GlyphKind::Resonator)).sim,
                Hex::new(0, 0),
            );
            sim.place(
                &sim::fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Cobalt))).sim,
                Hex::new(4, 0),
            );
            world.sim = sim;
        }
        "rig" | "particles" => {
            let mut sim = Sim::empty();
            let bonder = Glyph::new(GlyphKind::Bonder, Hex::new(-2, 0), Direction::East);
            sim.glyphs.push(Some(bonder));
            for pos in bonder.slots() {
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos,
                });
            }
            let (applicator, _) = second_bond(&[]);
            sim.place(&applicator, Hex::new(3, 0));
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Source,
                Hex::new(-5, 1),
                Direction::East,
            )));
            if name == "particles" {
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(0, 3),
                    Direction::East,
                    vec![Instr::Grab],
                ));
            }
            world.sim = sim;
            world.edit().reset_interpolation();
            world.set_period(TICK_MS / 1000.0);
        }
        "sound" => {
            let mut sim = Sim::empty();
            sim.place(
                &sim::fixture(Machine::Glyph(GlyphKind::Bonder)).sim,
                Hex::new(-8, 0),
            );
            let shared = Hex::new(8, 0);
            let receiver = Arm::new(
                ArmLength::One,
                Hex::new(7, 0),
                Direction::East,
                vec![Instr::Grab, Instr::Drop],
            );
            let mut giver = Arm::new(
                ArmLength::One,
                Hex::new(9, 0),
                Direction::West,
                vec![Instr::Drop, Instr::Grab],
            );
            giver.holding = true;
            sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: shared,
            });
            sim.arms.push(receiver);
            sim.arms.push(giver);
            world.sim = sim;
            world.edit().reset_interpolation();
            world.set_period(TICK_MS / 1000.0);
        }
        "converter-sheet" => {
            let mut sim = Sim::empty();
            for (kind, at) in [
                (AtomKind::Base, Hex::new(-3, -1)),
                (AtomKind::Amber, Hex::new(-1, -1)),
                (AtomKind::Plum, Hex::new(1, -1)),
                (AtomKind::Cobalt, Hex::new(3, -1)),
            ] {
                sim.spawn(Atom { kind, pos: at });
            }
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Converter(AtomKind::Amber),
                Hex::new(-1, 1),
                Direction::East,
            )));
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Resonator,
                Hex::new(1, 1),
                Direction::East,
            )));
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Converter(AtomKind::Cobalt),
                Hex::new(4, 1),
                Direction::East,
            )));
            world.sim = sim;
            world.set_period(f32::INFINITY);
        }
        "craft" | "copy" => {
            let mut sim = sim::start();
            sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: Hex::new(-4, 1),
            });
            world.sim = sim;
            script.extend(carry(20, &[(-4, 1), (-3, 1), (-2, 1), (-1, 1)], None));
            script.extend(carry(
                56,
                &[(-4, 1), (-3, 1), (-2, 1), (-1, 1), (0, 1)],
                None,
            ));
            if name == "craft" {
                script.extend(carry(110, &[(-1, 1), (0, 0), (1, -1), (1, -2)], None));
                let bonder = Machine::Glyph(GlyphKind::Bonder);
                script.push((190, Act::Lift(bonder)));
                script.push((196, Act::Drag(Hex::new(-3, -3))));
                script.push((202, Act::Drag(Hex::new(-2, -3))));
                script.push((214, Act::Release(Hex::new(-2, -3))));
            } else {
                script.extend(carry(
                    110,
                    &[(-1, 1), (-2, 0), (-3, -1), (-3, -2), (-3, -3)],
                    None,
                ));
                script.push((160, Act::Press(Hex::new(-5, -2))));
                script.push((166, Act::Drag(Hex::new(-4, -3))));
                script.push((178, Act::Drag(Hex::new(-2, -4))));
                script.push((184, Act::Release(Hex::new(-2, -4))));
                script.extend(tap(200, KeyCode::KeyC));
            }
        }
        name if name.starts_with("card:") => {
            let machine = look::named(&name[5..]);
            world.sim = Sim::empty();
            world.set_period(f32::INFINITY);
            world.set_motion(0.0);
            world.set_hover(Some(Item::Machine(machine)));
            world.set_play(Play::at(machine, ticks));
        }
        "walk" | "ghost" => {
            let mut sim = Sim::empty();
            let mut arm = Arm::new(
                ArmLength::One,
                Hex::new(-4, 0),
                Direction::East,
                [0, 0, 0, 2, 2, 3, 4, 4]
                    .map(|i| Instr::Move(Direction::ALL[i]))
                    .to_vec(),
            );
            arm.holding = true;
            sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: arm.hand(),
            });
            sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: ORIGIN,
            });
            sim.arms.push(arm);
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(1, -1),
                Direction::NorthWest,
                vec![
                    Instr::Wait,
                    Instr::Wait,
                    Instr::Wait,
                    Instr::Grab,
                    Instr::Rot(Spin::Cw),
                    Instr::Wait,
                    Instr::Wait,
                    Instr::Rot(Spin::Ccw),
                    Instr::Drop,
                    Instr::Wait,
                    Instr::Wait,
                ],
            ));
            world.sim = sim;
            world.edit().focus_tape(0);
            if name == "ghost" {
                script.extend(tap(60, Space));
                script.extend(tap(84, KeyG));
                script.extend(tap(108, KeyG));
                script.extend(tap(132, KeyS));
            }
        }
        "arm-local-move-81" => {
            let tape = [0, 0, 1, 2, 3, 3, 4, 5]
                .map(|i| Instr::Move(Direction::ALL[i]))
                .to_vec();
            let mut blueprint = Sim::empty();
            blueprint
                .arms
                .push(Arm::new(ArmLength::One, ORIGIN, Direction::East, tape));
            let mut rotated = blueprint.clone();
            edit::turn(&mut rotated, Spin::Cw);
            edit::turn(&mut rotated, Spin::Cw);
            let mut sim = Sim::empty();
            sim.place(&blueprint, Hex::new(-4, 1));
            sim.place(&rotated, Hex::new(4, -1));
            world.sim = sim;
            world.edit().focus_tape(0);
        }
        "arm-lengths-102" => {
            let mut sim = Sim::empty();
            let tape = vec![Instr::Grab, Instr::Rot(Spin::Cw), Instr::Drop];
            for (length, pivot) in
                ArmLength::ALL
                    .into_iter()
                    .zip([Hex::new(-4, -3), Hex::new(-4, 0), Hex::new(-4, 3)])
            {
                let arm = Arm::new(length, pivot, Direction::East, tape.clone());
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: arm.hand(),
                });
                sim.arms.push(arm);
            }
            world.sim = sim;
            world.edit().focus_tape(0);
        }
        "hold" => {
            world
                .edit()
                .lift(fresh(Item::Machine(Machine::Glyph(GlyphKind::Bonder))));
            keys = vec![(KeyD, false); 2];
        }
        "select" => {
            let walk = |f0: u32, cells: &[(i32, i32)], act: fn(Hex) -> Act| {
                cells
                    .iter()
                    .enumerate()
                    .map(|(k, (q, r))| (f0 + 6 * k as u32, act(Hex::new(*q, *r))))
                    .collect::<Vec<_>>()
            };
            script = [(16, Act::Press(Hex::new(-3, -3)))].to_vec();
            script.extend(walk(
                22,
                &[(-2, -2), (-1, -1), (0, 0), (1, 1), (2, 2)],
                Act::Drag,
            ));
            script.push((54, Act::Release(Hex::new(2, 2))));
            script.push((70, Act::Press(Hex::new(0, 0))));
            script.extend(walk(
                76,
                &[(1, -1), (2, -1), (3, -2), (4, -2), (5, -2)],
                Act::Drag,
            ));
            script.extend(tap(114, KeyD));
            script.extend(tap(132, KeyD));
            script.push((152, Act::Release(Hex::new(5, -2))));
        }
        "machine-drag-88" => {
            let from = Hex::new(-3, 0);
            let to = Hex::new(3, 0);
            world.sim = Sim::empty();
            world
                .sim
                .glyphs
                .push(Some(Glyph::new(GlyphKind::Bonder, from, Direction::East)));
            world.sim.glyphs.push(Some(Glyph::new(
                GlyphKind::SecondBond,
                Hex::new(0, 3),
                Direction::SouthEast,
            )));
            script.push((20, Act::Press(from)));
            for step in 0..=120 {
                let point = px(from).lerp(px(to), step as f32 / 120.0);
                script.push((21 + step, Act::DragPoint(point)));
            }
            script.push((151, Act::Release(to)));
        }
        "atom-machine-pick-92" => {
            world.sim = Sim::empty();
            world
                .sim
                .glyphs
                .push(Some(Glyph::new(GlyphKind::Bonder, ORIGIN, Direction::East)));
            world.sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: ORIGIN,
            });
            world.set_pointer(Some(px(ORIGIN)));
            script.push((20, Act::Press(ORIGIN)));
            for step in 0..=40 {
                let point = px(ORIGIN).lerp(px(Hex::new(-3, 0)), step as f32 / 40.0);
                script.push((21 + step, Act::DragPoint(point)));
            }
            for step in 0..=40 {
                let point = px(Hex::new(-3, 0)).lerp(px(ORIGIN), step as f32 / 40.0);
                script.push((62 + step, Act::DragPoint(point)));
            }
            script.push((103, Act::Release(ORIGIN)));
            let beside = px(ORIGIN) + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
            script.push((120, Act::DragPoint(beside)));
            script.push((132, Act::PressPoint(beside)));
            script.push((140, Act::DragPoint(beside + Vec2::new(DRAG_PX * 2.0, 0.0))));
            for step in 0..=60 {
                let point = beside.lerp(px(Hex::new(3, 0)), step as f32 / 60.0);
                script.push((141 + step, Act::DragPoint(point)));
            }
            script.push((202, Act::Release(Hex::new(3, 0))));
        }
        "machine-turn-89" => {
            world.sim = Sim::empty();
            world
                .sim
                .glyphs
                .push(Some(Glyph::new(GlyphKind::Bonder, FOCUS, Direction::East)));
            world.pick(vec![Id::Glyph(0)]);
            for frame in [20, 32, 44, 56, 68, 80] {
                script.extend(tap(frame, KeyD));
            }
        }
        "output" => {
            let mut sim = Sim::empty();
            for (k, (_, recipe)) in recipes().iter().take(3).enumerate() {
                let at = Hex::new(k as i32 * 4 - 4, -1);
                sim.glyphs.push(Some(Glyph {
                    kind: GlyphKind::Output(sim::Tier::One),
                    at,
                    dir: Direction::ALL[k],
                    energy: sim::ActivationEnergy::default(),
                }));
                sim.place(&recipe.sim(), at - recipe.centre(1).unwrap());
            }
            world.sim = sim;
        }
        "bonding" => {
            let (mut sim, _) = second_bond(&[]);
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(1, 0),
                Direction::SouthEast,
                vec![Instr::Grab, Instr::Wait],
            ));
            world.sim = sim;
            world.edit().focus_tape(0);
        }
        "amber-chain-97" => {
            let forms = ["A0,0", "B0,0 B0,1 B0,2 0,0-0,1 0,1=0,2"]
                .map(|text| text.parse::<Form>().unwrap());
            let amber = forms[0].sim();
            let mut sim = forms[1].sim();
            let base = sim
                .atoms
                .iter()
                .enumerate()
                .find(|(id, _)| {
                    sim.bonds
                        .iter()
                        .filter(|bond| bond.a == *id || bond.b == *id)
                        .count()
                        == 1
                })
                .map(|(_, atom)| atom.unwrap().pos)
                .unwrap();
            let (dir, amber_at) = Direction::ALL
                .into_iter()
                .map(|dir| (dir, base + dir.step()))
                .find(|(_, at)| sim.atom_at(*at).is_none())
                .unwrap();
            sim.place(&amber, amber_at);
            sim.glyphs
                .push(Some(Glyph::new(GlyphKind::Bonder, base, dir)));
            world.sim = sim;
        }
        "chorus" => {
            let mut sim = Sim::empty();
            for q in [-8, -4, 0, 4, 8] {
                let mut arm = Arm::new(
                    ArmLength::One,
                    Hex::new(q, -1),
                    Direction::SouthWest,
                    vec![Instr::Rot(Spin::Cw)],
                );
                arm.holding = true;
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: arm.hand(),
                });
                sim.arms.push(arm);
            }
            world.sim = sim;
        }
        "rotation" => {
            let mut sim = Sim::empty();
            for (q, dir) in [(-4, Direction::East), (4, Direction::SouthWest)] {
                let pivot = Hex::new(q, 0);
                let mut arm = Arm::new(ArmLength::One, pivot, dir, Vec::new());
                arm.holding = true;
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: arm.hand(),
                });
                sim.arms.push(arm);
                let glyph = Glyph {
                    kind: GlyphKind::Bonder,
                    at: Hex::new(q, 2),
                    dir,
                    energy: sim::ActivationEnergy::default(),
                };
                sim.glyphs.push(Some(glyph));
                let ends: Vec<usize> = glyph
                    .slots()
                    .map(|pos| {
                        sim.spawn(Atom {
                            kind: AtomKind::Base,
                            pos,
                        })
                    })
                    .collect();
                sim.bonds.push(Bond {
                    a: ends[0],
                    b: ends[1],
                    kind: BondKind::Single,
                });
            }
            world.sim = sim;
        }
        "delete" => {
            let mut sim = Sim::empty();
            let chain: Vec<usize> = [DIRS[3], ORIGIN, DIRS[0]]
                .iter()
                .map(|pos| {
                    sim.spawn(Atom {
                        kind: AtomKind::Base,
                        pos: *pos,
                    })
                })
                .collect();
            for pair in chain.windows(2) {
                sim.bonds.push(Bond {
                    a: pair[0],
                    b: pair[1],
                    kind: BondKind::Single,
                });
            }
            world.sim = sim;
            script.extend(tap(30, Space));
            script.push((54, Act::Press(ORIGIN)));
            script.push((60, Act::Release(ORIGIN)));
            script.extend(tap(96, KeyZ));
        }
        "overlap" => {
            let mut sim = Sim::empty();
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Bonder,
                Hex::new(-3, 0),
                Direction::East,
            )));
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::SecondBond,
                Hex::new(1, 0),
                Direction::SouthEast,
            )));
            world.sim = sim;
            script.extend(carry(30, &[(-3, 0), (-2, 0), (-1, 0), (0, 0)], None));
            script.extend(carry(96, &[(-3, 0), (-2, 0), (-1, 0)], None));
        }
        "base" => {
            let mut sim = Sim::empty();
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Bonder,
                Hex::new(-2, 0),
                Direction::East,
            )));
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(2, 0),
                Direction::East,
                Vec::new(),
            ));
            world.sim = sim;
            script.extend(carry(30, &[(2, 0), (1, 0), (0, 0), (-1, 0)], None));
            script.extend(carry(96, &[(2, 0), (1, 0), (0, 0)], None));
        }
        "refuse" => {
            let mut sim = Sim::empty();
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Bonder,
                Hex::new(-2, 0),
                Direction::East,
            )));
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(1, 0),
                Direction::East,
                vec![Instr::Grab],
            ));
            sim.receive(Item::Machine(Machine::Arm(ArmLength::One)));
            sim.receive(Item::Token(Instr::Grab));
            world.sim = sim;
            script.extend(tap(20, Space));
            script.push((30, Act::Press(Hex::new(-5, -3))));
            script.push((36, Act::Drag(Hex::new(0, 1))));
            script.push((42, Act::Drag(Hex::new(4, 3))));
            script.push((48, Act::Release(Hex::new(4, 3))));
            script.push((72, Act::Paste("arm 1 0,0 2 F 0\nbonder 0,3 2")));
            script.push((96, Act::Press(Hex::new(2, -4))));
            script.push((150, Act::Press(Hex::new(-2, 0))));
            script.extend(tap(168, KeyZ));
            script.push((192, Act::Paste("arm 1 0,0 2 F 0\nbonder 0,3 2")));
            script.push((216, Act::Press(Hex::new(2, -4))));
        }
        "reification" => {
            let machine = Machine::Glyph(GlyphKind::Reification);
            let form = machine.recipe().unwrap();
            let centre = form.centre(sim::Tier::Two.radius()).unwrap();
            let mut sim = Sim::empty();
            sim.place(&form.sim(), Hex::new(-4, 0) - centre);
            let centre_atom = sim.atom_at(Hex::new(-4, 0)).unwrap();
            sim.atoms[centre_atom].as_mut().unwrap().kind = AtomKind::Amber;
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Reification,
                Hex::new(-4, 0),
                Direction::East,
            )));
            sim.receive(Item::Atom(AtomKind::Base));
            sim.receive(Item::Atom(AtomKind::Base));
            world.sim = sim;
            script.push((52, Act::Paste("B0,0 B1,0 0,0-1,0")));
            script.push((58, Act::Press(Hex::new(3, 0))));
        }
        "pivot" => {
            let mut sim = Sim::empty();
            let mut arm = Arm::new(
                ArmLength::One,
                Hex::new(0, 0),
                Direction::East,
                vec![
                    Instr::Rot(Spin::Ccw),
                    Instr::Pivot(Spin::Cw),
                    Instr::Pivot(Spin::Cw),
                    Instr::Rot(Spin::Cw),
                ],
            );
            arm.holding = true;
            let a = sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: arm.hand(),
            });
            let b = sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: arm.hand() + DIRS[0],
            });
            sim.bonds.push(Bond {
                a,
                b,
                kind: BondKind::Single,
            });
            sim.arms.push(arm);
            world.sim = sim;
        }
        "twohands" => {
            let mut sim = Sim::empty();
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(0, 0),
                Direction::East,
                vec![Instr::Grab, Instr::Rot(Spin::Cw)],
            ));
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(2, -2),
                Direction::NorthWest,
                vec![Instr::Grab, Instr::Wait],
            ));
            let a = sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: Hex::new(1, 0),
            });
            let b = sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: Hex::new(1, -1),
            });
            sim.bonds.push(Bond {
                a,
                b,
                kind: BondKind::Single,
            });
            world.sim = sim;
            world.edit().focus_tape(0);
        }
        "heldeat" => {
            let (mut sim, _) = second_bond(&[Hex::new(0, 0)]);
            let mut eaten = Arm::new(
                ArmLength::One,
                Hex::new(0, -1),
                Direction::East,
                vec![
                    Instr::Wait,
                    Instr::Wait,
                    Instr::Wait,
                    Instr::Rot(Spin::Ccw),
                    Instr::Wait,
                ],
            );
            eaten.holding = true;
            sim.arms.push(eaten);
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(1, 0),
                Direction::West,
                vec![Instr::Grab, Instr::Rot(Spin::Ccw), Instr::Drop, Instr::Wait],
            ));
            world.sim = sim;
            world.edit().focus_tape(0);
        }
        "heldout" => {
            let mut sim = Sim::empty();
            sim.glyphs.push(Some(Glyph::new(
                GlyphKind::Output(sim::Tier::One),
                Hex::new(2, -1),
                Direction::East,
            )));
            let a = sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: Hex::new(1, -1),
            });
            let b = sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: Hex::new(2, -1),
            });
            sim.bonds.push(Bond {
                a,
                b,
                kind: BondKind::Double,
            });
            let mut arm = Arm::new(
                ArmLength::One,
                Hex::new(0, -1),
                Direction::East,
                vec![Instr::Wait],
            );
            arm.holding = true;
            sim.arms.push(arm);
            world.sim = sim;
            world.edit().focus_tape(0);
        }
        "caught" => {
            let mut sim = Sim::empty();
            sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: Hex::new(3, -1),
            });
            let mut closed = Arm::new(
                ArmLength::One,
                Hex::new(0, 0),
                Direction::East,
                vec![Instr::Wait],
            );
            closed.holding = true;
            sim.arms.push(closed);
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(2, 0),
                Direction::SouthEast,
                vec![
                    Instr::Grab,
                    Instr::Rot(Spin::Cw),
                    Instr::Rot(Spin::Cw),
                    Instr::Rot(Spin::Cw),
                ],
            ));
            world.sim = sim;
            world.edit().focus_tape(1);
        }
        "grabnothing" => {
            let mut sim = Sim::empty();
            sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: Hex::new(2, -1),
            });
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(0, 0),
                Direction::East,
                vec![Instr::Grab, Instr::Wait, Instr::Rot(Spin::Cw), Instr::Wait],
            ));
            sim.arms.push(Arm::new(
                ArmLength::One,
                Hex::new(2, 0),
                Direction::SouthWest,
                vec![Instr::Grab, Instr::Rot(Spin::Cw), Instr::Drop, Instr::Wait],
            ));
            world.sim = sim;
            world.edit().focus_tape(0);
        }
        "dropfirst" | "grabfirst" => {
            let mut sim = Sim::empty();
            sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: Hex::new(1, -1),
            });
            let dropper = Arm::new(
                ArmLength::One,
                Hex::new(1, 0),
                Direction::SouthWest,
                vec![Instr::Grab, Instr::Drop, Instr::Wait],
            );
            let grabber = Arm::new(
                ArmLength::One,
                Hex::new(1, -2),
                Direction::NorthEast,
                vec![Instr::Wait, Instr::Grab, Instr::Wait],
            );
            let dropper_first = name == "dropfirst";
            sim.arms = if dropper_first {
                vec![dropper, grabber]
            } else {
                vec![grabber, dropper]
            };
            world.sim = sim;
            world.edit().focus_tape(usize::from(dropper_first));
        }
        other => panic!("unknown scene {other}"),
    }
    world.sim = world.sim.replay(ticks);
    world.edit().reset_interpolation();
    let typed = typed(&keys);
    let warm = typed
        .last()
        .map_or(WARM, |(frame, _)| (frame + 2).max(WARM));
    script.extend(typed);
    (world, frame, script, warm)
}
