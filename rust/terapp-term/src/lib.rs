pub mod grid;
pub mod parser;
pub mod snapshot;

use parser::TerminalState;
use vte::Parser;

pub const DEFAULT_SCROLLBACK: usize = 2000;

pub struct TerminalEmulator {
    parser: Parser,
    pub(crate) state: TerminalState,
    pub(crate) revision: u64,
}

impl TerminalEmulator {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            parser: Parser::new(),
            state: TerminalState::new(cols, rows, DEFAULT_SCROLLBACK),
            revision: 1,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.state.dirty = false;
        self.parser.advance(&mut self.state, bytes);
        if self.state.dirty {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn feed_str(&mut self, text: &str) {
        self.feed(text.as_bytes());
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cur = self.state.active();
        if cur.cols == cols.max(1) && cur.rows == rows.max(1) {
            return;
        }
        self.state.resize(cols, rows);
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn size(&self) -> (usize, usize) {
        let g = self.state.active();
        (g.cols, g.rows)
    }

    pub fn scroll_viewport(&mut self, delta: isize) {
        let g = self.state.active_mut();
        let max_offset = g.scrollback.len();
        let next = if delta >= 0 {
            g.scroll_offset.saturating_add(delta as usize).min(max_offset)
        } else {
            g.scroll_offset.saturating_sub(delta.unsigned_abs())
        };
        if next != g.scroll_offset {
            g.scroll_offset = next;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn reset_scroll(&mut self) {
        let g = self.state.active_mut();
        if g.scroll_offset != 0 {
            g.scroll_offset = 0;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn snapshot_bytes(&self) -> Vec<u8> {
        snapshot::encode_snapshot(self)
    }

    pub fn title(&self) -> &str {
        &self.state.title
    }

    pub fn cursor(&self) -> (usize, usize, bool) {
        let g = self.state.active();
        (g.cursor.col, g.cursor.row, g.cursor.visible)
    }

    pub fn visible_text(&self) -> String {
        let g = self.state.active();
        let mut lines = Vec::with_capacity(g.rows);
        for r in 0..g.rows {
            if let Some(row) = g.viewport_row(r) {
                let s: String = row.cells.iter().map(|c| c.ch).collect();
                lines.push(s.trim_end().to_owned());
            }
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::flags;
    use crate::snapshot::decode_snapshot;

    #[test]
    fn basic_text_and_crlf() {
        let mut t = TerminalEmulator::new(20, 4);
        t.feed_str("hello\r\nworld");
        let text = t.visible_text();
        assert!(text.starts_with("hello\nworld"), "got: {text:?}");
        assert_eq!(t.cursor(), (5, 1, true));
    }

    #[test]
    fn sgr_truecolor_and_256_color() {
        let mut t = TerminalEmulator::new(10, 2);
        t.feed_str("\x1b[1;38;2;10;20;30;48;5;196mA\x1b[0mB");
        let snap = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert_eq!(snap.cells[0].ch, 'A');
        assert_eq!(snap.cells[0].fg_rgb, [10, 20, 30]);
        assert_eq!(snap.cells[0].bg_rgb, [255, 0, 0]);
        assert_ne!(snap.cells[0].flags & flags::BOLD, 0);

        assert_eq!(snap.cells[1].ch, 'B');
        assert_eq!(snap.cells[1].flags, 0);
    }

    #[test]
    fn cursor_positioning_and_erase() {
        let mut t = TerminalEmulator::new(10, 3);
        t.feed_str("0123456789\r\nabcdefghij");
        t.feed_str("\x1b[2;4H\x1b[K");
        assert!(t.visible_text().contains("abc"));
        assert!(!t.visible_text().contains("def"));
        t.feed_str("\x1b[2J\x1b[Hok");
        assert_eq!(t.visible_text().trim(), "ok");
    }

    #[test]
    fn alt_screen_preserves_main_buffer() {
        let mut t = TerminalEmulator::new(20, 3);
        t.feed_str("main-line");
        t.feed_str("\x1b[?1049h\x1b[Halt-view");
        assert!(t.visible_text().starts_with("alt-view"));
        let snap_alt = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert!(snap_alt.alt_screen);

        t.feed_str("\x1b[?1049l");
        assert!(t.visible_text().starts_with("main-line"));
        let snap_main = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert!(!snap_main.alt_screen);
    }

    #[test]
    fn scrollback_and_viewport_scroll() {
        let mut t = TerminalEmulator::new(10, 2);
        for i in 1..=5 {
            t.feed_str(&format!("L{i}\r\n"));
        }
        assert!(t.visible_text().contains("L5"));
        t.scroll_viewport(2);
        assert!(t.visible_text().contains("L3"));
        t.reset_scroll();
        assert!(t.visible_text().contains("L5"));
    }

    #[test]
    fn osc_title_and_utf8() {
        let mut t = TerminalEmulator::new(20, 2);
        t.feed_str("\x1b]0;armbian@terapp\x07✓ siap");
        assert_eq!(t.title(), "armbian@terapp");
        assert!(t.visible_text().starts_with("✓ siap"));
    }

    #[test]
    fn snapshot_binary_roundtrip_and_inverse() {
        let mut t = TerminalEmulator::new(4, 2);
        t.feed_str("\x1b[7;31;44mX");
        let bytes = t.snapshot_bytes();
        assert_eq!(bytes.len(), 24 + 4 * 2 * 12);
        let decoded = decode_snapshot(&bytes).unwrap();
        assert_eq!(decoded.cols, 4);
        assert_eq!(decoded.rows, 2);
        assert_eq!(decoded.cells[0].ch, 'X');
        // Inverse swaps fg (red) and bg (blue)
        assert_eq!(decoded.cells[0].fg_rgb, [0x38, 0xBD, 0xF8]);
        assert_eq!(decoded.cells[0].bg_rgb, [0xF8, 0x71, 0x71]);
    }

    #[test]
    fn dec_private_modes_decckm_and_bracketed_paste() {
        let mut t = TerminalEmulator::new(10, 2);
        let s0 = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert!(!s0.app_cursor_keys);
        assert!(!s0.bracketed_paste);

        t.feed_str("\x1b[?1h\x1b[?2004h");
        let s1 = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert!(s1.app_cursor_keys);
        assert!(s1.bracketed_paste);

        t.feed_str("\x1b[?1l");
        let s2 = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert!(!s2.app_cursor_keys);
        assert!(s2.bracketed_paste);

        t.feed_str("\x1b[?2004l");
        let s3 = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert!(!s3.app_cursor_keys);
        assert!(!s3.bracketed_paste);

        t.feed_str("\x1b[?1h\x1b[?2004h\x1bc");
        let s4 = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert!(!s4.app_cursor_keys);
        assert!(!s4.bracketed_paste);
    }
}
