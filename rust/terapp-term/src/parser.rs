use crate::grid::{flags, Cell, Color, Grid};
use vte::{Params, Perform};

pub struct TerminalState {
    pub main_grid: Grid,
    pub alt_grid: Grid,
    pub alt_active: bool,
    pub app_cursor_keys: bool,
    pub bracketed_paste: bool,
    pub wrap_pending: bool,
    pub title: String,
    pub bell_count: u64,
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
            wrap_pending: false,
            title: String::from("TerApp"),
            bell_count: 0,
            dirty: true,
        }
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
                22 => grid.pen_flags &= !(flags::BOLD | flags::DIM),
                23 => grid.pen_flags &= !flags::ITALIC,
                24 => grid.pen_flags &= !flags::UNDERLINE,
                27 => grid.pen_flags &= !flags::INVERSE,
                30..=37 => grid.pen_fg = Color::Indexed((code - 30) as u8),
                39 => grid.pen_fg = Color::Default,
                40..=47 => grid.pen_bg = Color::Indexed((code - 40) as u8),
                49 => grid.pen_bg = Color::Default,
                90..=97 => grid.pen_fg = Color::Indexed((code - 90 + 8) as u8),
                100..=107 => grid.pen_bg = Color::Indexed((code - 100 + 8) as u8),
                38 | 48 => {
                    let is_fg = code == 38;
                    let color = if flat[i].len() >= 3 && flat[i][1] == 5 {
                        Some(Color::Indexed(flat[i][2].min(255) as u8))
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

impl Perform for TerminalState {
    fn print(&mut self, c: char) {
        let push_sb = !self.alt_active;
        let wrap_now = self.wrap_pending;
        let grid = self.active_mut();
        grid.scroll_offset = 0;

        if wrap_now {
            if let Some(row) = grid.lines.get_mut(grid.cursor.row) {
                row.wrapped = true;
            }
            grid.cursor.col = 0;
            grid.linefeed(push_sb);
        }

        let cell = Cell {
            ch: c,
            fg: grid.pen_fg,
            bg: grid.pen_bg,
            flags: grid.pen_flags,
        };
        if let Some(row) = grid.lines.get_mut(grid.cursor.row) {
            if let Some(slot) = row.cells.get_mut(grid.cursor.col) {
                *slot = cell;
            }
        }
        let next_wrap = if grid.cursor.col + 1 >= grid.cols {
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
        match byte {
            b'7' => self.active_mut().save_cursor(),
            b'8' => {
                self.active_mut().restore_cursor();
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
        let push_sb = !self.alt_active;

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
                    (2004, 'h') => {
                        self.bracketed_paste = true;
                        self.dirty = true;
                    }
                    (2004, 'l') => {
                        self.bracketed_paste = false;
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
            'B' => {
                let n = param_or(params, 0, 1);
                let g = self.active_mut();
                g.cursor.row = (g.cursor.row + n).min(g.rows.saturating_sub(1));
                self.wrap_pending = false;
            }
            'C' => {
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
            'G' => {
                let col = param_or(params, 0, 1).saturating_sub(1);
                let g = self.active_mut();
                g.cursor.col = col.min(g.cols.saturating_sub(1));
                self.wrap_pending = false;
            }
            'd' => {
                let row = param_or(params, 0, 1).saturating_sub(1);
                let g = self.active_mut();
                g.cursor.row = row.min(g.rows.saturating_sub(1));
                self.wrap_pending = false;
            }
            'H' | 'f' => {
                let row = param_or(params, 0, 1).saturating_sub(1);
                let col = param_or(params, 1, 1).saturating_sub(1);
                let g = self.active_mut();
                g.cursor.row = row.min(g.rows.saturating_sub(1));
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
            }
        }
    }

    fn hook(&mut self, _params: &Params, _intermediates: &[u8], _ignore: bool, _action: char) {}
    fn put(&mut self, _byte: u8) {}
    fn unhook(&mut self) {}
}
