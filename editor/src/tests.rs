use crate::card::*;
use crate::cue::{Action, ActionCue};
use crate::edit::*;
use crate::game::*;
use crate::geometry::*;
use crate::keys::{KEYS, instr_of};
use crate::motion::*;
use crate::record::Input;
use crate::save;
use crate::testing::*;
use bevy_input::keyboard::KeyCode;
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use std::ops::{Add, Sub};
use ziral_sim::form::{self, Fragment, atom_machine, recipes};
use ziral_sim::sim::Direction;
use ziral_sim::sim::{
    self, Arm, ArmLength, Atom, AtomKind, Bond, BondKind, DIRS, Glyph, GlyphKind, Hex, Id, Instr,
    Item, Machine, ORIGIN, Short, Sim, Spin, Stall, Tier, fixture,
};

#[test]
fn portal_click_copies_and_holds_the_canonical_contents_and_placement_pays_the_normal_bill() {
    let mut game = portal_copy_game();
    let baseline = game.portal(0).sim.clone();
    game.cross(Crossing::Enter(0));
    game.edit().forward();
    assert_ne!(game.shown(), &baseline);
    game.cross(Crossing::Exit);
    let at = game.portal(0).at;
    game.press(px(at), px(at));
    assert!(game.clipboard.is_none());
    game.edit().release(Some(at));
    let Some(ClipboardRequest::Write(text)) = game.clipboard.take() else {
        panic!("portal click must write its contents")
    };
    assert_eq!(text, Fragment::of(&baseline).unwrap().to_string());
    assert_eq!(game.portal(0).sim, baseline);
    let fragment = text.parse::<Fragment>().unwrap().into_sim();
    assert_eq!(fragment.arms[0].tape, baseline.arms[0].tape);
    assert_eq!(fragment.arms[0].pc, baseline.arms[0].pc);
    assert_eq!(fragment.inventory, sim::Inventory::EMPTY);
    assert!(fragment.portals.is_empty());
    let before = game.sim().clone();
    assert!(matches!(&game.focus, Some(Focus::Hold { set, .. }) if **set == fragment));
    game.press(px(ORIGIN), px(ORIGIN));
    assert_eq!(game.sim(), &before);
    assert!(game.refused.is_some());
    for item in fragment.bill() {
        game.overworld.sim.receive(item);
    }
    game.press(px(at), px(at));
    game.edit().release(Some(at));
    assert!(game.holding());
    game.press(px(ORIGIN), px(ORIGIN));
    assert!(game.refused.is_none());
    assert_eq!(game.sim().inventory, sim::Inventory::EMPTY);
    let mut pasted = game.sim().clone();
    pasted.portals.clear();
    assert_eq!(Fragment::of(&pasted).unwrap().to_string(), text);
    assert_eq!(game.portal(0).sim, baseline);
}

#[test]
fn portal_encounter_palette_matches_receipts_and_board_atoms_and_survives_save() {
    let mut game = Game::new(sim::start());
    let expected: Vec<_> = palette().filter(|item| {
        game.sim().inventory.count(*item).is_some_and(|n| n > 0)
            || matches!(item, Item::Atom(kind) if game.sim().atoms.iter().flatten().any(|atom| atom.kind == *kind))
    }).collect();
    game.cross(Crossing::Enter(0));
    assert_eq!(
        palette()
            .filter(|item| game.view().available(*item))
            .collect::<Vec<_>>(),
        expected
    );
    game.cross(Crossing::Exit);
    let received = [
        Machine::Arm(ArmLength::One).into(),
        Item::Token(Instr::Grab),
        Item::Atom(AtomKind::Plum),
    ];
    for item in received {
        game.overworld.sim.receive(item);
        assert!(game.overworld.sim.inventory.spend(item));
    }
    let id = game.overworld.sim.spawn(Atom {
        kind: AtomKind::Base,
        pos: Hex::new(12, 0),
    });
    game.overworld.sim.consume(&[id]);
    let save = save::encode(&game.state(), "test");
    let mut game = Game::new(save::decode(&save, "test").unwrap());
    game.cross(Crossing::Enter(0));
    for item in received.into_iter().chain([Item::Atom(AtomKind::Base)]) {
        assert!(game.view().available(item), "{item:?}");
    }
    assert!(!game.view().available(Item::Atom(AtomKind::Amber)));
    assert!(
        !game
            .view()
            .available(Machine::Glyph(GlyphKind::Bonder).into())
    );
}

#[test]
fn portal_encounter_amber_unlocks_from_overworld_crafting_only() {
    let amber = Item::Atom(AtomKind::Amber);
    let fixture = fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Amber)));
    let mut sim = fixture.sim.clone();
    sim.portals.push(Some(sim::Portal::new(Hex::new(10, 0))));
    let mut game = Game::new(sim);
    game.cross(Crossing::Enter(0));
    *game.edit().sim = fixture.sim.clone().replay(fixture.ticks);
    assert!(!game.view().available(amber));
    game.edit().lift_inventory(amber);
    assert!(!game.holding());
    for _ in 0..fixture.ticks {
        game.overworld.sim.step();
    }
    assert!(game.view().available(amber));
    game.edit().lift_inventory(amber);
    assert!(game.holding());
}

#[test]
fn portal_encounter_edits_are_free_and_locked_pastes_and_tokens_are_refused() {
    let arm = Item::Machine(Machine::Arm(ArmLength::One));
    let base = Item::Atom(AtomKind::Base);
    let grab = Item::Token(Instr::Grab);
    let mut sim = Sim::empty();
    sim.portals.push(Some(sim::Portal::new(ORIGIN)));
    for item in [arm, base, grab] {
        sim.receive(item);
        assert!(sim.inventory.spend(item));
    }
    let mut game = Game::new(sim);
    let inventory = serde_json::to_vec(&game.overworld.sim.inventory).unwrap();
    let encountered = game.overworld.sim.encountered.clone();
    game.cross(Crossing::Enter(0));
    for i in 0..3 {
        game.edit().lift_inventory(arm);
        game.edit().release(Some(Hex::new(i * 3, 0)));
        game.edit().lift_inventory(base);
        game.edit().release(Some(Hex::new(i * 3 + 1, 0)));
    }
    assert_eq!(game.sim().arms.len(), 3);
    assert_eq!(game.sim().atoms.iter().flatten().count(), 3);
    game.edit().focus_tape(0);
    game.key(KeyCode::KeyF, false);
    game.key(KeyCode::KeyF, false);
    assert_eq!(game.sim().arms[0].tape, [Instr::Grab, Instr::Grab]);
    game.key(KeyCode::KeyR, false);
    assert_eq!(game.sim().arms[0].tape.len(), 2);
    game.key(KeyCode::Backspace, false);
    game.edit().lift(fresh(Item::Atom(AtomKind::Amber)));
    assert!(!game.holding());
    game.edit().delete(&[Id::Arm(1)]);
    assert_eq!(game.sim().arms.len(), 2);
    assert_eq!(game.sim().inventory, sim::Inventory::EMPTY);
    assert_eq!(
        serde_json::to_vec(&game.overworld.sim.inventory).unwrap(),
        inventory
    );
    assert_eq!(game.overworld.sim.encountered, encountered);
}

#[test]
fn portal_encounter_free_bonds_require_only_the_fragment_kinds() {
    let mut sim = Sim::empty();
    sim.portals.push(Some(sim::Portal::new(ORIGIN)));
    sim.receive(Item::Atom(AtomKind::Amber));
    let mut game = Game::new(sim);
    game.cross(Crossing::Enter(0));
    let mut set = Sim::empty();
    let a = set.spawn(Atom {
        kind: AtomKind::Amber,
        pos: ORIGIN,
    });
    let b = set.spawn(Atom {
        kind: AtomKind::Amber,
        pos: DIRS[0],
    });
    set.bonds.push(Bond {
        a,
        b,
        kind: BondKind::Double,
    });
    game.edit().lift(set);
    game.edit().release(Some(ORIGIN));
    assert_eq!(game.sim().atoms.iter().flatten().count(), 2);
    assert_eq!(game.sim().bonds[0].kind, BondKind::Double);
    assert_eq!(game.sim().inventory, sim::Inventory::EMPTY);
}

#[test]
fn portal_machine_has_one_cell_one_first_tier_recipe_and_one_palette_row() {
    let item = Item::Machine(Machine::Portal);
    let recipe = item.recipe().expect("portal recipe");
    assert_eq!(recipe.atoms().len(), 6);
    assert_eq!(recipe.sim().bonds.len(), 6);
    assert_eq!(palette().filter(|entry| *entry == item).count(), 1);
    assert_eq!(
        footprint(Machine::Portal)
            .iter()
            .map(|c| c.at)
            .collect::<Vec<_>>(),
        [ORIGIN]
    );
    let mut sim = Sim::empty();
    sim.place(
        &recipe.sim(),
        ORIGIN.sub(recipe.centre(1).expect("first tier recipe")),
    );
    sim.glyphs.push(Some(Glyph::new(
        GlyphKind::Output(sim::Tier::One),
        ORIGIN,
        Direction::East,
    )));
    sim.step();
    assert_eq!(sim.inventory.count(item), Some(1));
    assert_eq!(
        fresh(item)
            .ids()
            .flat_map(|id| fresh(item).stands(id).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
        [ORIGIN]
    );
}

#[test]
fn portal_placement_move_save_and_entry_preserve_its_interior() {
    let item = Item::Machine(Machine::Portal);
    let mut game = Game::new(Sim::empty());
    game.edit().sim.receive(item);
    game.edit().lift_inventory(item);
    let at = Hex::new(4, 2);
    game.edit().release(Some(at));
    assert_eq!(game.sim().inventory.count(item), Some(0));
    assert_eq!(game.sim().portals[0].as_ref().unwrap().at, at);
    let atom = sim::Atom {
        kind: AtomKind::Plum,
        pos: Hex::new(9, 0),
    };
    game.overworld.sim.portals[0]
        .as_mut()
        .unwrap()
        .sim
        .spawn(atom);
    game.prev = game.sim().clone();
    game.press(Vec2::ZERO, px(at));
    Input::Drag.apply(&mut game);
    game.edit().release(Some(ORIGIN));
    assert_eq!(game.sim().portals[0].as_ref().unwrap().at, ORIGIN);
    let save = save::encode(&game.state(), "test");
    let mut restored = Game::new(save::decode(&save, "test").unwrap());
    assert!(restored.cross(Crossing::Enter(0)));
    assert_eq!(restored.sim().atoms, [Some(atom)]);
    restored.edit().lift_inventory(item);
    assert!(!restored.holding(), "interiors cannot contain portals");
    restored.edit().lift(fresh(item));
    assert!(!restored.holding(), "pasting cannot nest a portal");
}

#[test]
fn placed_portals_focus_and_delete_through_the_shared_grammar() {
    for populated in [false, true] {
        for held in [false, true] {
            let item = Item::Machine(Machine::Portal);
            let mut game = Game::new(Sim::empty());
            game.edit().sim.receive(item);
            game.edit().lift_inventory(item);
            let at = Hex::new(4, 2);
            game.edit().release(Some(at));
            if populated {
                game.overworld.sim.portals[0].as_mut().unwrap().sim =
                    fixture(Machine::Arm(ArmLength::One)).sim;
                game.prev = game.sim().clone();
            }
            game.press(Vec2::ZERO, px(at));
            assert_eq!(game.focus, Some(Focus::Pick(vec![Id::Portal(0)])));
            if held {
                Input::Drag.apply(&mut game);
            }
            game.key(KeyCode::KeyZ, false);
            game.edit().release(Some(at));
            assert!(game.sim().portals[0].is_none());
            assert!(game.focus.is_none());
            assert_eq!(game.sim().inventory.count(item), Some(1));
        }
    }
}

#[test]
fn portal_deletion_retires_interior_cards() {
    let mut sim = Sim::empty();
    sim.portals.push(Some(sim::Portal::new(ORIGIN)));
    let mut game = Game::new(sim);
    game.cross(Crossing::Enter(0));
    game.pin_world(Machine::Arm(ArmLength::One).into(), Vec2::ZERO);
    game.cross(Crossing::Exit);
    game.press(Vec2::ZERO, Vec2::ZERO);
    game.key(KeyCode::KeyZ, false);
    assert!(game.overworld.sim.portals[0].is_none());
    game.edit().lift_inventory(Machine::Portal.into());
    game.edit().release(Some(ORIGIN));
    game.cross(Crossing::Enter(0));
    assert!(game.pinned.is_empty(), "a new portal has no old cards");
}

#[test]
fn portal_focus_keeps_the_overworld_running_and_its_time_keys_unbound() {
    let mut game = Game::new(sim::start());
    let before = game.overworld.sim.clone();
    for key in [KeyCode::Space, KeyCode::KeyG, KeyCode::KeyS] {
        game.key(key, false);
        assert!(game.running);
        assert_eq!(game.view().ghosts(), 0);
        assert_eq!(game.overworld.sim, before);
    }
    assert!(game.cross(Crossing::Enter(0)));
    let baseline = game.sim().clone();
    game.advance(0.4);
    assert_eq!(game.overworld.sim, before.replay(1));
    assert_eq!(game.sim(), &baseline);
    game.key(KeyCode::KeyG, false);
    assert_eq!(game.view().ghosts(), 1);
    assert!(game.score.is_some());
    game.key(KeyCode::Space, false);
    game.advance(0.4);
    assert_eq!(game.view().ghosts(), 2);
    assert_eq!(game.sim(), &baseline);
    game.key(KeyCode::Space, false);
    game.key(KeyCode::KeyS, false);
    assert_eq!(game.view().ghosts(), 1);
    assert_eq!(game.overworld.sim, before.replay(2));
}

#[test]
fn portal_tape_edits_replay_the_interior_baseline() {
    let mut game = Game::new(sim::start());
    game.cross(Crossing::Enter(0));
    game.key(KeyCode::KeyG, false);
    game.key(KeyCode::KeyG, false);
    game.edit().focus_tape(0);
    game.key(KeyCode::End, false);
    game.key(KeyCode::KeyZ, false);
    assert_eq!(
        game.sim().arms[0].tape,
        vec![Instr::Grab, Instr::Rot(Spin::Cw)]
    );
    assert_eq!(game.view().ghosts(), 2);
    assert_eq!(game.shown(), &game.sim().replay(2));
    assert_eq!(game.sim().tick, 0);
    let mut outside = sim::start();
    outside.portals = game.overworld.sim.portals.clone();
    assert_eq!(game.overworld.sim, outside);
    let saved = game.state();
    let restored = Game::new(save::decode(&save::encode(&saved, "test"), "test").unwrap());
    assert_eq!(restored.portal(0).sim, *game.sim());
    game.pin_world(Machine::Arm(ArmLength::One).into(), Vec2::ZERO);
    game.cross(Crossing::Exit);
    assert_eq!(game.overworld.prev.portals, game.overworld.sim.portals);
    assert!(game.pinned.is_empty());
    game.cross(Crossing::Enter(0));
    assert_eq!(game.pinned.len(), 1);
    assert_eq!(game.view().ghosts(), 0);
    assert_eq!(game.sim().arms[0].tape.len(), 2);
}

#[test]
fn portal_tile_blocks_placement_and_movement_only_in_its_world() {
    let mut game = Game::new(sim::start());
    let arm = fresh(Item::Machine(Machine::Arm(ArmLength::One)));
    assert!(!game.sim().fits(&arm, sim::START_PORTAL, &[]));
    game.edit().sim.arms.push(Arm::new(
        ArmLength::One,
        sim::START_PORTAL.sub(DIRS[0]),
        Direction::East,
        vec![Instr::Move(Direction::East)],
    ));
    game.advance(0.4);
    assert_eq!(game.sim().arms[0].pivot, sim::START_PORTAL.sub(DIRS[0]));
    assert_eq!(game.sim().arms[0].stall, Some(Stall::Illegal));
    game.cross(Crossing::Enter(0));
    assert!(game.sim().fits(&arm, sim::START_PORTAL, &[]));
}

#[test]
fn portal_viewers_have_independent_replay_positions_on_one_baseline() {
    let mut game = Game::new(sim::start());
    let baseline = game.portal(0).sim.clone();
    let mut first = Viewer::new(&baseline);
    let mut second = Viewer::new(&baseline);
    first.running = false;
    second.running = false;
    let sim = &mut game.overworld.sim.portals[0].as_mut().unwrap().sim;
    Editor {
        encountered: None,
        sim: &mut *sim,
        viewer: &mut first,
    }
    .key(KeyCode::KeyG, false);
    let mut view = Editor {
        encountered: None,
        sim: &mut *sim,
        viewer: &mut second,
    };
    for _ in 0..3 {
        view.key(KeyCode::KeyG, false);
    }
    assert_eq!(view.ghosts(), 3);
    assert_eq!(
        Editor {
            encountered: None,
            sim: &*sim,
            viewer: &first
        }
        .ghosts(),
        1
    );
    assert_eq!(*sim, baseline);
}

#[test]
fn portal_crossing_preserves_screen_positions_and_uses_uncapped_baseline_extent() {
    let mut game = Game::new(sim::start());
    for distance in [0, 10000] {
        game.overworld.sim.portals[0].as_mut().unwrap().sim.arms[0].pivot = Hex::new(distance, 0);
        let portal = game.portal(0);
        let fit = PortalView::of(&portal.sim);
        let aperture = PortalView::aperture(game.overworld.sim.portals[0].as_ref().unwrap().at);
        let mut viewport = Viewport {
            cam: aperture,
            size: Vec2::new(1280.0, 720.0),
            scale: PortalView::hop() / 720.0 * 0.9999,
        };
        assert_eq!(
            game.crossing(&viewport, viewport.cam),
            Some(Crossing::Enter(0))
        );
        let before = viewport.clone();
        let points = [
            fit.center,
            px(portal.sim.arms[0].pivot),
            px(portal.sim.arms[0].hand()),
        ];
        let screens = points.map(|p| before.screen(aperture + (p - fit.center) * fit.scale()));
        game.cross(Crossing::Enter(0));
        game.reframe(&mut viewport);
        for (point, screen) in points.into_iter().zip(screens) {
            assert!(viewport.screen(point).distance(screen) < 0.1);
        }
        game.key(KeyCode::KeyG, false);
        assert_eq!(PortalView::of(game.sim()).side, fit.side);
        assert_eq!(game.crossing(&viewport, viewport.cam), None);
        viewport.scale *= 1.0002;
        assert_eq!(game.crossing(&viewport, viewport.cam), Some(Crossing::Exit));
        viewport.scale /= 1.0002;
        game.cross(Crossing::Exit);
        game.reframe(&mut viewport);
        assert!(viewport.cam.distance(before.cam) < 0.1);
        assert_eq!(viewport.scale, PortalView::hop() / 720.0);
    }
}

#[test]
fn a_wheel_step_hops_into_the_portal_six_notches_wider_than_its_tile() {
    let game = Game::new(sim::start());
    let size = Vec2::new(1280.0, 720.0);
    let mut viewport = Viewport {
        cam: px(game.portal(0).at),
        size,
        scale: zoomed(PortalView::tile(), 7.0) / size.min_element(),
    };
    assert_eq!(game.zoom(&mut viewport, size / 2.0, 0.5, true), None);
    assert_eq!(
        game.zoom(&mut viewport, size / 2.0, 1.0, true),
        Some(Crossing::Enter(0))
    );
}

#[test]
fn a_wheel_step_past_the_hop_is_refused_unless_it_crosses_the_portal_under_the_pointer() {
    let mut game = Game::new(sim::start());
    let size = Vec2::new(1280.0, 720.0);
    let portal = px(game.portal(0).at);
    let near = Viewport {
        cam: portal + Vec2::new(HEX * 2.0, 0.0),
        size,
        scale: zoomed(PortalView::hop(), 0.5) / size.min_element(),
    };
    let mut viewport = near.clone();
    for (screen, crossable) in [(size / 2.0, true), (near.screen(portal), false)] {
        assert_eq!(game.zoom(&mut viewport, screen, 1.0, crossable), None);
        assert_eq!(viewport, near);
    }
    assert_eq!(
        game.zoom(&mut viewport, near.screen(portal), 1.0, true),
        Some(Crossing::Enter(0))
    );
    game.cross(Crossing::Enter(0));
    game.reframe(&mut viewport);
    let mut steps = 0;
    loop {
        let before = viewport.clone();
        assert_eq!(game.zoom(&mut viewport, size / 2.0, 1.0, true), None);
        if viewport == before {
            break;
        }
        steps += 1;
    }
    assert!(steps > 0);
    assert!(viewport.span() > PortalView::hop());
    assert!(zoomed(viewport.span(), -1.0) <= PortalView::hop());
}

#[test]
fn a_wheel_step_outward_is_never_refused_and_crosses_only_its_own_way() {
    let mut game = Game::new(sim::start());
    let size = Vec2::new(1280.0, 720.0);
    let mut viewport = Viewport {
        cam: px(game.portal(0).at),
        size,
        scale: PortalView::hop() / 2.0 / size.min_element(),
    };
    let before = viewport.span();
    assert_eq!(game.zoom(&mut viewport, size / 2.0, -1.0, true), None);
    assert!(viewport.span() > before);
    game.cross(Crossing::Enter(0));
    viewport.scale =
        PortalView::hop() * 2.0 / PortalView::of(game.sim()).scale() / size.min_element();
    let before = viewport.span();
    assert_eq!(game.zoom(&mut viewport, size / 2.0, 1.0, true), None);
    assert!(viewport.span() < before);
}

#[test]
fn a_restore_from_inside_lands_the_overworld_no_closer_than_the_hop_view() {
    let mut game = Game::new(sim::start());
    let size = Vec2::new(1280.0, 720.0);
    let floor = PortalView::hop() / size.min_element();
    let mut viewport = Viewport {
        cam: px(sim::START_PORTAL),
        size,
        scale: floor * 1.5,
    };
    game.cross(Crossing::Enter(0));
    game.reframe(&mut viewport);
    viewport.scale = floor * 1.01;
    game.restore(game.state());
    game.reframe(&mut viewport);
    assert!(!game.inside());
    assert_eq!(viewport.scale, floor);
}

#[test]
fn portal_crossing_sound_fires_once_per_direction_during_a_bounce() {
    let mut game = Game::new(sim::start());
    assert!(game.cross(Crossing::Enter(0)));
    assert_eq!(game.cue.take(), Some(Crossing::Enter(0)));
    assert!(game.cross(Crossing::Exit));
    assert_eq!(game.cue.take(), Some(Crossing::Exit));
    for _ in 0..3 {
        game.cross(Crossing::Enter(0));
        assert_eq!(game.cue.take(), None);
        game.cross(Crossing::Exit);
        assert_eq!(game.cue.take(), None);
    }
    game.advance(0.25);
    game.cross(Crossing::Enter(0));
    assert_eq!(game.cue.take(), Some(Crossing::Enter(0)));
    game.cross(Crossing::Exit);
    assert_eq!(game.cue.take(), Some(Crossing::Exit));
}

#[test]
fn portal_save_rejects_interior_portal_cells() {
    let mut state = Game::new(sim::start()).state();
    assert!(save::decode(&save::encode(&state, "test"), "test").is_ok());
    state.portals[0]
        .as_mut()
        .unwrap()
        .sim
        .portals
        .push(Some(sim::Portal::new(ORIGIN)));
    assert!(save::decode(&save::encode(&state, "test"), "test").is_err());
}

#[test]
fn a_pick_carrying_a_portal_with_the_upgrade_compound_onto_a_source_pops_back_whole() {
    let mut w = lone(
        vec![Glyph::new(GlyphKind::Source, ORIGIN, Direction::East)],
        vec![],
    );
    w.running = false;
    let home = Hex::new(8, 0);
    w.sim.place(&form::source_upgrade().sim(), home);
    w.sim.portals.push(Some(sim::Portal::new(Hex::new(8, 4))));
    w.prev = w.sim.clone();
    let before = w.sim.clone();
    let atom = w
        .sim
        .atom_at(home.add(form::source_upgrade().atoms()[0].0))
        .unwrap();
    w.pick(vec![Id::Portal(0), Id::Atom(atom)]);
    let cell = w.sim.atoms[atom].unwrap().pos;
    lift_at(&mut w, cell);
    w.edit().release(Some(ORIGIN));
    assert_eq!(w.sim, before);
}

#[test]
fn every_upgrade_grab_point_rolls_back_sparse_ids_and_unrelated_bonds_exactly() {
    for grab in 0..5 {
        for dir in Direction::ALL {
            let source = Glyph::new(GlyphKind::Source, ORIGIN, dir);
            for target in source.cells() {
                let mut w = lone(vec![source], vec![]);
                w.running = false;
                let hole = w.sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: Hex::new(-8, 0),
                });
                let home = Hex::new(8, 0);
                w.sim.place(&form::source_upgrade().sim(), home);
                pair(&mut w, Hex::new(-8, 1), BondKind::Single);
                w.sim.consume(&[hole]);
                w.sim.glyphs.push(Some(bonder(dir.step(), dir)));
                let before = serde_json::to_vec(&w.sim).unwrap();
                let at = home.add(form::source_upgrade().atoms()[grab].0);
                lift_at(&mut w, at);
                w.edit().key(KeyCode::KeyD, false);
                w.edit().release(Some(target));
                assert_eq!(serde_json::to_vec(&w.sim).unwrap(), before);
                assert!(w.score.is_none());
            }
        }
    }
}

