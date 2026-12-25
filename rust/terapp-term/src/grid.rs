use std::collections::VecDeque;

pub const DEFAULT_FG: [u8; 3] = [0xD8, 0xDE, 0xE9];
pub const DEFAULT_BG: [u8; 3] = [0x0B, 0x0E, 0x14];

pub const ANSI_16_PALETTE: [[u8; 3]; 16] = [
    [0x15, 0x19, 0x22], // Black
    [0xF8, 0x71, 0x71], // Red
    [0x34, 0xD3, 0x99], // Green
    [0xF5, 0x9E, 0x0B], // Yellow
    [0x38, 0xBD, 0xF8], // Blue
    [0xC0, 0x84, 0xFC], // Magenta
    [0x22, 0xD3, 0xEE], // Cyan
    [0xCB, 0xD5, 0xE1], // White
    [0x47, 0x55, 0x69], // Bright Black
    [0xFC, 0xA5, 0xA5], // Bright Red
    [0x6E, 0xE7, 0xB7], // Bright Green
    [0xFC, 0xD3, 0x4D], // Bright Yellow
    [0x7D, 0xD3, 0xFC], // Bright Blue
    [0xD8, 0xB4, 0xFE], // Bright Magenta
    [0x67, 0xE8, 0xF9], // Bright Cyan
    [0xF8, 0xFA, 0xFC], // Bright White
];

pub mod flags {
    pub const BOLD: u8 = 1 << 0;
    pub const ITALIC: u8 = 1 << 1;
    pub const UNDERLINE: u8 = 1 << 2;
    pub const INVERSE: u8 = 1 << 3;
    pub const DIM: u8 = 1 << 4;
    pub const WIDE_CHAR: u8 = 1 << 5;
    pub const WIDE_SPACER: u8 = 1 << 6;
    pub const HIDDEN: u8 = 1 << 7;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    pub fn to_rgb(self, is_fg: bool) -> [u8; 3] {
        match self {
            Color::Default => {
                if is_fg {
                    DEFAULT_FG
                } else {
                    DEFAULT_BG
                }
            }
            Color::Rgb(r, g, b) => [r, g, b],
            Color::Indexed(idx) => xterm_256_to_rgb(idx),
        }
    }
}

pub fn xterm_256_to_rgb(idx: u8) -> [u8; 3] {
    if idx < 16 {
        return ANSI_16_PALETTE[idx as usize];
    }
    if idx >= 232 {
        let gray = 8 + (idx - 232) * 10;
        return [gray, gray, gray];
    }
    let c = idx - 16;
    let r = c / 36;
    let g = (c % 36) / 6;
    let b = c % 6;
    let scale = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
    [scale(r), scale(g), scale(b)]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: Color,
    pub bg: Color,
    pub flags: u8,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: Color::Default,
            bg: Color::Default,
            flags: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub wrapped: bool,
}

impl Row {
    pub fn blank(cols: usize, template: Cell) -> Self {
        Self {
            cells: vec![template; cols],
            wrapped: false,
        }
    }

