use crate::sim::Direction;
use crate::sim::{
    Arm, ArmLength, Atom, AtomKind, Bond, BondKind, DIRS, Glyph, GlyphKind, Hex, Instr, Item,
    MAX_COMPOUND_ATOMS, Machine, Sim, Spin, Tier,
};
use std::fmt;
use std::ops::{Add, Sub};
use std::str::FromStr;
use std::sync::OnceLock;

pub const RECIPES: [(Item, &str); 29] = [
    (glyph(GlyphKind::Bonder), "B0,0 B0,1 0,0-0,1"),
    (
        glyph(GlyphKind::SecondBond),
        "B0,0 B0,1 B1,0 0,0-0,1 0,0-1,0 0,1-1,0",
    ),
    (glyph(GlyphKind::Breaker), "B0,0 B0,1 0,0=0,1"),
    (
        Item::Machine(Machine::Arm(ArmLength::One)),
        "C0,1 C0,2 C1,0 C1,1 C2,1 0,1-1,0 0,2-1,1 1,0-1,1 1,1-2,1",
    ),
    (
        Item::Machine(Machine::Arm(ArmLength::Two)),
        "C0,1 C0,2 C1,0 C1,1 C2,1 C3,1 0,1-1,0 0,2-1,1 1,0-1,1 1,1-2,1 2,1-3,1",
    ),
    (
        Item::Machine(Machine::Arm(ArmLength::Three)),
        "C0,1 C0,2 C1,0 C1,1 C2,1 C3,1 C4,1 0,1-1,0 0,2-1,1 1,0-1,1 1,1-2,1 2,1-3,1 3,1-4,1",
    ),
    (
        glyph(GlyphKind::Converter(AtomKind::Amber)),
        "B0,0 B0,1 B1,0 B1,1 0,0-0,1 0,0=1,0 0,1-1,1",
    ),
    (
        glyph(GlyphKind::Output(Tier::One)),
        "B0,0 B0,1 B1,1 0,0-0,1 0,1-1,1",
    ),
    (
        glyph(GlyphKind::Output(Tier::Two)),
        "B0,1 B1,1 B1,2 B2,0 0,1-1,1 1,1-1,2 1,1-2,0",
    ),
    (
        glyph(GlyphKind::Resonator),
        "B0,0 A0,1 A1,0 0,0-0,1 0,0-1,0",
    ),
    (
        glyph(GlyphKind::Converter(AtomKind::Cobalt)),
        "B0,0 B0,1 B0,2 A1,0 A1,1 P1,2 0,0-0,1 0,0-1,0 0,1=0,2 0,1-1,1 0,2-1,2 1,0-1,1 1,1-1,2",
    ),
    (glyph(GlyphKind::Fuse), "C0,0 C0,1 C0,2 0,0-0,1 0,1-0,2"),
    (
        glyph(GlyphKind::Output(Tier::Three)),
        "B0,1 B0,2 B1,0 J1,1 B1,2 B2,0 B2,1 0,1-1,1 0,2-1,1 1,0-1,1 1,1-1,2 1,1-2,0 1,1-2,1",
    ),
    (
        glyph(GlyphKind::Reification),
        "B0,2 B0,3 B0,4 B1,1 B1,2 B1,3 B1,4 B2,0 B2,1 B2,2 B2,3 B2,4 B3,0 B3,1 B3,2 B3,3 B4,0 B4,1 B4,2 0,2-0,3 0,2-1,1 0,2-1,2 0,3-0,4 0,3-1,2 0,3-1,3 0,4-1,3 0,4-1,4 1,1-1,2 1,1-2,0 1,1-2,1 1,2-1,3 1,2-2,1 1,2-2,2 1,3-1,4 1,3-2,2 1,3-2,3 1,4-2,3 1,4-2,4 2,0-2,1 2,0-3,0 2,1-2,2 2,1-3,0 2,1-3,1 2,2-2,3 2,2-3,1 2,2-3,2 2,3-2,4 2,3-3,2 2,3-3,3 2,4-3,3 3,0-3,1 3,0-4,0 3,1-3,2 3,1-4,0 3,1-4,1 3,2-3,3 3,2-4,1 3,2-4,2 3,3-4,2 4,0-4,1 4,1-4,2",
    ),
    (Item::Token(Instr::Grab), "C0,0"),
    (Item::Token(Instr::Drop), "B0,0 C0,1 0,0-0,1"),
    (
        Item::Token(Instr::Rot(Spin::Ccw)),
        "B0,0 B0,1 C1,0 0,0-0,1 0,0-1,0 0,1-1,0",
    ),
    (
        Item::Token(Instr::Rot(Spin::Cw)),
        "B0,0 B0,1 C1,0 0,0=0,1 0,0-1,0 0,1-1,0",
    ),
    (
        Item::Token(Instr::Pivot(Spin::Ccw)),
        "B0,0 B0,1 C1,0 0,0-1,0 0,1-1,0",
    ),
    (
        Item::Token(Instr::Pivot(Spin::Cw)),
        "B0,0 C0,1 B1,1 0,0-0,1 0,1-1,1",
    ),
    (Item::Token(Instr::Wait), "B0,0 C0,1 B0,2 0,0-0,1 0,1-0,2"),
    (
        Item::Token(Instr::Move(Direction::East)),
        "B0,0 B0,1 C1,0 0,0-0,1 0,1-1,0",
    ),
    (
        Item::Token(Instr::Move(Direction::SouthEast)),
        "B0,0 B0,1 C1,1 0,0-0,1 0,1-1,1",
    ),
    (
        Item::Token(Instr::Move(Direction::SouthWest)),
        "B0,0 B0,1 C0,2 0,0=0,1 0,1-0,2",
    ),
    (
        Item::Token(Instr::Move(Direction::West)),
        "B0,0 B0,1 C1,1 0,0=0,1 0,1-1,1",
    ),
    (
        Item::Token(Instr::Move(Direction::NorthWest)),
        "B0,0 B0,1 C1,0 0,0=0,1 0,1-1,0",
    ),
    (
        Item::Token(Instr::Move(Direction::NorthEast)),
        "B0,0 B0,1 C0,2 0,0-0,1 0,1-0,2",
    ),
    (
        Item::Machine(Machine::Portal),
        "B0,1 B0,2 B1,0 B1,2 B2,0 B2,1 0,1-0,2 0,1-1,0 0,2-1,2 1,0-2,0 1,2-2,1 2,0-2,1",
    ),
    (
        glyph(GlyphKind::SourceTwo),
        "P0,1 P0,2 P1,0 P1,2 P2,0 0,1=0,2 0,1=1,0 0,2=1,2 1,0=2,0",
    ),
];