#[test]
fn pasted_source_upgrades_pay_inventory_only_after_growth_can_succeed() {
    let recipe = form::source_upgrade();
    for stocked in [0, 1, 2] {
        for blocked in [false, true] {
            let mut w = lone(
                vec![Glyph::new(GlyphKind::Source, ORIGIN, Direction::East)],
                vec![],
            );
            if blocked {
                w.sim
                    .arms
                    .push(Arm::new(ArmLength::One, DIRS[0], Direction::East, vec![]));
            }
            if stocked > 0 {
                for item in recipe.sim().bill() {
                    w.sim.receive(item);
                }
                if stocked == 1 {
                    w.sim
                        .inventory
                        .spend_all(&[Item::Atom(AtomKind::Plum)])
                        .unwrap();
                }
            }
            let before = w.sim.clone();
            assert!(w.edit().paste_text(&recipe.to_string()));
            w.edit().release(Some(ORIGIN));
            if stocked == 2 && !blocked {
                assert_eq!(w.sim.glyphs[0].unwrap().kind, GlyphKind::SourceTwo);
                assert_eq!(w.sim.inventory, sim::Inventory::EMPTY);
                assert!(w.score.is_some());
            } else {
                assert_eq!(w.sim, before);
                assert!(w.score.is_none());
            }
        }
    }
}

#[test]
fn a_wrong_compound_dropped_on_the_source_stays_a_compound() {
    let mut w = lone(
        vec![Glyph::new(GlyphKind::Source, ORIGIN, Direction::East)],
        vec![],
    );
    let home = Hex::new(8, 0);
    let mut wrong = form::source_upgrade().sim();
    wrong.atoms[0].as_mut().unwrap().kind = AtomKind::Base;
    w.sim.place(&wrong, home);
    let first = home.add(wrong.atoms[0].unwrap().pos);
    lift_at(&mut w, first);
    w.edit().release(Some(ORIGIN));
    assert_eq!(w.sim.glyphs[0].unwrap().kind, GlyphKind::Source);
    assert_eq!(w.sim.atoms.iter().flatten().count(), 5);
    assert_eq!(w.sim.bonds.len(), 4);
    assert!(w.score.is_none());
}

fn rotating_arm_with_atom(length: ArmLength) -> (Sim, Sim) {
    let mut prev = Sim::empty();
    prev.arms.push(Arm::new(
        length,
        Hex::new(2, 1),
        Direction::SouthWest,
        vec![Instr::Rot(Spin::Cw)],
    ));
    prev.arms[0].holding = true;
    prev.spawn(Atom {
        kind: AtomKind::Base,
        pos: prev.arms[0].hand(),
    });
    let mut cur = prev.clone();
    cur.step();
    (prev, cur)
}

#[test]
fn every_arm_length_draws_its_hand_and_atom_through_its_full_arc() {
    for length in ArmLength::ALL {
        let (prev, cur) = rotating_arm_with_atom(length);
        let reach = |arm: &Arm| px(arm.hand()) - px(arm.pivot);
        let (start, end) = (reach(&prev.arms[0]), reach(&cur.arms[0]));
        assert!((start.length() - px(DIRS[0]).length() * length.cells() as f32).abs() < 1e-3);
        let swing = Swing::from_cell(prev.arms[0].pivot);
        for t in [0.4, 0.55] {
            let f = Frame::between(&prev, &cur, t);
            let expected = Vec2::from_angle(start.angle_to(end) * swing.at(t)).rotate(start);
            assert!((f.arms[0].hand - f.arms[0].pivot).abs_diff_eq(expected, 1e-3));
            assert!(
                f.atoms[0]
                    .unwrap()
                    .abs_diff_eq(f.arms[0].pivot + expected, 1e-3)
            );
            assert_eq!(f.arms[0].ring, RING_CLOSED);
        }
    }
}

#[test]
fn a_long_arms_body_cells_are_all_hit_targets() {
    let arm = Arm::new(
        ArmLength::Three,
        Hex::new(2, -1),
        Direction::NorthWest,
        Vec::new(),
    );
    let expected = arm.cells();
    let mut sim = Sim::empty();
    sim.arms.push(arm);
    let world = World::new(sim);
    assert_eq!(world.view().cells(Id::Arm(0)), expected);
}

#[test]
fn between_ticks_only_the_turn_an_arm_just_ran_sweeps() {
    let mut prev = Sim::empty();
    prev.arms.push(Arm::new(
        ArmLength::One,
        Hex::new(0, 0),
        Direction::East,
        vec![Instr::Pivot(Spin::Cw), Instr::Wait],
    ));
    prev.arms.push(Arm::new(
        ArmLength::One,
        Hex::new(4, 0),
        Direction::East,
        vec![Instr::Rot(Spin::Cw)],
    ));
    prev.arms.push(Arm::new(
        ArmLength::One,
        Hex::new(8, 0),
        Direction::East,
        Vec::new(),
    ));
    for arm in &mut prev.arms {
        arm.holding = true;
        prev.atoms.push(Some(Atom {
            kind: AtomKind::Base,
            pos: arm.hand(),
        }));
    }
    prev.spawn(Atom {
        kind: AtomKind::Base,
        pos: Hex::new(5, -1),
    });
    let far = prev.spawn(Atom {
        kind: AtomKind::Base,
        pos: Hex::new(2, -1),
    });
    prev.bonds.push(sim::Bond {
        a: 0,
        b: far,
        kind: BondKind::Single,
    });
    prev.step();
    let mut cur = prev.clone();
    cur.step();
    assert_eq!(prev.arms[0].pc, 1);
    assert_eq!(cur.arms[1].stall, Some(Stall::Illegal));
    let f = Frame::between(&prev, &cur, 0.5);
    let still = Frame::settled(&prev);
    assert_eq!(f.atoms, still.atoms);
    for (a, b) in f.arms.iter().zip(&still.arms) {
        assert_eq!(a.hand, b.hand);
    }
}

#[test]
fn mid_pivot_the_far_atom_sweeps_about_the_still_hand() {
    let mut prev = Sim::empty();
    prev.arms.push(Arm::new(
        ArmLength::One,
        Hex::new(2, 1),
        Direction::SouthWest,
        vec![Instr::Pivot(Spin::Cw)],
    ));
    prev.arms[0].holding = true;
    let hand = prev.arms[0].hand();
    prev.spawn(Atom {
        kind: AtomKind::Base,
        pos: hand,
    });
    prev.spawn(Atom {
        kind: AtomKind::Base,
        pos: hand.add(DIRS[3]),
    });
    prev.bonds.push(sim::Bond {
        a: 0,
        b: 1,
        kind: BondKind::Single,
    });
    let mut cur = prev.clone();
    cur.step();
    let (start, end) = (px(DIRS[3]), px(DIRS[4]));
    let swing = Swing::from_cell(prev.arms[0].pivot);
    for t in [0.4, 0.55] {
        let f = Frame::between(&prev, &cur, t);
        let expected = Vec2::from_angle(start.angle_to(end) * swing.at(t)).rotate(start);
        assert_eq!(f.arms[0].hand, px(hand));
        assert_eq!(f.atoms[0], Some(px(hand)));
        assert!(f.atoms[1].unwrap().abs_diff_eq(px(hand) + expected, 1e-3));
        assert!(!f.atoms[1].unwrap().abs_diff_eq(px(hand) + start, 1e-3));
    }
}

#[test]
fn what_a_glyph_makes_appears_only_when_the_transition_ends() {
    let mut prev = Sim::empty();
    prev.glyphs.push(Some(Glyph::new(
        GlyphKind::Source,
        Hex::new(0, 0),
        Direction::East,
    )));
    let mut cur = prev.clone();
    cur.step();
    assert!(Frame::between(&prev, &cur, 0.99).atoms.is_empty());
    assert_eq!(
        Frame::between(&prev, &cur, 1.0).atoms,
        vec![Some(px(Hex::new(0, 0)))]
    );
}

#[test]
fn a_grab_closes_the_ring_over_the_transition() {
    let mut prev = Sim::empty();
    prev.arms.push(Arm::new(
        ArmLength::One,
        Hex::new(0, 0),
        Direction::East,
        vec![Instr::Grab],
    ));
    prev.spawn(Atom {
        kind: AtomKind::Base,
        pos: Hex::new(1, 0),
    });
    let mut cur = prev.clone();
    cur.step();
    let swing = Swing::from_cell(Hex::new(0, 0));
    let ring = |t| Frame::between(&prev, &cur, t).arms[0].ring;
    assert_eq!(ring(0.0), RING_OPEN);
    let creeping = swing.release / 2.0;
    assert!(ring(creeping) > RING_OPEN + (RING_CLOSED - RING_OPEN) * creeping);
    let running = swing.release + swing.run / 2.0;
    assert!(ring(running) < RING_OPEN && ring(running) > RING_CLOSED);
    let clenched = (1..100)
        .map(|i| ring(i as f32 / 100.0))
        .fold(f32::MAX, f32::min);
    assert!(clenched < RING_CLOSED);
    assert_eq!(ring(1.0), RING_CLOSED);
}

const OVERSHOOT_LEAST: f32 = 1.04;

const OVERSHOOT_MOST: f32 = 1.16;

const VISIBLE_BOUNCE: f32 = 1.01;

fn patch() -> Vec<Hex> {
    (-4..4)
        .flat_map(|q| (-4..4).map(move |r| Hex::new(q, r)))
        .collect()
}

fn family() -> Vec<Swing> {
    let mut all = vec![SWING];
    all.extend(patch().into_iter().map(Swing::from_cell));
    all
}

#[test]
fn a_cell_keeps_its_swing_and_a_patch_has_no_two_alike() {
    assert_eq!(
        Swing::from_cell(Hex::new(2, -3)),
        Swing {
            creep: 0.1640625,
            release: 0.2734375,
            run: 0.2509375,
            half_bounces: 6,
            decay: 3.515625,
        }
    );
    let swings: Vec<Swing> = patch().into_iter().map(Swing::from_cell).collect();
    for (i, a) in swings.iter().enumerate() {
        for b in &swings[i + 1..] {
            assert_ne!(a, b);
        }
    }
    let span = |f: fn(&Swing) -> f32| {
        let v: Vec<f32> = swings.iter().map(f).collect();
        v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)
    };
    assert!(span(|s| s.creep) > SPREAD.creep);
    assert!(span(|s| s.release) > SPREAD.release);
    assert!(span(|s| s.run) > SPREAD.run);
    assert!(span(|s| s.decay) > SPREAD.decay);
    assert_eq!(
        span(|s| s.half_bounces as f32),
        2.0 * SPREAD.half_bounces as f32
    );
}

#[test]
fn every_swing_creeps_lets_go_overshoots_and_settles_exactly() {
    for q in -8..8 {
        for r in -8..8 {
            let swing = Swing::from_cell(Hex::new(q, r));
            assert_eq!(swing.at(1.0), 1.0);
            assert_eq!(swing.at(1.23), 1.0);
        }
    }
    for swing in family() {
        assert_eq!(swing.at(0.0), 0.0);
        let samples: Vec<f32> = (1..1000).map(|i| swing.at(i as f32 / 1000.0)).collect();
        let released = (swing.release * 1000.0) as usize;
        for (i, s) in samples.iter().enumerate().take(released) {
            assert!(
                *s > 0.0 && *s < (i + 1) as f32 / 1000.0,
                "{swing:?} creep at {i}: {s}"
            );
        }
        let peak = samples.iter().cloned().fold(0.0, f32::max);
        assert!(
            peak > OVERSHOOT_LEAST && peak < OVERSHOOT_MOST,
            "{swing:?} overshoot {peak}"
        );
        let first_crossing = samples.iter().position(|s| *s >= 1.0).unwrap();
        let sign_changes = samples[first_crossing..]
            .windows(2)
            .filter(|w| (w[0] - 1.0).signum() != (w[1] - 1.0).signum())
            .count();
        assert!(sign_changes >= 2, "{swing:?} {sign_changes} sign changes");
        let bounces = samples[first_crossing..]
            .windows(3)
            .filter(|w| w[1] > w[0] && w[1] > w[2] && w[1] > VISIBLE_BOUNCE)
            .count();
        assert!(bounces >= 2, "{swing:?} {bounces} visible bounces");
    }
}

#[test]
fn the_centre_swing_holds_its_golden_shape() {
    let golden = [
        0.02344, 0.12656, 0.3625, 0.7875, 1.07547, 0.98219, 0.98985, 1.01396,
    ];
    for (i, g) in golden.iter().enumerate() {
        let t = (2 * i + 1) as f32 / 16.0;
        assert!(
            (SWING.at(t) - g).abs() < 1e-4,
            "swing({t}) = {} not {g}",
            SWING.at(t)
        );
    }
}

fn held_dir(w: &World) -> Direction {
    match &w.focus {
        Some(Focus::Hold { set, .. }) => set.arms[0].dir,
        other => panic!("not holding: {other:?}"),
    }
}

#[test]
fn a_drag_from_a_non_anchor_slot_moves_the_glyph_and_keeps_that_slot_under_the_cursor() {
    let bonder = bonder(Hex::new(1, 1), Direction::SouthWest);
    let mut w = lone(vec![bonder], vec![]);
    let slot = bonder.slots().nth(1).unwrap();
    assert_ne!(slot, bonder.at);
    let to = Hex::new(-4, 3);
    drag(&mut w, slot, to);
    let moved = w.sim.glyphs[0].unwrap();
    assert_eq!(moved.slots().nth(1), Some(to));
    assert_eq!(moved.at, to.add(bonder.at.sub(slot)));
    assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
}

