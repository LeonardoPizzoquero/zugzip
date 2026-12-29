//! Guesses the next move.
//!
//! Every legal move gets a score, the sum of small weights chosen by what can be said about it: which piece, from where,
//! what it takes, whether it would be taken back. The weights start at zero and learn from each move that was played. For
//! the opening there is also a memory of positions and of what was played there.

use cozy_chess::{
    BitBoard, Board, Color, Move, Piece, Square, get_bishop_moves, get_king_moves, get_knight_moves, get_pawn_attacks,
    get_rook_moves,
};

use crate::coder::Coder;
use crate::float::exp;
use crate::game::NO_MOVE;

/// Things said about each move.
const CLUES: usize = 21;
const WEIGHT_BITS: u32 = 20;
const WEIGHTS: usize = 1 << WEIGHT_BITS;
/// How fast the weights learn.
const RATE: f32 = 0.07;
/// Smaller corrections are skipped, to save time.
const SMALLEST: f32 = 1e-3;
/// How fast the confidence learns.
const HEAT_RATE: f32 = 0.002;
/// Positions remembered, in the first half-moves of a game.
const POSITIONS: usize = 1 << 18;
const REMEMBERED: u32 = 24;
/// Moves remembered for each position.
const WAYS: usize = 6;
/// No position has more legal moves than this.
const MOST: usize = 256;

#[derive(Clone, Copy)]
struct Weight {
    value: f32,
    /// Sum of the squares of the corrections so far: the more there were, the smaller the next.
    moved: f32,
}

/// What was played in a position.
#[derive(Clone, Copy, Default)]
struct Position {
    key: u32,
    moves: [u16; WAYS],
    times: [u16; WAYS],
}

/// The model, which keeps learning from game to game.
pub struct Mover {
    weights: Vec<Weight>,
    positions: Vec<Position>,
    heat: Vec<f32>,
}

/// What the model remembers of the current game.
#[derive(Default)]
pub struct Past {
    /// Half-moves played.
    ply: u32,
    /// The piece that moved last, and to where.
    last: Option<(u32, Square)>,
    /// Where each side moved to last.
    own: [Option<Square>; 2],
    /// How expected the last move was, from 0 (sure) to 7 (a surprise).
    pub surprise: u32,
    /// The same for the most expected move.
    pub doubt: u32,
}

/// Squares attacked at least once, twice and three times.
struct Attacks([BitBoard; 3]);

impl Attacks {
    fn of(board: &Board, side: Color) -> Self {
        let occupied = board.occupied();
        let mut times = [BitBoard::EMPTY; 3];
        let mut add = |squares: BitBoard| {
            times[2] |= times[1] & squares;
            times[1] |= times[0] & squares;
            times[0] |= squares;
        };
        for square in board.colored_pieces(side, Piece::Pawn) {
            add(get_pawn_attacks(square, side));
        }
        for square in board.colored_pieces(side, Piece::Knight) {
            add(get_knight_moves(square));
        }
        for square in board.colored_pieces(side, Piece::Bishop) {
            add(get_bishop_moves(square, occupied));
        }
        for square in board.colored_pieces(side, Piece::Rook) {
            add(get_rook_moves(square, occupied));
        }
        for square in board.colored_pieces(side, Piece::Queen) {
            add(get_rook_moves(square, occupied) | get_bishop_moves(square, occupied));
        }
        add(get_king_moves(board.king(side)));
        Self(times)
    }

    #[inline]
    fn count(&self, square: Square) -> u32 {
        self.0.iter().map(|&squares| has(squares, square)).sum()
    }
}

#[inline]
fn has(squares: BitBoard, square: Square) -> u32 {
    (squares.0 >> square as u32 & 1) as u32
}

#[inline]
fn distance(a: Square, b: Square) -> u32 {
    let files = (a.file() as i32 - b.file() as i32).unsigned_abs();
    let ranks = (a.rank() as i32 - b.rank() as i32).unsigned_abs();
    files.max(ranks)
}

#[inline]
fn place(clue: u32, value: u32) -> u32 {
    let hash = value.wrapping_mul(0x9E37_79B1) ^ (clue + 1).wrapping_mul(0x85EB_CA6B);
    hash.wrapping_mul(0xC2B2_AE35) >> (32 - WEIGHT_BITS)
}