#[derive(Clone, Copy)]
pub enum AtomRoute {
    Source,
    Resonator,
    Fuse,
    Converter(&'static str),
}

pub const ATOM_ROUTES: [(AtomKind, AtomRoute); 5] = [
    (AtomKind::Base, AtomRoute::Source),
    (
        AtomKind::Amber,
        AtomRoute::Converter("B0,0 B0,1 B1,0 0,0-0,1 0,0-1,0"),
    ),
    (AtomKind::Plum, AtomRoute::Resonator),
    (AtomKind::Cobalt, AtomRoute::Converter("B0,0")),
    (AtomKind::Jade, AtomRoute::Fuse),
];

pub fn atom_route(kind: AtomKind) -> AtomRoute {
    ATOM_ROUTES
        .iter()
        .find(|(made, _)| *made == kind)
        .map(|(_, route)| *route)
        .expect("an atom route")
}

pub fn atom_machine(kind: AtomKind) -> Machine {
    match atom_route(kind) {
        AtomRoute::Source => Machine::Glyph(GlyphKind::Source),
        AtomRoute::Resonator => Machine::Glyph(GlyphKind::Resonator),
        AtomRoute::Fuse => Machine::Glyph(GlyphKind::Fuse),
        AtomRoute::Converter(_) => Machine::Glyph(GlyphKind::Converter(kind)),
    }
}

const fn glyph(kind: GlyphKind) -> Item {
    Item::Machine(Machine::Glyph(kind))
}

fn all_recipes() -> &'static [(Item, Form)] {
    static FORMS: OnceLock<Vec<(Item, Form)>> = OnceLock::new();
    FORMS.get_or_init(|| {
        RECIPES
            .iter()
            .map(|(item, text)| {
                let form = text
                    .parse()
                    .unwrap_or_else(|e| panic!("the recipe of {item:?}: {e}"));
                (*item, form)
            })
            .collect()
    })
}

pub const CRAFT_RECIPE_COUNT: usize = {
    let mut count = 0;
    let mut i = 0;
    while i < RECIPES.len() {
        if !matches!(RECIPES[i].0, Item::Machine(Machine::Glyph(kind)) if kind.is_source()) {
            count += 1;
        }
        i += 1;
    }
    count
};

pub fn recipes() -> &'static [(Item, Form)] {
    static CRAFTS: OnceLock<Vec<(Item, Form)>> = OnceLock::new();
    CRAFTS.get_or_init(|| all_recipes().iter()
        .filter(|(item, _)| !matches!(item, Item::Machine(Machine::Glyph(kind)) if kind.is_source()))
        .cloned().collect())
}

pub fn source_upgrade() -> &'static Form {
    &all_recipes()
        .iter()
        .find(|(item, _)| *item == glyph(GlyphKind::SourceTwo))
        .expect("the source upgrade row")
        .1
}

/// Why a simulation cannot be written as a [`Fragment`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FragmentError {
    /// It holds a portal.
    Portal,
    /// It holds a machine that a player cannot place.
    Unplaceable(GlyphKind),
    /// A machine at this cell reaches past the end of the grid.
    OutsideGrid(Hex),
    /// A bond joins an atom to itself, to nothing, or to an atom it is already bonded to.
    Bond,
    /// One of its six turns does not fit in the grid.
    TooWide,
    /// Its parts overlap, or a compound has more than [`MAX_COMPOUND_ATOMS`] atoms.
    Overfull,
}

impl fmt::Display for FragmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Portal => f.write_str("a portal cannot be copied"),
            Self::Unplaceable(kind) => write!(f, "{kind:?} cannot be copied"),
            Self::OutsideGrid(at) => {
                write!(f, "the machine at {} reaches outside the grid", cell(*at))
            }
            Self::Bond => f.write_str("a bond is not between two atoms, or is there twice"),
            Self::TooWide => f.write_str("the fragment cannot turn inside the grid"),
            Self::Overfull => {
                f.write_str("the fragment overlaps itself or has too large a compound")
            }
        }
    }
}

impl std::error::Error for FragmentError {}