#[test]
fn an_edge_grab_pins_the_whole_pick_through_zoom_motion_and_interrupted_turns() {
    for scale in [0.125, 1.0, 8.0] {
        for group in [false, true] {
            for slot in [0, 1] {
                let glyph = bonder(Hex::new(3, -2), Direction::NorthWest);
                let mut w = lone(vec![glyph], vec![]);
                w.running = false;
                if group {
                    w.sim.arms.push(Arm::new(
                        ArmLength::One,
                        Hex::new(5, -2),
                        Direction::East,
                        vec![],
                    ));
                    w.sim.spawn(Atom {
                        kind: AtomKind::Base,
                        pos: Hex::new(5, -3),
                    });
                    w.prev = w.sim.clone();
                    w.pick(vec![Id::Glyph(0), Id::Arm(0), Id::Atom(0)]);
                }
                let viewport = Viewport {
                    cam: Vec2::new(33.0, -27.0),
                    size: Vec2::new(1280.0, 720.0),
                    scale,
                };
                let grab = px(glyph.slots().nth(slot).unwrap()) + Vec2::new(HEX * 0.7, 0.0);
                let screen = viewport.screen(grab);
                let original = held_poses(&w.sim, Vec2::ZERO);
                let mut gesture = w.press(screen, viewport.world(screen));
                for delta in [Vec2::new(DRAG_PX * 2.0, 0.0), Vec2::new(47.0, -31.0)] {
                    let pointer = viewport.world(screen + delta);
                    w.pointer = Some(pointer);
                    w.drag(&mut gesture, screen + delta);
                    let poses = w.view().facing_poses(TurnTarget::Held, pointer);
                    assert_eq!(poses.len(), original.len());
                    for (pose, before) in poses.iter().zip(&original) {
                        assert!(pose.at.distance(before.at + pointer - grab) < 1e-3);
                    }
                }
                for key in [KeyCode::KeyD, KeyCode::KeyD, KeyCode::KeyA] {
                    w.edit().key(key, false);
                    for dt in [0.0, w.period * TURN_MOTION * 0.23] {
                        w.edit().advance(dt);
                        let pointer = w.pointer.unwrap() + Vec2::new(1.3, -0.7);
                        w.pointer = Some(pointer);
                        let poses = w.view().facing_poses(TurnTarget::Held, pointer);
                        let angle = poses[0].angle - original[0].angle;
                        for (pose, before) in poses.iter().zip(&original) {
                            let expected =
                                pointer + Vec2::from_angle(angle).rotate(before.at - grab);
                            assert!(pose.at.distance(expected) < 1e-3, "{pose:?} != {expected}");
                        }
                    }
                }
                let dt = w.period;
                w.edit().advance(dt);
                let pointer = w.pointer.unwrap();
                let poses = w.view().facing_poses(TurnTarget::Held, pointer);
                for (pose, before) in poses.iter().zip(&original) {
                    let expected =
                        pointer + Vec2::from_angle(spin_angle(Spin::Cw)).rotate(before.at - grab);
                    assert!(pose.at.distance(expected) < 1e-3);
                }
                w.edit().key(KeyCode::Escape, false);
                w.edit()
                    .lift(fresh(Item::Machine(Machine::Arm(ArmLength::One))));
                assert_eq!(
                    w.view().facing_poses(TurnTarget::Held, pointer)[0].at,
                    pointer
                );
            }
        }
    }
}

#[test]
fn a_machine_drag_across_three_cells_draws_one_sprite_at_each_raw_pointer_position() {
    let from = Hex::new(-1, 0);
    let mut w = lone(vec![bonder(from, Direction::East)], vec![]);
    w.running = false;
    let mut gesture = w.press(px(from), px(from));
    let points = [
        px(from) + Vec2::new(DRAG_PX * 2.0, 0.0),
        px(from).lerp(px(Hex::new(0, 0)), 0.5),
        px(Hex::new(0, 0)).lerp(px(Hex::new(1, 0)), 0.5),
        px(Hex::new(1, 0)).lerp(px(Hex::new(2, 0)), 0.5),
    ];
    for pointer in points {
        w.pointer = Some(pointer);
        w.drag(&mut gesture, pointer);
        let Some(Focus::Hold { set, .. }) = &w.focus else {
            panic!("the machine is not held")
        };
        let poses = held_poses(set, pointer);
        assert_eq!(poses.len(), 1);
        assert_eq!(poses[0].at, pointer);
    }
    let between = points[2];
    assert_ne!(between, px(hex_at(between)));
}

#[test]
fn the_origin_cell_draws_no_machine_while_its_machine_is_held() {
    let mut w = lone(vec![bonder(ORIGIN, Direction::East)], vec![]);
    w.running = false;
    let mut gesture = w.press(px(ORIGIN), px(ORIGIN));
    let pointer = px(Hex::new(2, 0)) + Vec2::new(7.0, 3.0);
    w.pointer = Some(pointer);
    w.drag(&mut gesture, pointer);
    assert_eq!(w.shown().glyphs, [None]);
    let Some(Focus::Hold { set, .. }) = &w.focus else {
        panic!("the machine is not held")
    };
    assert_eq!(held_poses(set, pointer).len(), 1);
    assert!(w.shown().ids().all(|id| w.view().anchor(id) != ORIGIN));
}

#[test]
fn a_refused_machine_drop_restores_the_world_byte_for_byte() {
    let mover = bonder(ORIGIN, Direction::East);
    let other = bonder(Hex::new(2, 0), Direction::East);
    let mut w = lone(vec![mover, other], vec![]);
    w.running = false;
    let before = w.sim.clone();
    let mut gesture = w.press(px(ORIGIN), px(ORIGIN));
    let pointer = px(Hex::new(1, 0)) + Vec2::new(8.0, 2.0);
    w.pointer = Some(pointer);
    w.drag(&mut gesture, pointer);
    assert_ne!(w.sim, before);
    w.edit().release(Some(Hex::new(1, 0)));
    assert_eq!(w.sim, before);
    assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
}

#[test]
fn a_drag_from_an_empty_cell_moves_nothing() {
    let bonder = bonder(ORIGIN, Direction::East);
    let arm = Arm::new(ArmLength::One, Hex::new(4, 0), Direction::East, vec![]);
    let mut w = lone(vec![bonder], vec![arm.clone()]);
    drag(&mut w, Hex::new(0, 3), Hex::new(-4, 4));
    assert_eq!(w.sim.glyphs, vec![Some(bonder)]);
    assert_eq!(w.sim.arms, vec![arm]);
    assert!(w.focus.is_none() && w.down.is_none());
}

#[test]
fn an_arm_is_grabbed_by_its_hand_cell_and_that_cell_lands_under_the_cursor() {
    let arm = Arm::new(ArmLength::One, Hex::new(2, -1), Direction::West, vec![]);
    let mut w = lone(vec![], vec![arm.clone()]);
    let to = Hex::new(0, 5);
    drag(&mut w, arm.hand(), to);
    assert_eq!(w.sim.arms[0].hand(), to);
    assert_eq!(w.sim.arms[0].pivot, to.add(arm.pivot.sub(arm.hand())));
}

#[test]
fn turning_while_held_keeps_the_grabbed_slot_under_the_cursor() {
    let bonder = bonder(Hex::new(3, -2), Direction::NorthWest);
    let mut w = lone(vec![bonder], vec![]);
    let slot = bonder.slots().nth(1).unwrap();
    let mut gesture = w.press(px(slot), px(slot));
    w.drag(&mut gesture, px(slot) + Vec2::new(DRAG_PX * 2.0, 0.0));
    w.edit().key(KeyCode::KeyA, false);
    w.edit().key(KeyCode::KeyA, false);
    w.edit().key(KeyCode::KeyD, false);
    let to = Hex::new(-1, -1);
    w.edit().release(Some(to));
    let moved = w.sim.glyphs[0].unwrap();
    assert_eq!(moved.dir, Direction::West);
    assert_eq!(moved.slots().nth(1), Some(to));
}

#[test]
fn a_frame_sampled_mid_sweep_draws_a_placed_sprite_strictly_between_rest_angles() {
    let mut w = lone(vec![bonder(ORIGIN, Direction::East)], vec![]);
    w.running = false;
    w.since = w.period;
    w.focus = picked(&[Id::Glyph(0)]);
    let start = facing(Direction::East);
    let end = facing(Direction::SouthEast);
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.sim.glyphs[0].unwrap().dir, Direction::SouthEast);
    assert_eq!(w.turn_phase(), 0.0);
    let dt = w.period * TURN_MOTION * 0.3;
    w.edit().advance(dt);
    let angle = w
        .view()
        .facing_poses(TurnTarget::Board(Id::Glyph(0)), px(ORIGIN))[0]
        .angle;
    assert!(end < angle && angle < start, "{end} < {angle} < {start}");
}

#[test]
fn a_held_machine_turn_changes_its_state_before_its_sprite_finishes_sweeping() {
    let mut w = lone(vec![bonder(ORIGIN, Direction::East)], vec![]);
    w.running = false;
    w.since = w.period * 0.4;
    let mut gesture = w.press(px(ORIGIN), px(ORIGIN));
    let pointer = px(ORIGIN) + Vec2::new(DRAG_PX * 2.0, 0.0);
    w.pointer = Some(pointer);
    w.drag(&mut gesture, pointer);
    assert!(w.has_rollback());
    w.edit().key(KeyCode::KeyD, false);
    assert!((w.board_phase() - 0.4).abs() < 1e-5);
    let Some(Focus::Hold { set, .. }) = &w.focus else {
        panic!("the machine is not held")
    };
    assert_eq!(set.glyphs[0].unwrap().dir, Direction::SouthEast);
    assert_eq!(w.turn_phase(), 0.0);
    let start = facing(Direction::East);
    let end = facing(Direction::SouthEast);
    let dt = w.period * TURN_MOTION * 0.3;
    w.edit().advance(dt);
    let angle = w.view().facing_poses(TurnTarget::Held, pointer)[0].angle;
    assert!(end < angle && angle < start, "{end} < {angle} < {start}");
    let dt = w.period * TURN_MOTION;
    w.edit().advance(dt);
    assert!((w.since - w.period * 0.4).abs() < 1e-5);
}

#[test]
fn a_machine_turn_follows_the_twist_not_the_arm_swing() {
    assert_eq!(TWIST.at(0.0), 0.0);
    assert_eq!(TWIST.at(1.0), 1.0);
    assert_eq!(TWIST.at(1.5), 1.0);
    assert!(
        (0..=100)
            .map(|i| TWIST.at(i as f32 / 100.0))
            .any(|e| e > 1.0)
    );
    let mut w = lone(vec![bonder(ORIGIN, Direction::East)], vec![]);
    w.running = false;
    w.since = w.period;
    w.focus = picked(&[Id::Glyph(0)]);
    w.edit().key(KeyCode::KeyD, false);
    let turn = w.turn.as_ref().unwrap();
    for i in 1..10 {
        let t = i as f32 / 10.0;
        assert_eq!(turn.progress(t), TWIST.at(t));
        assert_ne!(turn.progress(t), Swing::from_cell(ORIGIN).at(t));
    }
}

#[test]
fn six_turn_presses_land_the_sprite_exactly_on_its_start_angle() {
    let mut w = lone(vec![bonder(ORIGIN, Direction::East)], vec![]);
    w.running = false;
    w.since = w.period;
    w.focus = picked(&[Id::Glyph(0)]);
    let start = facing(Direction::East);
    for _ in 0..6 {
        w.edit().key(KeyCode::KeyD, false);
    }
    assert_eq!(w.sim.glyphs[0].unwrap().dir, Direction::East);
    let dt = w.period * TURN_MOTION;
    w.edit().advance(dt);
    assert!(w.turn.is_none());
    let angle = w
        .view()
        .facing_poses(TurnTarget::Board(Id::Glyph(0)), px(ORIGIN))[0]
        .angle;
    assert_eq!(angle, start);
}

#[test]
fn an_editor_turn_during_an_arm_sweep_finishes_at_the_new_simulation_facing() {
    let mut w = lone(
        vec![],
        vec![Arm::new(ArmLength::One, ORIGIN, Direction::East, vec![])],
    );
    w.running = false;
    w.sim.arms[0].pivot = DIRS[0];
    w.sim.arms[0].dir = Direction::SouthEast;
    w.since = w.period * 0.3;
    w.focus = picked(&[Id::Arm(0)]);
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.sim.arms[0].dir, Direction::SouthWest);
    let turn = w.turn.as_ref().unwrap();
    assert!((turn.from[0].angle + turn.angle - facing(Direction::SouthWest)).abs() < 1e-5);
    assert_eq!(turn.poses(1.0, px(DIRS[0]))[0].at, px(DIRS[0]));
    let dt = w.period * TURN_MOTION;
    w.edit().advance(dt);
    let angle = w
        .view()
        .facing_poses(TurnTarget::Board(Id::Arm(0)), px(DIRS[0]))[0]
        .angle;
    assert_eq!(angle, facing(Direction::SouthWest));
}

#[test]
fn an_anchor_under_the_cursor_wins_over_a_body_cell() {
    let bonder = bonder(Hex::new(1, 0), Direction::East);
    let arm = Arm::new(ArmLength::One, ORIGIN, Direction::East, vec![]);
    assert_eq!(arm.hand(), bonder.at);
    assert_eq!(
        hit(&lone(vec![bonder], vec![arm.clone()]), px(bonder.at)),
        Some(Id::Glyph(0))
    );
    assert_eq!(
        hit(&lone(vec![bonder], vec![arm]), px(ORIGIN)),
        Some(Id::Arm(0))
    );
}

#[test]
fn overlapping_arm_hands_pick_by_position_in_every_storage_order() {
    let left = Arm::new(ArmLength::One, DIRS[3], Direction::East, vec![]);
    let right = Arm::new(ArmLength::One, DIRS[0], Direction::West, vec![]);
    assert_eq!(left.hand(), ORIGIN);
    assert_eq!(right.hand(), ORIGIN);
    for arms in [vec![left.clone(), right.clone()], vec![right, left]] {
        let w = lone(vec![], arms);
        assert_eq!(w.view().anchor(hit(&w, px(ORIGIN)).unwrap()), DIRS[3]);
    }
}

fn atom_over_machine(reverse_atoms: bool, reverse_glyphs: bool) -> World {
    let near_atom = Some(Atom {
        kind: AtomKind::Base,
        pos: ORIGIN,
    });
    let far_atom = Some(Atom {
        kind: AtomKind::Amber,
        pos: Hex::new(8, 8),
    });
    let near_glyph = Some(bonder(ORIGIN, Direction::East));
    let far_glyph = Some(bonder(Hex::new(-8, -8), Direction::East));
    let mut sim = Sim::empty();
    sim.atoms = if reverse_atoms {
        vec![far_atom, near_atom]
    } else {
        vec![near_atom, far_atom]
    };
    sim.glyphs = if reverse_glyphs {
        vec![far_glyph, near_glyph]
    } else {
        vec![near_glyph, far_glyph]
    };
    World::new(sim)
}

#[test]
fn an_atom_body_and_the_rest_of_its_machine_cell_pick_the_same_targets_the_hover_outlines_in_every_storage_order()
 {
    let centre = px(ORIGIN);
    let corner = centre + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
    assert_eq!(hex_at(corner), ORIGIN);
    for reverse_atoms in [false, true] {
        for reverse_glyphs in [false, true] {
            let mut w = atom_over_machine(reverse_atoms, reverse_glyphs);
            let hovered = hit(&w, centre).unwrap();
            assert!(matches!(hovered, Id::Atom(_)));
            assert_eq!(w.view().anchor(hovered), ORIGIN);
            let mut gesture = w.press(centre, centre);
            assert!(w.picks(hovered));
            assert!(matches!(w.down, Some(Press::Atom { id, .. }) if Id::Atom(id) == hovered));
            w.drag(&mut gesture, centre + Vec2::new(DRAG_PX * 2.0, 0.0));
            assert!(matches!(
                &w.focus,
                Some(Focus::Hold {
                    set,
                    back: Back::Pick { pick, .. },
                    ..
                }) if *pick == [hovered] && set.atoms.iter().flatten().any(|atom| atom.pos == ORIGIN)
            ));
            assert_eq!(w.sim.glyphs.iter().flatten().count(), 2);

            let mut w = atom_over_machine(reverse_atoms, reverse_glyphs);
            let hovered = hit(&w, corner).unwrap();
            assert!(matches!(hovered, Id::Glyph(_)));
            assert_eq!(w.view().anchor(hovered), ORIGIN);
            let mut gesture = w.press(corner, corner);
            assert!(w.picks(hovered));
            assert!(matches!(w.down, Some(Press::Cell { .. })));
            w.drag(&mut gesture, corner + Vec2::new(DRAG_PX * 2.0, 0.0));
            assert!(matches!(
                w.focus,
                Some(Focus::Hold {
                    back: Back::Pick { .. },
                    ..
                })
            ));
            assert_eq!(w.sim.atoms.iter().flatten().count(), 2);
        }
    }
}

#[test]
fn an_atom_over_a_machine_raises_the_card_selected_by_the_point_aware_target() {
    let centre = px(ORIGIN);
    let corner = centre + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
    for reverse_atoms in [false, true] {
        for reverse_glyphs in [false, true] {
            let mut w = atom_over_machine(reverse_atoms, reverse_glyphs);
            let item = {
                let frame = Frame::between(&w.prev, w.shown(), w.phase());
                w.view().target_item(centre, &frame)
            };
            w.set_hover(item);
            assert_eq!(
                w.hover,
                Some(Item::Machine(Machine::Glyph(GlyphKind::Source)))
            );
            let item = {
                let frame = Frame::between(&w.prev, w.shown(), w.phase());
                w.view().target_item(corner, &frame)
            };
            w.set_hover(item);
            assert_eq!(
                w.hover,
                Some(Item::Machine(Machine::Glyph(GlyphKind::Bonder)))
            );
        }
    }
}

#[test]
fn a_lone_atom_or_machine_owns_its_whole_cell() {
    let point = px(ORIGIN) + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
    let mut atom = Sim::empty();
    atom.atoms.push(Some(Atom {
        kind: AtomKind::Base,
        pos: ORIGIN,
    }));
    assert_eq!(hit(&World::new(atom), point), Some(Id::Atom(0)));
    assert_eq!(
        hit(&lone(vec![bonder(ORIGIN, Direction::East)], vec![]), point),
        Some(Id::Glyph(0))
    );
}

