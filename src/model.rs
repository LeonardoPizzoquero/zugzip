//! Codes whole games, one after the other, learning from each.
//!
//! Writing and reading run the same steps in the same order. Each value is coded with what is already known: who the
//! players are, the time control, the clock before the move.

use std::collections::HashMap;

use cozy_chess::{Board, Color};

use crate::book;
use crate::coder::Coder;
use crate::float::{chance, exp};
use crate::game::{GLYPHS, Game, Half, MATE, MOST_HALVES, NO_MOVE, RESULTS, can_move, worth};
use crate::mix::Mix;
use crate::moves::{Mover, Past};

/// What is being coded: each has its own memories. The numbers are part of the format.
mod field {
    pub const NAME_KNOWN: u32 = 1;
    pub const NAME_BACK: u32 = 2;
    pub const NAME_TEXT: u32 = 3;
    pub const TIME: u32 = 4;
    pub const RATING_STEP: u32 = 5;
    pub const RATING_FIRST: u32 = 6;
    pub const RATING_GAP: u32 = 7;
    pub const RESULT: u32 = 8;
    /// Of a list of words: the index; plus the number of the list.
    pub const WORD: u32 = 10;
    /// Of a list of words: the spelling; plus the number of the list.
    pub const WORD_TEXT: u32 = 20;
    pub const HAS_CHANGE: u32 = 32;
    pub const CHANGE: u32 = 33;
    pub const HAS_TITLE: u32 = 34;
    pub const STOP: u32 = 35;
    pub const HAS_NOTE: u32 = 36;
    pub const HAS_EVAL: u32 = 37;
    pub const IS_MATE: u32 = 38;
    pub const MATE: u32 = 39;
    pub const EVAL: u32 = 40;
    pub const GLYPH: u32 = 41;
    pub const GLYPH_ALONE: u32 = 42;
    pub const HAS_CLOCK: u32 = 43;
    pub const CLOCK: u32 = 44;
    pub const OPENING_KNOWN: u32 = 45;
    pub const TEXT: u32 = 48;
    pub const FLAG: u32 = 49;
    pub const STYLE: u32 = 50;
    pub const TIGHT: u32 = 51;
}

/// Lists of words that come back again and again.
mod list {
    pub const EVENT: usize = 0;
    pub const CONTROL: usize = 1;
    pub const SITE: usize = 2;
    pub const TERMINATION: usize = 3;
    pub const TITLE: usize = 4;
    pub const NOTE: usize = 5;
    pub const OPENING: usize = 6;
    pub const PLAYER: usize = 7;
    pub const COUNT: usize = 8;
}

const ID_LETTERS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
/// Speeds: correspondence, ultrabullet, bullet, blitz, rapid and classical.
const SPEEDS: usize = 6;

#[derive(Default)]
struct Words {
    index: HashMap<String, u32>,
    words: Vec<String>,
}

impl Words {
    fn len(&self) -> u32 {
        self.words.len() as u32
    }

    fn add(&mut self, word: &str) -> u32 {
        let index = self.len();
        self.index.insert(word.into(), index);
        self.words.push(word.into());
        index
    }
}

/// What is known of a player.
#[derive(Default, Clone)]
struct Player {
    games: u32,
    /// Last rating at each speed; zero when unknown.
    ratings: [i32; SPEEDS],
    has_title: Option<bool>,
    /// By how much the last guess of a rating change was wrong.
    miss: i32,
    last_rival: Option<u32>,
}

/// The whole model.
pub struct Model {
    mover: Mover,
    mix: Mix,
    words: [Words; list::COUNT],
    last_word: [u32; list::COUNT],
    players: Vec<Player>,
    time: i64,
    style: u8,
    /// No text is longer than this: the size of the block.
    limit: usize,
    /// Set when the bytes being read cannot be from a real file.
    broken: bool,
}

/// Number of bits of a number: rough buckets.
fn size(n: u32) -> u32 {
    32 - n.leading_zeros()
}

/// Finer buckets: four for each doubling.
fn bucket(n: u32) -> u32 {
    if n < 8 {
        n
    } else {
        let bits = size(n);
        bits * 4 + (n >> (bits - 3) & 3)
    }
}

fn is_mate(eval: i32) -> bool {
    eval.unsigned_abs() > MATE as u32 / 2
}

/// Chances of white by an evaluation, from -1 to 1, the way Lichess counts them.
fn prospects(eval: i32) -> f32 {
    let score = eval.clamp(-1000, 1000) as f32 * 0.003_682_08;
    if score > 0.0 { 2.0 / (1.0 + exp(-score)) - 1.0 } else { 1.0 - 2.0 / (1.0 + exp(score)) }
}