/// Why a text does not parse as a [`Form`] or a [`Fragment`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// A token is not what its place in the text calls for.
    Unexpected {
        token: String,
        expected: &'static str,
    },
    /// A token or line stands on a cell already taken.
    Overlap(String),
    /// A bond joins a cell to itself, to no atom, or to a cell it is already bonded to.
    Bond(String),
    /// A compound has no atom.
    Empty,
    /// A compound has this many atoms, over [`MAX_COMPOUND_ATOMS`].
    TooManyAtoms(usize),
    /// The bonds do not join every atom of a compound.
    Disconnected,
    /// The text parses, and what it describes is not a fragment.
    Fragment(FragmentError),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unexpected { token, expected } => write!(f, "{token:?} is not {expected}"),
            Self::Overlap(text) => write!(f, "{text:?} stands on a cell already taken"),
            Self::Bond(token) => write!(f, "{token:?} is not a new bond between two atoms"),
            Self::Empty => f.write_str("no atom"),
            Self::TooManyAtoms(count) => write!(f, "{count} atoms, over {MAX_COMPOUND_ATOMS}"),
            Self::Disconnected => f.write_str("not one compound"),
            Self::Fragment(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ParseError {}

impl From<FragmentError> for ParseError {
    fn from(error: FragmentError) -> Self {
        Self::Fragment(error)
    }
}

fn unexpected(token: &str, expected: &'static str) -> ParseError {
    ParseError::Unexpected {
        token: token.to_owned(),
        expected,
    }
}

/// A compound up to translation and rotation: two compounds are the same molecule exactly when
/// their forms are equal.
///
/// Written as atoms, a kind letter and a cell, then bonds, two cells joined by `-` or `=`:
///
/// ```
/// use ziral_sim::form::Form;
///
/// let form: Form = "B0,0 B0,1 0,0-0,1".parse()?;
/// assert_eq!(form.to_string(), "B0,0 B0,1 0,0-0,1");
/// assert_eq!(form, "B3,5 B4,5 3,5-4,5".parse()?);
/// # Ok::<(), ziral_sim::form::ParseError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Form {
    atoms: Vec<(Hex, AtomKind)>,
    bonds: Vec<(Hex, Hex, BondKind)>,
}

/// Loose machines and compounds a player can copy, in the one position and rotation that every
/// copy of them shares.
///
/// Written as one compound or machine a line. An arm is its length, cell, direction, tape and
/// tape position; another machine is its name, cell and direction:
///
/// ```
/// use ziral_sim::form::Fragment;
///
/// let fragment: Fragment = "arm 1 2,0 1 FwR 1\nbonder 0,2 4".parse()?;
/// assert_eq!(fragment.into_sim().arms[0].tape.len(), 3);
/// # Ok::<(), ziral_sim::form::ParseError>(())
/// ```
#[derive(Clone, Debug)]
pub struct Fragment(Sim);

impl Fragment {
    pub fn of(sim: &Sim) -> Result<Fragment, FragmentError> {
        validate_fragment(sim)?;
        let posed = (0..6)
            .map(|turn| posed(sim, turn))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .min_by_key(fragment_key)
            .expect("six turns");
        validate_fragment(&posed).map_err(|_| FragmentError::TooWide)?;
        validate_turns(&posed)?;
        parse_fragment(&fragment_text(&posed))
            .map(Fragment)
            .map_err(|_| FragmentError::Overfull)
    }

    pub fn into_sim(self) -> Sim {
        self.0
    }
}

impl Form {
    pub fn of(sim: &Sim) -> Form {
        let atoms: Vec<Atom> = sim.atoms.iter().flatten().copied().collect();
        (0..6)
            .map(|turn| {
                let at = |atom: &Atom| atom.pos.turned(turn);
                let origin = Hex::new(
                    atoms.iter().map(|a| at(a).q).min().unwrap_or(0),
                    atoms.iter().map(|a| at(a).r).min().unwrap_or(0),
                );
                let mut placed: Vec<(Hex, AtomKind)> = atoms
                    .iter()
                    .map(|atom| (at(atom).sub(origin), atom.kind))
                    .collect();
                let mut bonds: Vec<(Hex, Hex, BondKind)> = sim
                    .bonds
                    .iter()
                    .map(|bond| {
                        let end = |id: usize| at(&sim.atoms[id].unwrap()).sub(origin);
                        let (a, b) = (end(bond.a), end(bond.b));
                        (a.min(b), a.max(b), bond.kind)
                    })
                    .collect();
                placed.sort_unstable();
                bonds.sort_unstable();
                Form {
                    atoms: placed,
                    bonds,
                }
            })
            .min()
            .expect("six turns")
    }

    pub fn atoms(&self) -> &[(Hex, AtomKind)] {
        &self.atoms
    }

    pub fn centre(&self, radius: i32) -> Option<Hex> {
        let first = self.atoms.first()?.0;
        let within = |c: &Hex| self.atoms.iter().all(|(at, _)| at.sub(*c).ring() <= radius);
        self.atoms
            .iter()
            .map(|(at, _)| *at)
            .chain(DIRS.iter().map(|d| first.add(*d)))
            .find(within)
    }

    pub fn sim(&self) -> Sim {
        let mut sim = Sim::empty();
        for (pos, kind) in &self.atoms {
            sim.spawn(Atom {
                kind: *kind,
                pos: *pos,
            });
        }
        for (a, b, kind) in &self.bonds {
            let end = |at: Hex| sim.atom_at(at).expect("a bond joins atoms of the form");
            let bond = Bond {
                a: end(*a),
                b: end(*b),
                kind: *kind,
            };
            sim.bonds.push(bond);
        }
        sim
    }

    pub fn crafts(&self) -> Option<Item> {
        recipes()
            .iter()
            .find(|(_, form)| form == self)
            .map(|(item, _)| *item)
    }
}

fn letter(kind: AtomKind) -> char {
    match kind {
        AtomKind::Base => 'B',
        AtomKind::Amber => 'A',
        AtomKind::Plum => 'P',
        AtomKind::Cobalt => 'C',
        AtomKind::Jade => 'J',
    }
}

fn kind(letter: char) -> Option<AtomKind> {
    match letter {
        'B' => Some(AtomKind::Base),
        'A' => Some(AtomKind::Amber),
        'P' => Some(AtomKind::Plum),
        'C' => Some(AtomKind::Cobalt),
        'J' => Some(AtomKind::Jade),
        _ => None,
    }
}

