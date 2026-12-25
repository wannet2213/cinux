use crate::virtio::{GuestMemory, SplitQueue, VirtioDevice};
use crate::VmmError;
use std::collections::VecDeque;

pub const VIRTIO_ID_NET: u32 = 1;
pub const VIRTIO_NET_F_MAC: u64 = 1 << 5;
pub const VIRTIO_NET_HDR_LEN: usize = 12;

pub const DEFAULT_GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
pub const GATEWAY_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x02];
pub const GUEST_IP: [u8; 4] = [10, 0, 2, 15];
pub const GATEWAY_IP: [u8; 4] = [10, 0, 2, 2];
pub const DNS_IP: [u8; 4] = [10, 0, 2, 3];
pub const SUBNET_MASK: [u8; 4] = [255, 255, 255, 0];

pub struct VirtioNet {
    mac: [u8; 6],
    queue_sizes: [u16; 2], // 0 = RX, 1 = TX
    rx_pending: VecDeque<Vec<u8>>,
}

impl Default for VirtioNet {
    fn default() -> Self {
        Self::new(DEFAULT_GUEST_MAC)
    }
}

impl VirtioNet {
    pub fn new(mac: [u8; 6]) -> Self {
        Self {
            mac,
            queue_sizes: [128, 128],
            rx_pending: VecDeque::new(),
        }
    }

    pub fn pending_rx_len(&self) -> usize {
        self.rx_pending.len()
    }

    /// Process a raw Ethernet frame transmitted by the guest through the built-in
    /// zero-root userspace virtual gateway (ARP, ICMP Echo, DHCP).
    pub fn handle_tx_frame(&mut self, eth: &[u8]) {
        if eth.len() < 14 {
            return;
        }
        let ethertype = u16::from_be_bytes([eth[12], eth[13]]);
        match ethertype {
            0x0806 => {
                if let Some(reply) = build_arp_reply(eth) {
                    self.rx_pending.push_back(reply);
                }
            }
            0x0800 => {
                if let Some(reply) = handle_ipv4(eth, &self.mac) {
                    self.rx_pending.push_back(reply);
                }
            }
            _ => {}
        }
    }

    pub fn pop_rx_frame(&mut self) -> Option<Vec<u8>> {
        self.rx_pending.pop_front()
    }
}