#[test]
fn a_moving_atoms_drawn_body_wins_over_the_machine_beneath_it() {
    let mut prev = Sim::empty();
    prev.glyphs.push(Some(bonder(ORIGIN, Direction::East)));
    let mut arm = Arm::new(ArmLength::One, DIRS[3], Direction::East, vec![]);
    arm.holding = true;
    prev.arms.push(arm);
    prev.atoms.push(Some(Atom {
        kind: AtomKind::Base,
        pos: ORIGIN,
    }));
    let mut sim = prev.clone();
    sim.arms[0].pivot = ORIGIN;
    sim.atoms[0].as_mut().unwrap().pos = DIRS[0];
    let mut w = World::new(sim);
    w.prev = prev;
    w.since = w.period * 0.1;
    let drawn = Frame::between(&w.prev, w.shown(), w.phase()).atoms[0].unwrap();
    assert_eq!(hit(&w, drawn), Some(Id::Atom(0)));
    assert!(matches!(
        hit(&w, px(DIRS[0])),
        Some(Id::Arm(_) | Id::Glyph(_))
    ));
    let mut gesture = w.press(drawn, drawn);
    w.drag(&mut gesture, drawn + Vec2::new(DRAG_PX * 2.0, 0.0));
    let grabbed = [Some(Atom {
        kind: AtomKind::Base,
        pos: ORIGIN,
    })];
    assert!(
        matches!(&w.focus, Some(Focus::Hold { set, back: Back::Pick { pick, .. }, .. }) if *pick == [Id::Atom(0)] && set.atoms == grabbed)
    );
}

#[test]
fn consuming_a_pressed_atom_cancels_the_drag_before_its_slot_is_reused() {
    let mut w = World::new(fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Amber))).sim);
    let mut gesture = w.press(px(ORIGIN), px(ORIGIN));
    assert!(matches!(w.down, Some(Press::Atom { id: 0, .. })));
    w.edit().step();
    assert_eq!(
        w.sim.atoms[0],
        Some(Atom {
            kind: AtomKind::Amber,
            pos: ORIGIN,
        })
    );
    w.drag(&mut gesture, px(ORIGIN) + Vec2::new(DRAG_PX * 2.0, 0.0));
    assert!(w.down.is_none());
    assert!(!matches!(w.focus, Some(Focus::Hold { .. })));
}

#[test]
fn a_consumed_slot_cannot_borrow_its_previous_atoms_drawn_body() {
    let mut w = World::new(fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Amber))).sim);
    w.edit().step();
    w.since = w.period * 0.1;
    assert_eq!(hit(&w, px(ORIGIN)), Some(Id::Glyph(0)));
    w.since = w.period;
    assert_eq!(hit(&w, px(ORIGIN)), Some(Id::Atom(0)));

    let mut replay = World::new(fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Amber))).sim);
    replay.running = false;
    replay.edit().key(KeyCode::KeyG, false);
    replay.edit().key(KeyCode::KeyG, false);
    replay.edit().key(KeyCode::KeyS, false);
    assert_eq!(replay.prev, *replay.shown());
    assert_eq!(hit(&replay, px(ORIGIN)), Some(Id::Atom(0)));
}

#[test]
fn changing_the_preview_cancels_a_pending_atom_press() {
    let mut w = World::new(fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Amber))).sim);
    w.running = false;
    w.press(px(ORIGIN), px(ORIGIN));
    w.edit().key(KeyCode::KeyG, false);
    assert!(w.down.is_none());
    w.press(px(ORIGIN), px(ORIGIN));
    w.edit().key(KeyCode::KeyS, false);
    assert!(w.down.is_none());
    w.press(px(ORIGIN), px(ORIGIN));
    w.edit().key(KeyCode::KeyG, false);
    w.press(px(ORIGIN), px(ORIGIN));
    w.edit().key(KeyCode::Space, false);
    assert!(w.down.is_none());
}

#[test]
fn a_click_on_a_body_cell_focuses_the_machine_without_moving_it() {
    let bonder = bonder(Hex::new(2, 2), Direction::SouthEast);
    let mut w = lone(vec![bonder], vec![]);
    let slot = bonder.slots().nth(1).unwrap();
    let mut gesture = w.press(px(slot), px(slot));
    w.drag(&mut gesture, px(slot) + Vec2::new(DRAG_PX / 2.0, 0.0));
    w.edit().release(Some(slot));
    assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
    assert_eq!(w.sim.glyphs, vec![Some(bonder)]);
}

fn cluster() -> World {
    let source = Glyph::new(GlyphKind::Source, Hex::new(2, 3), Direction::East);
    let mut w = lone(
        vec![bonder(ORIGIN, Direction::East), source],
        vec![
            Arm::new(
                ArmLength::One,
                Hex::new(3, 0),
                Direction::West,
                vec![Instr::Grab, Instr::Rot(Spin::Cw)],
            ),
            Arm::new(ArmLength::One, Hex::new(-3, 0), Direction::East, vec![]),
        ],
    );
    stock_consumables(&mut w);
    stocked(&mut w, Machine::Arm(ArmLength::One), sim::DEFAULT_CAP);
    stocked(&mut w, Machine::Glyph(GlyphKind::Bonder), sim::DEFAULT_CAP);
    w
}

const CORNER_A: Hex = Hex::new(-1, -1);

const CORNER_B: Hex = Hex::new(2, 1);

const INSIDE: [Id; 2] = [Id::Arm(0), Id::Glyph(0)];

#[test]
fn the_marquee_picks_every_machine_with_a_body_cell_inside_and_none_outside() {
    let w = cluster();
    assert_eq!(w.sim.arms[0].hand(), Hex::new(2, 0));
    assert_eq!(w.sim.arms[1].hand(), Hex::new(-2, 0));
    assert_eq!(w.view().marquee(px(CORNER_A), px(CORNER_B)), INSIDE);
    assert_eq!(w.view().marquee(px(CORNER_B), px(CORNER_A)), INSIDE);
}

#[test]
fn a_drag_from_empty_ground_selects_and_a_click_on_empty_ground_clears() {
    let mut w = cluster();
    let before = w.sim.clone();
    drag(&mut w, CORNER_A, CORNER_B);
    assert_eq!(w.focus, picked(&INSIDE));
    assert_eq!(w.sim, before);
    w.press(px(CORNER_A), px(CORNER_A));
    w.edit().release(Some(CORNER_A));
    assert_eq!(w.focus, None);
    assert_eq!(w.sim, before);
}

#[test]
fn holding_a_selected_machine_lifts_the_set_and_letting_go_moves_it_by_the_cursor_delta() {
    let mut w = cluster();
    w.pick(INSIDE.to_vec());
    let before = w.sim.clone();
    let grab = Hex::new(2, 0);
    let to = Hex::new(-2, 4);
    drag(&mut w, grab, to);
    let delta = to.sub(grab);
    assert_eq!(w.sim.arms[0].pivot, before.arms[0].pivot.add(delta));
    assert_eq!(w.sim.arms[0].dir, before.arms[0].dir);
    assert_eq!(w.sim.arms[0].tape, before.arms[0].tape);
    assert_eq!(
        w.sim.glyphs[0].unwrap().at,
        before.glyphs[0].unwrap().at.add(delta)
    );
    assert_eq!(w.sim.arms[1], before.arms[1]);
    assert_eq!(w.sim.glyphs[1], before.glyphs[1]);
    assert_eq!(w.focus, picked(&INSIDE));
}

#[test]
fn a_press_on_an_unselected_arm_focuses_it_alone_and_a_press_on_the_ground_starts_a_marquee() {
    let mut w = cluster();
    w.pick(INSIDE.to_vec());
    let lone_arm = w.sim.arms[1].pivot;
    let mut gesture = w.press(px(lone_arm), px(lone_arm));
    assert_eq!(w.focus, Some(Focus::Tape { arm: 1, cursor: 0 }));
    w.drag(&mut gesture, px(lone_arm) + Vec2::new(DRAG_PX * 2.0, 0.0));
    assert!(
        matches!(&w.focus, Some(Focus::Hold { set, back: Back::Pick { pick, .. }, .. }) if set.arms.len() == 1 && *pick == [Id::Arm(1)])
    );
    w.edit().release(None);
    w.pick(INSIDE.to_vec());
    let mut gesture = w.press(px(CORNER_A), px(CORNER_A));
    w.drag(&mut gesture, px(CORNER_A) + Vec2::new(DRAG_PX * 2.0, 0.0));
    assert!(matches!(w.down, Some(Press::Marquee { .. })));
    assert!(!matches!(w.focus, Some(Focus::Hold { .. })));
}

fn offsets(w: &World, ids: &[Id]) -> Vec<(Hex, Direction)> {
    ids.iter()
        .map(|id| (w.view().anchor(*id), w.view().dir(*id)))
        .collect()
}

#[test]
fn a_rotated_array_keeps_every_pairwise_offset_up_to_rotation_and_advances_every_orientation() {
    let mut w = cluster();
    w.pick(INSIDE.to_vec());
    let before = offsets(&w, &INSIDE);
    let grab = ORIGIN;
    let mut gesture = w.press(px(grab), px(grab));
    w.drag(&mut gesture, px(grab) + Vec2::new(DRAG_PX * 2.0, 0.0));
    w.edit().key(KeyCode::KeyD, false);
    w.edit().key(KeyCode::KeyD, false);
    let to = Hex::new(4, -3);
    w.edit().release(Some(to));
    let after = offsets(&w, &INSIDE);
    for (i, (at_i, dir_i)) in before.iter().enumerate() {
        assert_eq!(after[i].1, dir_i.rotated(2));
        assert_eq!(after[i].0, to.add(at_i.sub(grab).turned(2)));
        for (j, (at_j, _)) in before.iter().enumerate() {
            assert_eq!(after[j].0.sub(after[i].0), at_j.sub(*at_i).turned(2));
        }
    }
    assert_eq!(w.focus, picked(&INSIDE));
}

#[test]
fn one_move_driven_blueprint_pasted_at_all_six_turns_reaches_rotated_cells_tick_for_tick() {
    let tape = vec![
        Instr::Move(Direction::East),
        Instr::Move(Direction::SouthEast),
        Instr::Move(Direction::SouthEast),
        Instr::Move(Direction::NorthEast),
        Instr::Move(Direction::NorthWest),
    ];
    let mut blueprint = Sim::empty();
    blueprint.arms.push(Arm::new(
        ArmLength::One,
        ORIGIN,
        Direction::East,
        tape.clone(),
    ));
    let placements = [
        Hex::new(-30, 0),
        Hex::new(-18, 0),
        Hex::new(-6, 0),
        Hex::new(6, 0),
        Hex::new(18, 0),
        Hex::new(30, 0),
    ];
    let mut sim = Sim::empty();
    for (facing, placement) in placements.iter().enumerate() {
        let mut pasted = blueprint.clone();
        for _ in 0..facing {
            turn(&mut pasted, Spin::Cw);
        }
        assert_eq!(pasted.arms[0].tape, tape);
        sim.place(&pasted, *placement);
    }
    for tick in 0..=tape.len() {
        let original = sim.arms[0].pivot.sub(placements[0]);
        for (facing, (arm, placement)) in sim.arms.iter().zip(placements).enumerate() {
            assert_eq!(
                arm.pivot.sub(placement),
                original.turned(facing),
                "turn {facing}, tick {tick}"
            );
        }
        if tick < tape.len() {
            sim.step();
        }
    }
}

#[test]
fn turning_a_placed_arm_turns_its_future_moves_without_rewriting_its_tape() {
    let tape = vec![Instr::Move(Direction::East)];
    let mut w = lone(
        vec![],
        vec![Arm::new(
            ArmLength::One,
            ORIGIN,
            Direction::East,
            tape.clone(),
        )],
    );
    w.pick(vec![Id::Arm(0)]);
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.sim.arms[0].dir, Direction::SouthEast);
    assert_eq!(w.sim.arms[0].tape, tape);
    w.edit().step();
    assert_eq!(w.sim.arms[0].pivot, DIRS[1]);
}

#[test]
fn escape_while_holding_puts_the_set_back_untouched() {
    let mut w = cluster();
    w.pointer = Some(px(Hex::new(5, 5)));
    w.pick(INSIDE.to_vec());
    let before = w.sim.clone();
    let mut gesture = w.press(px(ORIGIN), px(ORIGIN));
    w.drag(&mut gesture, px(ORIGIN) + Vec2::new(DRAG_PX * 2.0, 0.0));
    w.edit().key(KeyCode::KeyD, false);
    w.edit().key(KeyCode::Escape, false);
    assert_eq!(w.sim, before);
    assert_eq!(w.focus, picked(&INSIDE));
}

#[test]
fn cut_removes_the_selection_and_paste_reproduces_it_under_the_cursor() {
    let mut w = cluster();
    w.pick(INSIDE.to_vec());
    w.sim.arms[0].pc = 1;
    let text = w.view().copy(&INSIDE).unwrap();
    let mut expected = text.parse::<Fragment>().unwrap().into_sim();
    turn(&mut expected, Spin::Cw);
    let (other_arm, other_glyph) = (w.sim.arms[1].clone(), w.sim.glyphs[1]);
    w.edit().delete(&INSIDE);
    assert_eq!(w.sim.arms, vec![other_arm.clone()]);
    assert_eq!(w.sim.glyphs, vec![None, other_glyph]);
    assert_eq!(w.focus, None);
    assert!(w.edit().paste_text(&text));
    assert!(matches!(
        &w.focus,
        Some(Focus::Hold { set, back: Back::Inventory, .. }) if set.arms.len() == 1 && set.glyphs.len() == 1
    ));
    w.edit().key(KeyCode::KeyD, false);
    let to = Hex::new(5, 5);
    w.press(px(to), px(to));
    assert_eq!(w.sim.arms.len(), 2);
    assert_eq!(w.sim.glyphs.len(), 2);
    let pasted = [Id::Arm(1), Id::Glyph(0)];
    let after = offsets(&w, &pasted);
    assert_eq!(
        after[0],
        (to.add(expected.arms[0].pivot), expected.arms[0].dir)
    );
    let expected_glyph = expected.glyphs[0].unwrap();
    assert_eq!(after[1], (to.add(expected_glyph.at), expected_glyph.dir));
    assert_eq!(w.sim.arms[1].tape, expected.arms[0].tape);
    assert_eq!(w.sim.arms[1].pc, 1);
    assert_eq!(w.focus, picked(&pasted));
    assert!(w.view().copy(&pasted).is_some());
    assert_eq!(w.sim.arms.len(), 2);
}

fn armed(tape: Vec<Instr>) -> World {
    let mut w = lone(
        vec![],
        vec![Arm::new(ArmLength::One, ORIGIN, Direction::East, tape)],
    );
    stock_consumables(&mut w);
    w.sim.spawn(Atom {
        kind: AtomKind::Base,
        pos: DIRS[0],
    });
    w
}

#[test]
fn a_click_on_an_arm_focuses_its_tape_with_the_cursor_at_the_end_and_a_reclick_puts_it_there_again()
{
    let mut w = armed(vec![Instr::Wait, Instr::Wait]);
    w.press(px(ORIGIN), px(ORIGIN));
    w.edit().release(Some(ORIGIN));
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 2 }));
    w.edit().key(KeyCode::Home, false);
    w.press(px(ORIGIN), px(ORIGIN));
    w.edit().release(Some(ORIGIN));
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 2 }));
}

#[test]
fn f_and_d_on_a_clicked_fresh_arm_write_grab_and_rotate_that_run_on_the_steps_and_not_before() {
    let mut w = armed(vec![]);
    w.running = false;
    w.press(px(ORIGIN), px(ORIGIN));
    w.edit().release(Some(ORIGIN));
    let before = w.sim.clone();
    w.edit().key(KeyCode::KeyF, false);
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.sim.arms[0].tape, vec![Instr::Grab, Instr::Rot(Spin::Cw)]);
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 2 }));
    assert!(!w.sim.arms[0].holding);
    assert_eq!(w.sim.arms[0].dir, before.arms[0].dir);
    assert_eq!(w.sim.atoms, before.atoms);
    assert_eq!(w.ghost, None);
    w.edit().key(KeyCode::KeyG, false);
    assert!(w.shown().arms[0].holding);
    assert_eq!(w.shown().atoms[0].unwrap().pos, DIRS[0]);
    w.edit().key(KeyCode::KeyG, false);
    assert_eq!(w.shown().arms[0].dir, Direction::SouthEast);
    assert_eq!(w.shown().atoms[0].unwrap().pos, DIRS[1]);
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 2 }));
}

#[test]
fn z_deletes_the_focused_machine() {
    let mut w = armed(vec![]);
    w.sim.glyphs.push(Some(Glyph::new(
        GlyphKind::Bonder,
        Hex::new(3, 3),
        Direction::East,
    )));
    w.pick(vec![Id::Glyph(0)]);
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(w.sim.glyphs, vec![None]);
    w.pick(vec![Id::Arm(0)]);
    w.edit().key(KeyCode::KeyZ, false);
    assert!(w.sim.arms.is_empty());
    assert_eq!(w.focus, None);
}

#[test]
fn the_shifted_keys_write_the_six_moves_to_a_focused_tape() {
    let mut w = armed(vec![Instr::Wait]);
    w.edit().focus_tape(0);
    use KeyCode::*;
    for key in [KeyW, KeyE, KeyC, KeyX, KeyZ, KeyQ] {
        w.edit().key(key, true);
    }
    assert_eq!(
        w.sim.arms[0].tape,
        [Instr::Wait]
            .into_iter()
            .chain(Direction::ALL.into_iter().map(Instr::Move))
            .collect::<Vec<_>>()
    );
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 7 }));
    w.edit().key(KeyF, false);
    assert_eq!(w.sim.arms[0].tape[7], Instr::Grab);
    w.edit().key(KeyZ, false);
    assert_eq!(w.sim.arms[0].tape.len(), 7);
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 7 }));
}

#[test]
fn the_six_move_keys_ring_the_arm_clockwise_from_where_it_points() {
    let moves: Vec<(KeyCode, usize)> = KEYS
        .iter()
        .filter_map(|k| match k.instr {
            Instr::Move(d) => Some((k.code, d as usize)),
            _ => None,
        })
        .collect();
    let (codes, dirs): (Vec<KeyCode>, Vec<usize>) = moves.into_iter().unzip();
    use KeyCode::*;
    assert_eq!(codes, [KeyW, KeyE, KeyC, KeyX, KeyZ, KeyQ]);
    assert_eq!(dirs, [0, 1, 2, 3, 4, 5]);
    let sum = dirs.iter().fold(ORIGIN, |h, d| h.add(DIRS[*d]));
    assert_eq!(sum, ORIGIN);
}

#[test]
fn shift_w_walks_a_turned_arm_the_way_it_points_and_shift_x_back() {
    for turn in Direction::ALL {
        let arm = Arm::new(ArmLength::One, Hex::new(2, -1), turn, Vec::new());
        let ahead = arm.hand().sub(arm.pivot);
        let walk = |code| {
            let instr = instr_of(code, true).unwrap();
            instr.posed(arm.pivot, arm.dir).0.sub(arm.pivot)
        };
        assert_eq!(walk(KeyCode::KeyW), ahead);
        assert_eq!(walk(KeyCode::KeyX), ORIGIN.sub(ahead));
    }
}