fn cell(at: Hex) -> String {
    format!("{},{}", at.q, at.r)
}

impl fmt::Display for Form {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let atoms = self
            .atoms
            .iter()
            .map(|(at, kind)| format!("{}{}", letter(*kind), cell(*at)));
        let bonds = self.bonds.iter().map(|(a, b, kind)| {
            let mark = match kind {
                BondKind::Single => '-',
                BondKind::Double => '=',
            };
            format!("{}{mark}{}", cell(*a), cell(*b))
        });
        f.write_str(&atoms.chain(bonds).collect::<Vec<_>>().join(" "))
    }
}

fn machine_name(kind: GlyphKind) -> &'static str {
    match kind {
        GlyphKind::Source | GlyphKind::SourceTwo => {
            panic!("a source is world-placed and never copied")
        }
        GlyphKind::Bonder => "bonder",
        GlyphKind::SecondBond => "second-bond",
        GlyphKind::Breaker => "breaker",
        GlyphKind::Reification => "reification",
        GlyphKind::Converter(AtomKind::Base | AtomKind::Plum | AtomKind::Jade) => {
            panic!("only amber and cobalt have converters")
        }
        GlyphKind::Converter(AtomKind::Amber) => "amber-converter",
        GlyphKind::Resonator => "resonator",
        GlyphKind::Converter(AtomKind::Cobalt) => "cobalt-converter",
        GlyphKind::Fuse => "fuse",
        GlyphKind::Output(Tier::One) => "output-1",
        GlyphKind::Output(Tier::Two) => "output-2",
        GlyphKind::Output(Tier::Three) => "output-3",
    }
}

fn footprint_fits(kind: GlyphKind, at: Hex, dir: Direction) -> bool {
    kind.cells().iter().all(|cell| {
        let offset = cell.turned(dir as usize);
        at.q.checked_add(offset.q).is_some() && at.r.checked_add(offset.r).is_some()
    })
}

fn reach(arm: &Arm) -> Result<Hex, FragmentError> {
    arm.pivot
        .checked_add(arm.dir.step().scale(arm.length.cells()))
        .ok_or(FragmentError::OutsideGrid(arm.pivot))
}

fn validate_fragment(sim: &Sim) -> Result<(), FragmentError> {
    if sim.portals.iter().any(Option::is_some) {
        return Err(FragmentError::Portal);
    }
    for glyph in sim.glyphs.iter().flatten() {
        if matches!(
            glyph.kind,
            GlyphKind::Source
                | GlyphKind::SourceTwo
                | GlyphKind::Converter(AtomKind::Base | AtomKind::Plum | AtomKind::Jade)
        ) {
            return Err(FragmentError::Unplaceable(glyph.kind));
        }
        if !footprint_fits(glyph.kind, glyph.at, glyph.dir) {
            return Err(FragmentError::OutsideGrid(glyph.at));
        }
    }
    for arm in &sim.arms {
        reach(arm)?;
    }
    let missing = |id: usize| sim.atoms.get(id).and_then(Option::as_ref).is_none();
    for (i, bond) in sim.bonds.iter().enumerate() {
        if bond.a == bond.b
            || missing(bond.a)
            || missing(bond.b)
            || sim.bond_between(bond.a, bond.b) != Some(i)
        {
            return Err(FragmentError::Bond);
        }
    }
    Ok(())
}

fn validate_turns(sim: &Sim) -> Result<(), FragmentError> {
    let hands = sim.arms.iter().map(|arm| reach(arm).expect("a valid arm"));
    let mut cells = sim.ids().flat_map(|id| sim.stands(id)).chain(hands);
    let leaves = |at: Hex| {
        (0..6).any(|turn| {
            let (q, r) = wide_turn(at, turn);
            i32::try_from(q).is_err() || i32::try_from(r).is_err()
        })
    };
    if cells.any(leaves) {
        return Err(FragmentError::TooWide);
    }
    Ok(())
}

fn glyph_kind(name: &str) -> Option<GlyphKind> {
    match name {
        "bonder" => Some(GlyphKind::Bonder),
        "second-bond" => Some(GlyphKind::SecondBond),
        "breaker" => Some(GlyphKind::Breaker),
        "reification" => Some(GlyphKind::Reification),
        "amber-converter" => Some(GlyphKind::Converter(AtomKind::Amber)),
        "resonator" => Some(GlyphKind::Resonator),
        "cobalt-converter" => Some(GlyphKind::Converter(AtomKind::Cobalt)),
        "fuse" => Some(GlyphKind::Fuse),
        "output-1" => Some(GlyphKind::Output(Tier::One)),
        "output-2" => Some(GlyphKind::Output(Tier::Two)),
        "output-3" => Some(GlyphKind::Output(Tier::Three)),
        _ => None,
    }
}

fn instruction_letter(instr: Instr) -> char {
    match instr {
        Instr::Grab => 'F',
        Instr::Drop => 'R',
        Instr::Rot(Spin::Ccw) => 'A',
        Instr::Rot(Spin::Cw) => 'D',
        Instr::Pivot(Spin::Ccw) => 'Q',
        Instr::Pivot(Spin::Cw) => 'E',
        Instr::Wait => 'X',
        Instr::Move(Direction::East) => 'w',
        Instr::Move(Direction::SouthEast) => 'e',
        Instr::Move(Direction::SouthWest) => 'c',
        Instr::Move(Direction::West) => 'x',
        Instr::Move(Direction::NorthWest) => 'z',
        Instr::Move(Direction::NorthEast) => 'q',
    }
}