fn number(m: Move) -> u16 {
    m.from as u16 | (m.to as u16) << 6 | m.promotion.map_or(0, |piece| piece as u16) << 12
}

/// From a share of the chances to a step from 0 (sure) to 7 (rare).
fn step(chance: u32, total: u32) -> u32 {
    let share = chance as f32 / total as f32;
    [0.9, 0.7, 0.45, 0.25, 0.12, 0.05, 0.015].iter().filter(|&&limit| share <= limit).count() as u32
}

/// What does not depend on the move: the same for all legal moves of a position.
struct View {
    me: Color,
    /// Turns the board so that both sides play upwards.
    flip: u32,
    phase: u32,
    theirs: Attacks,
    mine: Attacks,
    pawns: BitBoard,
    /// From where each piece would give check, and who gives check by stepping aside.
    checks: [BitBoard; 6],
    screens: BitBoard,
    discovers: bool,
    their_king: Square,
    in_check: u32,
    /// Worth and square of the best piece that is under attack.
    danger: (u32, u32),
    open_for_me: BitBoard,
    open_for_them: BitBoard,
}

impl View {
    fn of(board: &Board, ply: u32) -> Self {
        let (me, them) = (board.side_to_move(), !board.side_to_move());
        let occupied = board.occupied();
        let (theirs, mine) = (Attacks::of(board, them), Attacks::of(board, me));
        let mut pawns = BitBoard::EMPTY;
        for square in board.colored_pieces(them, Piece::Pawn) {
            pawns |= get_pawn_attacks(square, them);
        }
        let king = board.king(them);
        let (diagonal, straight) = (get_bishop_moves(king, occupied), get_rook_moves(king, occupied));
        let ours = board.colors(me);
        let sliders = |piece| (board.pieces(piece) | board.pieces(Piece::Queen)) & ours;
        let hidden = get_bishop_moves(king, occupied ^ (diagonal & ours)) & sliders(Piece::Bishop) & !diagonal
            | get_rook_moves(king, occupied ^ (straight & ours)) & sliders(Piece::Rook) & !straight;
        let mut danger = (0, 64);
        for square in ours & theirs.0[0] {
            let piece = board.piece_on(square).expect("an occupied square has a piece");
            let worth = [1, 3, 3, 5, 9, 0][piece as usize];
            let lost = pawns.has(square) && piece != Piece::Pawn
                || !mine.0[0].has(square)
                || piece == Piece::Queen && theirs.count(square) > 0;
            if lost && worth > danger.0 {
                danger = (worth, square as u32);
            }
        }
        let files = |side| {
            let own = board.colored_pieces(side, Piece::Pawn);
            let mut open = BitBoard::EMPTY;
            for file in cozy_chess::File::ALL {
                if (own & file.bitboard()).is_empty() {
                    open |= file.bitboard();
                }
            }
            open
        };
        Self {
            me,
            flip: if me == Color::White { 0 } else { 56 },
            phase: (ply / 12).min(5),
            theirs,
            mine,
            pawns,
            checks: [
                get_pawn_attacks(king, them),
                get_knight_moves(king),
                diagonal,
                straight,
                diagonal | straight,
                BitBoard::EMPTY,
            ],
            screens: diagonal | straight,
            discovers: !hidden.is_empty(),
            their_king: king,
            in_check: u32::from(!board.checkers().is_empty()),
            danger,
            open_for_me: files(me),
            open_for_them: files(them),
        }
    }