#[test]
fn mid_move_the_base_hand_and_held_atom_slide_together() {
    let mut prev = Sim::empty();
    let mut arm = Arm::new(
        ArmLength::One,
        Hex::new(0, 0),
        Direction::East,
        vec![Instr::Move(Direction::NorthWest), Instr::Wait],
    );
    arm.holding = true;
    prev.atoms.push(Some(Atom {
        kind: AtomKind::Base,
        pos: arm.hand(),
    }));
    prev.arms.push(arm);
    let mut cur = prev.clone();
    cur.step();
    assert_eq!(cur.arms[0].pivot, DIRS[4]);
    let f = Frame::between(&prev, &cur, 0.3);
    let still = Frame::settled(&prev);
    let slid = f.arms[0].pivot - still.arms[0].pivot;
    assert!(slid.length() > 0.0 && slid.length() < px(DIRS[4]).length());
    let near = |a: Vec2, b: Vec2| (a - b).length() < 1e-3;
    assert!(near(f.arms[0].hand - still.arms[0].hand, slid));
    assert!(near(f.atoms[0].unwrap() - still.atoms[0].unwrap(), slid));
    let f = Frame::between(&prev, &cur, 1.0);
    assert_eq!(f.arms[0].pivot, px(DIRS[4]));
}

#[test]
fn tape_focus_keys_insert_at_the_cursor_and_leave_the_arm_alone() {
    let mut w = armed(vec![Instr::Wait, Instr::Drop]);
    w.edit().focus_tape(0);
    w.edit().key(KeyCode::ArrowLeft, false);
    w.edit().key(KeyCode::KeyF, false);
    w.edit().key(KeyCode::KeyA, false);
    w.edit().key(KeyCode::KeyD, false);
    w.edit().key(KeyCode::KeyX, false);
    assert_eq!(
        w.sim.arms[0].tape,
        vec![
            Instr::Wait,
            Instr::Grab,
            Instr::Rot(Spin::Ccw),
            Instr::Rot(Spin::Cw),
            Instr::Wait,
            Instr::Drop
        ]
    );
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 5 }));
    assert!(!w.sim.arms[0].holding);
    assert_eq!(w.sim.arms[0].dir, Direction::East);
    assert_eq!(w.sim.atoms[0].unwrap().pos, DIRS[0]);
}

#[test]
fn q_and_e_write_pivots_to_a_focused_tape_and_turn_nothing_else() {
    let mut w = armed(vec![Instr::Wait]);
    w.edit().focus_tape(0);
    w.edit().key(KeyCode::KeyQ, false);
    w.edit().key(KeyCode::KeyE, false);
    assert_eq!(
        w.sim.arms[0].tape,
        vec![Instr::Wait, Instr::Pivot(Spin::Ccw), Instr::Pivot(Spin::Cw)]
    );
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 3 }));
    w.sim.glyphs.push(Some(Glyph::new(
        GlyphKind::Bonder,
        Hex::new(3, 3),
        Direction::SouthWest,
    )));
    w.pick(vec![Id::Glyph(0)]);
    w.edit().key(KeyCode::KeyQ, false);
    w.edit().key(KeyCode::KeyE, false);
    assert_eq!(w.sim.glyphs[0].unwrap().dir, Direction::SouthWest);
    w.edit()
        .lift(fresh(Item::Machine(Machine::Arm(ArmLength::One))));
    w.edit().key(KeyCode::KeyQ, false);
    w.edit().key(KeyCode::KeyE, false);
    assert_eq!(held_dir(&w), Direction::East);
}

#[test]
fn glyph_focus_and_a_held_item_turn_with_a_and_d() {
    let bonder = Glyph::new(GlyphKind::Bonder, ORIGIN, Direction::East);
    let mut w = lone(vec![bonder], vec![]);
    w.pick(vec![Id::Glyph(0)]);
    w.edit().key(KeyCode::KeyA, false);
    assert_eq!(w.sim.glyphs[0].unwrap().dir, Direction::NorthEast);
    w.edit().key(KeyCode::KeyD, false);
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.sim.glyphs[0].unwrap().dir, Direction::SouthEast);
    assert_eq!(w.prev, w.sim);
    w.edit()
        .lift(fresh(Item::Machine(Machine::Arm(ArmLength::One))));
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(held_dir(&w), Direction::SouthEast);
    w.edit().key(KeyCode::KeyA, false);
    w.edit().key(KeyCode::KeyA, false);
    assert_eq!(held_dir(&w), Direction::NorthEast);
}

#[test]
fn z_in_tape_focus_removes_the_instruction_before_the_cursor() {
    let mut w = armed(vec![Instr::Grab, Instr::Rot(Spin::Cw), Instr::Drop]);
    w.edit().focus_tape(0);
    w.edit().key(KeyCode::ArrowLeft, false);
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(w.sim.arms[0].tape, vec![Instr::Grab, Instr::Drop]);
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 1 }));
    w.edit().key(KeyCode::Home, false);
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(w.sim.arms[0].tape, vec![Instr::Grab, Instr::Drop]);
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 0 }));
    w.edit().key(KeyCode::End, false);
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 2 }));
}

#[test]
fn a_copied_arm_keeps_its_counter_but_not_transient_running_state() {
    let mut w = cluster();
    w.sim.arms[0].pc = 1;
    w.sim.arms[0].holding = true;
    w.sim.arms[0].stall = Some(Stall::Illegal);
    w.pick(vec![Id::Arm(0)]);
    let text = w.view().copy(&[Id::Arm(0)]).unwrap();
    w.focus = None;
    assert!(w.edit().paste_text(&text));
    w.press(px(Hex::new(6, 6)), px(Hex::new(6, 6)));
    let pasted = &w.sim.arms[2];
    let mut expected = Arm::new(
        ArmLength::One,
        Hex::new(6, 6),
        Direction::East,
        pasted.tape.clone(),
    );
    expected.pc = 1;
    assert_eq!(*pasted, expected);
}

#[test]
fn a_press_whose_selection_was_cleared_before_the_drag_lifts_nothing() {
    let mut w = cluster();
    let mut gesture = w.press(px(ORIGIN), px(ORIGIN));
    w.edit().key(KeyCode::Escape, false);
    w.drag(&mut gesture, px(ORIGIN) + Vec2::new(DRAG_PX * 2.0, 0.0));
    assert_eq!(w.focus, None);
    assert_eq!(w.down, None);
}

#[test]
fn a_palette_placement_lands_its_anchor_on_the_cursor_cell() {
    let mut w = lone(vec![], vec![]);
    stocked(&mut w, Machine::Arm(ArmLength::One), 1);
    w.edit()
        .lift(fresh(Item::Machine(Machine::Arm(ArmLength::One))));
    let to = Hex::new(-2, 3);
    w.edit().release(Some(to));
    assert_eq!(w.sim.arms[0].pivot, to);
    assert_eq!(w.focus, picked(&[Id::Arm(0)]));
}

#[test]
fn a_click_on_a_bare_atom_picks_it_and_z_deletes_it_severing_its_bonds_returning_nothing_where_a_glyph_returns_itself()
 {
    let mut w = lone(vec![bonder(Hex::new(4, 4), Direction::East)], vec![]);
    w.running = false;
    let [left, mid, right] = chain(&mut w);
    let stock = w.sim.inventory;
    w.press(px(ORIGIN), px(ORIGIN));
    assert_eq!(w.focus, picked(&[Id::Atom(mid)]));
    w.edit().release(Some(ORIGIN));
    assert_eq!(w.focus, picked(&[Id::Atom(mid)]));
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(w.sim.atoms[mid], None);
    assert_eq!(w.sim.atoms[left].unwrap().pos, DIRS[3]);
    assert_eq!(w.sim.atoms[right].unwrap().pos, DIRS[0]);
    assert!(w.sim.bonds.is_empty());
    assert_eq!(w.sim.inventory, stock);
    assert_eq!(w.focus, None);
    w.press(px(Hex::new(4, 4)), px(Hex::new(4, 4)));
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(w.sim.glyphs, vec![None]);
    assert_eq!(count(&w, Machine::Glyph(GlyphKind::Bonder)), 1);
}

#[test]
fn z_on_an_atom_at_a_ghost_frame_leaves_both_frames_as_they_were() {
    let mut w = lone(vec![], vec![]);
    w.running = false;
    let [_, mid, _] = chain(&mut w);
    w.edit().resim(1);
    let (sim, ghost) = (w.sim.clone(), w.ghost.clone());
    w.press(px(ORIGIN), px(ORIGIN));
    assert_eq!(w.focus, picked(&[Id::Atom(mid)]));
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(w.sim, sim);
    assert_eq!(w.ghost, ghost);
    assert_eq!(w.shown().bonds.len(), 2);
}

#[test]
fn g_drops_a_picked_atom_from_the_pick_as_s_does() {
    let mut w = lone(vec![], vec![]);
    w.running = false;
    stock_consumables(&mut w);
    let [_, mid, _] = chain(&mut w);
    w.press(px(ORIGIN), px(ORIGIN));
    assert_eq!(w.focus, picked(&[Id::Atom(mid)]));
    w.edit().key(KeyCode::KeyG, false);
    assert_eq!(w.view().ghosts(), 1);
    assert_eq!(w.focus, None);
}

#[test]
fn space_keeps_the_interior_projection_and_autoplay_advances_it() {
    let mut game = Game::new(sim::start());
    game.cross(Crossing::Enter(0));
    let baseline = game.sim().clone();
    for _ in 0..3 {
        game.key(KeyCode::KeyG, false);
    }
    game.key(KeyCode::Space, false);
    assert_eq!(game.view().ghosts(), 3);
    game.advance(0.4);
    assert_eq!(game.view().ghosts(), 4);
    assert_eq!(game.sim(), &baseline);
    game.key(KeyCode::KeyG, false);
    game.key(KeyCode::KeyS, false);
    assert_eq!(game.view().ghosts(), 4);
    game.key(KeyCode::Space, false);
    game.advance(0.4);
    assert_eq!(game.view().ghosts(), 4);
    game.cross(Crossing::Exit);
    game.advance(0.4);
    assert_eq!(game.view().ghosts(), 0);
    assert_eq!(game.overworld.sim.tick, 3);
}

fn taken(back: &Back, cell: Hex) {
    assert!(
        matches!(back, Back::Pick { pick, sim, .. } if sim.atom_at(cell).is_some_and(|atom| *pick == [Id::Atom(atom)]))
    );
}

#[test]
fn a_drag_from_an_atom_takes_its_whole_compound_off_the_grid_and_a_drag_from_the_picked_glyph_under_it_takes_the_glyph()
 {
    let mut w = lone(vec![bonder(ORIGIN, Direction::East)], vec![]);
    w.running = false;
    pair(&mut w, ORIGIN, BondKind::Single);
    let loose = w.sim.spawn(Atom {
        kind: AtomKind::Base,
        pos: Hex::new(3, 3),
    });
    w.prev = w.sim.clone();
    lift_at(&mut w, DIRS[0]);
    let (cells, bonds, back) = held(&w);
    assert_eq!(cells, vec![ORIGIN, DIRS[3]]);
    assert_eq!(
        bonds,
        vec![Bond {
            a: 1,
            b: 0,
            kind: BondKind::Single
        }]
    );
    taken(&back, DIRS[0]);
    assert_eq!(atoms(&w), vec![Hex::new(3, 3)]);
    assert_eq!(w.sim.atom_at(Hex::new(3, 3)), Some(loose));
    assert!(w.sim.bonds.is_empty());
    assert_eq!(w.sim.glyphs[0], Some(bonder(ORIGIN, Direction::East)));
    assert_eq!(w.prev, w.sim);
    assert_eq!(w.down, None);
    w.edit().release(None);
    assert_eq!(w.focus, picked(&[Id::Atom(1)]));
    let beside = px(DIRS[0]) + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
    let mut gesture = w.press(beside, beside);
    assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
    w.drag(&mut gesture, beside + Vec2::new(DRAG_PX * 2.0, 0.0));
    assert!(matches!(held(&w).2, Back::Pick { pick, .. } if pick == [Id::Glyph(0)]));
    assert_eq!(atoms(&w).len(), 3);
    w.edit().release(None);
    w.press(px(Hex::new(3, 3)), px(Hex::new(3, 3)));
    assert_eq!(
        w.focus,
        picked(&[Id::Atom(w.sim.atom_at(Hex::new(3, 3)).unwrap())])
    );
    assert!(matches!(w.down, Some(Press::Atom { .. })));
}

#[test]
fn a_and_d_turn_the_lifted_compound_about_the_grabbed_atom_and_escape_puts_it_back_as_it_lay() {
    let mut w = lone(vec![], vec![]);
    pair(&mut w, ORIGIN, BondKind::Single);
    let before = w.sim.clone();
    lift_at(&mut w, ORIGIN);
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(held(&w).0, vec![ORIGIN, DIRS[1]]);
    w.edit().key(KeyCode::KeyA, false);
    w.edit().key(KeyCode::KeyA, false);
    assert_eq!(held(&w).0, vec![ORIGIN, DIRS[5]]);
    taken(&held(&w).2, ORIGIN);
    w.edit().key(KeyCode::Escape, false);
    assert_eq!(w.sim, before);
    assert_eq!(w.focus, picked(&[Id::Atom(0)]));
}

#[test]
fn a_legal_drop_moves_every_atom_and_its_bonds() {
    let mut w = lone(vec![], vec![]);
    w.running = false;
    let [a, b] = pair(&mut w, ORIGIN, BondKind::Double);
    let to = Hex::new(2, 3);
    drag(&mut w, DIRS[0], to);
    assert_eq!(w.focus, picked(&[Id::Atom(b)]));
    assert_eq!(w.sim.atom_at(to.sub(DIRS[0])), Some(a));
    assert_eq!(w.sim.atom_at(to), Some(b));
    assert_eq!(atoms(&w).len(), 2);
    assert_eq!(
        w.sim.bonds,
        vec![Bond {
            a,
            b,
            kind: BondKind::Double
        }]
    );
    assert_eq!(w.prev, w.sim);
}

#[test]
fn a_drop_on_an_atom_or_a_base_pops_back_and_so_does_a_release_over_the_panels() {
    let squats = [
        (Hex::new(5, 5), Some(Hex::new(5, 5))),
        (Hex::new(5, 5), Some(Hex::new(6, 5))),
        (Hex::new(4, 0), None),
    ];
    for (blocked, squatter) in squats {
        let mut w = lone(
            vec![],
            vec![Arm::new(
                ArmLength::One,
                Hex::new(5, 0),
                Direction::East,
                vec![],
            )],
        );
        w.running = false;
        pair(&mut w, ORIGIN, BondKind::Double);
        if let Some(pos) = squatter {
            w.sim.spawn(Atom {
                kind: AtomKind::Base,
                pos,
            });
            w.prev = w.sim.clone();
        }
        let before = w.sim.clone();
        drag(&mut w, ORIGIN, blocked);
        assert_eq!(w.sim, before, "a drop at {blocked:?} must pop back");
        assert_eq!(w.prev, before);
        assert_eq!(w.focus, picked(&[Id::Atom(0)]));
        lift_at(&mut w, ORIGIN);
        w.edit().release(None);
        assert_eq!(w.sim, before);
        assert_eq!(w.focus, picked(&[Id::Atom(0)]));
    }
}

fn carried_as_one(w: &World, pointer: Vec2) -> f32 {
    let Some(Focus::Hold { set, .. }) = &w.focus else {
        panic!("not holding: {:?}", w.focus)
    };
    let drawn = w.view().facing_poses(TurnTarget::Held, pointer);
    assert_eq!(drawn.len(), set.ids().count());
    assert!(set.ids().all(|id| drawn.iter().any(|pose| pose.id == id)));
    let rest = |id: Id| match id {
        Id::Portal(i) => (set.portals[i].as_ref().unwrap().at, Direction::East),
        Id::Arm(i) => (set.arms[i].pivot, set.arms[i].dir),
        Id::Glyph(i) => (set.glyphs[i].unwrap().at, set.glyphs[i].unwrap().dir),
        Id::Atom(i) => (set.atoms[i].unwrap().pos, Direction::East),
    };
    let facing = |pose: &Pose| {
        Vec2::from_angle(facing(rest(pose.id).1)).angle_to(Vec2::from_angle(pose.angle))
    };
    let lag = drawn
        .iter()
        .find(|pose| !matches!(pose.id, Id::Atom(_)))
        .map_or(0.0, facing);
    for pose in &drawn {
        let expected = pointer + Vec2::from_angle(lag).rotate(px(rest(pose.id).0));
        assert!(
            pose.at.distance(expected) < 1e-3,
            "{:?} drawn at {} where the held set puts it at {expected}",
            pose.id,
            pose.at
        );
        if !matches!(pose.id, Id::Atom(_)) {
            assert!(
                (facing(pose) - lag).abs() < 1e-4,
                "{:?} turns apart",
                pose.id
            );
        }
    }
    lag
}

#[test]
fn building_cues_follow_successful_edits_not_selection_or_refusal() {
    let mut w = lone(vec![bonder(ORIGIN, Direction::East)], Vec::new());
    w.running = false;
    w.pick(vec![Id::Glyph(0)]);
    assert!(w.actions.is_empty());
    w.pointer = Some(px(ORIGIN));
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.actions.len(), 1);
    w.actions.clear();
    w.edit().delete(&[Id::Glyph(0)]);
    assert_eq!(w.actions.len(), 1);
    w.actions.clear();
    let mut set = Sim::empty();
    set.glyphs.push(Some(bonder(ORIGIN, Direction::East)));
    w.edit().lift(set);
    assert_eq!(w.actions.len(), 1);
    w.actions.clear();
    w.edit().place(None);
    assert!(w.actions.is_empty());
    let mut w = lone(
        Vec::new(),
        vec![Arm::new(
            ArmLength::One,
            ORIGIN,
            Direction::East,
            Vec::new(),
        )],
    );
    w.sim.fill_inventory();
    w.edit().focus_tape(0);
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.actions.len(), 1);
    w.actions.clear();
    w.edit().key(KeyCode::Backspace, false);
    assert_eq!(w.actions.len(), 1);
    w.actions.clear();
    w.edit().key(KeyCode::Backspace, false);
    assert!(w.actions.is_empty());
}