fn instruction(letter: char) -> Option<Instr> {
    match letter {
        'F' => Some(Instr::Grab),
        'R' => Some(Instr::Drop),
        'A' => Some(Instr::Rot(Spin::Ccw)),
        'D' => Some(Instr::Rot(Spin::Cw)),
        'Q' => Some(Instr::Pivot(Spin::Ccw)),
        'E' => Some(Instr::Pivot(Spin::Cw)),
        'X' => Some(Instr::Wait),
        'w' => Some(Instr::Move(Direction::East)),
        'e' => Some(Instr::Move(Direction::SouthEast)),
        'c' => Some(Instr::Move(Direction::SouthWest)),
        'x' => Some(Instr::Move(Direction::West)),
        'z' => Some(Instr::Move(Direction::NorthWest)),
        'q' => Some(Instr::Move(Direction::NorthEast)),
        _ => None,
    }
}

fn machine_lines(sim: &Sim) -> Vec<String> {
    sim.glyphs
        .iter()
        .flatten()
        .map(|g| format!("{} {} {}", machine_name(g.kind), cell(g.at), g.dir as usize))
        .chain(sim.arms.iter().map(|a| {
            let tape = if a.tape.is_empty() {
                "-".to_string()
            } else {
                a.tape.iter().copied().map(instruction_letter).collect()
            };
            format!(
                "arm {} {} {} {tape} {}",
                a.length.cells(),
                cell(a.pivot),
                a.dir as usize,
                a.pc
            )
        }))
        .collect()
}

fn fragment_text(sim: &Sim) -> String {
    let mut lines = machine_lines(sim);
    let mut seen = Vec::new();
    for i in sim
        .atoms
        .iter()
        .enumerate()
        .filter_map(|(i, a)| a.map(|_| i))
    {
        if seen.contains(&i) {
            continue;
        }
        let compound = sim.component(i);
        seen.extend(&compound);
        let form = sim.fragment(&compound, Hex::new(0, 0));
        lines.push(compound_text(&form));
    }
    lines.join("\n")
}

fn posed_form(sim: &Sim) -> Form {
    let mut atoms: Vec<(Hex, AtomKind)> = sim
        .atoms
        .iter()
        .flatten()
        .map(|atom| (atom.pos, atom.kind))
        .collect();
    let mut bonds: Vec<(Hex, Hex, BondKind)> = sim
        .bonds
        .iter()
        .map(|bond| {
            let (a, b) = (
                sim.atoms[bond.a].unwrap().pos,
                sim.atoms[bond.b].unwrap().pos,
            );
            (a.min(b), a.max(b), bond.kind)
        })
        .collect();
    atoms.sort_unstable();
    bonds.sort_unstable();
    Form { atoms, bonds }
}

fn fragment_key(sim: &Sim) -> (Form, Vec<String>) {
    let mut machines = machine_lines(sim);
    machines.sort_unstable();
    (posed_form(sim), machines)
}

fn compound_text(sim: &Sim) -> String {
    posed_form(sim).to_string()
}

fn wide_turn(at: Hex, turn: usize) -> (i64, i64) {
    let (q, r) = (i64::from(at.q), i64::from(at.r));
    match turn % 6 {
        0 => (q, r),
        1 => (q + r, -q),
        2 => (r, -q - r),
        3 => (-q, -r),
        4 => (-q - r, q),
        _ => (-r, q + r),
    }
}

fn posed(sim: &Sim, turn: usize) -> Result<Sim, FragmentError> {
    let ids: Vec<usize> = sim
        .atoms
        .iter()
        .enumerate()
        .filter_map(|(i, atom)| atom.map(|_| i))
        .collect();
    let positions: Vec<(i64, i64)> = sim
        .arms
        .iter()
        .map(|arm| arm.pivot)
        .chain(sim.glyphs.iter().flatten().map(|glyph| glyph.at))
        .chain(sim.atoms.iter().flatten().map(|atom| atom.pos))
        .map(|at| wide_turn(at, turn))
        .collect();
    let origin = (
        positions.iter().map(|at| at.0).min().unwrap_or(0),
        positions.iter().map(|at| at.1).min().unwrap_or(0),
    );
    let at = |position: Hex| {
        let position = wide_turn(position, turn);
        let q = i32::try_from(position.0 - origin.0);
        let r = i32::try_from(position.1 - origin.1);
        match (q, r) {
            (Ok(q), Ok(r)) => Ok(Hex::new(q, r)),
            _ => Err(FragmentError::TooWide),
        }
    };
    let mut posed = sim.fragment(&ids, Hex::new(0, 0));
    posed.arms = sim
        .arms
        .iter()
        .map(|a| {
            let mut arm = Arm::new(a.length, at(a.pivot)?, a.dir.rotated(turn), a.tape.clone());
            arm.pc = a.pc;
            Ok(arm)
        })
        .collect::<Result<_, _>>()?;
    posed.glyphs = sim
        .glyphs
        .iter()
        .flatten()
        .map(|g| Ok(Some(Glyph::new(g.kind, at(g.at)?, g.dir.rotated(turn)))))
        .collect::<Result<_, _>>()?;
    for (atom, id) in posed.atoms.iter_mut().flatten().zip(ids) {
        atom.pos = at(sim.atoms[id].unwrap().pos)?;
    }
    Ok(posed)
}

impl fmt::Display for Fragment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&fragment_text(&self.0))
    }
}

fn number<T: FromStr>(text: &str) -> Option<T> {
    // `parse` alone would admit a sign.
    text.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| text.parse().ok())
        .flatten()
}

fn parse_cell(text: &str) -> Result<Hex, ParseError> {
    text.split_once(',')
        .and_then(|(q, r)| Some(Hex::new(number(q)?, number(r)?)))
        .ok_or_else(|| unexpected(text, "a cell"))
}

