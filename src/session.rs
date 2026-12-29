use super::*;
pub use ziral_editor::record::{Input, Pointer, Record};

#[derive(Resource)]
pub struct Session {
    pub record: Record,
    pub elapsed: f64,
    sampled: f64,
    pointer: Option<Pointer>,
    mode: Mode,
    sent: usize,
}

impl Session {
    pub fn new(initial: &Sim) -> Self {
        begin_record(persist::BUILD_TAG, 0);
        let mut record = Record {
            build: persist::BUILD_TAG.to_owned(),
            seed: 0,
            inputs: Vec::new(),
        };
        if initial != &Game::new(sim::start()).state() {
            record
                .inputs
                .push((0.0, Input::Restore(Box::new(initial.clone()))));
        }
        Self {
            record,
            elapsed: 0.0,
            sampled: -1.0,
            pointer: None,
            mode: Mode::Recording,
            sent: 0,
        }
    }

    pub fn send(&mut self, world: &mut Game, input: Input) {
        if self.replaying() {
            return;
        }
        if let Input::Frame(dt) = input {
            self.elapsed += f64::from(dt);
        }
        if matches!(input, Input::Import(_)) {
            self.pointer = None;
        }
        input.apply(world);
        self.record.inputs.push((self.elapsed, input));
    }

    pub fn paste(&mut self, world: &mut Game, text: &str) {
        if !world.holding()
            && let Ok(fragment) = text.parse::<Fragment>()
        {
            self.send(world, Input::Paste(Box::new(fragment.into_sim())));
        }
    }

    pub fn pointer(&mut self, world: &mut Game, pointer: Pointer, force: bool) -> bool {
        let resized = self
            .pointer
            .as_ref()
            .is_none_or(|p| p.viewport != pointer.viewport);
        if force || resized || self.elapsed - self.sampled >= 0.05 {
            self.sampled = self.elapsed;
            if force || self.pointer.as_ref() != Some(&pointer) {
                self.pointer = Some(pointer.clone());
                self.send(world, Input::Pointer(pointer));
            }
            true
        } else {
            false
        }
    }
}

pub fn flush(mut session: ResMut<Session>) {
    session.publish();
}