#[test]
fn a_pick_of_machines_and_atoms_lifts_carries_turns_and_lands_as_one_from_either_kind() {
    for grab in [ORIGIN, Hex::new(1, 1)] {
        let arm = Arm::new(
            ArmLength::One,
            Hex::new(-2, 2),
            Direction::SouthEast,
            vec![Instr::Grab],
        );
        let mut w = lone(vec![bonder(ORIGIN, Direction::East)], vec![arm.clone()]);
        w.running = false;
        let [a, b] = pair(&mut w, Hex::new(1, 1), BondKind::Single);
        let loose = w.sim.spawn(Atom {
            kind: AtomKind::Base,
            pos: Hex::new(8, 8),
        });
        w.prev = w.sim.clone();
        let pick = vec![Id::Glyph(0), Id::Arm(0), Id::Atom(a)];
        w.pick(pick.clone());
        let mut gesture = w.press(px(grab), px(grab));
        let points = [
            px(grab) + Vec2::new(DRAG_PX * 2.0, 0.0),
            px(grab).lerp(px(Hex::new(-3, 4)), 0.4),
            px(Hex::new(-5, 5)).lerp(px(Hex::new(-4, 5)), 0.5),
        ];
        for pointer in points {
            w.pointer = Some(pointer);
            w.drag(&mut gesture, pointer);
            assert_eq!(carried_as_one(&w, pointer), 0.0);
        }
        let Some(Focus::Hold { set, .. }) = &w.focus else {
            panic!("the pick is not held")
        };
        assert_eq!(
            (
                set.glyphs.len(),
                set.arms.len(),
                set.atoms.len(),
                set.bonds.len()
            ),
            (1, 1, 2, 1)
        );
        for frame in [&w.sim, &w.prev] {
            assert_eq!(frame.glyphs, [None]);
            assert!(frame.arms.is_empty());
            assert_eq!((frame.atoms[a], frame.atoms[b]), (None, None));
            assert!(frame.atoms[loose].is_some());
        }
        let pickup = ActionCue::new(Action::Pickup, set.items());
        assert_eq!(w.actions, [pickup]);
        let rotate = ActionCue::of(Action::Rotate, set);
        let drop = ActionCue::new(Action::Drop, set.items());
        w.edit().key(KeyCode::KeyD, false);
        let dt = w.period * TURN_MOTION * 0.3;
        w.edit().advance(dt);
        assert!(carried_as_one(&w, points[2]).abs() > 0.1);
        let to = Hex::new(-5, 5);
        w.edit().release(Some(to));
        let moved = |cell: Hex| to.add(cell.sub(grab).turned(1));
        assert_eq!(
            w.sim.glyphs,
            [Some(bonder(moved(ORIGIN), Direction::SouthEast))]
        );
        assert_eq!(
            (w.sim.arms[0].pivot, w.sim.arms[0].dir, &w.sim.arms[0].tape),
            (moved(arm.pivot), Direction::SouthWest, &arm.tape)
        );
        assert_eq!(w.sim.atoms[a].unwrap().pos, moved(Hex::new(1, 1)));
        assert_eq!(w.sim.atoms[b].unwrap().pos, moved(Hex::new(2, 1)));
        assert_eq!(w.sim.atoms[loose].unwrap().pos, Hex::new(8, 8));
        assert_eq!(
            w.sim.bonds,
            [Bond {
                a,
                b,
                kind: BondKind::Single
            }]
        );
        assert_eq!(w.focus, picked(&pick));
        assert_eq!(w.actions, [pickup, rotate, drop]);
    }
}

#[test]
fn a_clicked_portal_blueprint_carries_its_arm_and_atom_as_one_and_lands_picked_whole() {
    let mut w = World::new(sim::start());
    w.running = false;
    w.sim.fill_inventory();
    let portal = w.sim.portals[0].as_ref().unwrap().at;
    w.press(px(portal), px(portal));
    w.edit().release(Some(portal));
    let Some(ClipboardRequest::Write(text)) = w.clipboard.take() else {
        panic!("the portal copied nothing")
    };
    assert!(
        matches!(&w.focus, Some(Focus::Hold { set, .. }) if Fragment::of(set).unwrap().to_string() == text)
    );
    let points = [
        px(Hex::new(-6, 6)),
        px(Hex::new(-6, 6)).lerp(px(Hex::new(-5, 6)), 0.3),
        px(Hex::new(-5, 6)).lerp(px(Hex::new(-5, 7)), 0.6),
    ];
    for pointer in points {
        w.pointer = Some(pointer);
        assert_eq!(carried_as_one(&w, pointer), 0.0);
    }
    w.edit().key(KeyCode::KeyD, false);
    let dt = w.period * TURN_MOTION * 0.3;
    w.edit().advance(dt);
    assert!(carried_as_one(&w, points[2]).abs() > 0.1);
    w.edit().release(Some(Hex::new(-6, 7)));
    let atom = w.sim.atoms.iter().position(Option::is_some).unwrap();
    assert_eq!(w.focus, picked(&[Id::Arm(0), Id::Atom(atom)]));
    let at = w.sim.atoms[atom].unwrap().pos;
    lift_at(&mut w, at);
    assert!(
        matches!(&w.focus, Some(Focus::Hold { set, .. }) if set.arms.len() == 1 && set.atoms.iter().flatten().count() == 1)
    );
}

#[test]
fn z_on_a_held_pick_deletes_the_pick_as_z_on_the_board_does() {
    let world = || {
        let mut w = lone(vec![bonder(ORIGIN, Direction::East)], vec![]);
        w.running = false;
        let [a, _] = pair(&mut w, Hex::new(3, 3), BondKind::Double);
        w.pick(vec![Id::Glyph(0), Id::Atom(a)]);
        w
    };
    let mut board = world();
    board.edit().key(KeyCode::KeyZ, false);
    let mut held = world();
    lift_at(&mut held, ORIGIN);
    assert!(held.has_rollback());
    held.edit().key(KeyCode::KeyZ, false);
    assert_eq!(held.focus, None);
    assert_eq!(held.sim, board.sim);
    assert_eq!(held.sim.glyphs, [None]);
    assert_eq!(atoms(&held), vec![Hex::new(4, 3)]);
    assert!(held.sim.bonds.is_empty());
    assert_eq!(
        count(&held, Machine::Glyph(GlyphKind::Bonder)),
        count(&world(), Machine::Glyph(GlyphKind::Bonder)) + 1
    );
    assert_eq!(
        count(&held, Item::Atom(AtomKind::Base)),
        count(&world(), Item::Atom(AtomKind::Base))
    );
}

#[test]
fn a_glyph_dragged_onto_another_glyphs_cell_pops_back_picked_and_slid_one_cell_over_its_own_place_lands()
 {
    let mover = bonder(ORIGIN, Direction::East);
    let other = bonder(Hex::new(3, 0), Direction::East);
    let mut w = lone(vec![mover, other], vec![]);
    w.running = false;
    drag(&mut w, ORIGIN, Hex::new(2, 0));
    assert_eq!(w.sim.glyphs, vec![Some(mover), Some(other)]);
    assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
    drag(&mut w, ORIGIN, Hex::new(1, 0));
    assert_eq!(
        w.sim.glyphs,
        vec![Some(bonder(Hex::new(1, 0), Direction::East)), Some(other)]
    );
}

#[test]
fn a_picked_glyph_turned_onto_another_glyphs_cell_keeps_its_turn_and_turned_onto_free_cells_turns()
{
    let mover = bonder(ORIGIN, Direction::East);
    let other = bonder(Hex::new(1, -1), Direction::East);
    let mut w = lone(vec![mover, other], vec![]);
    w.running = false;
    w.press(px(ORIGIN), px(ORIGIN));
    w.edit().release(Some(ORIGIN));
    assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.sim.glyphs[0], Some(mover));
    w.edit().key(KeyCode::KeyA, false);
    assert_eq!(w.sim.glyphs[0], Some(bonder(ORIGIN, Direction::NorthEast)));
    w.sim.arms.push(Arm::new(
        ArmLength::One,
        Hex::new(3, -1),
        Direction::West,
        vec![],
    ));
    w.pick(vec![Id::Arm(0)]);
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.sim.arms[0].dir, Direction::NorthWest);
}

#[test]
fn a_palette_glyph_or_a_paste_on_another_glyphs_cell_is_refused_unspent_and_beside_it_lands() {
    let other = bonder(Hex::new(3, 0), Direction::East);
    let item = Item::Machine(Machine::Glyph(GlyphKind::Bonder));
    let mut w = lone(vec![other], vec![]);
    w.running = false;
    w.sim.receive(item);
    w.edit().lift_inventory(item);
    w.edit().release(Some(Hex::new(2, 0)));
    assert_eq!(w.sim.glyphs, vec![Some(other)]);
    assert_eq!(w.sim.inventory.count(item), Some(1));
    assert_eq!(w.focus, None);
    w.edit().lift_inventory(item);
    w.edit().release(Some(Hex::new(1, 0)));
    assert_eq!(
        w.sim.glyphs,
        vec![Some(other), Some(bonder(Hex::new(1, 0), Direction::East))]
    );
    assert_eq!(w.sim.inventory.count(item), Some(0));
    let text = "bonder 0,0 0";
    w.sim.receive(item);
    assert!(w.edit().paste_text(text));
    w.edit().release(Some(Hex::new(4, 0)));
    assert_eq!(w.sim.glyphs.len(), 2);
    assert_eq!(w.sim.inventory.count(item), Some(1));
    assert!(w.edit().paste_text(text));
    w.edit().release(Some(Hex::new(5, 0)));
    assert_eq!(
        w.sim.glyphs[2],
        Some(bonder(Hex::new(5, 0), Direction::East))
    );
    assert_eq!(w.sim.inventory.count(item), Some(0));
}

#[test]
fn an_arm_whose_hand_reaches_over_a_glyph_lands() {
    let other = bonder(Hex::new(3, 0), Direction::East);
    let mut w = lone(vec![other], vec![]);
    w.running = false;
    stocked(&mut w, Machine::Arm(ArmLength::One), 1);
    w.edit()
        .lift(fresh(Item::Machine(Machine::Arm(ArmLength::One))));
    w.edit().release(Some(Hex::new(2, 0)));
    assert_eq!(w.sim.arms[0].hand(), other.at);
}

#[test]
fn a_base_dragged_onto_a_glyph_a_base_or_an_atom_pops_back_picked_and_beside_them_lands() {
    let other = Arm::new(ArmLength::One, Hex::new(0, 2), Direction::West, vec![]);
    let mut w = lone(
        vec![bonder(ORIGIN, Direction::East)],
        vec![
            Arm::new(ArmLength::One, Hex::new(3, 0), Direction::East, vec![]),
            other.clone(),
        ],
    );
    w.running = false;
    w.sim.spawn(Atom {
        kind: AtomKind::Base,
        pos: Hex::new(0, -2),
    });
    w.prev = w.sim.clone();
    let before = w.sim.clone();
    for blocked in [Hex::new(1, 0), Hex::new(0, 2), Hex::new(0, -2)] {
        drag(&mut w, Hex::new(3, 0), blocked);
        assert_eq!(
            w.sim, before,
            "a base set down at {blocked:?} must pop back"
        );
        assert_eq!(w.focus, picked(&[Id::Arm(0)]));
    }
    drag(&mut w, Hex::new(3, 0), Hex::new(2, 0));
    assert_eq!(w.sim.arms[0].pivot, Hex::new(2, 0));
    assert_eq!(w.sim.arms[1], other);
}

#[test]
fn a_glyph_dragged_onto_a_base_pops_back_picked_and_a_palette_arm_on_a_glyph_is_refused_unspent() {
    let mover = bonder(Hex::new(-3, 0), Direction::East);
    let mut w = lone(
        vec![mover],
        vec![Arm::new(ArmLength::One, ORIGIN, Direction::East, vec![])],
    );
    w.running = false;
    drag(&mut w, Hex::new(-3, 0), Hex::new(-1, 0));
    assert_eq!(w.sim.glyphs, vec![Some(mover)]);
    assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
    let item = Item::Machine(Machine::Arm(ArmLength::One));
    w.sim.receive(item);
    w.edit().lift_inventory(item);
    w.edit().release(Some(Hex::new(-2, 0)));
    assert_eq!(w.sim.arms.len(), 1);
    assert_eq!(w.sim.inventory.count(item), Some(1));
    assert_eq!(w.focus, None);
    w.edit().lift_inventory(item);
    w.edit().release(Some(Hex::new(-2, 1)));
    assert_eq!(w.sim.arms.len(), 2);
    assert_eq!(w.sim.inventory.count(item), Some(0));
}

#[test]
fn the_preview_names_the_glyph_a_held_base_would_stand_on_and_nothing_where_it_lands() {
    let mut w = lone(
        vec![bonder(ORIGIN, Direction::East)],
        vec![Arm::new(
            ArmLength::One,
            Hex::new(3, 0),
            Direction::East,
            vec![],
        )],
    );
    w.running = false;
    lift_at(&mut w, Hex::new(3, 0));
    let Some(Focus::Hold { set, .. }) = w.focus.clone() else {
        panic!("not holding: {:?}", w.focus)
    };
    let blocked = |at: Hex| w.sim.blocked(&set, at, &[]).collect::<Vec<Id>>();
    assert_eq!(blocked(Hex::new(1, 0)), vec![Id::Glyph(0)]);
    assert_eq!(blocked(Hex::new(2, 0)), Vec::<Id>::new());
    assert_eq!(blocked(Hex::new(3, 0)), Vec::<Id>::new());
}

#[test]
fn no_glyph_fires_on_a_carried_compound_and_a_drop_on_an_output_is_eaten_at_the_end_of_that_tick() {
    let at = Hex::new(2, -2);
    let mut w = lone(
        vec![Glyph::new(
            GlyphKind::Output(Tier::One),
            at,
            Direction::East,
        )],
        vec![],
    );
    w.running = false;
    let recipe = Item::Machine(Machine::Arm(ArmLength::One))
        .recipe()
        .unwrap();
    let centre = recipe.centre(sim::Tier::One.radius()).unwrap();
    w.sim.place(&recipe.sim(), at.sub(centre));
    lift_at(&mut w, at);
    w.edit().step();
    assert_eq!(count(&w, Machine::Arm(ArmLength::One)), 0);
    w.pointer = Some(px(at));
    w.edit().release(Some(at));
    assert_eq!(count(&w, Machine::Arm(ArmLength::One)), 0);
    assert_eq!(atoms(&w).len(), 5);
    w.edit().step();
    assert_eq!(count(&w, Machine::Arm(ArmLength::One)), 1);
    assert_eq!(atoms(&w), vec![]);
}

#[test]
fn a_machine_lifted_from_the_inventory_is_spent_at_the_drop_and_returned_by_z_and_by_x() {
    let bonder = Item::from(Machine::Glyph(GlyphKind::Bonder));
    let mut w = lone(vec![], vec![]);
    w.edit().lift_inventory(bonder);
    assert_eq!(w.focus, None);
    stocked(&mut w, bonder, 1);
    w.edit().lift_inventory(bonder);
    assert!(matches!(
        w.focus,
        Some(Focus::Hold {
            back: Back::Inventory,
            ..
        })
    ));
    assert_eq!(count(&w, bonder), 1);
    w.edit().key(KeyCode::Escape, false);
    assert_eq!(w.focus, None);
    assert_eq!(count(&w, bonder), 1);
    w.edit().lift_inventory(bonder);
    let to = Hex::new(-2, 3);
    w.edit().release(Some(to));
    assert_eq!(count(&w, bonder), 0);
    assert_eq!(w.sim.glyphs[0].unwrap().at, to);
    assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
    w.edit().lift_inventory(bonder);
    assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
    stocked(&mut w, bonder, sim::DEFAULT_CAP);
    let text = w.view().copy(&[Id::Glyph(0)]).unwrap();
    w.edit().delete(&[Id::Glyph(0)]);
    assert_eq!(w.sim.glyphs[0], None);
    assert_eq!(count(&w, bonder), sim::DEFAULT_CAP + 1);
    assert!(w.edit().paste_text(&text));
    w.edit().release(Some(to));
    assert_eq!(count(&w, bonder), sim::DEFAULT_CAP);
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(w.sim.glyphs[0], None);
    assert_eq!(count(&w, bonder), sim::DEFAULT_CAP + 1);
    assert!(w.sim.inventory.full(bonder));
}

#[test]
fn a_scroll_over_an_entry_changes_only_that_cap_and_the_glyph_reads_it() {
    let bonder = Item::from(Machine::Glyph(GlyphKind::Bonder));
    let at = Hex::new(2, -2);
    let mut w = lone(
        vec![Glyph::new(
            GlyphKind::Output(Tier::One),
            at,
            Direction::East,
        )],
        vec![],
    );
    w.running = false;
    w.edit().set_cap(bonder, -(sim::DEFAULT_CAP as i32) - 5);
    assert_eq!(w.sim.inventory.cap(bonder), Some(1));
    for item in palette().filter(|item| *item != bonder) {
        assert_eq!(
            w.sim.inventory.cap(item),
            Some(sim::DEFAULT_CAP),
            "{item:?}"
        );
    }
    w.edit().set_cap(bonder, i32::MAX);
    assert_eq!(w.sim.inventory.cap(bonder), Some(sim::MAX_CAP));
    w.edit().set_cap(bonder, -(sim::MAX_CAP as i32));
    stocked(&mut w, bonder, 1);
    pair(&mut w, at, BondKind::Single);
    w.edit().step();
    assert_eq!(atoms(&w).len(), 2);
    assert_eq!(count(&w, bonder), 1);
    w.edit().set_cap(bonder, 1);
    w.edit().step();
    assert_eq!(atoms(&w), vec![]);
    assert_eq!(count(&w, bonder), 2);
}

#[test]
fn a_wheel_notch_from_eight_reaches_sixteen_or_four() {
    let item = Item::from(Machine::Glyph(GlyphKind::Bonder));
    let mut inventory = sim::Inventory::EMPTY;
    inventory.set_cap(item, -1);
    assert_eq!(inventory.cap(item), Some(8));
    inventory.set_cap(item, 1);
    assert_eq!(inventory.cap(item), Some(16));
    inventory.set_cap(item, -2);
    assert_eq!(inventory.cap(item), Some(4));
}

#[test]
fn the_palette_lists_every_machine_but_the_source() {
    let listed: Vec<Item> = palette().collect();
    let all: Vec<Item> = Machine::ALL
        .into_iter()
        .filter(|m| !matches!(m, Machine::Glyph(kind) if kind.is_source()))
        .map(Item::Machine)
        .chain(KEYS.map(|k| Item::Token(k.instr)))
        .chain(AtomKind::ALL.map(Item::Atom))
        .collect();
    assert_eq!(listed.len(), all.len());
    assert!(all.iter().all(|item| listed.contains(item)));
}

#[test]
fn a_marquee_over_one_atom_of_a_compound_copies_the_whole_compound_and_the_machines_beside_it() {
    let mut w = lone(vec![bonder(Hex::new(4, 4), Direction::East)], vec![]);
    let bent = |w: &mut World, q: i32, r: i32| {
        let a = spawn(w, q, r);
        let b = spawn(w, q, r + 1);
        let c = spawn(w, q + 1, r + 1);
        w.sim.bonds.push(sim::Bond {
            a,
            b,
            kind: BondKind::Single,
        });
        w.sim.bonds.push(sim::Bond {
            a: b,
            b: c,
            kind: BondKind::Single,
        });
        a
    };
    let first = bent(&mut w, 0, 0);
    bent(&mut w, -6, 2);
    let output = Item::Machine(Machine::Glyph(GlyphKind::Output(sim::Tier::One)));
    let text = form::RECIPES
        .iter()
        .find(|(item, _)| *item == output)
        .unwrap()
        .1;
    let corner = px(Hex::new(0, 0));
    let from = px(Hex::new(-1, 0));
    let mut gesture = w.press(from, from);
    w.drag(&mut gesture, corner + Vec2::splat(1.0));
    w.pointer = Some(corner + Vec2::splat(1.0));
    w.edit().release(Some(Hex::new(0, 0)));
    assert_eq!(w.focus, picked(&[Id::Atom(first)]));
    assert_eq!(w.view().copy(&[Id::Atom(first)]).as_deref(), Some(text));
    let (lo, hi) = (px(Hex::new(-7, 0)), px(Hex::new(5, 5)));
    let mut gesture = w.press(lo, lo);
    w.drag(&mut gesture, hi);
    w.pointer = Some(hi);
    w.edit().release(Some(Hex::new(5, 5)));
    let ids = w.focus.as_ref().unwrap().picked();
    assert!(ids.contains(&Id::Glyph(0)));
    assert_eq!(ids.iter().filter(|id| matches!(id, Id::Atom(_))).count(), 6);
    let copied = w.view().copy(&ids).unwrap();
    let fragment = copied.parse::<Fragment>().unwrap().into_sim();
    assert_eq!(fragment.glyphs.iter().flatten().count(), 1);
    assert_eq!(fragment.atoms.iter().flatten().count(), 6);
    assert_eq!(copied.lines().count(), 3);
}