    pub fn resize(&mut self, cols: usize) {
        if self.cells.len() != cols {
            self.cells.resize(cols, Cell::default());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub col: usize,
    pub row: usize,
    pub visible: bool,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            col: 0,
            row: 0,
            visible: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    pub lines: Vec<Row>,
    pub scrollback: VecDeque<Row>,
    pub max_scrollback: usize,
    pub scroll_offset: usize,
    pub cursor: Cursor,
    pub saved_cursor: Cursor,
    pub scroll_top: usize,
    pub scroll_bottom: usize,
    pub pen_fg: Color,
    pub pen_bg: Color,
    pub pen_flags: u8,
    pub saved_pen: (Color, Color, u8),
}

impl Grid {
    pub fn new(cols: usize, rows: usize, max_scrollback: usize) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let lines = (0..rows).map(|_| Row::blank(cols, Cell::default())).collect();
        Self {
            cols,
            rows,
            lines,
            scrollback: VecDeque::new(),
            max_scrollback,
            scroll_offset: 0,
            cursor: Cursor::default(),
            saved_cursor: Cursor::default(),
            scroll_top: 0,
            scroll_bottom: rows - 1,
            pen_fg: Color::Default,
            pen_bg: Color::Default,
            pen_flags: 0,
            saved_pen: (Color::Default, Color::Default, 0),
        }
    }

    pub fn blank_cell(&self) -> Cell {
        Cell {
            ch: ' ',
            fg: self.pen_fg,
            bg: self.pen_bg,
            flags: 0,
        }
    }

    pub fn erase_cell(&self) -> Cell {
        Cell {
            ch: ' ',
            fg: Color::Default,
            bg: self.pen_bg,
            flags: 0,
        }
    }

    pub fn save_cursor(&mut self) {
        self.saved_cursor = self.cursor;
        self.saved_pen = (self.pen_fg, self.pen_bg, self.pen_flags);
    }

    pub fn restore_cursor(&mut self) {
        self.cursor = self.saved_cursor;
        self.cursor.col = self.cursor.col.min(self.cols.saturating_sub(1));
        self.cursor.row = self.cursor.row.min(self.rows.saturating_sub(1));
        self.pen_fg = self.saved_pen.0;
        self.pen_bg = self.saved_pen.1;
        self.pen_flags = self.saved_pen.2;
    }

    pub fn reset_scroll_region(&mut self) {
        self.scroll_top = 0;
        self.scroll_bottom = self.rows.saturating_sub(1);
    }

    pub fn scroll_up(&mut self, count: usize, push_scrollback: bool) {
        if count == 0 || self.rows == 0 {
            return;
        }
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        let region_len = bottom - top + 1;
        let steps = count.min(region_len);
        let template = self.erase_cell();
        for _ in 0..steps {
            let removed = self.lines.remove(top);
            if push_scrollback && top == 0 && self.max_scrollback > 0 {
                if self.scrollback.len() >= self.max_scrollback {
                    self.scrollback.pop_front();
                }
                self.scrollback.push_back(removed);
                if self.scroll_offset > 0 {
                    self.scroll_offset = (self.scroll_offset + 1).min(self.scrollback.len());
                }
            }
            self.lines.insert(bottom, Row::blank(self.cols, template));
        }
    }

    pub fn scroll_down(&mut self, count: usize) {
        if count == 0 || self.rows == 0 {
            return;
        }
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        let region_len = bottom - top + 1;
        let steps = count.min(region_len);
        let template = self.erase_cell();
        for _ in 0..steps {
            self.lines.remove(bottom);
            self.lines.insert(top, Row::blank(self.cols, template));
        }
    }

    pub fn insert_lines(&mut self, count: usize) {
        let row = self.cursor.row;
        let bottom = self.scroll_bottom.min(self.rows.saturating_sub(1));
        if row < self.scroll_top || row > bottom {
            return;
        }
        let steps = count.min(bottom - row + 1);
        let template = self.erase_cell();
        for _ in 0..steps {
            self.lines.remove(bottom);
            self.lines.insert(row, Row::blank(self.cols, template));
        }
    }

    pub fn delete_lines(&mut self, count: usize) {
        let row = self.cursor.row;
        let bottom = self.scroll_bottom.min(self.rows.saturating_sub(1));
        if row < self.scroll_top || row > bottom {
            return;
        }
        let steps = count.min(bottom - row + 1);
        let template = self.erase_cell();
        for _ in 0..steps {
            self.lines.remove(row);
            self.lines.insert(bottom, Row::blank(self.cols, template));
        }
    }

    pub fn linefeed(&mut self, push_scrollback: bool) {
        if self.cursor.row == self.scroll_bottom {
            self.scroll_up(1, push_scrollback);
        } else if self.cursor.row + 1 < self.rows {
            self.cursor.row += 1;
        }
    }

    pub fn reverse_index(&mut self) {
        if self.cursor.row == self.scroll_top {
            self.scroll_down(1);
        } else if self.cursor.row > 0 {
            self.cursor.row -= 1;
        }
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize, push_scrollback: bool) {
        let new_cols = new_cols.max(1);
        let new_rows = new_rows.max(1);
        for row in &mut self.lines {
            row.resize(new_cols);
        }
        for row in &mut self.scrollback {
            row.resize(new_cols);
        }
        if new_rows > self.rows {
            let need = new_rows - self.rows;
            if push_scrollback {
                let pull = need.min(self.scrollback.len());
                for _ in 0..pull {
                    if let Some(mut line) = self.scrollback.pop_back() {
                        line.resize(new_cols);
                        self.lines.insert(0, line);
                        self.cursor.row += 1;
                    }
                }
            }
            while self.lines.len() < new_rows {
                self.lines.push(Row::blank(new_cols, Cell::default()));
            }
        } else if new_rows < self.rows {
            let drop_count = self.rows - new_rows;
            for _ in 0..drop_count {
                if self.cursor.row + 1 < self.lines.len() {
                    self.lines.pop();
                } else {
                    let removed = self.lines.remove(0);
                    if push_scrollback && self.max_scrollback > 0 {
                        if self.scrollback.len() >= self.max_scrollback {
                            self.scrollback.pop_front();
                        }
                        self.scrollback.push_back(removed);
                    }
                    self.cursor.row = self.cursor.row.saturating_sub(1);
                }
            }
        }
        self.cols = new_cols;
        self.rows = new_rows;
        self.cursor.col = self.cursor.col.min(self.cols - 1);
        self.cursor.row = self.cursor.row.min(self.rows - 1);
        self.saved_cursor.col = self.saved_cursor.col.min(self.cols - 1);
        self.saved_cursor.row = self.saved_cursor.row.min(self.rows - 1);
        self.reset_scroll_region();
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
    }

    pub fn viewport_row(&self, screen_row: usize) -> Option<&Row> {
        if self.scroll_offset == 0 {
            return self.lines.get(screen_row);
        }
        let sb_len = self.scrollback.len();
        let total = sb_len + self.rows;
        let top_idx = total.saturating_sub(self.rows + self.scroll_offset);
        let idx = top_idx + screen_row;
        if idx < sb_len {
            self.scrollback.get(idx)
        } else {
            self.lines.get(idx - sb_len)
        }
    }
}