impl Session {
    pub fn publish(&mut self) {
        if self.replaying() || self.sent == self.record.inputs.len() {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(&self.record.inputs[self.sent..]) {
            append_record(
                &bytes[1..bytes.len() - 1],
                (self.record.inputs.len() - self.sent) as u32,
            );
            self.sent = self.record.inputs.len();
            #[cfg(target_arch = "wasm32")]
            {
                self.record.inputs.clear();
                self.sent = 0;
            }
        }
    }

    pub fn finish(&mut self) {
        self.publish();
        finish_record();
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(module = "/web/record.js")]
extern "C" {
    fn begin_record(build: &str, seed: u64);
    fn finish_record();
    pub fn bench_record();
    fn append_record(inputs: &[u8], count: u32);
}

#[cfg(not(target_arch = "wasm32"))]
fn begin_record(_: &str, _: u64) {}
#[cfg(not(target_arch = "wasm32"))]
fn finish_record() {}
#[cfg(not(target_arch = "wasm32"))]
pub fn bench_record() {}
#[cfg(not(target_arch = "wasm32"))]
fn append_record(_: &[u8], _: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_initial_snapshot_is_silent_and_player_imports_sound_when_changed() {
        let mut world = Game::new(sim::start());
        let mut state = world.state();
        state.glyphs[0].as_mut().unwrap().at = Hex::new(-8, 1);
        Input::Restore(Box::new(state.clone())).apply(&mut world);
        assert!(world.actions().is_empty());
        Input::Import(Box::new(state.clone())).apply(&mut world);
        assert!(world.actions().is_empty());
        Input::Import(Box::new(sim::start())).apply(&mut world);
        assert_eq!(
            world.actions(),
            [sound::ActionCue::of(sound::Action::Edit, &sim::start())]
        );
    }

    #[test]
    fn record_keeps_import_targets_raw_pointer_viewport_and_clock() {
        let mut initial = sim::start();
        initial.fill_inventory();
        let mut world = Game::new(initial.clone());
        let mut session = Session::new(&Game::new(initial.clone()).state());
        let pointer = Pointer {
            screen: Some(Vec2::new(23.0, 51.0)),
            viewport: Viewport {
                cam: Vec2::new(3.0, 5.0),
                size: Vec2::new(900.0, 600.0),
                scale: 0.5,
            },
            world: Some(px(Hex::new(4, 7))),
            cell: Some(Hex::new(4, 7)),
            panel: false,
        };
        session.pointer(&mut world, pointer.clone(), true);
        session.send(&mut world, Input::Frame(0.025));
        let mut next = pointer.clone();
        next.screen = Some(Vec2::new(24.0, 51.0));
        assert!(!session.pointer(&mut world, next.clone(), false));
        session.send(&mut world, Input::Frame(0.025));
        assert!(session.pointer(&mut world, next.clone(), false));
        let key = Input::Key(KeyCode::Space, false);
        session.send(&mut world, key.clone());
        let record: Record =
            serde_json::from_str(&serde_json::to_string(&session.record).unwrap()).unwrap();
        assert_eq!(record.build, persist::BUILD_TAG);
        assert_eq!(record.seed, 0);
        assert_eq!(
            record.inputs[0].1,
            Input::Restore(Box::new(Game::new(initial).state()))
        );
        assert_eq!(record.inputs[1].1, Input::Pointer(pointer));
        assert_eq!(record.inputs[4].1, Input::Pointer(next));
        assert_eq!(record.inputs[5], (f64::from(0.025f32) * 2.0, key));
        assert!(world.running());
    }
}

#[derive(Default)]
enum Mode {
    #[default]
    Recording,
    Replay {
        next: usize,
        paused: bool,
    },
}

impl Session {
    pub fn replay(record: Record) -> Self {
        Self {
            record,
            elapsed: 0.0,
            sampled: -1.0,
            pointer: None,
            mode: Mode::Replay {
                next: 0,
                paused: false,
            },
            sent: 0,
        }
    }

    pub fn replaying(&self) -> bool {
        matches!(self.mode, Mode::Replay { .. })
    }

    pub fn advance(&mut self, world: &mut Game, dt: f32) {
        let Mode::Replay { next, paused } = &mut self.mode else {
            self.send(world, Input::Frame(dt));
            return;
        };
        if *paused {
            return;
        }
        self.elapsed = (self.elapsed + f64::from(dt)).min(self.record.duration());
        while let Some((at, input)) = self.record.inputs.get(*next) {
            if *at > self.elapsed {
                break;
            }
            input.apply(world);
            *next += 1;
        }
    }

    pub fn control(&mut self, world: &mut Game, key: KeyCode) {
        let Mode::Replay { next, paused } = &mut self.mode else {
            return;
        };
        match key {
            KeyCode::Space => *paused = !*paused,
            KeyCode::KeyG | KeyCode::KeyS => {
                *paused = true;
                let current = *next;
                let mut probe = Game::new(sim::start());
                let initial = self.record.inputs.partition_point(|(at, _)| *at == 0.0);
                let current = current.max(initial);
                let mut stops = vec![initial];
                for (index, (_, input)) in self.record.inputs.iter().enumerate() {
                    let before = (probe.overworld.sim.tick, probe.shown().tick);
                    input.apply(&mut probe);
                    if index + 1 > initial
                        && !matches!(
                            input,
                            Input::Focus(_) | Input::Import(_) | Input::Restore(_)
                        )
                        && (probe.overworld.sim.tick, probe.shown().tick) != before
                    {
                        stops.push(index + 1);
                    }
                }
                let current_tick_start = stops
                    .iter()
                    .rev()
                    .find(|stop| **stop <= current)
                    .copied()
                    .unwrap_or(initial);
                let end = if key == KeyCode::KeyG {
                    stops
                        .into_iter()
                        .find(|stop| *stop > current)
                        .unwrap_or(self.record.inputs.len())
                } else {
                    stops
                        .into_iter()
                        .rev()
                        .find(|stop| *stop < current_tick_start)
                        .unwrap_or(initial)
                };
                world.replace_with(self.record.world_at(end));
                self.elapsed = end.checked_sub(1).map_or(0.0, |i| self.record.inputs[i].0);
                *next = end;
            }
            _ => {}
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn argument(args: &mut Vec<String>) -> Option<Record> {
    let at = args.iter().position(|arg| arg == "--replay")?;
    let path = args
        .get(at + 1)
        .unwrap_or_else(|| {
            eprintln!("usage: ziral --replay <record.json>");
            std::process::exit(2);
        })
        .clone();
    args.drain(at..=at + 1);
    Some(
        std::fs::read_to_string(path)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                Record::decode(&text, persist::BUILD_TAG).map_err(|error| error.to_string())
            })
            .unwrap_or_else(|error| {
                eprintln!("{error}");
                std::process::exit(1);
            }),
    )
}

pub fn open(record: Record, world: &mut Game, end: bool) -> Session {
    let next = if end { record.inputs.len() } else { 0 };
    world.replace_with(record.world_at(next));
    let mut session = Session::replay(record);
    if end {
        session.elapsed = session.record.duration();
        session.mode = Mode::Replay { next, paused: true };
    }
    session
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    #[test]
    fn recorded_actions_reproduce_world_bytes_at_every_tick() {
        let mut initial = fixture(Machine::Glyph(GlyphKind::Bonder)).sim;
        initial.fill_inventory();
        let mut live = Game::new(initial.clone());
        let mut recording = Session::new(&Game::new(initial.clone()).state());
        let mut frames = Vec::new();
        for frame in 0..80 {
            recording.send(&mut live, Input::Frame(0.05));
            let action = match frame {
                8 | 13 | 25 | 27 => Some(Input::Key(KeyCode::Space, false)),
                9 => Some(Input::Tape { arm: 0, cursor: 0 }),
                10 | 11 => Some(Input::Key(KeyCode::KeyG, false)),
                12 => Some(Input::Key(KeyCode::KeyS, false)),
                15 => Some(Input::Pointer(Pointer {
                    screen: Some(Vec2::new(52.0, 92.0)),
                    viewport: Viewport {
                        cam: Vec2::new(1.0, 2.0),
                        size: Vec2::new(900.0, 600.0),
                        scale: 0.5,
                    },
                    world: Some(px(Hex::new(10, 10))),
                    cell: Some(Hex::new(10, 10)),
                    panel: false,
                })),
                16 => Some(Input::Inventory(Item::Machine(Machine::Arm(
                    sim::ArmLength::One,
                )))),
                17 => Some(Input::Release(Some(Hex::new(10, 10)))),
                26 => Some(Input::Key(KeyCode::KeyX, false)),
                45 => Some(Input::Import(Box::new(initial.clone()))),
                _ => None,
            };
            if let Some(action) = action {
                recording.send(&mut live, action);
            }
            frames.push(format!("{live:?}").into_bytes());
        }
        assert!(live.sim().tick > 3);
        let text = serde_json::to_string(&recording.record).unwrap();
        let mut record = Record::decode(&text, crate::persist::BUILD_TAG).unwrap();
        for (_, input) in &mut record.inputs {
            if let Input::Pointer(pointer) = input {
                pointer.viewport.size = Vec2::new(400.0, 1000.0);
                pointer.viewport.scale = 2.0;
                pointer.screen = Some(Vec2::new(300.0, 700.0));
            }
        }
        let mut replayed = Game::new(sim::start());
        let mut playback = Session::replay(record);
        for bytes in frames {
            playback.advance(&mut replayed, 0.025);
            playback.advance(&mut replayed, 0.025);
            assert_eq!(format!("{replayed:?}").into_bytes(), bytes);
        }
    }

    #[test]
    fn scrubbing_reconstructs_ticks_and_stays_paused() {
        let initial = fixture(Machine::Glyph(GlyphKind::Bonder)).sim;
        let mut world = Game::new(initial.clone());
        let mut recording = Session::new(&world.state());
        for _ in 0..48 {
            recording.send(&mut world, Input::Frame(0.1));
        }
        let mut playback = Session::replay(recording.record);
        let mut viewer = Game::new(sim::start());
        playback.control(&mut viewer, KeyCode::KeyG);
        assert_eq!(viewer.sim().tick, 1);
        playback.control(&mut viewer, KeyCode::KeyG);
        assert_eq!(viewer.sim().tick, 2);
        playback.control(&mut viewer, KeyCode::KeyS);
        assert_eq!(viewer.sim().tick, 1);
        let before = serde_json::to_vec(viewer.sim()).unwrap();
        playback.advance(&mut viewer, 9.0);
        assert_eq!(serde_json::to_vec(viewer.sim()).unwrap(), before);
        playback.control(&mut viewer, KeyCode::KeyS);
        assert_eq!(viewer.sim(), Game::new(initial).sim());
        playback.control(&mut viewer, KeyCode::Space);
        playback.advance(&mut viewer, 0.95);
        assert_eq!(viewer.sim().tick, 2);
        playback.control(&mut viewer, KeyCode::Space);
        playback.control(&mut viewer, KeyCode::KeyS);
        assert_eq!(viewer.sim().tick, 1);
        let before = format!("{viewer:?}");
        playback.send(&mut viewer, Input::Key(KeyCode::Space, false));
        assert_eq!(format!("{viewer:?}"), before);
    }
}