#[test]
fn the_playback_ticks_with_the_world_clock_holds_its_last_frame_and_loops() {
    let bonder = Machine::Glyph(GlyphKind::Bonder);
    let f = fixture(bonder);
    let mut w = World::new(Sim::empty());
    w.set_hover(Some(bonder.into()));
    for t in 0..=f.ticks + HOLD + 1 {
        let (sim, prev) = match t {
            0 => (0, 0),
            t if t <= f.ticks => (t, t - 1),
            t if t <= f.ticks + HOLD => (f.ticks, f.ticks),
            _ => (0, 0),
        };
        let play = w.play.as_ref().unwrap();
        let (before, now) = play.sims();
        assert_eq!(*now, f.sim.replay(sim), "tick {t}");
        assert_eq!(*before, f.sim.replay(prev), "tick {t} prev");
        let dt = w.period;
        w.edit().advance(dt);
    }
    w.set_hover(Some(Machine::Arm(ArmLength::One).into()));
    assert_eq!(
        *w.play.as_ref().unwrap().sims().1,
        fixture(Machine::Arm(ArmLength::One)).sim
    );
    w.set_hover(None);
    assert!(w.play.is_none());
    let past = Play::at(bonder, f.ticks + 99);
    assert_eq!((past.at, past.sims().1), (f.ticks, &f.sim.replay(f.ticks)));
}

#[test]
fn the_card_playback_keeps_the_fixture_tick_stream_that_made_its_frames() {
    let machine = Machine::Glyph(GlyphKind::Bonder);
    let play = Play::at(machine, 0);
    let (_, expected) = fixture(machine).sim.replayed(fixture(machine).ticks);
    assert_eq!(play.events, expected);
    assert_eq!(play.frames.len(), play.events.len() + 1);
    assert!(play.events.iter().any(|tick| {
        tick.events
            .iter()
            .any(|event| matches!(event, sim::TickEvent::Fired { glyph: 0, .. }))
    }));
}

#[test]
fn hovering_and_pinning_each_atom_uses_the_machine_on_its_route() {
    let routes = [
        (AtomKind::Base, Machine::Glyph(GlyphKind::Source)),
        (
            AtomKind::Amber,
            Machine::Glyph(GlyphKind::Converter(AtomKind::Amber)),
        ),
        (AtomKind::Plum, Machine::Glyph(GlyphKind::Resonator)),
        (
            AtomKind::Cobalt,
            Machine::Glyph(GlyphKind::Converter(AtomKind::Cobalt)),
        ),
    ];
    for (kind, machine) in routes {
        let mut sim = Sim::empty();
        sim.spawn(Atom { kind, pos: ORIGIN });
        let mut world = World::new(sim);
        let frame = Frame::between(&world.prev, world.shown(), world.phase());
        let hover = world.view().target_item(px(ORIGIN), &frame);
        world.set_hover(hover);
        assert_eq!(
            world.play.as_ref().map(|play| (play.machine, play.at)),
            Some((machine, 0))
        );
        let dt = world.period;
        world.edit().advance(dt);
        assert_eq!(world.hover, Some(Item::Machine(machine)), "{kind:?} hover");
        assert_eq!(
            world.play.as_ref().map(|play| (play.machine, play.at)),
            Some((machine, 1))
        );
        let id = world.pin_world(Item::Atom(kind), Vec2::splat(20.0));
        let pinned = world.pinned.iter().find(|card| card.id == id).unwrap();
        assert_eq!(pinned.item, Item::Machine(machine), "{kind:?} pin");
        assert!(
            world.pinned_play.iter().any(|play| play.machine == machine),
            "{kind:?} playback"
        );
    }
}

#[test]
fn inventory_and_card_items_hover_and_drag_through_the_same_target() {
    let viewport = Viewport {
        cam: Vec2::new(30.0, -20.0),
        size: Vec2::new(1280.0, 720.0),
        scale: MICRO_SCALE,
    };
    let mut world = Game::new(Sim::empty());
    let item = Item::Machine(Machine::Glyph(GlyphKind::Bonder));
    world.pin_world(item, Vec2::ZERO);
    let before = world.sim().clone();
    for scale in [0.5, 1.0, 2.0] {
        world.pinned[0].scale = scale;
        let recipe = item.recipe().unwrap();
        for (at, kind) in recipe.atoms() {
            let point = layout(item).recipe - recipe_center(recipe) + px(*at);
            let pointer = viewport.screen(point * scale * MICRO_SCALE);
            let card = world.view().item_target(pointer, &viewport, None).unwrap();
            let inventory = world
                .view()
                .item_target(Vec2::ZERO, &viewport, Some(Item::Atom(*kind)))
                .unwrap();
            assert_eq!(card, inventory);
            for target in [inventory, card] {
                target.hover().apply(&mut world);
                assert_eq!(world.hover, Some(card_item(Item::Atom(*kind))));
                for button in [MouseButton::Left, MouseButton::Right] {
                    target
                        .press(viewport.world(pointer), button)
                        .apply(&mut world);
                    assert!(matches!(world.card_drag, Some(CardDrag::New { .. })));
                    Input::MoveCard(Vec2::new(900.0, 400.0)).apply(&mut world);
                    Input::EndCard(false).apply(&mut world);
                    let pin = world.pinned.last().unwrap();
                    assert_eq!(pin.item, card_item(Item::Atom(*kind)));
                    assert_eq!(pin.anchor, Vec2::new(900.0, 400.0));
                    let id = pin.id;
                    world.unpin(id);
                }
            }
        }
    }
    assert_eq!(world.sim(), &before);
    let atom = Item::Atom(AtomKind::Plum);
    world.edit().sim.receive(atom);
    let target = world
        .view()
        .item_target(Vec2::ZERO, &viewport, Some(atom))
        .unwrap();
    assert!(
        matches!(target.press(Vec2::ZERO, MouseButton::Left), Input::Inventory(found) if found == atom)
    );
    assert!(
        matches!(target.press(Vec2::ZERO, MouseButton::Right), Input::Pin(found, _, _) if found == atom)
    );
}

#[test]
fn card_recipe_routes_chain_and_animated_atoms_are_items() {
    let mut world = Game::new(Sim::empty());
    let mut item = Item::Machine(Machine::Glyph(GlyphKind::Converter(AtomKind::Cobalt)));
    for kind in [AtomKind::Plum, AtomKind::Amber, AtomKind::Base] {
        let recipe = item.recipe().unwrap();
        let (at, _) = recipe
            .atoms()
            .iter()
            .find(|(_, atom)| *atom == kind)
            .unwrap();
        let point = layout(item).recipe - recipe_center(recipe) + px(*at);
        let target = card_target(item, point, None, TICK_MS / 1000.0, MOTION).unwrap();
        assert_eq!(target.item, Item::Atom(kind));
        target
            .press(Vec2::ZERO, MouseButton::Left)
            .apply(&mut world);
        Input::EndCard(false).apply(&mut world);
        item = world.pinned.last().unwrap().item;
        assert_eq!(item, Item::Machine(atom_machine(kind)));
    }
    let machine = Machine::Glyph(GlyphKind::Source);
    let play = Play::at(machine, 1);
    let point = layout(machine.into()).field.unwrap();
    assert_eq!(
        card_target(machine.into(), point, Some(&play), TICK_MS / 1000.0, MOTION)
            .unwrap()
            .item,
        Item::Atom(AtomKind::Base)
    );
}

#[test]
fn a_left_drag_from_a_zero_count_palette_row_keeps_the_sim_and_pins_its_card_at_the_drop() {
    let item = Item::from(Machine::Glyph(GlyphKind::Bonder));
    let mut world = Game::new(Sim::empty());
    let before = world.sim().clone();
    let destination = Vec2::new(640.0, 240.0);
    let viewport = Viewport {
        cam: Vec2::new(80.0, -30.0),
        size: Vec2::new(1280.0, 720.0),
        scale: 1.5,
    };
    world
        .view()
        .item_target(Vec2::new(90.0, 610.0), &viewport, Some(item))
        .unwrap()
        .press(viewport.world(Vec2::new(90.0, 610.0)), MouseButton::Left)
        .apply(&mut world);
    assert_eq!(world.sim(), &before);
    assert!(matches!(
        world.card_drag,
        Some(CardDrag::New {
            button: MouseButton::Left,
            ..
        })
    ));
    Input::MoveCard(viewport.world(destination)).apply(&mut world);
    Input::EndCard(false).apply(&mut world);
    assert_eq!(world.sim(), &before);
    assert_eq!(world.pinned.len(), 1);
    assert_eq!(world.pinned[0].item, item);
    assert_eq!(world.pinned[0].anchor, viewport.world(destination));
}

#[test]
fn a_left_drag_from_a_one_count_palette_row_lifts_the_item_and_pins_nothing() {
    let item = Item::from(Machine::Glyph(GlyphKind::Bonder));
    let mut world = Game::new(Sim::empty());
    world.edit().sim.receive(item);
    let before = world.sim().clone();
    let drop = Hex::new(-2, 3);
    let viewport = Viewport {
        cam: Vec2::ZERO,
        size: Vec2::new(1280.0, 720.0),
        scale: 1.0,
    };
    world
        .view()
        .item_target(Vec2::new(90.0, 610.0), &viewport, Some(item))
        .unwrap()
        .press(viewport.world(Vec2::new(90.0, 610.0)), MouseButton::Left)
        .apply(&mut world);
    assert_eq!(world.sim(), &before);
    assert!(matches!(world.focus, Some(Focus::Hold { .. })));
    assert!(world.pinned.is_empty());
    world.pointer = Some(px(drop));
    world.edit().release(Some(drop));
    assert_eq!(world.sim().inventory.count(item), Some(0));
    assert_eq!(world.sim().glyphs[0].unwrap().at, drop);
    assert!(world.pinned.is_empty());
}

#[test]
fn a_dragged_cards_anchor_is_the_world_point_under_the_drop_and_the_wheel_changes_only_its_world_scale()
 {
    let item = Machine::Glyph(GlyphKind::Bonder).into();
    let mut world = Game::new(Sim::empty());
    world.pin_world(item, Vec2::splat(20.0));
    let viewport = Viewport {
        cam: Vec2::new(80.0, -30.0),
        size: Vec2::new(1280.0, 720.0),
        scale: 1.5,
    };
    let id = world.pinned[0].id;
    let press = viewport.screen(world.pinned[0].anchor) + Vec2::splat(10.0);
    let anchor = world.pinned[0].anchor;
    use crate::gesture::{Gestures, Surface};
    use bevy_input::ButtonInput;
    let mut gestures = Gestures::default();
    let mut buttons = ButtonInput::default();
    let mut frame = |world: &mut Game, cursor, pressed| {
        buttons.clear();
        if pressed {
            buttons.press(MouseButton::Left);
        } else {
            buttons.release(MouseButton::Left);
        }
        gestures.update(
            world,
            &buttons,
            Some(cursor),
            &viewport,
            Surface {
                card: Some(id),
                ..Default::default()
            },
            |game, input| input.apply(game),
        );
    };
    frame(&mut world, press, true);
    frame(&mut world, press, false);
    assert_eq!(world.pinned[0].anchor, anchor);
    frame(&mut world, press, true);
    let destination = Vec2::new(310.0, 170.0);
    frame(&mut world, destination - Vec2::splat(20.0), true);
    frame(&mut world, destination, false);
    assert_eq!(world.pinned[0].anchor, viewport.world(destination));
    let anchor = world.pinned[0].anchor;
    let base = card_size(item);
    let mut board = viewport.clone();
    board.scale = 1.25;
    world.focus = Some(Focus::Hold {
        set: Box::new(Sim::empty()),
        offset: Vec2::ZERO,
        back: Back::Inventory,
    });
    let resize = |game: &mut Game, cursor, notches, viewport: &Viewport| {
        Gestures::resize_card(game, cursor, notches, viewport)
            .map(|input| input.apply(game))
            .is_some()
    };
    let card = resize(&mut world, viewport.screen(anchor), 2.0, &viewport);
    assert!(card);
    assert_eq!(board.scale, 1.25);
    assert!(matches!(world.focus, Some(Focus::Hold { .. })));
    let grown = zoomed(1.0, 2.0);
    assert!((world.pinned[0].scale - grown).abs() < 1e-5);
    assert_eq!(card_size(item) * world.pinned[0].scale, base * grown);
    assert_eq!(world.pinned[0].anchor, anchor);
    let card = resize(&mut world, viewport.screen(anchor), -2.0, &viewport);
    assert!(card);
    assert_eq!(board.scale, 1.25);
    assert!((world.pinned[0].scale - 1.0).abs() < 1e-5);
    let card = resize(&mut world, Vec2::new(1200.0, 40.0), 2.0, &viewport);
    assert!(!card);
    board.scroll(Vec2::new(1200.0, 40.0), 2.0);
    assert!((board.scale - zoomed(1.25, -2.0)).abs() < 1e-5);
    assert!((world.pinned[0].scale - 1.0).abs() < 1e-5);
    board.scale = 0.05;
    assert!(resize(&mut world, board.screen(anchor), 1.0, &board));
    assert!(world.pinned[0].scale > 1.0);
}

#[test]
fn two_pinned_cards_stay_over_their_world_points_through_a_pan_and_a_zoom_in_and_out_at_constant_world_scale()
 {
    let cards = [
        Pinned {
            id: 0,
            item: Machine::Glyph(GlyphKind::Bonder).into(),
            anchor: Vec2::new(-120.0, 40.0),
            scale: 1.0,
        },
        Pinned {
            id: 1,
            item: Machine::Arm(ArmLength::One).into(),
            anchor: Vec2::new(180.0, -90.0),
            scale: 0.8,
        },
    ];
    let viewports = [
        Viewport {
            cam: Vec2::ZERO,
            size: Vec2::new(1280.0, 720.0),
            scale: 1.0,
        },
        Viewport {
            cam: Vec2::new(70.0, -25.0),
            size: Vec2::new(1280.0, 720.0),
            scale: 1.0,
        },
        Viewport {
            cam: Vec2::new(70.0, -25.0),
            size: Vec2::new(1280.0, 720.0),
            scale: 0.5,
        },
        Viewport {
            cam: Vec2::new(70.0, -25.0),
            size: Vec2::new(1280.0, 720.0),
            scale: 1.0,
        },
    ];
    for card in &cards {
        let size = card_size(card.item) * card.scale;
        for viewport in &viewports {
            let (at, shown_size) = card.screen_rect(viewport);
            assert_eq!(at + shown_size / 2.0, viewport.screen(card.anchor));
            assert_eq!(shown_size * viewport.scale, size * MICRO_SCALE);
            let mut world = World::new(Sim::empty());
            world.pinned.push(card.clone());
            assert_eq!(
                world.card_at(at + shown_size - Vec2::ONE, viewport),
                Some(card.id)
            );
            assert_eq!(
                world.card_at(
                    at + shown_size + Vec2::splat(CARD_BORDER_PX + 1.0),
                    viewport
                ),
                None
            );
        }
        assert_ne!(
            card.screen_rect(&viewports[0]).0,
            card.screen_rect(&viewports[1]).0
        );
        assert_ne!(
            card.screen_rect(&viewports[1]).0,
            card.screen_rect(&viewports[2]).0
        );
        assert_eq!(
            card.screen_rect(&viewports[1]),
            card.screen_rect(&viewports[3])
        );
    }
}

#[test]
fn a_token_card_ends_at_its_recipe_and_a_machine_card_holds_its_playfield() {
    let item = Item::Token(Instr::Grab);
    let card = layout(item);
    assert_eq!(card.field, None);
    assert_eq!(
        card.size.x,
        3.0 * CARD_PAD + picture_side(item) + recipe_side()
    );
    let bonder = Machine::Glyph(GlyphKind::Bonder);
    let (lo, hi) = play_bounds(&playfield(bonder));
    let card = layout(bonder.into());
    assert_eq!(
        card.size.x,
        4.0 * CARD_PAD + picture_side(bonder.into()) + recipe_side() + (hi - lo).x
    );
    let corner = Vec2::new(card.size.x / 2.0 - CARD_PAD, (hi - lo).y / 2.0);
    assert!((card.field.unwrap() + hi).distance(corner) < 1e-3);
}

#[test]
fn an_arm_whose_compound_the_pointer_lifts_is_left_closed_on_nothing_and_its_rotate_runs() {
    let mut w = lone(
        vec![],
        vec![Arm::new(
            ArmLength::One,
            Hex::new(-1, 0),
            Direction::East,
            vec![Instr::Rot(Spin::Cw)],
        )],
    );
    w.running = false;
    w.sim.arms[0].holding = true;
    pair(&mut w, ORIGIN, BondKind::Single);
    assert_eq!(w.sim.replay(1).arms[0].stall, None);
    lift_at(&mut w, DIRS[0]);
    let to = Hex::new(3, 3);
    w.edit().release(Some(to));
    w.edit().step();
    let arm = &w.sim.arms[0];
    assert_eq!(
        (arm.stall, arm.dir, arm.holding, arm.pc),
        (None, Direction::SouthEast, true, 1)
    );
    assert_eq!(atoms(&w), vec![to.sub(DIRS[0]), to]);
    assert_eq!(w.sim.atom_at(w.sim.arms[0].hand()), None);
}

#[test]
fn a_palette_lift_or_a_tape_focus_while_a_compound_is_in_the_hand_leaves_it_there() {
    let mut w = lone(
        vec![],
        vec![Arm::new(
            ArmLength::One,
            Hex::new(5, 5),
            Direction::East,
            vec![],
        )],
    );
    w.running = false;
    pair(&mut w, ORIGIN, BondKind::Single);
    lift_at(&mut w, ORIGIN);
    let hold = w.focus.clone();
    w.edit()
        .lift(fresh(Item::Machine(Machine::Arm(ArmLength::One))));
    assert_eq!(w.focus, hold);
    w.edit().focus_tape(0);
    assert_eq!(w.focus, hold);
    assert_eq!(atoms(&w), vec![]);
    w.edit().release(None);
    assert_eq!(atoms(&w), vec![ORIGIN, DIRS[0]]);
}

#[test]
fn an_arm_covered_by_an_atom_gives_its_body_to_the_atom_and_the_rest_of_its_cell_to_the_arm() {
    let mut w = lone(
        vec![],
        vec![Arm::new(
            ArmLength::One,
            Hex::new(-1, 0),
            Direction::East,
            vec![],
        )],
    );
    w.running = false;
    pair(&mut w, ORIGIN, BondKind::Single);
    lift_at(&mut w, ORIGIN);
    taken(&held(&w).2, ORIGIN);
    w.edit().release(None);
    assert_eq!(w.focus, picked(&[Id::Atom(0)]));
    let beside = px(ORIGIN) + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
    w.press(beside, beside);
    w.edit().release(Some(ORIGIN));
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 0 }));
    let mut gesture = w.press(beside, beside);
    w.drag(&mut gesture, beside + Vec2::new(DRAG_PX * 2.0, 0.0));
    assert!(matches!(held(&w).2, Back::Pick { pick, .. } if pick == [Id::Arm(0)]));
    assert_eq!(atoms(&w).len(), 2);
}