fn parse_turn(text: &str) -> Result<Direction, ParseError> {
    number(text)
        .and_then(|index: usize| Direction::try_from(index).ok())
        .ok_or_else(|| unexpected(text, "one of six turns"))
}

fn parse_compound(text: &str) -> Result<Sim, ParseError> {
    let mut sim = Sim::empty();
    let (atoms, bonds): (Vec<&str>, Vec<&str>) = text
        .split_whitespace()
        .partition(|token| token.starts_with(|c: char| c.is_ascii_alphabetic()));
    for token in atoms {
        let kind = kind(token.chars().next().unwrap())
            .ok_or_else(|| unexpected(token, "an atom of a known kind"))?;
        let pos = parse_cell(&token[1..])?;
        if sim.atom_at(pos).is_some() {
            return Err(ParseError::Overlap(token.to_owned()));
        }
        sim.spawn(Atom { kind, pos });
    }
    for token in bonds {
        let k = token
            .find(['-', '='])
            .ok_or_else(|| unexpected(token, "an atom or a bond"))?;
        let kind = match &token[k..=k] {
            "-" => BondKind::Single,
            _ => BondKind::Double,
        };
        let bad = || ParseError::Bond(token.to_owned());
        let end = |s: &str| sim.atom_at(parse_cell(s)?).ok_or_else(bad);
        let (a, b) = (end(&token[..k])?, end(&token[k + 1..])?);
        if a == b || sim.bond_between(a, b).is_some() {
            return Err(bad());
        }
        sim.bonds.push(Bond { a, b, kind });
    }
    let count = sim.atoms.len();
    if count == 0 {
        return Err(ParseError::Empty);
    }
    if count > MAX_COMPOUND_ATOMS {
        return Err(ParseError::TooManyAtoms(count));
    }
    if sim.component(0).len() != count {
        return Err(ParseError::Disconnected);
    }
    Ok(sim)
}

fn parse_machine(line: &str) -> Result<Sim, ParseError> {
    let mut machine = Sim::empty();
    match line.split_whitespace().collect::<Vec<_>>()[..] {
        ["arm", length, pivot, dir, tape, pc] => {
            let length = number(length)
                .and_then(ArmLength::from_cells)
                .ok_or_else(|| unexpected(length, "an arm length"))?;
            let tape = match tape {
                "-" => Vec::new(),
                tape => tape
                    .chars()
                    .map(|letter| {
                        instruction(letter)
                            .ok_or_else(|| unexpected(tape, "a tape of known instructions"))
                    })
                    .collect::<Result<_, _>>()?,
            };
            let mut arm = Arm::new(length, parse_cell(pivot)?, parse_turn(dir)?, tape);
            arm.pc = number(pc).ok_or_else(|| unexpected(pc, "a tape position"))?;
            reach(&arm)?;
            machine.arms.push(arm);
        }
        [name, at, dir] if name != "arm" => {
            let kind = glyph_kind(name).ok_or_else(|| unexpected(name, "a machine kind"))?;
            let (at, dir) = (parse_cell(at)?, parse_turn(dir)?);
            if !footprint_fits(kind, at, dir) {
                return Err(FragmentError::OutsideGrid(at).into());
            }
            machine.glyphs.push(Some(Glyph::new(kind, at, dir)));
        }
        _ => return Err(unexpected(line, "a machine")),
    }
    Ok(machine)
}

fn parse_fragment(text: &str) -> Result<Sim, ParseError> {
    let mut sim = Sim::empty();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let first = line.split_whitespace().next().unwrap();
        let part = if first == "arm" || glyph_kind(first).is_some() || first == "source" {
            parse_machine(line)?
        } else {
            parse_compound(line)?
        };
        if !sim.fits(&part, Hex::new(0, 0), &[]) {
            return Err(ParseError::Overlap(line.to_owned()));
        }
        sim.place(&part, Hex::new(0, 0));
    }
    Ok(sim)
}

impl FromStr for Form {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Form, ParseError> {
        Ok(Form::of(&parse_compound(text)?))
    }
}

impl FromStr for Fragment {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Fragment, ParseError> {
        Ok(Fragment::of(&parse_fragment(text)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spokes(centre: Hex, turn: usize) -> Sim {
        let mut sim = Sim::empty();
        let hub = sim.spawn(Atom {
            kind: AtomKind::Base,
            pos: centre,
        });
        for k in [0, 2, 4] {
            let spoke = sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: centre.add(DIRS[k].turned(turn)),
            });
            let tip = sim.spawn(Atom {
                kind: AtomKind::Base,
                pos: centre.add(DIRS[k].add(DIRS[(k + 1) % 6]).turned(turn)),
            });
            sim.bonds.push(Bond {
                a: hub,
                b: spoke,
                kind: BondKind::Single,
            });
            sim.bonds.push(Bond {
                a: spoke,
                b: tip,
                kind: BondKind::Double,
            });
        }
        sim
    }