fn internet_checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        sum += u32::from(u16::from_be_bytes([data[i], data[i + 1]]));
        i += 2;
    }
    if i < data.len() {
        sum += u32::from(data[i]) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

fn build_arp_reply(eth: &[u8]) -> Option<Vec<u8>> {
    if eth.len() < 42 {
        return None;
    }
    let arp = &eth[14..42];
    let op = u16::from_be_bytes([arp[6], arp[7]]);
    if op != 1 {
        return None;
    }
    let sender_mac = &arp[8..14];
    let sender_ip = &arp[14..18];
    let target_ip = &arp[24..28];
    if target_ip != GATEWAY_IP && target_ip != DNS_IP {
        return None;
    }
    let mut out = vec![0u8; 42];
    // Ethernet header
    out[0..6].copy_from_slice(sender_mac);
    out[6..12].copy_from_slice(&GATEWAY_MAC);
    out[12..14].copy_from_slice(&0x0806u16.to_be_bytes());
    // ARP reply
    out[14..16].copy_from_slice(&1u16.to_be_bytes()); // Ethernet
    out[16..18].copy_from_slice(&0x0800u16.to_be_bytes()); // IPv4
    out[18] = 6;
    out[19] = 4;
    out[20..22].copy_from_slice(&2u16.to_be_bytes()); // Reply
    out[22..28].copy_from_slice(&GATEWAY_MAC);
    out[28..32].copy_from_slice(target_ip);
    out[32..38].copy_from_slice(sender_mac);
    out[38..42].copy_from_slice(sender_ip);
    Some(out)
}

fn handle_ipv4(eth: &[u8], guest_mac: &[u8; 6]) -> Option<Vec<u8>> {
    if eth.len() < 34 {
        return None;
    }
    let ip = &eth[14..];
    let ihl = ((ip[0] & 0x0F) as usize) * 4;
    if ihl < 20 || ip.len() < ihl {
        return None;
    }
    let proto = ip[9];
    let src_ip = &ip[12..16];
    let dst_ip = &ip[16..20];
    let payload = &ip[ihl..];

    match proto {
        1 => build_icmp_echo_reply(&eth[6..12], src_ip, dst_ip, payload),
        17 => build_dhcp_reply(guest_mac, payload),
        _ => None,
    }
}

fn build_icmp_echo_reply(
    dst_mac: &[u8],
    src_ip: &[u8],
    dst_ip: &[u8],
    icmp: &[u8],
) -> Option<Vec<u8>> {
    if icmp.len() < 8 || icmp[0] != 8 {
        return None;
    }
    let ip_len = 20 + icmp.len();
    let mut out = vec![0u8; 14 + ip_len];
    out[0..6].copy_from_slice(dst_mac);
    out[6..12].copy_from_slice(&GATEWAY_MAC);
    out[12..14].copy_from_slice(&0x0800u16.to_be_bytes());

    let ip = &mut out[14..14 + ip_len];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&(ip_len as u16).to_be_bytes());
    ip[8] = 64;
    ip[9] = 1; // ICMP
    ip[12..16].copy_from_slice(dst_ip);
    ip[16..20].copy_from_slice(src_ip);
    let ip_ck = internet_checksum(&ip[..20]);
    ip[10..12].copy_from_slice(&ip_ck.to_be_bytes());

    let reply_icmp = &mut ip[20..];
    reply_icmp.copy_from_slice(icmp);
    reply_icmp[0] = 0; // Echo Reply
    reply_icmp[2] = 0;
    reply_icmp[3] = 0;
    let icmp_ck = internet_checksum(reply_icmp);
    reply_icmp[2..4].copy_from_slice(&icmp_ck.to_be_bytes());
    Some(out)
}

fn build_dhcp_reply(guest_mac: &[u8; 6], udp: &[u8]) -> Option<Vec<u8>> {
    if udp.len() < 8 + 240 {
        return None;
    }
    let src_port = u16::from_be_bytes([udp[0], udp[1]]);
    let dst_port = u16::from_be_bytes([udp[2], udp[3]]);
    if src_port != 68 || dst_port != 67 {
        return None;
    }
    let bootp = &udp[8..];
    if bootp[0] != 1 || bootp[236..240] != [99, 130, 83, 99] {
        return None;
    }
    // Find DHCP message type option (53)
    let mut msg_type = 0u8;
    let mut i = 240;
    while i < bootp.len() {
        let code = bootp[i];
        if code == 255 {
            break;
        }
        if code == 0 {
            i += 1;
            continue;
        }
        if i + 1 >= bootp.len() {
            break;
        }
        let len = bootp[i + 1] as usize;
        if code == 53 && len == 1 && i + 2 < bootp.len() {
            msg_type = bootp[i + 2];
            break;
        }
        i += 2 + len;
    }
    let reply_type = match msg_type {
        1 => 2u8, // Discover -> Offer
        3 => 5u8, // Request -> Ack
        _ => return None,
    };

    let mut reply_bootp = vec![0u8; 300];
    reply_bootp[0] = 2; // BOOTREPLY
    reply_bootp[1] = 1; // Ethernet
    reply_bootp[2] = 6; // MAC len
    reply_bootp[4..8].copy_from_slice(&bootp[4..8]); // xid
    reply_bootp[16..20].copy_from_slice(&GUEST_IP); // yiaddr
    reply_bootp[20..24].copy_from_slice(&GATEWAY_IP); // siaddr
    reply_bootp[28..34].copy_from_slice(guest_mac); // chaddr
    reply_bootp[236..240].copy_from_slice(&[99, 130, 83, 99]); // magic cookie
    let opts: &[u8] = &[
        53, 1, reply_type,
        54, 4, GATEWAY_IP[0], GATEWAY_IP[1], GATEWAY_IP[2], GATEWAY_IP[3],
        51, 4, 0x00, 0x01, 0x51, 0x80, // 86400s lease
        1, 4, SUBNET_MASK[0], SUBNET_MASK[1], SUBNET_MASK[2], SUBNET_MASK[3],
        3, 4, GATEWAY_IP[0], GATEWAY_IP[1], GATEWAY_IP[2], GATEWAY_IP[3],
        6, 4, DNS_IP[0], DNS_IP[1], DNS_IP[2], DNS_IP[3],
        255,
    ];
    reply_bootp[240..240 + opts.len()].copy_from_slice(opts);

    let udp_len = 8 + reply_bootp.len();
    let ip_len = 20 + udp_len;
    let mut out = vec![0u8; 14 + ip_len];
    out[0..6].copy_from_slice(guest_mac);
    out[6..12].copy_from_slice(&GATEWAY_MAC);
    out[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
    let ip = &mut out[14..14 + ip_len];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&(ip_len as u16).to_be_bytes());
    ip[8] = 64;
    ip[9] = 17; // UDP
    ip[12..16].copy_from_slice(&GATEWAY_IP);
    ip[16..20].copy_from_slice(&GUEST_IP);
    let ip_ck = internet_checksum(&ip[..20]);
    ip[10..12].copy_from_slice(&ip_ck.to_be_bytes());

    let reply_udp = &mut ip[20..];
    reply_udp[0..2].copy_from_slice(&67u16.to_be_bytes());
    reply_udp[2..4].copy_from_slice(&68u16.to_be_bytes());
    reply_udp[4..6].copy_from_slice(&(udp_len as u16).to_be_bytes());
    reply_udp[8..].copy_from_slice(&reply_bootp);
    Some(out)
}

