//! Classic-menus slice 13 (final): the minigames —
//! Sokoban, Minesweeper, Lights On — CDDA
//! `iuse_software_sokoban.cpp` /
//! `iuse_software_minesweeper.cpp` /
//! `iuse_software_lightson.cpp` on the 0.I-1 base, real
//! playable logic, never faked.
//!
//! Entry (researched, not assumed): CDDA has no arcade
//! action and no game key. `iuse::portable_game`
//! (iuse.cpp) is the `PORTABLE_GAME` use action carried
//! by the handheld game system (`portable_game`), phones,
//! laptops and the arcade machine item; Applying one
//! asks "What do you want to play?" (uilist hotkeys
//! 1-6/7), then assigns `ACT_GAME` for 15 minutes
//! ("Play in 15-minute chunks") and runs
//! `play_videogame` (iuse_software.cpp), whose score
//! becomes `morale_game` bonus (max 110). The sim has no
//! morale model (declared in rules.rs `exec_verb`), so
//! the score is logged at exit and the 15 minutes are
//! spent as one 900-second turn on quit/win/boom;
//! cancelling the choice costs nothing (CDDA returns
//! before assigning the activity). Battery charge and
//! the ILLITERATE refusal are unmodelled (carried stacks
//! carry no charge state; declared, not faked).
//! robotfindskitten, S N A K E and "Play anything for a
//! while" are listed in the choice menu as unavailable
//! with named reasons — out of this slice's scope,
//! never fake-played. DECLARED ENTRY ADDITION (slice-8
//! managers shape): the action menu / Modern palette
//! list "Play a game…", which opens the same choice
//! only when a `PORTABLE_GAME` device is carried and
//! refuses by name otherwise (CDDA's gating kept; no
//! key invented).
//!
//! Keys are the CDDA contexts exactly
//! (data/raw/keybindings.json): SOKOBAN cardinal +
//! NEXT `=`/`+`, PREV `-`, RESET `r`, UNDO `u`;
//! MINESWEEPER cardinal + NEW `n`, FLAG `f`, CONFIRM
//! Enter; LIGHTSON directions (cardinal + diagonals,
//! `register_directions`) + TOGGLE_SPACE Space,
//! TOGGLE_5 `5`, RESET `r`; all three QUIT (Esc/q/Q,
//! and Space where it is not TOGGLE_SPACE) and
//! HELP_KEYBINDINGS `?`. Only mouse is added (click a
//! cell / row, the editmap shape).
//!
//! Sokoban levels: CDDA reads `data/raw/sokoban.txt`
//! (228 Game Boy levels, Thinking Rabbit). BOUNDED
//! SUBSET DECLARED: the first 10 levels are transcribed
//! verbatim below; NEXT/PREV wrap within the subset.
//! Score/moves follow CDDA exactly, including its
//! quirks: +500 the first time each level is won
//! (`mAlreadyWon`), auto-advance on win, a push does
//! not increment Moves (`iMoves--` then `iMoves++`)
//! while Total moves always increments, UNDO does not
//! decrement either counter.
//!
//! Minesweeper: CDDA difficulties Beginner 8x8/10,
//! Intermediate 16x16/40, Expert 30x16/99, Custom
//! (width 8..=76, height 8..=20 — CDDA's
//! FULL_SCREEN 80x24 minus 4 — bombs
//! area/10..=area*6/10). Bombs are placed before any
//! reveal: CDDA has NO first-click safety, and CONFIRM
//! on a flagged bomb still booms (the bomb check comes
//! first); flood reveal passes through flags
//! (`rec_reveal`). Win = every non-bomb cell seen;
//! score 30 on a win, 5 otherwise. Win/boom show
//! CDDA's popup line as the board notice and exit to
//! Gameplay (CDDA sets action = QUIT after the popup).
//!
//! Lights On: win = ALL ON. A dealt level is all-on
//! scrambled by distinct random toggles (CDDA
//! `new_level`: half-perimeter rng(8,11), width
//! rng(4,6), height the remainder, steps
//! half/2 + rng_float(0,2)), so it is solvable by
//! construction; RESET re-deals the same scramble,
//! a win deals a fresh level, score min(15, wins*3).
//!
//! M9: GameChoice / Sokoban / Minesweeper / LightsOn
//! publish Modern MenuView+HUD (MenuGrid boards, mockups
//! 24-26); Classic grids unchanged. Pushes (Sokoban) and
//! moves (Lights On) are counted for the Modern header
//! (mockups show them; CDDA counts neither on screen --
//! declared presentation counters, no rule change). The
//! Lights On size picker enumerates exactly the sizes
//! CDDA's deal can produce (half-perimeter rng(8,11),
//! width rng(4,6)); picking one re-deals by the same
//! scramble construction (declared Modern convenience).