#[test]
fn a_source_has_no_palette_row_and_no_inventory_entry_so_nothing_lifts_it() {
    let source = Item::from(Machine::Glyph(GlyphKind::Source));
    let bonder = Item::from(Machine::Glyph(GlyphKind::Bonder));
    let mut w = World::new(sim::start());
    assert_eq!(w.sim.inventory.count(source), None);
    w.sim.receive(source);
    assert_eq!(w.sim.inventory, sim::Inventory::EMPTY);
    w.edit().lift_inventory(source);
    assert_eq!(w.focus, None);
    w.sim.receive(bonder);
    w.edit().lift_inventory(bonder);
    assert!(w.holding());
}

#[test]
fn the_hand_never_picks_lifts_or_deletes_a_source() {
    let mut sim = sim::start();
    sim.portals.clear();
    let mut w = World::new(sim);
    w.running = false;
    let glyphs = w.sim.glyphs.clone();
    let source = glyphs
        .iter()
        .flatten()
        .find(|g| g.kind == GlyphKind::Source)
        .unwrap()
        .at;
    w.pointer = Some(px(source));
    w.press(px(source), px(source));
    w.edit().release(Some(source));
    assert_eq!(w.focus, None);
    w.press(px(source), px(source));
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(w.sim.glyphs, glyphs);
    lift_at(&mut w, source);
    w.pointer = Some(px(source.add(DIRS[0])));
    w.edit().release(Some(source.add(DIRS[0])));
    assert_eq!(w.sim.glyphs, glyphs);
    assert_eq!(w.focus, None);
    w.edit().step();
    let glyphs = w.sim.glyphs.clone();
    lift_at(&mut w, source);
    taken(&held(&w).2, source);
    w.edit().release(Some(source.add(DIRS[0])));
    assert_eq!(w.sim.glyphs, glyphs);
    assert_eq!(atoms(&w), vec![source.add(DIRS[0])]);
    let far = Vec2::splat(1000.0);
    w.pointer = Some(far);
    let mut gesture = w.press(-far, -far);
    w.drag(&mut gesture, far);
    w.edit().release(Some(hex_at(far)));
    assert_eq!(w.focus, picked(&[Id::Glyph(1), Id::Glyph(2), Id::Atom(0)]));
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(w.sim.glyphs, vec![glyphs[0], None, None]);
    assert_eq!(atoms(&w), vec![]);
    w.edit().step();
    let on_source = w.sim.atom_at(source).unwrap();
    w.press(px(source), px(source));
    assert_eq!(w.focus, picked(&[Id::Atom(on_source)]));
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(atoms(&w), vec![]);
    assert_eq!(w.sim.glyphs, vec![glyphs[0], None, None]);
}

#[test]
fn the_keys_write_exactly_the_tokens_the_inventory_counts_in_the_same_order() {
    let tokens: Vec<Item> = recipes()
        .iter()
        .filter(|(item, _)| matches!(item, Item::Token(_)))
        .map(|(item, _)| *item)
        .collect();
    assert_eq!(tokens, KEYS.map(|k| Item::Token(k.instr)));
}

#[test]
fn an_insert_spends_the_token_is_refused_at_zero_and_backspace_returns_it() {
    let grab = Item::Token(Instr::Grab);
    let mut w = armed(vec![]);
    w.sim.inventory = sim::Inventory::EMPTY;
    stocked(&mut w, grab, 1);
    w.edit().focus_tape(0);
    w.edit().key(KeyCode::KeyF, false);
    assert_eq!(w.sim.arms[0].tape, vec![Instr::Grab]);
    assert_eq!(count(&w, grab), 0);
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 1 }));
    let before = w.sim.clone();
    w.edit().key(KeyCode::KeyF, false);
    w.edit().key(KeyCode::KeyD, false);
    assert_eq!(w.sim, before);
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 1 }));
    w.edit().key(KeyCode::Backspace, false);
    assert_eq!(w.sim.arms[0].tape, vec![]);
    assert_eq!(count(&w, grab), 1);
    assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 0 }));
    w.edit().key(KeyCode::KeyF, false);
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!((w.sim.arms[0].tape.len(), count(&w, grab)), (0, 1));
}

#[test]
fn deleting_or_cutting_an_arm_returns_the_arm_and_every_token_on_its_tape() {
    let tape = vec![
        Instr::Grab,
        Instr::Rot(Spin::Cw),
        Instr::Move(Direction::East),
        Instr::Grab,
    ];
    let counts = |w: &World| {
        (
            count(w, Machine::Arm(ArmLength::One)),
            count(w, Item::Token(Instr::Grab)),
            count(w, Item::Token(Instr::Rot(Spin::Cw))),
            count(w, Item::Token(Instr::Move(Direction::East))),
            count(w, Item::Token(Instr::Wait)),
        )
    };
    let mut w = armed(tape.clone());
    w.sim.inventory = sim::Inventory::EMPTY;
    w.pick(vec![Id::Arm(0)]);
    w.edit().key(KeyCode::KeyZ, false);
    assert!(w.sim.arms.is_empty());
    assert_eq!(counts(&w), (1, 2, 1, 1, 0));
    let mut w = armed(tape);
    w.sim.inventory = sim::Inventory::EMPTY;
    w.pick(vec![Id::Arm(0)]);
    let copied = w.view().copy(&[Id::Arm(0)]).unwrap();
    w.edit().delete(&[Id::Arm(0)]);
    assert!(w.sim.arms.is_empty());
    assert_eq!(counts(&w), (1, 2, 1, 1, 0));
    assert!(copied.starts_with("arm "));
}

fn counts(w: &World) -> (u32, u32, u32, u32) {
    (
        count(w, BONDER),
        count(w, SECOND),
        count(w, ARM),
        count(w, GRAB),
    )
}

#[test]
fn a_paste_pays_its_whole_bill_and_a_short_one_is_refused_whole_naming_the_short_items() {
    let at = Hex::new(0, 6);
    let (mut w, text) = copied();
    for (item, n) in [(BONDER, 1), (SECOND, 1), (ARM, 1), (GRAB, 1)] {
        stocked(&mut w, item, n);
    }
    let before = w.sim.clone();
    pasted(&mut w, &text, at);
    assert_eq!(w.sim, before);
    assert_eq!(w.focus, None);
    let refused = |short: Vec<Short>| Some(Refused { at, short });
    assert_eq!(w.refused, refused(vec![short(GRAB, 1, 2)]));
    assert!(w.sim.inventory.spend(BONDER));
    pasted(&mut w, &text, at);
    assert_eq!(
        w.sim.inventory,
        after_spending(&before, BONDER, 1).inventory
    );
    assert_eq!(w.sim.glyphs, before.glyphs);
    assert_eq!(w.sim.arms, before.arms);
    assert_eq!(
        w.refused,
        refused(vec![short(BONDER, 0, 1), short(GRAB, 1, 2)])
    );
    stocked(&mut w, BONDER, 1);
    stocked(&mut w, GRAB, 1);
    let set = text.parse::<Fragment>().unwrap().into_sim();
    pasted(&mut w, &text, at);
    assert_eq!(w.refused, None);
    assert_eq!(w.sim.arms.len(), 2);
    assert_eq!(w.sim.arms[1].tape, vec![Instr::Grab, Instr::Grab]);
    let expected: Vec<Glyph> = set
        .glyphs
        .iter()
        .flatten()
        .map(|g| Glyph::new(g.kind, at.add(g.at), g.dir))
        .collect();
    assert_eq!(w.sim.glyphs[2], Some(expected[0]));
    assert_eq!(w.sim.glyphs[3], Some(expected[1]));
    assert_eq!(counts(&w), (0, 0, 0, 0));
    let pasted = [Id::Arm(1), Id::Glyph(2), Id::Glyph(3)];
    assert_eq!(w.focus, picked(&pasted));
    let over = at.add(DIRS[0]);
    drag(&mut w, at, over);
    assert_eq!(
        w.sim.glyphs[2],
        Some(Glyph::new(
            expected[0].kind,
            expected[0].at.add(DIRS[0]),
            expected[0].dir
        ))
    );
    assert_eq!(counts(&w), (0, 0, 0, 0));
    assert_eq!(w.refused, None);
    assert_eq!(w.focus, picked(&pasted));
    w.edit().key(KeyCode::KeyZ, false);
    assert_eq!(counts(&w), (1, 1, 1, 2));
    assert_eq!(w.sim.arms.len(), 1);
    assert_eq!(w.sim.glyphs[0], Some(bonder(ORIGIN, Direction::East)));
    assert_eq!(
        w.sim.glyphs[1],
        Some(Glyph::new(
            GlyphKind::SecondBond,
            SECOND_AT,
            Direction::East
        ))
    );
    assert_eq!(&w.sim.glyphs[2..], &[None, None]);
}

#[test]
fn a_compound_paste_pays_for_its_atoms_and_double_bonds_or_changes_nothing() {
    let base = Item::Atom(AtomKind::Base);
    let text = "B0,0 B1,0 0,0=1,0";
    let at = Hex::new(4, 4);
    let mut affordable = lone(vec![], vec![]);
    stocked(&mut affordable, base, 3);
    assert!(affordable.edit().paste_text(text));
    affordable.edit().place(Some(at));
    assert_eq!(count(&affordable, base), 0);
    assert_eq!(affordable.sim.atoms.iter().flatten().count(), 2);
    assert_eq!(affordable.sim.bonds.len(), 1);
    assert_eq!(affordable.sim.bonds[0].kind, BondKind::Double);

    let mut unaffordable = lone(vec![], vec![]);
    stocked(&mut unaffordable, base, 2);
    let before = unaffordable.sim.clone();
    assert!(unaffordable.edit().paste_text(text));
    unaffordable.edit().place(Some(at));
    assert_eq!(unaffordable.sim, before);
    assert_eq!(
        unaffordable.refused,
        Some(Refused {
            at,
            short: vec![short(base, 2, 3)]
        })
    );
}

#[test]
fn one_notation_copies_and_pastes_two_machines_a_mid_program_tape_and_a_compound() {
    let mut source = lone(
        vec![bonder(Hex::new(-3, 2), Direction::NorthWest)],
        vec![Arm::new(
            ArmLength::One,
            Hex::new(2, -1),
            Direction::SouthEast,
            vec![Instr::Grab, Instr::Move(Direction::NorthWest), Instr::Drop],
        )],
    );
    source.sim.arms[0].pc = 1;
    let a = source.sim.spawn(Atom {
        kind: AtomKind::Base,
        pos: Hex::new(0, 3),
    });
    let b = source.sim.spawn(Atom {
        kind: AtomKind::Amber,
        pos: Hex::new(1, 3),
    });
    source.sim.bonds.push(sim::Bond {
        a,
        b,
        kind: BondKind::Single,
    });
    let ids = [Id::Arm(0), Id::Glyph(0), Id::Atom(a)];
    let text = source.view().copy(&ids).unwrap();
    let fragment = text.parse::<Fragment>().unwrap().into_sim();
    assert_eq!(Fragment::of(&fragment).unwrap().to_string(), text);

    let mut target = lone(vec![], vec![]);
    for item in fragment.bill() {
        target.sim.receive(item);
    }
    assert!(target.edit().paste_text(&text));
    target.edit().key(KeyCode::KeyD, false);
    let at = Hex::new(8, 5);
    target.edit().place(Some(at));
    assert_eq!(target.sim.arms[0].pc, 1);
    assert_eq!(target.sim.arms[0].tape, source.sim.arms[0].tape);
    assert_eq!(target.sim.arms[0].dir, fragment.arms[0].dir.rotated(1));
    assert_eq!(
        target.sim.arms[0].pivot,
        at.add(fragment.arms[0].pivot.rotate(ORIGIN, Spin::Cw))
    );
    assert_eq!(Fragment::of(&target.sim).unwrap().to_string(), text);
}

#[test]
fn one_malformed_machine_line_refuses_the_whole_paste_byte_equal() {
    let mut w = lone(vec![bonder(Hex::new(2, 2), Direction::East)], vec![]);
    stocked(&mut w, Machine::Arm(ArmLength::One), 1);
    stocked(&mut w, Item::Token(Instr::Grab), 1);
    stocked(&mut w, Item::Atom(AtomKind::Base), 1);
    let before = save::encode(&w.sim, "test");
    let text = "B0,0\narm 1,0 0 F nope\nbonder 2,0 0";
    assert!(!w.edit().paste_text(text));
    assert_eq!(save::encode(&w.sim, "test"), before);
    assert_eq!(w.focus, None);
    assert_eq!(w.refused, None);
}

#[test]
fn an_unrepresentable_fragment_translation_is_refused_byte_equal() {
    let mut w = lone(vec![], vec![]);
    stocked(&mut w, Item::Atom(AtomKind::Base), 2);
    let before = save::encode(&w.sim, "test");
    assert!(w.edit().paste_text("B0,0\nB0,2147483647"));
    w.edit().place(Some(Hex::new(0, 1)));
    assert_eq!(save::encode(&w.sim, "test"), before);
    assert_eq!(w.focus, None);
    assert_eq!(w.refused, None);
}

#[test]
fn an_arm_whose_translated_hand_is_outside_the_grid_is_refused_byte_equal() {
    let mut w = lone(vec![], vec![]);
    stocked(&mut w, Machine::Arm(ArmLength::One), 1);
    let before = save::encode(&w.sim, "test");
    assert!(w.edit().paste_text("arm 1 0,0 0 - 0"));
    w.edit().place(Some(Hex::new(i32::MAX, 0)));
    assert_eq!(save::encode(&w.sim, "test"), before);
    assert_eq!(w.focus, None);
    assert_eq!(w.refused, None);
}

#[test]
fn a_fragment_that_cannot_be_written_is_not_cut() {
    let mut w = lone(
        vec![],
        vec![
            Arm::new(
                ArmLength::One,
                Hex::new(i32::MIN, 0),
                Direction::East,
                vec![],
            ),
            Arm::new(
                ArmLength::One,
                Hex::new(i32::MAX, 0),
                Direction::West,
                vec![],
            ),
        ],
    );
    let ids = [Id::Arm(0), Id::Arm(1)];
    w.pick(ids.to_vec());
    let before = save::encode(&w.sim, "test");
    assert!(w.view().copy(&ids).is_none());
    w.edit().key(KeyCode::KeyX, false);
    assert_eq!(save::encode(&w.sim, "test"), before);
    assert_eq!(w.focus, picked(&ids));
}

#[test]
fn a_paste_does_not_replace_a_held_fragment() {
    let mut w = lone(vec![], vec![]);
    assert!(w.edit().paste_text("bonder 0,0 0"));
    assert!(!w.edit().paste_text("arm 1 0,0 0 - 0"));
    let Some(Focus::Hold { set, .. }) = &w.focus else {
        panic!("a held fragment")
    };
    assert_eq!(set.arms.len(), 0);
    assert_eq!(set.glyphs[0].unwrap().kind, GlyphKind::Bonder);
}

#[test]
fn an_atom_drag_from_the_palette_places_one_atom_and_spends_one() {
    let item = Item::Atom(AtomKind::Amber);
    let at = Hex::new(4, 4);
    let mut w = lone(vec![], vec![]);
    stocked(&mut w, item, 1);
    w.edit().lift_inventory(item);
    w.edit().place(Some(at));
    assert_eq!(count(&w, item), 0);
    assert_eq!(
        w.sim.atom_at(at).map(|id| w.sim.atoms[id].unwrap().kind),
        Some(AtomKind::Amber)
    );
}

#[test]
fn a_compound_paste_is_refused_on_an_atom_and_beyond_ghost_zero() {
    let base = Item::Atom(AtomKind::Base);
    let text = "B0,0 B1,0 0,0-1,0";
    let at = Hex::new(4, 4);
    let mut occupied = lone(vec![], vec![]);
    stocked(&mut occupied, base, 4);
    occupied.sim.spawn(Atom {
        kind: AtomKind::Base,
        pos: at,
    });
    let before = occupied.sim.clone();
    assert!(occupied.edit().paste_text(text));
    occupied.edit().place(Some(at));
    assert_eq!(occupied.sim, before);
    assert_eq!(occupied.refused, None);

    let mut on_base = lone(
        vec![],
        vec![Arm::new(ArmLength::One, at, Direction::East, vec![])],
    );
    stocked(&mut on_base, base, 2);
    let before = on_base.sim.clone();
    assert!(on_base.edit().paste_text(text));
    on_base.edit().place(Some(at));
    assert_eq!(on_base.sim, before);
    assert_eq!(count(&on_base, base), 2);

    let mut ghost = lone(vec![], vec![]);
    stocked(&mut ghost, base, 2);
    ghost.edit().resim(1);
    let before = ghost.sim.clone();
    assert!(ghost.edit().paste_text(text));
    ghost.edit().place(Some(at));
    assert_eq!(ghost.sim, before);
    assert_eq!(count(&ghost, base), 2);
}

#[test]
fn the_refusal_line_goes_on_the_next_press_and_on_the_next_key() {
    let at = Hex::new(0, 6);
    let (mut w, text) = copied();
    let before = w.sim.clone();
    let line = Some(Refused {
        at,
        short: vec![
            short(BONDER, 0, 1),
            short(SECOND, 0, 1),
            short(ARM, 0, 1),
            short(GRAB, 0, 2),
        ],
    });
    pasted(&mut w, &text, at);
    assert_eq!(w.sim, before);
    assert_eq!(w.focus, None);
    assert_eq!(w.refused, line);
    let ground = Hex::new(6, 6);
    w.press(px(ground), px(ground));
    assert_eq!(w.refused, None);
    w.edit().release(Some(ground));
    pasted(&mut w, &text, at);
    assert_eq!(w.refused, line);
    w.edit().key(KeyCode::Escape, false);
    assert_eq!(w.refused, None);
}

#[test]
fn a_viewport_maps_screen_to_world_and_back() {
    let v = Viewport {
        cam: Vec2::new(30.0, -70.0),
        size: Vec2::new(1280.0, 720.0),
        scale: 0.5,
    };
    for p in [Vec2::ZERO, Vec2::new(1280.0, 720.0), Vec2::new(17.0, 400.0)] {
        assert_eq!(v.screen(v.world(p)), p);
    }
    assert_eq!(v.screen(v.cam), Vec2::new(640.0, 360.0));
}

#[test]
fn zoom_about_a_pointer_keeps_card_hit_testing_on_the_updated_camera() {
    let mut viewport = Viewport {
        cam: Vec2::new(30.0, -70.0),
        size: Vec2::new(1280.0, 720.0),
        scale: 1.0,
    };
    let pointer = Vec2::new(180.0, 140.0);
    let fixed = viewport.world(pointer);
    let mut world = World::new(Sim::empty());
    let anchor = viewport.world(Vec2::new(900.0, 460.0));
    let id = world.pin_world(Machine::Arm(ArmLength::One).into(), anchor);
    viewport.zoom_about(pointer, 0.5);
    assert_eq!(viewport.world(pointer), fixed);
    assert_eq!(world.card_at(viewport.screen(anchor), &viewport), Some(id));
}

#[test]
fn portal_focus_keeps_the_recording_format() {
    for (crossing, json) in [
        (Crossing::Enter(3), r#"{"Focus":3}"#),
        (Crossing::Exit, r#"{"Focus":null}"#),
    ] {
        let input = Input::Focus(crossing);
        assert_eq!(serde_json::to_string(&input).unwrap(), json);
        assert_eq!(serde_json::from_str::<Input>(json).unwrap(), input);
    }
}
