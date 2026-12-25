use std::collections::VecDeque;
use std::sync::mpsc::Sender;

const UARTDR: u64 = 0x000;
const UARTRSR: u64 = 0x004;
const UARTFR: u64 = 0x018;
const UARTILPR: u64 = 0x020;
const UARTIBRD: u64 = 0x024;
const UARTFBRD: u64 = 0x028;
const UARTLCR_H: u64 = 0x02C;
const UARTCR: u64 = 0x030;
const UARTIFLS: u64 = 0x034;
const UARTIMSC: u64 = 0x038;
const UARTRIS: u64 = 0x03C;
const UARTMIS: u64 = 0x040;
const UARTICR: u64 = 0x044;
const UARTDMACR: u64 = 0x048;

const FR_RXFE: u32 = 1 << 4;
const FR_TXFF: u32 = 1 << 5;
const FR_TXFE: u32 = 1 << 7;

const INT_RX: u32 = 1 << 4;
const INT_TX: u32 = 1 << 5;
const INT_RT: u32 = 1 << 6;

const PL011_ID: [u32; 8] = [0x11, 0x10, 0x14, 0x00, 0x0D, 0xF0, 0x05, 0xB1];

pub struct Pl011 {
    rx_fifo: VecDeque<u8>,
    tx_sink: Option<Sender<Vec<u8>>>,
    tx_buffer: Vec<u8>,
    ibrd: u32,
    fbrd: u32,
    lcr_h: u32,
    cr: u32,
    ifls: u32,
    imsc: u32,
    ris: u32,
    ilpr: u32,
    dmacr: u32,
    rsr: u32,
}

impl Pl011 {
    pub fn new(tx_sink: Option<Sender<Vec<u8>>>) -> Self {
        Self {
            rx_fifo: VecDeque::new(),
            tx_sink,
            tx_buffer: Vec::new(),
            ibrd: 0,
            fbrd: 0,
            lcr_h: 0,
            cr: 0x0300, // TXE | RXE enabled by default
            ifls: 0x12,
            imsc: 0,
            ris: 0,
            ilpr: 0,
            dmacr: 0,
            rsr: 0,
        }
    }

    pub fn enqueue_rx(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.rx_fifo.extend(bytes.iter().copied());
        self.ris |= INT_RX | INT_RT;
    }

    pub fn take_tx_bytes(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.tx_buffer)
    }

    pub fn irq_pending(&self) -> bool {
        (self.ris & self.imsc) != 0
    }

    pub fn read(&mut self, offset: u64) -> u32 {
        match offset {
            UARTDR => {
                let b = self.rx_fifo.pop_front().unwrap_or(0);
                if self.rx_fifo.is_empty() {
                    self.ris &= !(INT_RX | INT_RT);
                }
                u32::from(b)
            }
            UARTRSR => self.rsr,
            UARTFR => {
                let mut fr = FR_TXFE;
                if self.rx_fifo.is_empty() {
                    fr |= FR_RXFE;
                }
                let _ = FR_TXFF;
                fr
            }
            UARTILPR => self.ilpr,
            UARTIBRD => self.ibrd,
            UARTFBRD => self.fbrd,
            UARTLCR_H => self.lcr_h,
            UARTCR => self.cr,
            UARTIFLS => self.ifls,
            UARTIMSC => self.imsc,
            UARTRIS => self.ris,
            UARTMIS => self.ris & self.imsc,
            UARTDMACR => self.dmacr,
            0xFE0..=0xFFC => {
                let idx = ((offset - 0xFE0) / 4) as usize;
                PL011_ID.get(idx).copied().unwrap_or(0)
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, offset: u64, val: u32) {
        match offset {
            UARTDR => {
                let byte = (val & 0xFF) as u8;
                if let Some(sink) = &self.tx_sink {
                    let _ = sink.send(vec![byte]);
                } else {
                    self.tx_buffer.push(byte);
                }
                self.ris |= INT_TX;
            }
            UARTRSR => self.rsr = 0,
            UARTILPR => self.ilpr = val,
            UARTIBRD => self.ibrd = val,
            UARTFBRD => self.fbrd = val,
            UARTLCR_H => self.lcr_h = val,
            UARTCR => self.cr = val,
            UARTIFLS => self.ifls = val,
            UARTIMSC => self.imsc = val,
            UARTICR => self.ris &= !val,
            UARTDMACR => self.dmacr = val,
            _ => {}
        }
    }
}