use crate::world::Rng;

/// The three in-scope games.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKind {
    Sokoban,
    Minesweeper,
    LightsOn,
}

impl GameKind {
    pub fn label(self) -> &'static str {
        match self {
            GameKind::Sokoban => "Sokoban",
            GameKind::Minesweeper => "Minesweeper",
            GameKind::LightsOn => "Lights on!",
        }
    }
    /// Morale score bands (iuse_software.cpp
    /// `play_videogame`): the raw in-game score mapped
    /// to the morale bonus CDDA would grant.
    pub fn morale_score(self, raw: i32) -> i32 {
        match self {
            GameKind::Sokoban => {
                if raw >= 5000 {
                    30
                } else if raw >= 1000 {
                    15
                } else {
                    5
                }
            }
            // Minesweeper's start_game returns the score
            // directly (5, or 30 on a win).
            GameKind::Minesweeper => raw,
            // Lights On raw is wins; score min(15, wins*3)
            // is already applied by LightsOn::score.
            GameKind::LightsOn => raw,
        }
    }
}

/// CDDA's "What do you want to play?" entries
/// (iuse.cpp portable_game): (hotkey, label, game or
/// unavailable reason).
pub const GAME_CHOICES: &[(char, &str, Option<GameKind>, &str)] = &[
    ('1', "robotfindskitten", None, "unavailable: not in the Classic-menus programme scope"),
    ('2', "S N A K E", None, "unavailable: not in the Classic-menus programme scope"),
    ('3', "Sokoban", Some(GameKind::Sokoban), ""),
    ('4', "Minesweeper", Some(GameKind::Minesweeper), ""),
    ('5', "Lights on!", Some(GameKind::LightsOn), ""),
    ('6', "Play anything for a while", None, "unavailable: generic gaming activity not modelled"),
];

/// CDDA ACT_GAME chunk: 15 minutes, spent on exit.
pub const GAME_SECONDS: i32 = 900;

// ---- Sokoban -------------------------------------------