    /// Where the weights for this move are.
    #[inline]
    fn clues(&self, board: &Board, past: &Past, rating: u32, m: Move) -> [u32; CLUES] {
        let (from, to) = (m.from, m.to);
        let piece = board.piece_on(from).map_or(0, |piece| piece as u32 + 1);
        let castles = board.colors(self.me).has(to);
        let taken = if castles { 0 } else { board.piece_on(to).map_or(0, |piece| piece as u32 + 1) };
        let (f, t) = (from as u32 ^ self.flip, to as u32 ^ self.flip);
        let phase = self.phase;
        // Who attacks the target and who guards it, without counting the piece itself.
        let guards = self.mine.count(to);
        let guards = if piece == 1 { guards.min(2) } else { guards.saturating_sub(1).min(2) };
        let target = self.theirs.count(to).min(2) * 3 + guards;
        let origin = self.theirs.count(from).min(2) * 3 + self.mine.count(from).min(2);
        let (last_piece, last) = past.last.map_or((0, 64), |(piece, square)| (piece, square as u32));
        let retakes = u32::from(to as u32 == last);
        let from_last = past.last.map_or(9, |(_, square)| distance(from, square));
        let to_king = distance(to, self.their_king);
        let same_piece = u32::from(past.own[self.me as usize] == Some(from));
        let promotion = m.promotion.map_or(0, |piece| piece as u32);
        let gives_check =
            self.checks[(piece as usize).saturating_sub(1)].has(to) || self.discovers && self.screens.has(from);
        let gives_check = u32::from(gives_check);
        let values = [
            piece | t << 3 | phase << 9,
            piece | f << 3 | phase << 9,
            piece | f << 3 | t << 9,
            piece | taken << 3 | target << 6 | has(self.pawns, to) << 10,
            piece | origin << 3 | has(self.pawns, from) << 7 | taken << 8,
            piece | retakes << 3 | last_piece << 4 | taken << 7,
            piece | f << 3 | t << 9 | past.ply.min(20) << 15,
            piece | taken << 3 | promotion << 6 | gives_check << 9 | target << 10 | rating << 14,
            piece | to_king << 3 | phase << 6,
            piece | from_last << 3 | retakes << 7 | origin << 8,
            piece | same_piece << 3 | taken << 4,
            piece | target << 3 | origin << 7 | taken << 11,
            f | t << 6 | last << 12,
            piece | t << 3 | last << 9 | last_piece << 16,
            piece | rating << 3 | phase << 5 | taken << 8,
            u32::from(castles) | (past.ply / 4) << 1,
            piece
                | self.danger.0 << 3
                | u32::from(self.danger.1 == from as u32) << 7
                | taken << 8
                | target << 11
                | self.in_check << 15,
            piece | taken << 3 | target << 6 | retakes << 10 | gives_check << 11 | rating << 12 | phase << 14,
            f | t << 6 | piece << 12 | rating << 15 | (past.ply / 20).min(3) << 17,
            piece
                | (to.file() as u32) << 3
                | to_king << 6
                | has(self.open_for_them, to) << 10
                | has(self.open_for_me, to) << 11,
            piece | t << 3 | (board.occupied().len() / 4) << 9 | origin << 13,
        ];
        let mut places = [0; CLUES];
        for (i, value) in values.into_iter().enumerate() {
            places[i] = place(i as u32, value);
        }
        places
    }
}

impl Mover {
    pub fn new() -> Self {
        Self {
            weights: vec![Weight { value: 0.0, moved: 0.01 }; WEIGHTS],
            positions: vec![Position::default(); POSITIONS],
            heat: vec![1.0; 1024],
        }
    }