    #[test]
    fn writing_then_parsing_every_recipe_is_identity_and_the_table_is_written_as_it_is_written() {
        for ((item, text), (_, form)) in RECIPES.iter().zip(recipes()) {
            let written = form.to_string();
            assert_eq!(written.parse::<Form>().as_ref(), Ok(form), "{item:?}");
            assert_eq!(
                &written, text,
                "{item:?} is not in canonical form in the table"
            );
            assert_eq!(Form::of(&form.sim()), *form, "{item:?}");
            assert_eq!(
                Fragment::of(&form.sim()).unwrap().to_string(),
                written,
                "{item:?}"
            );
            assert_eq!(form.crafts(), Some(*item));
        }
        assert_eq!(
            "0,1-0,0 B0,1 B0,0".parse::<Form>().unwrap(),
            *Machine::Glyph(GlyphKind::Bonder).recipe().unwrap()
        );
        let unexpected = |token: &str, expected| super::unexpected(token, expected);
        let bond = |token: &str| ParseError::Bond(token.to_owned());
        for (bad, error) in [
            ("", ParseError::Empty),
            ("B0,-1", unexpected("0,-1", "a cell")),
            ("B0,+1", unexpected("0,+1", "a cell")),
            ("B0,", unexpected("0,", "a cell")),
            ("B-0,1", unexpected("-0,1", "a cell")),
            ("B0,0 B0,1 0,0--0,1", unexpected("-0,1", "a cell")),
            ("B0,0 0,0-0,1", bond("0,0-0,1")),
            ("B0,0 B0,1 0,0-0,1 0,1-0,0", bond("0,1-0,0")),
            ("B0,0 B0,0", ParseError::Overlap("B0,0".to_owned())),
            ("B0,0 B0,1 x", unexpected("x", "an atom of a known kind")),
            ("B0,0 B0,1 7", unexpected("7", "an atom or a bond")),
            (
                "B0,0 B0,1 Q0,2",
                unexpected("Q0,2", "an atom of a known kind"),
            ),
            ("B0,0 0,0-0,0", bond("0,0-0,0")),
            ("B0,0 B0,1", ParseError::Disconnected),
            (
                "B0,0 B0,1 0,0-0,1 B5,5 B5,6 5,5-5,6",
                ParseError::Disconnected,
            ),
        ] {
            assert_eq!(bad.parse::<Form>(), Err(error), "{bad:?}");
        }
        let chain: String = (0..=MAX_COMPOUND_ATOMS as i32)
            .map(|r| format!("B0,{r}"))
            .chain((0..MAX_COMPOUND_ATOMS as i32).map(|r| format!("0,{r}-0,{}", r + 1)))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(chain.parse::<Form>(), Err(ParseError::TooManyAtoms(257)));
    }

    #[test]
    fn every_arm_recipe_has_its_cobalt_chain_and_the_long_ones_are_not_a_turned_or_mirrored_one() {
        let expected = [
            (
                ArmLength::One,
                "C0,1 C0,2 C1,0 C1,1 C2,1 0,1-1,0 0,2-1,1 1,0-1,1 1,1-2,1",
            ),
            (
                ArmLength::Two,
                "C0,1 C0,2 C1,0 C1,1 C2,1 C3,1 0,1-1,0 0,2-1,1 1,0-1,1 1,1-2,1 2,1-3,1",
            ),
            (
                ArmLength::Three,
                "C0,1 C0,2 C1,0 C1,1 C2,1 C3,1 C4,1 0,1-1,0 0,2-1,1 1,0-1,1 1,1-2,1 2,1-3,1 3,1-4,1",
            ),
        ];
        for (length, text) in expected {
            let recipe = Machine::Arm(length).recipe().unwrap();
            assert_eq!(recipe.to_string(), text);
            assert_eq!(recipe.atoms().len(), length.cells() as usize + 4);
            assert!(
                recipe
                    .atoms()
                    .iter()
                    .all(|(_, kind)| *kind == AtomKind::Cobalt)
            );
            assert_eq!(recipe.bonds.len(), length.cells() as usize + 3);
            assert!(
                recipe
                    .bonds
                    .iter()
                    .all(|(_, _, kind)| *kind == BondKind::Single)
            );
        }
        let one = Machine::Arm(ArmLength::One).recipe().unwrap();
        for turn in 0..6 {
            let mut turned = one.sim();
            for atom in turned.atoms.iter_mut().flatten() {
                atom.pos = atom.pos.turned(turn);
            }
            let turned = Form::of(&turned);
            let mut mirrored = one.sim();
            for atom in mirrored.atoms.iter_mut().flatten() {
                atom.pos = Hex::new(-atom.pos.q - atom.pos.r, atom.pos.r).turned(turn);
            }
            let mirrored = Form::of(&mirrored);
            for length in [ArmLength::Two, ArmLength::Three] {
                let long = Machine::Arm(length).recipe().unwrap();
                assert_ne!(long, &turned, "{length:?}, turn {turn}");
                assert_ne!(long, &mirrored, "{length:?}, mirror {turn}");
            }
        }
    }

    #[test]
    fn the_same_compound_placed_twice_moved_and_turned_writes_identical_text() {
        let text = Form::of(&spokes(Hex::new(0, 0), 0)).to_string();
        for turn in 0..6 {
            let moved = spokes(Hex::new(7, -3), turn);
            assert_eq!(Form::of(&moved).to_string(), text, "turn {turn}");
            assert_eq!(text.parse::<Form>().unwrap(), Form::of(&moved));
        }
        assert_eq!(
            text,
            "B0,0 B0,2 B0,3 B1,0 B1,1 B2,1 B3,0 0,0=1,0 0,2=0,3 0,2-1,1 1,0-1,1 1,1-2,1 2,1=3,0"
        );
        assert_eq!(text.len(), 82);
    }