/// First 10 of CDDA's 228 `data/raw/sokoban.txt` levels,
/// verbatim (`#` wall, `$` package, `.` goal, `*`
/// package on goal, `@` player, `+` player on goal).
pub const SOKOBAN_LEVELS: &[&[&str]] = &[
    &[
        " #####",
        " #   ####",
        " #   #  #",
        " ##    .#",
        "### ###.#",
        "# $ # #.#",
        "# $$# ###",
        "#@  #",
        "#####",
    ],
    &[
        "  #######",
        "  #     #",
        "  # $ @ #",
        "##### # #",
        "# $     #",
        "#  #$## ##",
        "#..$  #  #",
        "#..      #",
        "##########",
    ],
    &[
        "######",
        "#..*.#",
        "#.$  #",
        "## $ #",
        "##$ ##",
        "#@$ #",
        "##  #",
        " ####",
    ],
    &[
        "########",
        "#.   $ #",
        "#.$  # #",
        "#.# #  #",
        "### # ##",
        " # $  #",
        " #@ ###",
        " #####",
    ],
    &[
        " ########",
        "##..#   #",
        "# ..# $ ##",
        "# @ $  $ #",
        "##$###   #",
        " #     ###",
        " #######",
    ],
    &[
        " #######",
        " #     ####",
        " # ###.   #",
        "##    # # #",
        "# .#$ $ # #",
        "# #  *  # #",
        "# # $ $#. #",
        "# # #    ##",
        "#   .### ##",
        "####      #",
        "   #####  #",
        "       #@ #",
        "       ####",
    ],
    &[
        "#########",
        "#.....  #",
        "### $ # ##",
        "  # $##  #",
        "  #$ $ $ #",
        "  #   #  #",
        "  ##  # @#",
        "   #######",
    ],
    &[
        "    #####",
        "#####   #",
        "#.. $ $ ##",
        "#..$ $  @#",
        "##. $## ##",
        " ###    #",
        "   ######",
    ],
    &[
        "###########",
        "#     # @ #",
        "# $  $  $ #",
        "## #...# ##",
        " # #...# #",
        " #$ ### $#",
        " #   $   #",
        " #  ##   #",
        " #########",
    ],
    &[
        "   ####",
        "####  #",
        "# $...##",
        "#@ $.. #",
        "###$$$ #",
        "  #    #",
        "  ######",
    ],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SokobanEvent {
    Blocked,
    Moved,
    /// Level won: scored (first time) and auto-advanced.
    Won,
}

#[derive(Debug, Clone)]
pub struct Sokoban {
    levels: Vec<Vec<String>>,
    level: usize,
    grid: Vec<Vec<char>>,
    player: (i32, i32),
    goals: Vec<(i32, i32)>,
    score: i32,
    moves: i32,
    total_moves: i32,
    pushes: i32,
    already_won: Vec<bool>,
    /// Pre-move (grid, player) snapshots; behaviourally
    /// CDDA's undo stack (one move, push included).
    undo: Vec<(Vec<Vec<char>>, (i32, i32))>,
}

impl Default for Sokoban {
    fn default() -> Self {
        Self::new()
    }
}

impl Sokoban {
    pub fn new() -> Sokoban {
        let levels = SOKOBAN_LEVELS
            .iter()
            .map(|l| l.iter().map(|r| r.to_string()).collect())
            .collect();
        let mut g = Sokoban {
            levels,
            level: 0,
            grid: Vec::new(),
            player: (0, 0),
            goals: Vec::new(),
            score: 0,
            moves: 0,
            total_moves: 0,
            pushes: 0,
            already_won: vec![false; SOKOBAN_LEVELS.len()],
            undo: Vec::new(),
        };
        g.load_level(0);
        g
    }

    /// Single custom level (gates / fixtures).
    pub fn from_level(rows: &[&str]) -> Sokoban {
        let mut g = Sokoban {
            levels: vec![rows.iter().map(|r| r.to_string()).collect()],
            level: 0,
            grid: Vec::new(),
            player: (0, 0),
            goals: Vec::new(),
            score: 0,
            moves: 0,
            total_moves: 0,
            pushes: 0,
            already_won: vec![false],
            undo: Vec::new(),
        };
        g.load_level(0);
        g
    }

    fn load_level(&mut self, level: usize) {
        self.level = level;
        self.moves = 0;
        self.pushes = 0;
        self.undo.clear();
        self.goals.clear();
        self.grid = self.levels[level]
            .iter()
            .map(|r| r.chars().collect())
            .collect();
        for (y, row) in self.grid.iter().enumerate() {
            for (x, &c) in row.iter().enumerate() {
                if c == '@' || c == '+' {
                    self.player = (x as i32, y as i32);
                }
                if matches!(c, '.' | '*' | '+') {
                    self.goals.push((x as i32, y as i32));
                }
            }
        }
    }

    pub fn level_index(&self) -> usize {
        self.level
    }
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }
    pub fn score(&self) -> i32 {
        self.score
    }
    pub fn moves(&self) -> i32 {
        self.moves
    }
    pub fn total_moves(&self) -> i32 {
        self.total_moves
    }
    /// Crate pushes this level (M9 header counter).
    pub fn pushes(&self) -> i32 {
        self.pushes
    }
    pub fn player(&self) -> (i32, i32) {
        self.player
    }
    pub fn width(&self) -> usize {
        self.grid.iter().map(|r| r.len()).max().unwrap_or(0)
    }
    pub fn height(&self) -> usize {
        self.grid.len()
    }
    pub fn cell(&self, x: i32, y: i32) -> char {
        if y < 0 || x < 0 {
            return ' ';
        }
        self.grid
            .get(y as usize)
            .and_then(|r| r.get(x as usize))
            .copied()
            .unwrap_or(' ')
    }
    fn set_cell(&mut self, x: i32, y: i32, c: char) {
        if let Some(row) = self.grid.get_mut(y as usize) {
            if (x as usize) >= row.len() {
                row.resize(x as usize + 1, ' ');
            }
            row[x as usize] = c;
        }
    }

    fn check_win(&self) -> bool {
        self.goals.iter().all(|&(x, y)| self.cell(x, y) == '*')
    }

    /// One cardinal move (CDDA start_game move block).
    pub fn move_dir(&mut self, dx: i32, dy: i32) -> SokobanEvent {
        let (px, py) = self.player;
        let to = self.cell(px + dx, py + dy);
        if to == '#' {
            return SokobanEvent::Blocked;
        }
        let pushing = to == '$' || to == '*';
        if pushing {
            let beyond = self.cell(px + dx * 2, py + dy * 2);
            if beyond != '.' && beyond != ' ' {
                return SokobanEvent::Blocked;
            }
        }
        self.undo.push((self.grid.clone(), self.player));
        if pushing {
            let beyond = self.cell(px + dx * 2, py + dy * 2);
            self.set_cell(px + dx * 2, py + dy * 2, if beyond == '.' { '*' } else { '$' });
            // CDDA quirk: iMoves-- here, iMoves++ below.
            self.moves -= 1;
            self.pushes += 1;
        }
        let here = self.cell(px, py);
        self.set_cell(px, py, if here == '+' { '.' } else { ' ' });
        self.set_cell(
            px + dx,
            py + dy,
            if to == '.' || to == '*' { '+' } else { '@' },
        );
        self.player = (px + dx, py + dy);
        self.moves += 1;
        self.total_moves += 1;
        if self.check_win() {
            if !self.already_won[self.level] {
                self.score += 500;
                self.already_won[self.level] = true;
            }
            let next = (self.level + 1) % self.levels.len();
            self.load_level(next);
            return SokobanEvent::Won;
        }
        SokobanEvent::Moved
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some((grid, player)) => {
                self.grid = grid;
                self.player = player;
                true
            }
            None => false,
        }
    }

    pub fn reset(&mut self) {
        let level = self.level;
        self.load_level(level);
    }
    pub fn next_level(&mut self) {
        let next = (self.level + 1) % self.levels.len();
        self.load_level(next);
    }
    pub fn prev_level(&mut self) {
        let prev = (self.level + self.levels.len() - 1) % self.levels.len();
        self.load_level(prev);
    }
}

