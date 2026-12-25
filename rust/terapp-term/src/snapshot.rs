use crate::grid::flags;
use crate::TerminalEmulator;

pub const SNAPSHOT_MAGIC: [u8; 4] = *b"TERM";
pub const SNAPSHOT_VERSION: u16 = 1;
pub const HEADER_SIZE: usize = 24;
pub const CELL_SIZE: usize = 12;

pub const MODE_ALT_SCREEN: u8 = 1 << 0;
pub const MODE_APP_CURSOR: u8 = 1 << 1;
pub const MODE_BRACKETED_PASTE: u8 = 1 << 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedCell {
    pub ch: char,
    pub fg_rgb: [u8; 3],
    pub bg_rgb: [u8; 3],
    pub flags: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedSnapshot {
    pub cols: u16,
    pub rows: u16,
    pub cursor_col: u16,
    pub cursor_row: u16,
    pub cursor_visible: bool,
    pub alt_screen: bool,
    pub app_cursor_keys: bool,
    pub bracketed_paste: bool,
    pub revision: u64,
    pub cells: Vec<DecodedCell>,
}

pub fn encode_snapshot(term: &TerminalEmulator) -> Vec<u8> {
    let grid = term.state.active();
    let cols = grid.cols.min(u16::MAX as usize) as u16;
    let rows = grid.rows.min(u16::MAX as usize) as u16;
    let cursor_col = grid.cursor.col.min(cols.saturating_sub(1) as usize) as u16;
    let cursor_row = grid.cursor.row.min(rows.saturating_sub(1) as usize) as u16;
    let cursor_visible = u8::from(grid.cursor.visible && grid.scroll_offset == 0);
    let mut mode_flags = 0u8;
    if term.state.alt_active {
        mode_flags |= MODE_ALT_SCREEN;
    }
    if term.state.app_cursor_keys {
        mode_flags |= MODE_APP_CURSOR;
    }
    if term.state.bracketed_paste {
        mode_flags |= MODE_BRACKETED_PASTE;
    }

    let total_cells = (cols as usize) * (rows as usize);
    let mut out = Vec::with_capacity(HEADER_SIZE + total_cells * CELL_SIZE);

    out.extend_from_slice(&SNAPSHOT_MAGIC);
    out.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
    out.extend_from_slice(&cols.to_le_bytes());
    out.extend_from_slice(&rows.to_le_bytes());
    out.extend_from_slice(&cursor_col.to_le_bytes());
    out.extend_from_slice(&cursor_row.to_le_bytes());
    out.push(cursor_visible);
    out.push(mode_flags);
    out.extend_from_slice(&term.revision.to_le_bytes());

    debug_assert_eq!(out.len(), HEADER_SIZE);

    for r in 0..rows as usize {
        let row = grid.viewport_row(r);
        for c in 0..cols as usize {
            if let Some(cell) = row.and_then(|row| row.cells.get(c)) {
                let mut fg = cell.fg.to_rgb(true);
                let mut bg = cell.bg.to_rgb(false);
                if (cell.flags & flags::INVERSE) != 0 {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if (cell.flags & flags::HIDDEN) != 0 {
                    fg = bg;
                } else if (cell.flags & flags::DIM) != 0 {
                    fg = [
                        ((fg[0] as u16 * 2) / 3) as u8,
                        ((fg[1] as u16 * 2) / 3) as u8,
                        ((fg[2] as u16 * 2) / 3) as u8,
                    ];
                }
                out.extend_from_slice(&(cell.ch as u32).to_le_bytes());
                out.extend_from_slice(&fg);
                out.extend_from_slice(&bg);
                out.push(cell.flags);
                out.push(0);
            } else {
                out.extend_from_slice(&(b' ' as u32).to_le_bytes());
                out.extend_from_slice(&[0xD8, 0xDE, 0xE9]);
                out.extend_from_slice(&[0x0B, 0x0E, 0x14]);
                out.push(0);
                out.push(0);
            }
        }
    }

    out
}

pub fn decode_snapshot(bytes: &[u8]) -> Option<DecodedSnapshot> {
    if bytes.len() < HEADER_SIZE || bytes[0..4] != SNAPSHOT_MAGIC {
        return None;
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != SNAPSHOT_VERSION {
        return None;
    }
    let cols = u16::from_le_bytes([bytes[6], bytes[7]]);
    let rows = u16::from_le_bytes([bytes[8], bytes[9]]);
    let cursor_col = u16::from_le_bytes([bytes[10], bytes[11]]);
    let cursor_row = u16::from_le_bytes([bytes[12], bytes[13]]);
    let cursor_visible = bytes[14] != 0;
    let mode_flags = bytes[15];
    let alt_screen = (mode_flags & MODE_ALT_SCREEN) != 0;
    let app_cursor_keys = (mode_flags & MODE_APP_CURSOR) != 0;
    let bracketed_paste = (mode_flags & MODE_BRACKETED_PASTE) != 0;
    let revision = u64::from_le_bytes(bytes[16..24].try_into().ok()?);

    let count = (cols as usize) * (rows as usize);
    let expected = HEADER_SIZE + count * CELL_SIZE;
    if bytes.len() != expected {
        return None;
    }

    let mut cells = Vec::with_capacity(count);
    let mut off = HEADER_SIZE;
    for _ in 0..count {
        let cp = u32::from_le_bytes(bytes[off..off + 4].try_into().ok()?);
        let ch = char::from_u32(cp).unwrap_or('?');
        let fg_rgb = [bytes[off + 4], bytes[off + 5], bytes[off + 6]];
        let bg_rgb = [bytes[off + 7], bytes[off + 8], bytes[off + 9]];
        let flags = bytes[off + 10];
        cells.push(DecodedCell {
            ch,
            fg_rgb,
            bg_rgb,
            flags,
        });
        off += CELL_SIZE;
    }

    Some(DecodedSnapshot {
        cols,
        rows,
        cursor_col,
        cursor_row,
        cursor_visible,
        alt_screen,
        app_cursor_keys,
        bracketed_paste,
        revision,
        cells,
    })
}