    /// Codes one legal move and learns from it. There must be at least one. `rating` is from 0 to 3.
    pub fn play(&mut self, coder: &mut impl Coder, board: &Board, past: &mut Past, rating: u32, wanted: Move) -> Move {
        let mut moves = [NO_MOVE; MOST];
        let mut n = 0;
        board.generate_moves(|set| {
            for m in set {
                moves[n] = m;
                n += 1;
            }
            false
        });
        let moves = &moves[..n];

        let view = View::of(board, past.ply);
        let mut places = [[0; CLUES]; MOST];
        let mut scores = [0.0; MOST];
        let mut top = f32::MIN;
        for ((&m, places), score) in moves.iter().zip(&mut places).zip(&mut scores) {
            *places = view.clues(board, past, rating, m);
            *score = places.iter().map(|&place| self.weights[place as usize].value).fold(0.0, |a, b| a + b);
            top = top.max(*score);
        }
        let heat_place = rating
            | view.phase << 2
            | view.in_check << 5
            | u32::from(view.danger.0 > 0) << 6
            | (past.surprise.min(7) / 2) << 7;
        let heat = self.heat[heat_place as usize];
        let mut guess = [0.0; MOST];
        let mut sum = 0.0;
        for (score, guess) in scores[..n].iter_mut().zip(&mut guess) {
            *score = (*score - top) * heat;
            *guess = exp(*score);
            sum += *guess;
        }
        let scale = 1.0 / sum;
        guess[..n].iter_mut().for_each(|guess| *guess *= scale);

        let position = self.position(board, past.ply);
        let (chances, total) = self.chances(moves, &guess, position);
        let played = if n == 1 {
            0
        } else {
            let wanted = moves.iter().position(|&m| m == wanted).unwrap_or(0);
            coder.pick(&chances[..n], total, wanted)
        };

        if n > 1 {
            let mean = guess[..n].iter().zip(&scores).fold(0.0, |mean, (guess, score)| mean + guess * score);
            let push = (scores[played] - mean).clamp(-4.0, 4.0);
            self.heat[heat_place as usize] = (heat + HEAT_RATE * push).clamp(0.5, 2.0);
        }
        for (i, places) in places[..n].iter().enumerate() {
            let error = if i == played { 1.0 - guess[i] } else { -guess[i] };
            if error.abs() < SMALLEST {
                continue;
            }
            for &place in places {
                let weight = &mut self.weights[place as usize];
                weight.moved += error * error;
                weight.value += RATE * error / weight.moved.sqrt();
            }
        }
        let m = moves[played];
        if let Some(position) = position {
            self.positions[position].add(number(m));
        }
        past.surprise = step(chances[played], total);
        past.doubt = step(chances[..n].iter().copied().max().unwrap_or(1), total);
        past.last = board.piece_on(m.from).map(|piece| (piece as u32 + 1, m.to));
        past.own[view.me as usize] = Some(m.to);
        past.ply += 1;
        m
    }

    /// Where this position is remembered, if it is early in the game and its place is not taken by a more common one.
    fn position(&mut self, board: &Board, ply: u32) -> Option<usize> {
        if ply >= REMEMBERED {
            return None;
        }
        let hash = board.hash();
        let place = hash as usize % POSITIONS;
        let key = (hash >> 32) as u32 | 1;
        let position = &mut self.positions[place];
        if position.key != key {
            if position.total() > 3 {
                position.times.iter_mut().for_each(|times| *times /= 2);
                return None;
            }
            *position = Position { key, ..Position::default() };
        }
        Some(place)
    }

    /// Joins the guess and the memory of the position into whole numbers above zero.
    fn chances(&self, moves: &[Move], guess: &[f32; MOST], position: Option<usize>) -> ([u32; MOST], u32) {
        let known = position.map(|place| &self.positions[place]).filter(|known| known.total() > 0);
        // The more often the position was seen, and the fewer the moves played there, the more the memory counts.
        let trust = known.map_or(0.0, |known| {
            let different = known.times.iter().filter(|&&times| times > 0).count() as f32;
            let total = known.total() as f32;
            total / (total + different + 0.5)
        });
        let mut chances = [0; MOST];
        let mut total = 0;
        for (i, &m) in moves.iter().enumerate() {
            let mut chance = (1.0 - trust) * guess[i];
            if let Some(known) = known {
                chance += trust / known.total() as f32 * f32::from(known.times(number(m)));
            }
            chances[i] = 1 + (chance * 65_000.0) as u32;
            total += chances[i];
        }
        (chances, total)
    }
}

impl Position {
    fn total(&self) -> u32 {
        self.times.iter().map(|&times| u32::from(times)).sum()
    }

    fn times(&self, m: u16) -> u16 {
        (0..WAYS).find(|&i| self.times[i] > 0 && self.moves[i] == m).map_or(0, |i| self.times[i])
    }

    /// Counts a move, in the place of the rarest if it is new.
    fn add(&mut self, m: u16) {
        let known = (0..WAYS).find(|&i| self.times[i] > 0 && self.moves[i] == m);
        let i = known.unwrap_or_else(|| {
            let rarest = (0..WAYS).min_by_key(|&i| self.times[i]).unwrap_or(0);
            self.moves[rarest] = m;
            self.times[rarest] = 0;
            rarest
        });
        self.times[i] = self.times[i].saturating_add(1);
    }
}