// ---- Minesweeper ---------------------------------------

/// CDDA difficulty uilist: (label, hotkey, width,
/// height, bombs). Custom is the fourth entry (`c`).
pub const MINE_DIFFICULTIES: &[(&str, char, usize, usize, usize)] = &[
    ("Beginner", 'b', 8, 8, 10),
    ("Intermediate", 'i', 16, 16, 40),
    ("Expert", 'e', 30, 16, 99),
];

/// CDDA custom bounds: min 8x8, max FULL_SCREEN-4.
pub const MINE_MIN: usize = 8;
pub const MINE_MAX_W: usize = 76;
pub const MINE_MAX_H: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MineEvent {
    None,
    Revealed,
    Boom,
    Won,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reveal {
    Unknown,
    Flag,
    Seen,
}

#[derive(Debug, Clone)]
pub struct Minesweeper {
    w: usize,
    h: usize,
    bombs: usize,
    /// -1 = bomb, else adjacent bomb count.
    cells: Vec<i32>,
    reveal: Vec<Reveal>,
    cursor: (usize, usize),
    boom: bool,
    won: bool,
}

impl Minesweeper {
    pub fn new(w: usize, h: usize, bombs: usize, seed: i64) -> Minesweeper {
        let mut rng = Rng::new(seed);
        let mut placed: Vec<(usize, usize)> = Vec::new();
        while placed.len() < bombs.min(w * h) {
            let p = (rng.below(w as u64) as usize, rng.below(h as u64) as usize);
            if !placed.contains(&p) {
                placed.push(p);
            }
        }
        Self::from_bombs(w, h, &placed)
    }

    pub fn from_bombs(w: usize, h: usize, bombs: &[(usize, usize)]) -> Minesweeper {
        let mut cells = vec![0i32; w * h];
        for &(x, y) in bombs {
            cells[y * w + x] = -1;
        }
        for &(x, y) in bombs {
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                        let i = ny as usize * w + nx as usize;
                        if cells[i] != -1 {
                            cells[i] += 1;
                        }
                    }
                }
            }
        }
        Minesweeper {
            w,
            h,
            bombs: bombs.len(),
            cells,
            reveal: vec![Reveal::Unknown; w * h],
            cursor: (0, 0),
            boom: false,
            won: false,
        }
    }

    pub fn width(&self) -> usize {
        self.w
    }
    pub fn height(&self) -> usize {
        self.h
    }
    pub fn bomb_count(&self) -> usize {
        self.bombs
    }
    pub fn cursor(&self) -> (usize, usize) {
        self.cursor
    }
    pub fn boom(&self) -> bool {
        self.boom
    }
    pub fn won(&self) -> bool {
        self.won
    }
    pub fn score(&self) -> i32 {
        if self.won {
            30
        } else {
            5
        }
    }
    pub fn bomb_at(&self, x: usize, y: usize) -> bool {
        self.cells[y * self.w + x] == -1
    }
    pub fn number_at(&self, x: usize, y: usize) -> i32 {
        self.cells[y * self.w + x]
    }
    pub fn flagged_at(&self, x: usize, y: usize) -> bool {
        self.reveal[y * self.w + x] == Reveal::Flag
    }
    pub fn seen_at(&self, x: usize, y: usize) -> bool {
        self.reveal[y * self.w + x] == Reveal::Seen
    }
    /// CDDA draw glyphs: `#` unknown, `!` flag, `*`
    /// bomb (after boom / reveal-all), digit, space.
    pub fn display_at(&self, x: usize, y: usize) -> char {
        let i = y * self.w + x;
        match self.reveal[i] {
            Reveal::Unknown => {
                if self.boom && self.cells[i] == -1 {
                    '*'
                } else {
                    '#'
                }
            }
            Reveal::Flag => '!',
            Reveal::Seen => match self.cells[i] {
                -1 => '*',
                0 => ' ',
                n => char::from_digit(n as u32, 10).unwrap_or('?'),
            },
        }
    }

    pub fn set_cursor(&mut self, x: usize, y: usize) {
        self.cursor = (x.min(self.w - 1), y.min(self.h - 1));
    }
    /// CDDA: move only when the target is inside.
    pub fn move_cursor(&mut self, dx: i32, dy: i32) {
        let nx = self.cursor.0 as i32 + dx;
        let ny = self.cursor.1 as i32 + dy;
        if nx >= 0 && ny >= 0 && (nx as usize) < self.w && (ny as usize) < self.h {
            self.cursor = (nx as usize, ny as usize);
        }
    }

    pub fn flag(&mut self) {
        let i = self.cursor.1 * self.w + self.cursor.0;
        self.reveal[i] = match self.reveal[i] {
            Reveal::Unknown => Reveal::Flag,
            Reveal::Flag => Reveal::Unknown,
            Reveal::Seen => Reveal::Seen,
        };
    }

    fn rec_reveal(&mut self, x: usize, y: usize) {
        let i = y * self.w + x;
        if self.reveal[i] == Reveal::Seen {
            return;
        }
        self.reveal[i] = Reveal::Seen;
        if self.cells[i] == 0 {
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < self.w && (ny as usize) < self.h {
                        self.rec_reveal(nx as usize, ny as usize);
                    }
                }
            }
        }
    }

    fn reveal_all(&mut self) {
        for i in 0..self.cells.len() {
            if self.reveal[i] == Reveal::Unknown
                || (self.reveal[i] == Reveal::Flag && self.cells[i] != -1)
            {
                self.reveal[i] = Reveal::Seen;
            }
        }
    }

    fn check_win(&self) -> bool {
        (0..self.cells.len()).all(|i| {
            self.reveal[i] == Reveal::Seen || self.cells[i] == -1
        })
    }

    /// CDDA CONFIRM.
    pub fn confirm(&mut self) -> MineEvent {
        if self.boom || self.won {
            return MineEvent::None;
        }
        let (x, y) = self.cursor;
        let i = y * self.w + x;
        if self.reveal[i] == Reveal::Seen {
            return MineEvent::None;
        }
        if self.cells[i] == -1 {
            self.boom = true;
            self.reveal_all();
            return MineEvent::Boom;
        }
        if self.reveal[i] != Reveal::Unknown {
            return MineEvent::None;
        }
        self.rec_reveal(x, y);
        if self.check_win() {
            self.won = true;
            self.reveal_all();
            return MineEvent::Won;
        }
        MineEvent::Revealed
    }
}

