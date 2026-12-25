use crate::grid::{flags, Cell, Color, Grid};
use std::collections::VecDeque;
use vte::{Params, Perform};

pub const MAX_CLIPBOARD_BYTES: usize = 256 * 1024;
pub const MAX_CLIPBOARD_QUEUE: usize = 16;
pub const MAX_REPLY_QUEUE: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardEvent {
    Write { selection: String, text: String },
    ReadRequest { selection: String },
}

pub struct TerminalState {
    pub main_grid: Grid,
    pub alt_grid: Grid,
    pub alt_active: bool,
    pub app_cursor_keys: bool,
    pub bracketed_paste: bool,
    pub auto_wrap: bool,
    pub origin_mode: bool,
    pub sync_output: bool,
    pub last_printed_char: Option<char>,
    pub wrap_pending: bool,
    pub title: String,
    pub bell_count: u64,
    pub clipboard_events: VecDeque<ClipboardEvent>,
    pub replies: VecDeque<Vec<u8>>,
    pub dirty: bool,
}

impl TerminalState {
    pub fn new(cols: usize, rows: usize, max_scrollback: usize) -> Self {
        Self {
            main_grid: Grid::new(cols, rows, max_scrollback),
            alt_grid: Grid::new(cols, rows, 0),
            alt_active: false,
            app_cursor_keys: false,
            bracketed_paste: false,
            auto_wrap: true,
            origin_mode: false,
            sync_output: false,
            last_printed_char: None,
            wrap_pending: false,
            title: String::from("Cinux"),
            bell_count: 0,
            clipboard_events: VecDeque::new(),
            replies: VecDeque::new(),
            dirty: true,
        }
    }

    pub fn push_reply(&mut self, bytes: Vec<u8>) {
        if self.replies.len() >= MAX_REPLY_QUEUE {
            self.replies.pop_front();
        }
        self.replies.push_back(bytes);
    }

    pub fn push_clipboard_event(&mut self, ev: ClipboardEvent) {
        if self.clipboard_events.len() >= MAX_CLIPBOARD_QUEUE {
            self.clipboard_events.pop_front();
        }
        self.clipboard_events.push_back(ev);
    }

    pub fn active(&self) -> &Grid {
        if self.alt_active {
            &self.alt_grid
        } else {
            &self.main_grid
        }
    }

    pub fn active_mut(&mut self) -> &mut Grid {
        if self.alt_active {
            &mut self.alt_grid
        } else {
            &mut self.main_grid
        }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.main_grid.resize(cols, rows, true);
        self.alt_grid.resize(cols, rows, false);
        self.wrap_pending = false;
        self.dirty = true;
    }

    fn set_alt_screen(&mut self, enable: bool) {
        if enable == self.alt_active {
            return;
        }
        if enable {
            self.main_grid.save_cursor();
            let cols = self.main_grid.cols;
            let rows = self.main_grid.rows;
            self.alt_grid = Grid::new(cols, rows, 0);
            self.alt_active = true;
        } else {
            self.alt_active = false;
            self.main_grid.restore_cursor();
        }
        self.wrap_pending = false;
        self.dirty = true;
    }

