pub mod base64;
pub mod grid;
pub mod parser;
pub mod snapshot;
pub mod unicode_width;

pub use parser::{ClipboardEvent, MAX_CLIPBOARD_BYTES};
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

    pub fn resize(&mut self, cols: usize, rows: usize) -> bool {
        let cur = self.state.active();
        if cur.cols == cols.max(1) && cur.rows == rows.max(1) {
            return false;
        }
        self.state.resize(cols, rows);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    pub fn size(&self) -> (usize, usize) {
        let g = self.state.active();
        (g.cols, g.rows)
    }

    pub fn scroll_viewport(&mut self, delta: isize) -> bool {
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
            return true;
        }
        false
    }

    pub fn reset_scroll(&mut self) -> bool {
        let g = self.state.active_mut();
        if g.scroll_offset != 0 {
            g.scroll_offset = 0;
            self.revision = self.revision.wrapping_add(1);
            return true;
        }
        false
    }

    pub fn has_clipboard_event(&self) -> bool {
        !self.state.clipboard_events.is_empty()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn force_revision(&mut self, min_revision: u64) -> u64 {
        self.revision = self.revision.max(min_revision).wrapping_add(1);
        if self.revision == 0 {
            self.revision = 1;
        }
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

    pub fn take_clipboard_event(&mut self) -> Option<ClipboardEvent> {
        self.state.clipboard_events.pop_front()
    }

    pub fn take_replies(&mut self) -> Vec<Vec<u8>> {
        self.state.replies.drain(..).collect()
    }

    pub fn is_sync_output(&self) -> bool {
        self.state.sync_output
    }

    pub fn encode_osc52_response(selection: &str, text: &str) -> Vec<u8> {
        let mut sel: String = selection
            .bytes()
            .filter(|b| b.is_ascii_alphanumeric())
            .map(|b| b as char)
            .collect();
        if sel.is_empty() {
            sel.push('c');
        }
        let truncated = base64::truncate_utf8_bytes(text, MAX_CLIPBOARD_BYTES);
        let b64 = base64::encode(truncated.as_bytes());
        format!("\x1b]52;{sel};{b64}\x07").into_bytes()
    }

    pub fn extract_viewport_text(
        &self,
        start_row: usize,
        start_col: usize,
        end_row: usize,
        end_col: usize,
    ) -> String {
        let g = self.state.active();
        if g.rows == 0 || g.cols == 0 {
            return String::new();
        }
        let max_r = g.rows - 1;
        let max_c = g.cols - 1;
        let mut r1 = start_row.min(max_r);
        let mut c1 = start_col.min(max_c);
        let mut r2 = end_row.min(max_r);
        let mut c2 = end_col.min(max_c);
        if (r1, c1) > (r2, c2) {
            std::mem::swap(&mut r1, &mut r2);
            std::mem::swap(&mut c1, &mut c2);
        }

        let mut out = String::new();
        for r in r1..=r2 {
            let Some(row) = g.viewport_row(r) else {
                continue;
            };
            let cs = if r == r1 { c1 } else { 0 };
            let ce = if r == r2 { c2 } else { max_c };
            if cs > ce || cs >= row.cells.len() {
                if r < r2 && !row.wrapped {
                    out.push('\n');
                }
                continue;
            }
            let end_idx = ce.min(row.cells.len() - 1);
            let seg: String = row.cells[cs..=end_idx]
                .iter()
                .map(|c| c.ch)
                .filter(|&ch| ch != '\0')
                .collect();
            if r < r2 && row.wrapped {
                out.push_str(&seg);
            } else {
                out.push_str(seg.trim_end_matches(' '));
                if r < r2 {
                    out.push('\n');
                }
            }
        }
        out
    }

    pub fn visible_text(&self) -> String {
        let g = self.state.active();
        let mut lines = Vec::with_capacity(g.rows);
        for r in 0..g.rows {
            if let Some(row) = g.viewport_row(r) {
                let s: String = row.cells.iter().map(|c| c.ch).filter(|&ch| ch != '\0').collect();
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

    #[test]
    fn base64_roundtrip_and_tolerant_decode() {
        assert_eq!(base64::encode(b""), "");
        assert_eq!(base64::encode(b"f"), "Zg==");
        assert_eq!(base64::encode(b"fo"), "Zm8=");
        assert_eq!(base64::encode(b"foo"), "Zm9v");
        assert_eq!(base64::encode(b"halo terapp \xF0\x9F\x9A\x80"), "aGFsbyB0ZXJhcHAg8J+agA==");

        assert_eq!(base64::decode(b"").unwrap(), b"");
        assert_eq!(base64::decode(b"Zg").unwrap(), b"f");
        assert_eq!(base64::decode(b"Zm8\r\n").unwrap(), b"fo");
        assert_eq!(base64::decode(b"aGFsbyB0\tZXJhcHAg\n8J-agA").unwrap(), b"halo terapp \xF0\x9F\x9A\x80");
        assert!(base64::decode(b"A").is_none());
        assert!(base64::decode(b"Zm9v!").is_none());
        assert!(base64::decode(b"Zg=A").is_none());

        let s = "ab✓";
        assert_eq!(base64::truncate_utf8_bytes(s, 3), "ab");
        assert_eq!(base64::truncate_utf8_bytes(s, 5), "ab✓");
    }

    #[test]
    fn osc52_write_and_read_events() {
        let mut t = TerminalEmulator::new(20, 4);

        // BEL-terminated write with UTF-8
        let payload = base64::encode("halo dunia ✓".as_bytes());
        t.feed_str(&format!("\x1b]52;c;{payload}\x07"));
        assert_eq!(
            t.take_clipboard_event(),
            Some(ClipboardEvent::Write {
                selection: "c".into(),
                text: "halo dunia ✓".into(),
            })
        );

        // ST-terminated write with empty selection (defaults to "c")
        let p2 = base64::encode(b"from-st");
        t.feed_str(&format!("\x1b]52;;{p2}\x1b\\"));
        assert_eq!(
            t.take_clipboard_event(),
            Some(ClipboardEvent::Write {
                selection: "c".into(),
                text: "from-st".into(),
            })
        );

        // Empty payload clears clipboard
        t.feed_str("\x1b]52;p;\x07");
        assert_eq!(
            t.take_clipboard_event(),
            Some(ClipboardEvent::Write {
                selection: "p".into(),
                text: String::new(),
            })
        );

        // Read request "?"
        t.feed_str("\x1b]52;c;?\x07");
        assert_eq!(
            t.take_clipboard_event(),
            Some(ClipboardEvent::ReadRequest {
                selection: "c".into(),
            })
        );

        // Malformed base64 is safely ignored
        t.feed_str("\x1b]52;c;!!!invalid!!!\x07");
        assert_eq!(t.take_clipboard_event(), None);

        // Oversized payload is truncated at UTF-8 boundary to MAX_CLIPBOARD_BYTES
        let big = "a".repeat(MAX_CLIPBOARD_BYTES + 128);
        let big_b64 = base64::encode(big.as_bytes());
        t.feed_str(&format!("\x1b]52;c;{big_b64}\x07"));
        match t.take_clipboard_event() {
            Some(ClipboardEvent::Write { text, .. }) => assert_eq!(text.len(), MAX_CLIPBOARD_BYTES),
            other => panic!("unexpected event: {other:?}"),
        }

        // Response encoder sanitizes selection and stays valid OSC 52
        let resp = TerminalEmulator::encode_osc52_response("c;bad", "ok");
        assert_eq!(resp, b"\x1b]52;cbad;b2s=\x07");
    }

    #[test]
    fn extract_viewport_text_handles_wrapped_and_reversed_selection() {
        let mut t = TerminalEmulator::new(10, 4);
        t.feed_str("hello\r\nworld!\r\n1234567890abcdef");
        // Row 0: "hello"
        // Row 1: "world!"
        // Row 2: "1234567890" (wrapped = true)
        // Row 3: "abcdef"

        assert_eq!(t.extract_viewport_text(0, 1, 0, 4), "ello");
        // Reversed endpoints
        assert_eq!(t.extract_viewport_text(1, 5, 0, 0), "hello\nworld!");
        // Soft-wrapped rows join without newline
        assert_eq!(t.extract_viewport_text(2, 0, 3, 5), "1234567890abcdef");

        // Scrolled viewport extraction
        t.feed_str("\r\nlast");
        // Scroll up 1 line brings "hello" from scrollback into viewport row 0
        t.scroll_viewport(1);
        assert_eq!(t.extract_viewport_text(0, 0, 0, 9), "hello");
    }

    #[test]
    fn tui_ech_rep_hpa_vpa_tabs_and_decawm() {
        let mut t = TerminalEmulator::new(20, 4);
        // REP repeats last printed char; ECH erases without moving cursor
        t.feed_str("A\x1b[4b!");
        assert!(t.visible_text().starts_with("AAAAA!"), "got {:?}", t.visible_text());
        t.feed_str("\x1b[1;2H\x1b[3X");
        assert!(t.visible_text().starts_with("A   A!"), "got {:?}", t.visible_text());

        // HPA (`), HPR (a), VPR (e), CHT (I), CBT (Z)
        t.feed_str("\x1b[2;1H\x1b[5`x\x1b[2ay\x1b[1ez");
        assert_eq!(t.cursor(), (9, 2, true));
        t.feed_str("\x1b[3;1H\x1b[2I\x1b[1Z");
        assert_eq!(t.cursor(), (8, 2, true));

        // DECAWM off clamps at last column instead of wrapping
        t.feed_str("\x1b[?7l\x1b[4;18Habcdef");
        assert_eq!(t.cursor(), (19, 3, true));
        let line3 = t.visible_text().lines().nth(3).unwrap_or("").to_owned();
        assert!(line3.ends_with("abf"), "got {line3:?}");
    }

    #[test]
    fn sgr_colon_truecolor_and_underline_color_58_no_corruption() {
        let mut t = TerminalEmulator::new(10, 2);
        // ISO colon truecolor with empty colorspace slot + semicolon underline color 58;2;r;g;b
        t.feed_str("\x1b[38:2::11:22:33;48:2::44:55:66;58;2;255;0;0;4mX\x1b[59;0mY");
        let snap = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert_eq!(snap.cells[0].ch, 'X');
        assert_eq!(snap.cells[0].fg_rgb, [11, 22, 33]);
        assert_eq!(snap.cells[0].bg_rgb, [44, 55, 66]);
        assert_eq!(snap.cells[0].flags, flags::UNDERLINE);
        assert_eq!(snap.cells[1].ch, 'Y');
        assert_eq!(snap.cells[1].flags, 0);

        // Semicolon 58;5;196 should not leak intoDIM/fg/bg
        t.feed_str("\x1b[58;5;196;1mZ");
        let snap2 = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert_eq!(snap2.cells[2].ch, 'Z');
        assert_eq!(snap2.cells[2].flags, flags::BOLD);
        assert_eq!(snap2.cells[2].fg_rgb, crate::grid::DEFAULT_FG);
    }

    #[test]
    fn wide_emoji_and_combining_marks_alignment() {
        let mut t = TerminalEmulator::new(12, 2);
        t.feed_str("Hi 👋\u{FE0F}!");
        // H(0) i(1) ' '(2) 👋(3,4) !(5) -> cursor col 6, no NUL in text
        assert_eq!(t.cursor(), (6, 0, true));
        assert_eq!(t.visible_text().lines().next().unwrap(), "Hi 👋!");
        let snap = decode_snapshot(&t.snapshot_bytes()).unwrap();
        assert_ne!(snap.cells[3].flags & flags::WIDE_CHAR, 0);
        assert_ne!(snap.cells[4].flags & flags::WIDE_SPACER, 0);
        assert_eq!(snap.cells[5].ch, '!');

        // Combining mark has width 0 and does not advance cursor
        t.feed_str("e\u{0301}x");
        assert_eq!(t.cursor(), (8, 0, true));
    }

    #[test]
    fn terminal_queries_cpr_da_winsize_osc11_and_sync_output() {
        let mut t = TerminalEmulator::new(80, 24);
        t.feed_str("\x1b[3;5H\x1b[6n\x1b[5n\x1b[c\x1b[>c\x1b[18t\x1b]10;?\x07\x1b]11;?\x07\x1b[?2026h\x1b[?2026$p");
        assert!(t.is_sync_output());
        let replies = t.take_replies();
        assert!(replies.contains(&b"\x1b[3;5R".to_vec()), "{replies:?}");
        assert!(replies.contains(&b"\x1b[0n".to_vec()), "{replies:?}");
        assert!(replies.contains(&b"\x1b[?62;22c".to_vec()), "{replies:?}");
        assert!(replies.contains(&b"\x1b[>0;10;1c".to_vec()), "{replies:?}");
        assert!(replies.contains(&b"\x1b[8;24;80t".to_vec()), "{replies:?}");
        assert!(replies.contains(&b"\x1b]10;rgb:d8d8/dede/e9e9\x07".to_vec()), "{replies:?}");
        assert!(replies.contains(&b"\x1b]11;rgb:0b0b/0e0e/1414\x07".to_vec()), "{replies:?}");
        assert!(replies.contains(&b"\x1b[?2026;1$y".to_vec()), "{replies:?}");
        t.feed_str("\x1b[?2026l");
        assert!(!t.is_sync_output());
    }
}