// ---- Lights On -----------------------------------------

/// Every board size CDDA's Lights On deal can produce:
/// half-perimeter rng(8,11) (8..=11), width rng(4,6)
/// (4..=6), height the remainder. The M9 size picker
/// enumerates exactly this set.
pub const LIGHTS_SIZES: &[(usize, usize)] = &[
    (4, 4), (5, 3), (6, 2),
    (4, 5), (5, 4), (6, 3),
    (4, 6), (5, 5), (6, 4),
    (4, 7), (5, 6), (6, 5),
];

#[derive(Debug, Clone)]
pub struct LightsOn {
    w: usize,
    h: usize,
    cells: Vec<bool>,
    change_coords: Vec<(usize, usize)>,
    cursor: (usize, usize),
    wins: i32,
    moves: i32,
    /// Dealt board snapshot for from_grid fixtures.
    dealt: Vec<bool>,
    rng: Rng,
}

impl LightsOn {
    pub fn new(seed: i64) -> LightsOn {
        let mut g = LightsOn {
            w: 0,
            h: 0,
            cells: Vec::new(),
            change_coords: Vec::new(),
            cursor: (0, 0),
            wins: 0,
            moves: 0,
            dealt: Vec::new(),
            rng: Rng::new(seed),
        };
        g.new_level();
        g
    }