impl VirtioDevice for VirtioNet {
    fn device_id(&self) -> u32 {
        VIRTIO_ID_NET
    }

    fn device_features(&self) -> u64 {
        VIRTIO_NET_F_MAC
    }

    fn queue_sizes(&self) -> &[u16] {
        &self.queue_sizes
    }

    fn read_config(&self, offset: usize, dst: &mut [u8]) {
        for (i, byte) in dst.iter_mut().enumerate() {
            *byte = self.mac.get(offset + i).copied().unwrap_or(0);
        }
    }

    fn process_queue(
        &mut self,
        queue_idx: usize,
        queue: &mut SplitQueue,
        mem: &mut dyn GuestMemory,
    ) -> Result<bool, VmmError> {
        let mut used_any = false;
        match queue_idx {
            0 => {
                // RX queue: deliver pending frames into guest buffers
                while !self.rx_pending.is_empty() {
                    let Some(head) = queue.pop_avail(mem)? else {
                        break;
                    };
                    let frame = self.rx_pending.pop_front().unwrap();
                    let mut pkt = Vec::with_capacity(VIRTIO_NET_HDR_LEN + frame.len());
                    pkt.extend_from_slice(&[0u8; VIRTIO_NET_HDR_LEN]);
                    pkt.extend_from_slice(&frame);

                    let chain = queue.read_chain(mem, head)?;
                    let mut off = 0usize;
                    for d in &chain {
                        if !d.is_write_only() || off >= pkt.len() {
                            continue;
                        }
                        let n = (d.len as usize).min(pkt.len() - off);
                        mem.write_bytes(d.addr, &pkt[off..off + n])?;
                        off += n;
                    }
                    queue.push_used(mem, head, off as u32)?;
                    used_any = true;
                }
            }
            1 => {
                // TX queue: consume guest frames and pass through userspace gateway
                while let Some(head) = queue.pop_avail(mem)? {
                    let chain = queue.read_chain(mem, head)?;
                    let mut raw = Vec::new();
                    for d in &chain {
                        if d.is_write_only() {
                            continue;
                        }
                        let mut buf = vec![0u8; d.len as usize];
                        mem.read_bytes(d.addr, &mut buf)?;
                        raw.extend_from_slice(&buf);
                    }
                    if raw.len() > VIRTIO_NET_HDR_LEN {
                        self.handle_tx_frame(&raw[VIRTIO_NET_HDR_LEN..]);
                    }
                    queue.push_used(mem, head, 0)?;
                    used_any = true;
                }
            }
            _ => {}
        }
        Ok(used_any)
    }
}