    #[test]
    fn a_fragment_with_two_machines_a_mid_program_tape_and_a_compound_round_trips_byte_equal() {
        let mut sim = Sim::empty();
        sim.glyphs.push(Some(Glyph::new(
            GlyphKind::Bonder,
            Hex::new(-2, 3),
            Direction::NorthEast,
        )));
        let mut arm = Arm::new(
            ArmLength::One,
            Hex::new(4, -1),
            Direction::SouthWest,
            vec![
                Instr::Grab,
                Instr::Move(Direction::NorthWest),
                Instr::Rot(Spin::Cw),
            ],
        );
        arm.pc = 17;
        sim.arms.push(arm);
        let a = sim.spawn(Atom {
            kind: AtomKind::Base,
            pos: Hex::new(0, 1),
        });
        let b = sim.spawn(Atom {
            kind: AtomKind::Amber,
            pos: Hex::new(1, 1),
        });
        sim.bonds.push(Bond {
            a,
            b,
            kind: BondKind::Double,
        });

        let text = Fragment::of(&sim).unwrap().to_string();
        let read = text.parse::<Fragment>().unwrap();
        assert_eq!(read.to_string(), text);
        assert_eq!(read.0.arms.len(), 1);
        assert_eq!(read.0.glyphs.iter().flatten().count(), 1);
        assert_eq!(read.0.atoms.iter().flatten().count(), 2);
        assert_eq!(read.0.arms[0].pc, 17);
        assert_eq!(read.0.arms[0].tape, sim.arms[0].tape);
        assert!(text.lines().any(|line| line.contains(" FzD 17")));
        let empty_tape = "arm 1 0,0 0 - 23".parse::<Fragment>().unwrap();
        assert!(empty_tape.0.arms[0].tape.is_empty());
        assert_eq!(empty_tape.0.arms[0].pc, 23);
        for kind in GlyphKind::ALL.into_iter().filter(|kind| !kind.is_source()) {
            assert_eq!(glyph_kind(machine_name(kind)), Some(kind));
        }
    }

    #[test]
    fn fragment_construction_accepts_empty_and_rejects_sources_and_unrepresentable_coordinates() {
        let text = Fragment::of(&Sim::empty()).unwrap().to_string();
        assert_eq!(text, "");
        assert_eq!(text.parse::<Fragment>().unwrap().into_sim(), Sim::empty());
        let mut source = Sim::empty();
        source.glyphs.push(Some(Glyph::new(
            GlyphKind::Source,
            Hex::new(0, 0),
            Direction::East,
        )));
        assert_eq!(
            Fragment::of(&source).unwrap_err(),
            FragmentError::Unplaceable(GlyphKind::Source)
        );
        let mut overfull = Sim::empty();
        for r in 0..=MAX_COMPOUND_ATOMS {
            overfull.spawn(Atom {
                kind: AtomKind::Base,
                pos: Hex::new(0, r as i32),
            });
        }
        overfull.bonds = (0..MAX_COMPOUND_ATOMS)
            .map(|a| Bond {
                a,
                b: a + 1,
                kind: BondKind::Single,
            })
            .collect();
        assert_eq!(
            Fragment::of(&overfull).unwrap_err(),
            FragmentError::Overfull
        );
        overfull.bonds.truncate(1);
        overfull.bonds.push(Bond {
            a: 1,
            b: 0,
            kind: BondKind::Double,
        });
        assert_eq!(Fragment::of(&overfull).unwrap_err(), FragmentError::Bond);
        let past_the_edge = "arm 1 0,0 0 - 0\narm 1 2147483647,2147483647 0 - 0";
        assert_eq!(
            past_the_edge.parse::<Fragment>().unwrap_err(),
            ParseError::Fragment(FragmentError::OutsideGrid(Hex::new(i32::MAX, i32::MAX)))
        );
    }

    #[test]
    fn fragment_round_trip_preserves_machine_execution_order() {
        let mut sim = Sim::empty();
        sim.glyphs.push(Some(Glyph::new(
            GlyphKind::SecondBond,
            Hex::new(7, 4),
            Direction::West,
        )));
        sim.glyphs.push(Some(Glyph::new(
            GlyphKind::Bonder,
            Hex::new(0, 0),
            Direction::East,
        )));
        sim.arms.push(Arm::new(
            ArmLength::One,
            Hex::new(8, 6),
            Direction::SouthWest,
            vec![Instr::Wait],
        ));
        sim.arms.push(Arm::new(
            ArmLength::One,
            Hex::new(1, 2),
            Direction::SouthEast,
            vec![Instr::Grab],
        ));

        let text = Fragment::of(&sim).unwrap().to_string();
        let read = text.parse::<Fragment>().unwrap().into_sim();
        assert_eq!(
            read.glyphs
                .iter()
                .flatten()
                .map(|glyph| glyph.kind)
                .collect::<Vec<_>>(),
            [GlyphKind::SecondBond, GlyphKind::Bonder]
        );
        assert_eq!(
            read.arms
                .iter()
                .map(|arm| arm.tape.as_slice())
                .collect::<Vec<_>>(),
            [&[Instr::Wait][..], &[Instr::Grab][..]]
        );
    }

    #[test]
    fn fragment_parser_refuses_machine_footprints_that_overflow() {
        for (text, at) in [
            ("bonder 2147483647,0 0", Hex::new(i32::MAX, 0)),
            (
                "output-3 2147483647,2147483647 0",
                Hex::new(i32::MAX, i32::MAX),
            ),
            (
                "arm 1 0,0 0 - 0\narm 1 0,2147483647 5 - 0",
                Hex::new(0, i32::MAX),
            ),
        ] {
            assert_eq!(
                text.parse::<Fragment>().unwrap_err(),
                ParseError::Fragment(FragmentError::OutsideGrid(at))
            );
        }
        assert_eq!(
            "arm 1 0,0 6 - 0".parse::<Fragment>().unwrap_err(),
            unexpected("6", "one of six turns")
        );
        assert_eq!(
            "B0,0\nB0,0".parse::<Fragment>().unwrap_err(),
            ParseError::Overlap("B0,0".to_owned())
        );
    }

    #[test]
    fn fragment_parser_refuses_a_fragment_that_cannot_turn() {
        let text = "B0,1000000000\nB0,2000000000\nB1000000000,0\nB1000000000,2000000000\nB2000000000,0\nB2000000000,1000000000";
        assert_eq!(
            text.parse::<Fragment>().unwrap_err(),
            ParseError::Fragment(FragmentError::TooWide)
        );
    }
}