    /// Fixed board (gates / fixtures); reset re-deals it.
    pub fn from_grid(rows: &[&[bool]]) -> LightsOn {
        let h = rows.len();
        let w = rows.first().map_or(0, |r| r.len());
        let cells: Vec<bool> = rows.iter().flat_map(|r| r.iter().copied()).collect();
        LightsOn {
            w,
            h,
            dealt: cells.clone(),
            cells,
            change_coords: Vec::new(),
            cursor: (0, 0),
            wins: 0,
            moves: 0,
            rng: Rng::new(1),
        }
    }

    fn new_level(&mut self) {
        let half_perimeter = 8 + self.rng.below(4) as usize; // rng(8,11)
        let w = 4 + self.rng.below(3) as usize; // rng(4,6)
        let h = half_perimeter - w;
        self.w = w;
        self.h = h;
        // steps = half/2 + rng_float(0,2), truncated.
        let steps = half_perimeter / 2 + self.rng.below(2) as usize;
        let size = w * h;
        let mut coords: Vec<(usize, usize)> = Vec::new();
        while coords.len() < steps.min(size) {
            let idx = self.rng.below(size as u64) as usize;
            let p = (idx % w, idx / w);
            if !coords.contains(&p) {
                coords.push(p);
            }
        }
        self.change_coords = coords;
        self.reset();
    }

