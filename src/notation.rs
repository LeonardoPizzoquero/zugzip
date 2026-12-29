//! Chess moves as PGN writes them ("Nbd7", "exd8=Q").
//!
//! A castling move goes from the king to the rook's square, as in the `cozy-chess` crate.

use cozy_chess::{
    BitBoard, Board, File, Move, Piece, Rank, Square, get_bishop_moves, get_knight_moves, get_rook_moves,
};

const LETTERS: &[u8; 6] = b"PNBRQK";

/// The legal move that `text` names, if there is exactly one. Check marks and glyphs at the end are ignored.
pub fn read(board: &Board, text: &str) -> Option<Move> {
    let me = board.side_to_move();
    let text = text.trim_end_matches(['+', '#', '!', '?']).as_bytes();
    if text == b"O-O" || text == b"O-O-O" {
        let king = board.king(me);
        let rights = board.castle_rights(me);
        let file = if text.len() == 3 { rights.short } else { rights.long }?;
        let castle = Move { from: king, to: Square::new(file, king.rank()), promotion: None };
        return board.is_legal(castle).then_some(castle);
    }
    let piece_named = |letter: u8| LETTERS.iter().position(|&l| l == letter).map(Piece::index);
    let (piece, text) = match piece_named(*text.first()?) {
        Some(piece) if piece != Piece::Pawn => (piece, &text[1..]),
        _ => (Piece::Pawn, text),
    };
    let (text, promotion) = match text.iter().position(|&c| c == b'=') {
        Some(i) => (&text[..i], Some(piece_named(*text.get(i + 1)?)?)),
        None => (text, None),
    };
    let (clues, target) = text.split_at(text.len().checked_sub(2)?);
    let file = |c: u8| File::try_index(usize::from(c.wrapping_sub(b'a')));
    let rank = |c: u8| Rank::try_index(usize::from(c.wrapping_sub(b'1')));
    let to = Square::new(file(target[0])?, rank(target[1])?);
    let mut from = board.colored_pieces(me, piece);
    for &c in clues {
        if let Some(file) = file(c) {
            from &= file.bitboard();
        } else if let Some(rank) = rank(c) {
            from &= rank.bitboard();
        } else if c != b'x' {
            return None;
        }
    }
    if piece == Piece::King && board.colors(me).has(to) {
        return None;
    }
    let mut moves = from.into_iter().map(|from| Move { from, to, promotion }).filter(|&m| board.is_legal(m));
    let found = moves.next();
    if moves.next().is_some() { None } else { found }
}

/// Adds a legal move to `out`, without the check mark. `long_clues` is how Lichess wrote some moves in its first years:
/// file and rank where the rank alone would do.
pub fn write(board: &Board, m: Move, long_clues: bool, out: &mut Vec<u8>) {
    let me = board.side_to_move();
    if board.colors(me).has(m.to) {
        out.extend_from_slice(if m.to.file() > m.from.file() { b"O-O" } else { b"O-O-O" });
        return;
    }
    let piece = board.piece_on(m.from).expect("a legal move starts on a piece");
    let file = |s: Square| b'a' + s.file() as u8;
    let rank = |s: Square| b'1' + s.rank() as u8;
    let mut takes = board.colors(!me).has(m.to);
    if piece == Piece::Pawn {
        takes |= m.from.file() != m.to.file();
        if takes {
            out.push(file(m.from));
        }
    } else {
        out.push(LETTERS[piece as usize]);
        let (mut others, mut same_file, mut same_rank) = (false, false, false);
        for other in reach(board, piece, m.to) & board.colored_pieces(me, piece) {
            if other != m.from && board.is_legal(Move { from: other, to: m.to, promotion: None }) {
                others = true;
                same_file |= other.file() == m.from.file();
                same_rank |= other.rank() == m.from.rank();
            }
        }
        if others && (!same_file || same_rank || long_clues) {
            out.push(file(m.from));
        }
        if others && same_file {
            out.push(rank(m.from));
        }
    }
    if takes {
        out.push(b'x');
    }
    out.extend([file(m.to), rank(m.to)]);
    if let Some(piece) = m.promotion {
        out.extend([b'=', LETTERS[piece as usize]]);
    }
}

/// Squares from which a piece could move to `to`. There is only one king, so it needs none.
fn reach(board: &Board, piece: Piece, to: Square) -> BitBoard {
    let occupied = board.occupied();
    match piece {
        Piece::Knight => get_knight_moves(to),
        Piece::Bishop => get_bishop_moves(to, occupied),
        Piece::Rook => get_rook_moves(to, occupied),
        Piece::Queen => get_bishop_moves(to, occupied) | get_rook_moves(to, occupied),
        Piece::Pawn | Piece::King => BitBoard::EMPTY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn again(fen: &str, text: &str, long: bool) -> String {
        let board: Board = fen.parse().unwrap();
        let mut out = Vec::new();
        write(&board, read(&board, text).unwrap(), long, &mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn two_pieces_reach_the_square() {
        let knights = "4k3/8/8/1N6/8/8/8/1N2K3 w - - 0 1"; // both reach c3 and a3
        assert_eq!(again(knights, "N1c3", false), "N1c3");
        assert_eq!(again(knights, "N1c3", true), "Nb1c3");
        let rooks = "4k3/8/8/8/8/8/4K3/R6R w - - 0 1";
        assert_eq!(again(rooks, "Rad1", false), "Rad1");
        let queens = "1k6/8/8/8/Q6Q/8/4K3/Q7 w - - 0 1"; // from a4 to d4: a1 shares the file, h4 the rank
        assert_eq!(again(queens, "Qa4d4", false), "Qa4d4");
    }

    #[test]
    fn special_moves() {
        let castle = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1";
        assert_eq!(again(castle, "O-O", false), "O-O");
        assert_eq!(again(castle, "O-O-O", false), "O-O-O");
        assert_eq!(again("3r2k1/4P3/8/8/8/8/8/4K3 w - - 0 1", "exd8=N+", false), "exd8=N");
        assert_eq!(again("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 2", "exd6", false), "exd6");
        let start = Board::default();
        for bad in ["", "e5", "Ke2", "O-O", "é4", "N", "e8=", "Nf9"] {
            assert_eq!(read(&start, bad), None, "{bad}");
        }
    }
}