/// Initial time and increment of "300+3", in seconds.
fn control(text: &str) -> (u32, u32) {
    let mut parts = text.split('+').map(|part| part.parse().ok().filter(|&n| n < 1_000_000).unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

fn speed(base: u32, increment: u32) -> usize {
    match base + 40 * increment {
        0 => 0,
        1..=29 => 1,
        30..=179 => 2,
        180..=479 => 3,
        480..=1499 => 4,
        _ => 5,
    }
}

/// What does not change during a game.
struct Setting {
    /// Indexes of control and termination.
    control: u32,
    termination: u32,
    base: u32,
    increment: u32,
    speed: usize,
}

/// What is known while the moves go by.
struct Course {
    ply: u32,
    left: [u32; 2],
    /// Seconds spent by each side in its last three moves.
    spent: [[u32; 3]; 2],
    eval: i32,
    had_eval: bool,
    had_clock: bool,
    /// How much the evaluation moved.
    swing: u32,
}

impl Model {
    pub fn new(limit: usize) -> Self {
        Self {
            mover: Mover::new(),
            mix: Mix::new(),
            words: Default::default(),
            last_word: [0; list::COUNT],
            players: Vec::new(),
            time: 0,
            style: 0,
            limit,
            broken: false,
        }
    }

    /// Whether what was read makes no sense.
    pub fn broken(&self) -> bool {
        self.broken
    }

    /// Codes a yes/no answer about the file.
    pub fn flag(&mut self, coder: &mut impl Coder, which: u32, wanted: bool) -> bool {
        self.mix.bit(coder, field::FLAG, which, &[0], wanted)
    }

    /// Codes text that is not a game this model knows. It must not have zeros.
    pub fn text(&mut self, coder: &mut impl Coder, wanted: &str) -> String {
        self.spell(coder, field::TEXT, wanted)
    }

    fn spell(&mut self, coder: &mut impl Coder, field: u32, wanted: &str) -> String {
        let bytes = self.mix.text(coder, field, wanted.as_bytes(), self.limit);
        self.broken |= bytes.len() > self.limit;
        String::from_utf8(bytes).unwrap_or_else(|_| {
            self.broken = true;
            String::new()
        })
    }

    /// Codes a word of a list: its place there, or its letters if it is new.
    fn word(&mut self, coder: &mut impl Coder, list: usize, contexts: &[u32], wanted: &str) -> (u32, String) {
        let known = self.words[list].index.get(wanted).map_or(0, |&index| index + 1);
        let mut all = vec![0, self.last_word[list], 1 << 30];
        all.extend_from_slice(contexts);
        let place = self.mix.number(coder, field::WORD + list as u32, &all, known);
        let (index, word) = if place == 0 {
            let word = self.spell(coder, field::WORD_TEXT + list as u32, wanted);
            (self.words[list].add(&word), word)
        } else if let Some(word) = self.words[list].words.get(place as usize - 1) {
            (place - 1, word.clone())
        } else {
            self.broken = true;
            (0, String::new())
        };
        self.last_word[list] = index;
        (index, word)
    }

    /// Codes a player: the last rival of the other one, someone seen before, or a new name.
    fn player(&mut self, coder: &mut impl Coder, rival: Option<u32>, wanted: &str) -> (u32, String) {
        let names = &self.words[list::PLAYER];
        let known = names.index.get(wanted).copied();
        let count = names.len();
        if let Some(rival) = rival.map(|rival| &self.players[rival as usize])
            && let Some(last) = rival.last_rival
        {
            let contexts = [0, rival.games.min(9)];
            if self.mix.bit(coder, field::NAME_KNOWN, 9, &contexts, known == Some(last)) {
                return (last, self.words[list::PLAYER].words[last as usize].clone());
            }
        }
        let side = u32::from(rival.is_some());
        if self.mix.bit(coder, field::NAME_KNOWN, side, &[0, size(count)], known.is_some()) {
            let back = known.map_or(0, |index| count - 1 - index);
            let back = self.mix.number(coder, field::NAME_BACK, &[size(count), side], back);
            if let Some(index) = count.checked_sub(1).and_then(|last| last.checked_sub(back)) {
                return (index, self.words[list::PLAYER].words[index as usize].clone());
            }
            self.broken = true;
        }
        let name = self.spell(coder, field::NAME_TEXT, wanted);
        self.players.push(Player::default());
        (self.words[list::PLAYER].add(&name), name)
    }

    /// Codes one game. When reading, `wanted` is any game: it is not used.
    pub fn game(&mut self, coder: &mut impl Coder, wanted: &Game) -> Game {
        let mut game = Game::default();
        let (event, control_index);
        (event, game.event) = self.word(coder, list::EVENT, &[], &wanted.event);
        (control_index, game.control) = self.word(coder, list::CONTROL, &[event | 1 << 20], &wanted.control);
        let (base, increment) = control(&game.control);
        let speed = speed(base, increment);

        let old_style = [u32::from(self.style)];
        game.style = self.mix.choice(coder, field::STYLE, 4, &old_style, u32::from(wanted.style)) as u8;
        self.style = game.style;
        game.site = self.word(coder, list::SITE, &[], &wanted.site).1;
        for (letter, wanted) in game.id.iter_mut().zip(wanted.id) {
            // The eight letters are random: there is nothing to guess.
            let wanted = ID_LETTERS.iter().position(|&letter| letter == wanted).unwrap_or(0);
            *letter = ID_LETTERS[coder.pick(&[1000; 62], 62_000, wanted)];
        }
        let step = wanted.time.wrapping_sub(self.time).clamp(-2_000_000_000, 2_000_000_000) as i32;
        self.time += i64::from(self.mix.signed(coder, field::TIME, &[0, 1], step));
        game.time = self.time;

        let (white, name) = self.player(coder, None, &wanted.names[0]);
        game.names[0] = name;
        let (black, name) = self.player(coder, Some(white), &wanted.names[1]);
        game.names[1] = name;
        let players = [white as usize, black as usize];
        self.ratings(coder, &mut game, wanted, players, event, speed);

        let gap = game.ratings[0].abs_diff(game.ratings[1]).min(800) as i32;
        let gap = if game.ratings[0] < game.ratings[1] { -gap } else { gap };
        let contexts = [0, ((gap + 800) / 40) as u32 + 1, speed as u32 | 64, event.min(30) << 8];
        // One question for each half of the number: decided or not, then which.
        let first = self.mix.bit(coder, field::RESULT, 1, &contexts, wanted.result >> 1 & 1 == 1);
        let second = self.mix.bit(coder, field::RESULT, 3 + u32::from(first), &contexts, wanted.result & 1 == 1);
        let result = u32::from(first) << 1 | u32::from(second);
        game.result = result as u8;
        let contexts = [result | 1 << 20, result | (speed as u32) << 4 | 1 << 21];
        let (termination, word) = self.word(coder, list::TERMINATION, &contexts, &wanted.termination);
        game.termination = word;

        self.changes(coder, &mut game, wanted, players, event, gap);
        self.titles(coder, &mut game, wanted, players);
        for (i, id) in players.into_iter().enumerate() {
            let player = &mut self.players[id];
            player.ratings[speed] = (game.ratings[i] as i32).saturating_add(game.changes[i].unwrap_or(0));
            player.games += 1;
            player.last_rival = Some(players[1 - i] as u32);
        }

        let setting = Setting { control: control_index, termination, base, increment, speed };
        self.halves(coder, &mut game, wanted, &setting);
        if game.halves.is_empty() {
            game.tight = self.mix.bit(coder, field::TIGHT, 0, &[0], wanted.tight);
        }
        self.opening(coder, &mut game, wanted);
        game
    }

    fn ratings(
        &mut self,
        coder: &mut impl Coder,
        game: &mut Game,
        wanted: &Game,
        players: [usize; 2],
        event: u32,
        speed: usize,
    ) {
        for (i, id) in players.into_iter().enumerate() {
            let player = &self.players[id];
            let goal = wanted.ratings[i] as i32;
            let last = player.ratings[speed];
            let rating = if last > 0 {
                let contexts = [0, speed as u32, player.games.min(6) << 8];
                last.saturating_add(self.mix.signed(coder, field::RATING_STEP, &contexts, goal.saturating_sub(last)))
            } else if i == 0 {
                self.first_rating(coder, speed, wanted.ratings[0]) as i32
            } else {
                let rival = game.ratings[0] as i32;
                let contexts = [event.min(40), speed as u32 | 64, (game.ratings[0] / 200) | 128];
                rival.saturating_add(self.mix.signed(coder, field::RATING_GAP, &contexts, goal - rival))
            };
            self.broken |= !(0..4096).contains(&rating);
            game.ratings[i] = rating.clamp(0, 4095) as u32;
        }
    }

    /// A rating from nothing: the top bits are learned one by one.
    fn first_rating(&mut self, coder: &mut impl Coder, speed: usize, wanted: u32) -> u32 {
        let mut result = 1;
        for i in (0..12).rev() {
            let top = result < 128;
            let node = if top { result } else { 200 + i };
            let contexts = [0, speed as u32 + 1, if top { 9 } else { result }];
            let bit = self.mix.bit(coder, field::RATING_FIRST, node, &contexts, wanted >> i & 1 == 1);
            result = result << 1 | u32::from(bit);
        }
        result & 4095
    }

    /// Rating changes follow from the ratings and the result; only the difference from that guess is coded.
    fn changes(
        &mut self,
        coder: &mut impl Coder,
        game: &mut Game,
        wanted: &Game,
        players: [usize; 2],
        event: u32,
        gap: i32,
    ) {
        let expected = chance(gap as f32 * 0.005_756_46);
        let score = [1.0, 0.0, 0.5, 0.5][usize::from(game.result)];
        let mut rival_miss = 0;
        for (i, id) in players.into_iter().enumerate() {
            let node = if i == 0 { 0 } else { 1 + u32::from(game.changes[0].is_some()) };
            if !self.mix.bit(coder, field::HAS_CHANGE, node, &[0, event.min(99)], wanted.changes[i].is_some()) {
                continue;
            }
            let guess = if i == 0 { score - expected } else { expected - score } * 11.5;
            let whole = (if guess > 0.0 { guess + 0.5 } else { guess - 0.5 }) as i32;
            let fine = ((guess * 4.0) as i32 + 100) as u32;
            let player = &mut self.players[id];
            let contexts = [
                0,
                fine,
                fine << 8 | u32::from(game.result),
                (rival_miss + 50) as u32 | 1 << 16,
                (player.miss + 50) as u32 | 1 << 17,
            ];
            let miss = self.mix.signed(coder, field::CHANGE, &contexts, wanted.changes[i].unwrap_or(0) - whole);
            game.changes[i] = Some(whole.saturating_add(miss));
            rival_miss = miss.clamp(-40, 40);
            player.miss = rival_miss;
        }
    }

    fn titles(&mut self, coder: &mut impl Coder, game: &mut Game, wanted: &Game, players: [usize; 2]) {
        for (i, id) in players.into_iter().enumerate() {
            let known = self.players[id].has_title.map_or(0, |has| if has { 1 } else { 2 });
            let contexts = [known, (game.ratings[i] / 300) | 64];
            let has = self.mix.bit(coder, field::HAS_TITLE, 0, &contexts, wanted.titles[i].is_some());
            if has {
                let title = wanted.titles[i].as_deref().unwrap_or("");
                game.titles[i] = Some(self.word(coder, list::TITLE, &[], title).1);
            }
            self.players[id].has_title = Some(has);
        }
    }

    fn opening(&mut self, coder: &mut impl Coder, game: &mut Game, wanted: &Game) {
        let mut board = Board::startpos();
        let mut found = None;
        for (i, half) in game.halves.iter().enumerate().take(40) {
            board.play_unchecked(half.play);
            found = book::opening(&board, i + 1).or(found);
        }
        let key = found.map_or(0, |(_, name)| {
            name.bytes().fold(7u32, |hash, byte| hash.wrapping_mul(31).wrapping_add(u32::from(byte))) | 1
        });
        let (eco, name) = found.unwrap_or(("?", "?"));
        let as_known = wanted.eco == eco && wanted.opening == name;
        if self.mix.bit(coder, field::OPENING_KNOWN, 0, &[0, key], as_known) {
            (game.eco, game.opening) = (eco.into(), name.into());
        } else {
            let both = format!("{}\t{}", wanted.eco, wanted.opening);
            let both = self.word(coder, list::OPENING, &[key], &both).1;
            if let Some((eco, name)) = both.split_once('\t') {
                (game.eco, game.opening) = (eco.into(), name.into());
            } else {
                self.broken = true;
            }
        }
    }

    fn halves(&mut self, coder: &mut impl Coder, game: &mut Game, wanted: &Game, setting: &Setting) {
        let mut board = Board::startpos();
        let mut past = Past::default();
        let rating = (game.ratings[0].saturating_sub(1000) / 400).min(3);
        let mut course = Course {
            ply: 0,
            left: [setting.base; 2],
            spent: [[0; 3]; 2],
            eval: 15,
            had_eval: false,
            had_clock: true,
            swing: 0,
        };
        while can_move(&board) && !self.broken {
            if self.stops(coder, &board, &course, setting, game.result, wanted.halves.len()) {
                break;
            }
            if game.halves.len() == MOST_HALVES {
                self.broken = true;
                break;
            }
            let goal = wanted.halves.get(game.halves.len());
            let play = goal.map_or(NO_MOVE, |half| half.play);
            let play = self.mover.play(coder, &board, &mut past, rating, play);
            let me = board.side_to_move() as usize;
            let piece = board.piece_on(play.from).map_or(0, |piece| piece as u32);
            let takes = board.colors(!board.side_to_move()).has(play.to);
            board.play_unchecked(play);

            let mut half = Half { play, glyph: 0, eval: None, clock: None, note: None };
            let has_note = goal.is_some_and(|half| half.note.is_some());
            if self.mix.bit(coder, field::HAS_NOTE, 0, &[0, course.ply.min(1)], has_note) {
                let note = goal.and_then(|half| half.note.as_deref()).unwrap_or("");
                half.note = Some(self.word(coder, list::NOTE, &[me as u32 | 1 << 20], note).1);
            }
            let ended = !can_move(&board);
            let mover = Step { me, piece, takes: u32::from(takes) };
            self.eval(coder, &mut half, goal, &mut course, &mover, ended);
            self.clock(coder, &mut half, goal, &mut course, &mover, &past, setting);
            game.halves.push(half);
            course.ply += 1;
        }
    }

    /// Whether the game ends here, before the next move.
    fn stops(
        &mut self,
        coder: &mut impl Coder,
        board: &Board,
        course: &Course,
        setting: &Setting,
        result: u8,
        wanted: usize,
    ) -> bool {
        let me = board.side_to_move() as usize;
        let winner = if result == 0 { Color::White } else { Color::Black };
        let ahead = ((worth(board, winner) - worth(board, !winner)).clamp(-20, 20) + 20) as u32;
        let turn = if result > 1 { 2 } else { u32::from(me != usize::from(result)) };
        let in_check = u32::from(!board.checkers().is_empty());
        let contexts = [
            course.ply.min(300) / 4,
            ahead | in_check << 8,
            ahead | (course.ply.min(120) / 12) << 8,
            bucket(course.left[me]) | 1 << 20,
            bucket(course.spent[1 - me][0]) | in_check << 8,
            (course.swing / 2) | (1 << 21),
        ];
        let node = turn | setting.termination.min(7) << 2;
        self.mix.bit(coder, field::STOP, node, &contexts, course.ply as usize >= wanted)
    }

    fn eval(
        &mut self,
        coder: &mut impl Coder,
        half: &mut Half,
        goal: Option<&Half>,
        course: &mut Course,
        mover: &Step,
        ended: bool,
    ) {
        let had = u32::from(course.had_eval);
        let contexts = [had | u32::from(ended) << 1, course.ply.min(9) << 2 | had];
        let has = goal.is_some_and(|half| half.eval.is_some());
        course.had_eval = self.mix.bit(coder, field::HAS_EVAL, course.ply.min(1), &contexts, has);
        let glyph = goal.map_or(0, |half| u32::from(half.glyph));
        let glyph = if course.had_eval {
            let old = course.eval;
            let new = self.eval_value(coder, goal.and_then(|half| half.eval).unwrap_or(0), course, mover);
            let sign = if mover.me == 0 { 1.0 } else { -1.0 };
            let drop = (prospects(old) - prospects(new)) * sign;
            let drop = (drop.clamp(-0.05, 0.45) * 100.0 + 5.0) as u32;
            let contexts = [drop, drop | u32::from(is_mate(new)) << 6 | u32::from(is_mate(old)) << 7];
            course.swing = if is_mate(old) || is_mate(new) { 99 } else { new.abs_diff(old).min(2000) };
            course.eval = new;
            half.eval = Some(new);
            self.mix.number(coder, field::GLYPH, &contexts, glyph)
        } else {
            self.mix.number(coder, field::GLYPH_ALONE, &[0], glyph)
        };
        self.broken |= glyph as usize >= GLYPHS.len();
        half.glyph = glyph.min(GLYPHS.len() as u32 - 1) as u8;
    }

    fn eval_value(&mut self, coder: &mut impl Coder, wanted: i32, course: &Course, mover: &Step) -> i32 {
        let old = course.eval;
        let was_mate = is_mate(old);
        let mate = u32::from(was_mate);
        let contexts = [mate, ((old.clamp(-1500, 1500) + 1500) as u32 / 100) | (mate << 6)];
        let new = if self.mix.bit(coder, field::IS_MATE, 0, &contexts, is_mate(wanted)) {
            let near = if was_mate { MATE - old.abs() } else { 0 };
            let white = u32::from(old > 0);
            let contexts = [white | mate << 1, mover.me as u32 | white << 1 | 4];
            let white = self.mix.bit(coder, field::MATE, 0, &contexts, wanted > 0);
            let mine = u32::from(white == (mover.me == 0));
            let contexts = [near.clamp(0, 20) as u32, mine | 64];
            let more = self.mix.signed(coder, field::MATE, &contexts, MATE - wanted.saturating_abs() - near);
            let moves = near.saturating_add(more);
            self.broken |= !(0..MATE / 2).contains(&moves);
            let size = MATE - moves.clamp(0, MATE / 2 - 1);
            if white { size } else { -size }
        } else {
            // Seen from the player who moved: a move seldom makes one's own evaluation better.
            let sign = if mover.me == 0 { 1 } else { -1 };
            let base = if was_mate { 900 * old.signum() } else { old };
            let level = size(base.unsigned_abs() / 12);
            let swing = bucket(course.swing);
            let contexts = [
                level,
                level | swing << 4,
                swing | 1 << 12,
                ((base * sign + 2000).clamp(0, 4000) as u32 / 80) | (1 << 13),
                level | mover.piece << 5 | mover.takes << 8 | 1 << 14,
                bucket(course.spent[mover.me][0]) << 5 | level | 1 << 15,
            ];
            let change =
                self.mix.signed(coder, field::EVAL, &contexts, wanted.saturating_sub(base).saturating_mul(sign));
            base.saturating_add(change.saturating_mul(sign))
        };
        self.broken |= new.unsigned_abs() > MATE as u32;
        new.clamp(-MATE, MATE)
    }

    #[expect(clippy::too_many_arguments, reason = "the clock depends on nearly everything")]
    fn clock(
        &mut self,
        coder: &mut impl Coder,
        half: &mut Half,
        goal: Option<&Half>,
        course: &mut Course,
        mover: &Step,
        past: &Past,
        setting: &Setting,
    ) {
        let has = goal.is_some_and(|half| half.clock.is_some());
        let contexts = [u32::from(course.had_clock)];
        course.had_clock = self.mix.bit(coder, field::HAS_CLOCK, course.ply.min(1), &contexts, has);
        if !course.had_clock {
            return;
        }
        let (me, takes) = (mover.me, mover.takes);
        let start = course.ply.min(3);
        // Lichess adds no increment after the first move of each side.
        let had = course.left[me].saturating_add(if course.ply > 1 { setting.increment } else { 0 });
        let left = bucket(course.left[me]);
        let control = setting.control.min(255);
        let [last, before, earlier] = course.spent[me].map(bucket);
        let rival = bucket(course.spent[1 - me][0]);
        let contexts = [
            control | start << 8 | left << 10,
            control | (course.ply.min(100) / 6) << 8 | 1 << 18,
            last | rival << 6 | left << 12 | 2 << 20,
            last | before << 6 | control << 12 | 3 << 20,
            left | mover.piece << 6 | takes << 9 | (setting.speed as u32) << 10 | 4 << 20,
            course.left[me].min(30) | (course.left[1 - me].min(255) / 8) << 5 | last << 10 | 5 << 20,
            (had.min(4000) / (1 + setting.base / 60)) | (control << 12) | 6 << 20,
            past.surprise | past.doubt << 3 | last << 6 | start << 12 | 7 << 20,
            past.surprise | left << 3 | control << 9 | 8 << 20,
            (last + before + earlier) | (left << 8) | past.surprise << 16 | 9 << 20,
        ];
        let wanted = goal.and_then(|half| half.clock).unwrap_or(0);
        let wanted = (had as i32).saturating_sub(wanted as i32);
        let spent = self.mix.signed(coder, field::CLOCK, &contexts, wanted);
        let clock = (had as i32).saturating_sub(spent);
        self.broken |= clock < 0;
        course.left[me] = clock.max(0) as u32;
        course.spent[me] = [spent.max(0) as u32, course.spent[me][0], course.spent[me][1]];
        half.clock = Some(course.left[me]);
    }
}

/// Who moved, with what.
struct Step {
    me: usize,
    piece: u32,
    takes: u32,
}

const _: () = assert!(RESULTS.len() == 4, "a result is coded in two bits");