    /// Re-deal at an exact size by CDDA's scramble
    /// construction (all-on, distinct random toggles:
    /// steps = half-perimeter/2 + rng(0,2)); solvable by
    /// construction. M9 size picker (Classic sizes only).
    pub fn new_sized(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
        let half_perimeter = w + h;
        let steps = half_perimeter / 2 + self.rng.below(2) as usize;
        let size = w * h;
        let mut coords: Vec<(usize, usize)> = Vec::new();
        while coords.len() < steps.min(size) {
            let idx = self.rng.below(size as u64) as usize;
            let p = (idx % w, idx / w);
            if !coords.contains(&p) {
                coords.push(p);
            }
        }
        self.change_coords = coords;
        self.dealt = Vec::new();
        self.reset();
    }

    pub fn reset(&mut self) {
        self.moves = 0;
        if self.change_coords.is_empty() {
            // from_grid fixture: restore the dealt board.
            self.cells = self.dealt.clone();
            self.cursor = (0, 0);
            return;
        }
        self.cells = vec![true; self.w * self.h];
        let coords = self.change_coords.clone();
        for (x, y) in coords {
            self.toggle_at(x, y);
        }
        self.cursor = (0, 0);
    }

    fn toggle_at(&mut self, x: usize, y: usize) {
        let flip = |cells: &mut Vec<bool>, w: usize, x: usize, y: usize| {
            let i = y * w + x;
            cells[i] = !cells[i];
        };
        flip(&mut self.cells, self.w, x, y);
        if y > 0 {
            flip(&mut self.cells, self.w, x, y - 1);
        }
        if y + 1 < self.h {
            flip(&mut self.cells, self.w, x, y + 1);
        }
        if x > 0 {
            flip(&mut self.cells, self.w, x - 1, y);
        }
        if x + 1 < self.w {
            flip(&mut self.cells, self.w, x + 1, y);
        }
    }

    pub fn width(&self) -> usize {
        self.w
    }
    pub fn height(&self) -> usize {
        self.h
    }
    pub fn cursor(&self) -> (usize, usize) {
        self.cursor
    }
    pub fn wins(&self) -> i32 {
        self.wins
    }
    /// Toggles this level (M9 header counter).
    pub fn moves(&self) -> i32 {
        self.moves
    }
    pub fn score(&self) -> i32 {
        (self.wins * 3).min(15)
    }
    pub fn on_at(&self, x: usize, y: usize) -> bool {
        self.cells[y * self.w + x]
    }
    pub fn all_on(&self) -> bool {
        self.cells.iter().all(|&c| c)
    }
    pub fn set_cursor(&mut self, x: usize, y: usize) {
        self.cursor = (x.min(self.w - 1), y.min(self.h - 1));
    }
    /// CDDA clamp.
    pub fn move_cursor(&mut self, dx: i32, dy: i32) {
        self.cursor = (
            (self.cursor.0 as i32 + dx).clamp(0, self.w as i32 - 1) as usize,
            (self.cursor.1 as i32 + dy).clamp(0, self.h as i32 - 1) as usize,
        );
    }

    /// Toggle at the cursor; on a win, count it and deal
    /// a fresh level (CDDA). Returns true on a win.
    pub fn toggle(&mut self) -> bool {
        let (x, y) = self.cursor;
        self.moves += 1;
        self.toggle_at(x, y);
        if self.all_on() {
            self.wins += 1;
            self.new_level();
            return true;
        }
        false
    }
}