    fn apply_sgr(&mut self, params: &Params) {
        let grid = self.active_mut();
        if params.is_empty() {
            grid.pen_fg = Color::Default;
            grid.pen_bg = Color::Default;
            grid.pen_flags = 0;
            return;
        }

        let flat: Vec<Vec<u16>> = params.iter().map(|p| p.to_vec()).collect();
        let mut i = 0;
        while i < flat.len() {
            let code = flat[i].first().copied().unwrap_or(0);
            match code {
                0 => {
                    grid.pen_fg = Color::Default;
                    grid.pen_bg = Color::Default;
                    grid.pen_flags = 0;
                }
                1 => grid.pen_flags |= flags::BOLD,
                2 => grid.pen_flags |= flags::DIM,
                3 => grid.pen_flags |= flags::ITALIC,
                4 => grid.pen_flags |= flags::UNDERLINE,
                7 => grid.pen_flags |= flags::INVERSE,
                8 => grid.pen_flags |= flags::HIDDEN,
                9 | 29 => {}
                22 => grid.pen_flags &= !(flags::BOLD | flags::DIM),
                23 => grid.pen_flags &= !flags::ITALIC,
                24 => grid.pen_flags &= !flags::UNDERLINE,
                27 => grid.pen_flags &= !flags::INVERSE,
                28 => grid.pen_flags &= !flags::HIDDEN,
                30..=37 => grid.pen_fg = Color::Indexed((code - 30) as u8),
                39 => grid.pen_fg = Color::Default,
                40..=47 => grid.pen_bg = Color::Indexed((code - 40) as u8),
                49 => grid.pen_bg = Color::Default,
                58 => {
                    // Consume underline color arguments so they never corrupt fg/bg/dim/inverse.
                    if flat[i].len() >= 3 {
                        // Colon form (e.g. 58:5:196 or 58:2::r:g:b) is self-contained in flat[i].
                    } else if i + 2 < flat.len() && flat[i + 1].first().copied() == Some(5) {
                        i += 2;
                    } else if i + 4 < flat.len() && flat[i + 1].first().copied() == Some(2) {
                        i += 4;
                    }
                }
                59 => {}
                90..=97 => grid.pen_fg = Color::Indexed((code - 90 + 8) as u8),
                100..=107 => grid.pen_bg = Color::Indexed((code - 100 + 8) as u8),
                38 | 48 => {
                    let is_fg = code == 38;
                    let color = if flat[i].len() >= 3 && flat[i][1] == 5 {
                        Some(Color::Indexed(flat[i][2].min(255) as u8))
                    } else if flat[i].len() >= 6 && flat[i][1] == 2 {
                        Some(Color::Rgb(
                            flat[i][3].min(255) as u8,
                            flat[i][4].min(255) as u8,
                            flat[i][5].min(255) as u8,
                        ))
                    } else if flat[i].len() >= 5 && flat[i][1] == 2 {
                        Some(Color::Rgb(
                            flat[i][2].min(255) as u8,
                            flat[i][3].min(255) as u8,
                            flat[i][4].min(255) as u8,
                        ))
                    } else if i + 2 < flat.len() && flat[i + 1].first().copied() == Some(5) {
                        let idx = flat[i + 2].first().copied().unwrap_or(0).min(255) as u8;
                        i += 2;
                        Some(Color::Indexed(idx))
                    } else if i + 4 < flat.len() && flat[i + 1].first().copied() == Some(2) {
                        let r = flat[i + 2].first().copied().unwrap_or(0).min(255) as u8;
                        let g = flat[i + 3].first().copied().unwrap_or(0).min(255) as u8;
                        let b = flat[i + 4].first().copied().unwrap_or(0).min(255) as u8;
                        i += 4;
                        Some(Color::Rgb(r, g, b))
                    } else {
                        None
                    };
                    if let Some(c) = color {
                        if is_fg {
                            grid.pen_fg = c;
                        } else {
                            grid.pen_bg = c;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

fn param_or(params: &Params, idx: usize, default: usize) -> usize {
    params
        .iter()
        .nth(idx)
        .and_then(|s| s.first().copied())
        .map(|v| if v == 0 { default } else { v as usize })
        .unwrap_or(default)
}

fn param_raw(params: &Params, idx: usize, default: usize) -> usize {
    params
        .iter()
        .nth(idx)
        .and_then(|s| s.first().copied())
        .map(|v| v as usize)
        .unwrap_or(default)
}

fn clear_wide_conflict(cells: &mut [Cell], col: usize, blank: Cell) {
    if let Some(cell) = cells.get(col) {
        if (cell.flags & flags::WIDE_CHAR) != 0 && col + 1 < cells.len() {
            cells[col + 1] = blank;
        } else if (cell.flags & flags::WIDE_SPACER) != 0 && col > 0 {
            cells[col - 1] = blank;
        }
    }
}

impl Perform for TerminalState {
    fn print(&mut self, c: char) {
        let width = crate::unicode_width::char_width(c);
        if width == 0 {
            return;
        }
        self.last_printed_char = Some(c);
        let push_sb = !self.alt_active;
        let auto_wrap = self.auto_wrap;
        let wrap_now = self.wrap_pending;
        let grid = self.active_mut();
        grid.scroll_offset = 0;
        let cols = grid.cols;
        if cols == 0 {
            return;
        }

        if wrap_now {
            if auto_wrap {
                if let Some(row) = grid.lines.get_mut(grid.cursor.row) {
                    row.wrapped = true;
                }
                grid.cursor.col = 0;
                grid.linefeed(push_sb);
            } else {
                grid.cursor.col = cols - 1;
            }
        }

        if width == 2 && cols >= 2 {
            if grid.cursor.col + 1 >= cols {
                if auto_wrap {
                    let blank = grid.erase_cell();
                    let r = grid.cursor.row;
                    let c_idx = grid.cursor.col;
                    if let Some(row) = grid.lines.get_mut(r) {
                        clear_wide_conflict(&mut row.cells, c_idx, blank);
                        if let Some(slot) = row.cells.get_mut(c_idx) {
                            *slot = blank;
                        }
                        row.wrapped = true;
                    }
                    grid.cursor.col = 0;
                    grid.linefeed(push_sb);
                } else {
                    grid.cursor.col = cols - 2;
                }
            }
            let blank = grid.erase_cell();
            let col = grid.cursor.col;
            let row_idx = grid.cursor.row;
            let primary = Cell {
                ch: c,
                fg: grid.pen_fg,
                bg: grid.pen_bg,
                flags: grid.pen_flags | flags::WIDE_CHAR,
            };
            let spacer = Cell {
                ch: '\0',
                fg: grid.pen_fg,
                bg: grid.pen_bg,
                flags: flags::WIDE_SPACER,
            };
            if let Some(row) = grid.lines.get_mut(row_idx) {
                clear_wide_conflict(&mut row.cells, col, blank);
                clear_wide_conflict(&mut row.cells, col + 1, blank);
                if col + 1 < row.cells.len() {
                    row.cells[col] = primary;
                    row.cells[col + 1] = spacer;
                }
            }
            let next_wrap = if col + 2 >= cols {
                true
            } else {
                grid.cursor.col = col + 2;
                false
            };
            self.wrap_pending = next_wrap;
            self.dirty = true;
            return;
        }

        let blank = grid.erase_cell();
        let col = grid.cursor.col;
        let cell = Cell {
            ch: c,
            fg: grid.pen_fg,
            bg: grid.pen_bg,
            flags: grid.pen_flags,
        };
        if let Some(row) = grid.lines.get_mut(grid.cursor.row) {
            clear_wide_conflict(&mut row.cells, col, blank);
            if let Some(slot) = row.cells.get_mut(col) {
                *slot = cell;
            }
        }
        let next_wrap = if grid.cursor.col + 1 >= cols {
            true
        } else {
            grid.cursor.col += 1;
            false
        };
        self.wrap_pending = next_wrap;
        self.dirty = true;
    }

    fn execute(&mut self, byte: u8) {
        let push_sb = !self.alt_active;
        match byte {
            b'\r' => {
                self.active_mut().cursor.col = 0;
                self.wrap_pending = false;
                self.dirty = true;
            }
            b'\n' | 0x0B | 0x0C => {
                self.active_mut().linefeed(push_sb);
                self.wrap_pending = false;
                self.dirty = true;
            }
            0x08 => {
                let grid = self.active_mut();
                grid.cursor.col = grid.cursor.col.saturating_sub(1);
                self.wrap_pending = false;
                self.dirty = true;
            }
            b'\t' => {
                let grid = self.active_mut();
                let next_tab = ((grid.cursor.col / 8) + 1) * 8;
                grid.cursor.col = next_tab.min(grid.cols.saturating_sub(1));
                self.wrap_pending = false;
                self.dirty = true;
            }
            0x07 => {
                self.bell_count = self.bell_count.wrapping_add(1);
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, _intermediates: &[u8], _ignore: bool, byte: u8) {
        let push_sb = !self.alt_active;
        match byte {
            b'7' => self.active_mut().save_cursor(),
            b'8' => {
                self.active_mut().restore_cursor();
                self.wrap_pending = false;
                self.dirty = true;
            }
            b'D' => {
                self.active_mut().linefeed(push_sb);
                self.wrap_pending = false;
                self.dirty = true;
            }
            b'E' => {
                let g = self.active_mut();
                g.cursor.col = 0;
                g.linefeed(push_sb);
                self.wrap_pending = false;
                self.dirty = true;
            }
            b'M' => {
                self.active_mut().reverse_index();
                self.wrap_pending = false;
                self.dirty = true;
            }
            b'c' => {
                let cols = self.main_grid.cols;
                let rows = self.main_grid.rows;
                let max_sb = self.main_grid.max_scrollback;
                *self = TerminalState::new(cols, rows, max_sb);
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], _ignore: bool, action: char) {
        let is_private = intermediates.contains(&b'?');
        let is_secondary = intermediates.contains(&b'>');
        let is_dollar = intermediates.contains(&b'$');
        let push_sb = !self.alt_active;

        if is_secondary {
            if action == 'c' {
                self.push_reply(b"\x1b[>0;10;1c".to_vec());
            }
            return;
        }

        if is_private && is_dollar && action == 'p' {
            let code = param_raw(params, 0, 0);
            let status = match code {
                1 => if self.app_cursor_keys { 1 } else { 2 },
                6 => if self.origin_mode { 1 } else { 2 },
                7 => if self.auto_wrap { 1 } else { 2 },
                25 => if self.active().cursor.visible { 1 } else { 2 },
                1049 | 1047 | 47 => if self.alt_active { 1 } else { 2 },
                2004 => if self.bracketed_paste { 1 } else { 2 },
                2026 => if self.sync_output { 1 } else { 2 },
                _ => 0,
            };
            self.push_reply(format!("\x1b[?{code};{status}$y").into_bytes());
            return;
        }

        if is_private {
            for p in params.iter() {
                let code = p.first().copied().unwrap_or(0);
                match (code, action) {
                    (1, 'h') => {
                        self.app_cursor_keys = true;
                        self.dirty = true;
                    }
                    (1, 'l') => {
                        self.app_cursor_keys = false;
                        self.dirty = true;
                    }
                    (6, 'h') => {
                        self.origin_mode = true;
                        let g = self.active_mut();
                        g.cursor.row = g.scroll_top;
                        g.cursor.col = 0;
                        self.wrap_pending = false;
                        self.dirty = true;
                    }
                    (6, 'l') => {
                        self.origin_mode = false;
                        let g = self.active_mut();
                        g.cursor.row = 0;
                        g.cursor.col = 0;
                        self.wrap_pending = false;
                        self.dirty = true;
                    }
                    (7, 'h') => {
                        self.auto_wrap = true;
                        self.dirty = true;
                    }
                    (7, 'l') => {
                        self.auto_wrap = false;
                        self.wrap_pending = false;
                        self.dirty = true;
                    }
                    (2004, 'h') => {
                        self.bracketed_paste = true;
                        self.dirty = true;
                    }
                    (2004, 'l') => {
                        self.bracketed_paste = false;
                        self.dirty = true;
                    }
                    (2026, 'h') => {
                        self.sync_output = true;
                    }
                    (2026, 'l') => {
                        self.sync_output = false;
                        self.dirty = true;
                    }
                    (25, 'h') => {
                        self.active_mut().cursor.visible = true;
                        self.dirty = true;
                    }
                    (25, 'l') => {
                        self.active_mut().cursor.visible = false;
                        self.dirty = true;
                    }
                    (1048, 'h') => self.active_mut().save_cursor(),
                    (1048, 'l') => {
                        self.active_mut().restore_cursor();
                        self.wrap_pending = false;
                        self.dirty = true;
                    }
                    (1049 | 47 | 1047, 'h') => self.set_alt_screen(true),
                    (1049 | 47 | 1047, 'l') => self.set_alt_screen(false),
                    _ => {}
                }
            }
            return;
        }

        match action {
            'A' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                g.cursor.row = g.cursor.row.saturating_sub(n);
                self.wrap_pending = false;
            }
            'B' | 'e' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                g.cursor.row = (g.cursor.row + n).min(g.rows.saturating_sub(1));
                self.wrap_pending = false;
            }
            'C' | 'a' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                g.cursor.col = (g.cursor.col + n).min(g.cols.saturating_sub(1));
                self.wrap_pending = false;
            }
            'D' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                g.cursor.col = g.cursor.col.saturating_sub(n);
                self.wrap_pending = false;
            }
            'E' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                g.cursor.row = (g.cursor.row + n).min(g.rows.saturating_sub(1));
                g.cursor.col = 0;
                self.wrap_pending = false;
            }
            'F' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                g.cursor.row = g.cursor.row.saturating_sub(n);
                g.cursor.col = 0;
                self.wrap_pending = false;
            }
            'G' | '`' => {
                let col = param_or(params, 0, 1).saturating_sub(1);
                let g = self.active_mut();
                g.cursor.col = col.min(g.cols.saturating_sub(1));
                self.wrap_pending = false;
            }
            'I' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                let mut col = g.cursor.col;
                for _ in 0..n {
                    col = ((col / 8) + 1) * 8;
                }
                g.cursor.col = col.min(g.cols.saturating_sub(1));
                self.wrap_pending = false;
            }
            'Z' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                let mut col = g.cursor.col;
                for _ in 0..n {
                    if col == 0 {
                        break;
                    }
                    col = ((col - 1) / 8) * 8;
                }
                g.cursor.col = col;
                self.wrap_pending = false;
            }
            'd' => {
                let row = param_or(params, 0, 1).saturating_sub(1);
                let origin = self.origin_mode;
                let g = self.active_mut();
                g.cursor.row = if origin {
                    (g.scroll_top + row).min(g.scroll_bottom)
                } else {
                    row.min(g.rows.saturating_sub(1))
                };
                self.wrap_pending = false;
            }
            'H' | 'f' => {
                let row = param_or(params, 0, 1).saturating_sub(1);
                let col = param_or(params, 1, 1).saturating_sub(1);
                let origin = self.origin_mode;
                let g = self.active_mut();
                g.cursor.row = if origin {
                    (g.scroll_top + row).min(g.scroll_bottom)
                } else {
                    row.min(g.rows.saturating_sub(1))
                };
                g.cursor.col = col.min(g.cols.saturating_sub(1));
                self.wrap_pending = false;
            }
            'J' => {
                let mode = param_raw(params, 0, 0);
                let g = self.active_mut();
                let blank = g.erase_cell();
                match mode {
                    0 => {
                        let r = g.cursor.row;
                        let c = g.cursor.col;
                        if let Some(row) = g.lines.get_mut(r) {
                            for cell in row.cells.iter_mut().skip(c) {
                                *cell = blank;
                            }
                            row.wrapped = false;
                        }
                        for row in g.lines.iter_mut().skip(r + 1) {
                            row.cells.fill(blank);
                            row.wrapped = false;
                        }
                    }
                    1 => {
                        let r = g.cursor.row;
                        let c = g.cursor.col;
                        for row in g.lines.iter_mut().take(r) {
                            row.cells.fill(blank);
                            row.wrapped = false;
                        }
                        if let Some(row) = g.lines.get_mut(r) {
                            let end = (c + 1).min(row.cells.len());
                            for cell in row.cells.iter_mut().take(end) {
                                *cell = blank;
                            }
                        }
                    }
                    2 => {
                        for row in &mut g.lines {
                            row.cells.fill(blank);
                            row.wrapped = false;
                        }
                    }
                    3 => {
                        for row in &mut g.lines {
                            row.cells.fill(blank);
                            row.wrapped = false;
                        }
                        g.scrollback.clear();
                        g.scroll_offset = 0;
                    }
                    _ => {}
                }
                self.wrap_pending = false;
            }
            'K' => {
                let mode = param_raw(params, 0, 0);
                let g = self.active_mut();
                let blank = g.erase_cell();
                let r = g.cursor.row;
                let c = g.cursor.col;
                if let Some(row) = g.lines.get_mut(r) {
                    match mode {
                        0 => {
                            for cell in row.cells.iter_mut().skip(c) {
                                *cell = blank;
                            }
                            row.wrapped = false;
                        }
                        1 => {
                            let end = (c + 1).min(row.cells.len());
                            for cell in row.cells.iter_mut().take(end) {
                                *cell = blank;
                            }
                        }
                        2 => {
                            row.cells.fill(blank);
                            row.wrapped = false;
                        }
                        _ => {}
                    }
                }
                self.wrap_pending = false;
            }
            'L' => {
                let n = param_or(params, 0, 1);
                self.active_mut().insert_lines(n);
                self.wrap_pending = false;
            }
            'M' => {
                let n = param_or(params, 0, 1);
                self.active_mut().delete_lines(n);
                self.wrap_pending = false;
            }
            'P' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                let blank = g.erase_cell();
                let r = g.cursor.row;
                let c = g.cursor.col;
                if let Some(row) = g.lines.get_mut(r) {
                    let count = n.min(row.cells.len().saturating_sub(c));
                    row.cells.drain(c..c + count);
                    row.cells.resize(g.cols, blank);
                }
                self.wrap_pending = false;
            }
            '@' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                let blank = g.erase_cell();
                let r = g.cursor.row;
                let c = g.cursor.col;
                let cols = g.cols;
                if let Some(row) = g.lines.get_mut(r) {
                    for _ in 0..n.min(cols.saturating_sub(c)) {
                        row.cells.insert(c, blank);
                    }
                    row.cells.truncate(cols);
                }
                self.wrap_pending = false;
            }
            'S' => {
                let n = param_or(params, 0, 1);
                self.active_mut().scroll_up(n, push_sb);
                self.wrap_pending = false;
            }
            'T' => {
                let n = param_or(params, 0, 1);
                self.active_mut().scroll_down(n);
                self.wrap_pending = false;
            }
            'r' => {
                let rows = self.active().rows;
                let top = param_or(params, 0, 1).saturating_sub(1);
                let bottom = param_or(params, 1, rows).saturating_sub(1);
                let g = self.active_mut();
                if top < bottom && bottom < g.rows {
                    g.scroll_top = top;
                    g.scroll_bottom = bottom;
                } else {
                    g.reset_scroll_region();
                }
                g.cursor.row = 0;
                g.cursor.col = 0;
                self.wrap_pending = false;
            }
            'X' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                let blank = g.erase_cell();
                let r = g.cursor.row;
                let c = g.cursor.col;
                if let Some(row) = g.lines.get_mut(r) {
                    let end = (c + n).min(row.cells.len());
                    for i in c..end {
                        clear_wide_conflict(&mut row.cells, i, blank);
                        row.cells[i] = blank;
                    }
                }
                self.wrap_pending = false;
            }
            'b' => {
                if let Some(ch) = self.last_printed_char {
                    let max_rep = {
                        let g = self.active();
                        g.cols.saturating_mul(g.rows)
                    };
                    let count = param_or(params, 0, 1).min(max_rep);
                    for _ in 0..count {
                        self.print(ch);
                    }
                }
                return;
            }
            'n' => {
                let mode = param_raw(params, 0, 0);
                match mode {
                    5 => self.push_reply(b"\x1b[0n".to_vec()),
                    6 => {
                        let g = self.active();
                        let reply = format!("\x1b[{};{}R", g.cursor.row + 1, g.cursor.col + 1);
                        self.push_reply(reply.into_bytes());
                    }
                    _ => {}
                }
                return;
            }
            'c' => {
                if param_raw(params, 0, 0) == 0 {
                    self.push_reply(b"\x1b[?62;22c".to_vec());
                }
                return;
            }
            't' => {
                if param_raw(params, 0, 0) == 18 {
                    let g = self.active();
                    let reply = format!("\x1b[8;{};{}t", g.rows, g.cols);
                    self.push_reply(reply.into_bytes());
                }
                return;
            }
            'm' => self.apply_sgr(params),
            's' => self.active_mut().save_cursor(),
            'u' => {
                self.active_mut().restore_cursor();
                self.wrap_pending = false;
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        if params.len() >= 2 {
            let cmd = std::str::from_utf8(params[0]).unwrap_or("");
            if cmd == "0" || cmd == "2" {
                if let Ok(title) = std::str::from_utf8(params[1]) {
                    self.title = title.to_owned();
                }
            } else if cmd == "10" && params[1] == b"?" {
                self.push_reply(b"\x1b]10;rgb:d8d8/dede/e9e9\x07".to_vec());
            } else if cmd == "11" && params[1] == b"?" {
                self.push_reply(b"\x1b]11;rgb:0b0b/0e0e/1414\x07".to_vec());
            } else if cmd == "52" && params.len() >= 3 {
                let raw_sel = params[1];
                let mut selection: String = raw_sel
                    .iter()
                    .copied()
                    .filter(|b| b.is_ascii_alphanumeric())
                    .map(|b| b as char)
                    .collect();
                if selection.is_empty() {
                    selection.push('c');
                }
                let data = params[2];
                if data == b"?" {
                    self.push_clipboard_event(ClipboardEvent::ReadRequest { selection });
                } else if data.is_empty() {
                    self.push_clipboard_event(ClipboardEvent::Write {
                        selection,
                        text: String::new(),
                    });
                } else if let Some(bytes) = crate::base64::decode(data) {
                    let decoded = String::from_utf8_lossy(&bytes);
                    let truncated = crate::base64::truncate_utf8_bytes(&decoded, MAX_CLIPBOARD_BYTES);
                    self.push_clipboard_event(ClipboardEvent::Write {
                        selection,
                        text: truncated.to_owned(),
                    });
                }
            }
        }
    }

    fn hook(&mut self, _params: &Params, _intermediates: &[u8], _ignore: bool, _action: char) {}
    fn put(&mut self, _byte: u8) {}
    fn unhook(&mut self) {}
}
