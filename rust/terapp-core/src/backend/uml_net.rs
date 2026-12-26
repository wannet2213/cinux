use crate::config::{expand_port_forward_entries, VmProfile};
use smoltcp::iface::{Config as SmolConfig, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::tcp::{Socket as TcpSocket, SocketBuffer, State as TcpState};
use smoltcp::time::{Duration as SmolDuration, Instant as SmolInstant};
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpEndpoint, IpListenEndpoint};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, UdpSocket};
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const ETH_HLEN: usize = 14;
const ETH_TYPE_ARP: u16 = 0x0806;
const ETH_TYPE_IPV4: u16 = 0x0800;
const IPV4_MTU: usize = 1500;
const IPV4_HLEN: usize = 20;
const IP_PROTO_ICMP: u8 = 1;
const IP_PROTO_TCP: u8 = 6;
const IP_PROTO_UDP: u8 = 17;
const TCP_BUF_SIZE: usize = 65_536;
const MAX_UDP_FLOWS: usize = 256;
const MAX_ICMP_FLOWS: usize = 64;
const MAX_TCP_CONNS: usize = 256;
const MAX_PENDING_UML_TX: usize = 256;
const UDP_IDLE_SECS: u64 = 180;
const ICMP_IDLE_SECS: u64 = 30;
const PENDING_TCP_TIMEOUT_SECS: u64 = 15;
const SOCKET_BUF_BYTES: i32 = 1_048_576;

pub const DEFAULT_GATEWAY_MAC: [u8; 6] = [0x02, 0xca, 0xfe, 0x00, 0x00, 0x01];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardTarget {
    pub host_port: u16,
    pub target_ip: Option<Ipv4Addr>,
    pub target_port: u16,
}

#[derive(Debug, Clone)]
pub struct UmlNetConfig {
    pub guest_ip: Ipv4Addr,
    pub gateway_ip: Ipv4Addr,
    pub guest_mac: [u8; 6],
    pub gateway_mac: [u8; 6],
    pub isolate_host_loopback: bool,
    pub port_forwards: Vec<ForwardTarget>,
    pub lan_expose: bool,
}

impl UmlNetConfig {
    pub fn from_profile(profile: &VmProfile) -> Self {
        let guest_ip = profile
            .guest_ip
            .trim()
            .parse::<Ipv4Addr>()
            .unwrap_or(Ipv4Addr::new(10, 0, 2, 15));
        let gateway_ip = profile
            .gateway_ip
            .trim()
            .parse::<Ipv4Addr>()
            .unwrap_or(Ipv4Addr::new(10, 0, 2, 2));
        let guest_mac = parse_mac(&profile.mac_address).unwrap_or([0x02, 0x00, 0x00, 0x00, 0x00, 0x01]);
        let port_forwards = expand_port_forward_entries(&profile.port_forwards)
            .into_iter()
            .map(|(host_port, target_ip, target_port)| ForwardTarget {
                host_port,
                target_ip,
                target_port,
            })
            .collect();
        Self {
            guest_ip,
            gateway_ip,
            guest_mac,
            gateway_mac: DEFAULT_GATEWAY_MAC,
            isolate_host_loopback: profile.isolate_host_loopback,
            port_forwards,
            lan_expose: profile.lan_expose,
        }
    }
}

pub fn parse_mac(raw: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = raw.trim().split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut out = [0u8; 6];
    for (i, part) in parts.iter().enumerate() {
        if part.len() != 2 {
            return None;
        }
        out[i] = u8::from_str_radix(part, 16).ok()?;
    }
    Some(out)
}

pub fn create_uml_net_socketpair() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [-1 as RawFd; 2];
    let rc = unsafe {
        libc::socketpair(
            libc::AF_UNIX,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            0,
            fds.as_mut_ptr(),
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    let host_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    let guest_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };

    for fd in [host_fd.as_raw_fd(), guest_fd.as_raw_fd()] {
        let buf_sz = SOCKET_BUF_BYTES;
        unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                (&buf_sz as *const i32).cast(),
                std::mem::size_of::<i32>() as libc::socklen_t,
            );
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_SNDBUF,
                (&buf_sz as *const i32).cast(),
                std::mem::size_of::<i32>() as libc::socklen_t,
            );
        }
    }

    set_nonblocking(host_fd.as_raw_fd())?;
    Ok((host_fd, guest_fd))
}

fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn wake_eventfd(fd: RawFd) {
    let val: u64 = 1;
    unsafe {
        libc::write(fd, (&val as *const u64).cast(), std::mem::size_of::<u64>());
    }
}

fn drain_eventfd(fd: RawFd) {
    let mut buf = [0u8; 8];
    loop {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
    }
}

pub struct UmlNetHandle {
    stop_flag: Arc<AtomicBool>,
    net_epoch: Arc<AtomicU64>,
    fwd_epoch: Arc<AtomicU64>,
    desired_forwards: Arc<Mutex<(Vec<ForwardTarget>, bool)>>,
    wake_fd: Arc<OwnedFd>,
    join: Option<JoinHandle<()>>,
}

impl UmlNetHandle {
    pub fn notify_network_changed(&self) {
        self.net_epoch.fetch_add(1, Ordering::SeqCst);
        wake_eventfd(self.wake_fd.as_raw_fd());
    }

    pub fn update_port_forwards(&self, targets: Vec<ForwardTarget>, lan_expose: bool) {
        if let Ok(mut guard) = self.desired_forwards.lock() {
            *guard = (targets, lan_expose);
        }
        self.fwd_epoch.fetch_add(1, Ordering::SeqCst);
        wake_eventfd(self.wake_fd.as_raw_fd());
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        wake_eventfd(self.wake_fd.as_raw_fd());
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for UmlNetHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct UmlNetBridge;

impl UmlNetBridge {
    pub fn start(uml_fd: OwnedFd, config: UmlNetConfig) -> io::Result<UmlNetHandle> {
        let wake_raw = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if wake_raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let wake_fd = Arc::new(unsafe { OwnedFd::from_raw_fd(wake_raw) });
        let stop_flag = Arc::new(AtomicBool::new(false));
        let net_epoch = Arc::new(AtomicU64::new(0));
        let fwd_epoch = Arc::new(AtomicU64::new(0));
        let desired_forwards = Arc::new(Mutex::new((config.port_forwards.clone(), config.lan_expose)));

        let stop_bg = Arc::clone(&stop_flag);
        let epoch_bg = Arc::clone(&net_epoch);
        let fwd_epoch_bg = Arc::clone(&fwd_epoch);
        let desired_bg = Arc::clone(&desired_forwards);
        let wake_bg = Arc::clone(&wake_fd);

        let join = std::thread::Builder::new()
            .name("cinux-uml-net".into())
            .spawn(move || {
                run_bridge_loop(uml_fd, config, stop_bg, epoch_bg, fwd_epoch_bg, desired_bg, wake_bg);
            })?;

        Ok(UmlNetHandle {
            stop_flag,
            net_epoch,
            fwd_epoch,
            desired_forwards,
            wake_fd,
            join: Some(join),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TcpTuple {
    guest_ip: Ipv4Addr,
    guest_port: u16,
    remote_ip: Ipv4Addr,
    remote_port: u16,
}

struct UdpFlow {
    host_sock: UdpSocket,
    gateway_reply_ports: HashSet<u16>,
    bound_net_epoch: u64,
    last_active: Instant,
}

struct IcmpFlow {
    fd: OwnedFd,
    last_active: Instant,
}

struct PendingTcp {
    host_fd: OwnedFd,
    saved_syn_ip: Vec<u8>,
    tuple: TcpTuple,
    is_loopback: bool,
    started_at: Instant,
}

struct TcpConn {
    handle: SocketHandle,
    host_fd: OwnedFd,
    established: bool,
    host_eof: bool,
    guest_eof_sent: bool,
    pending_to_host: Vec<u8>,
    pending_off: usize,
    dead: bool,
}

struct ListenerEntry {
    listener: TcpListener,
    bind_ip: Ipv4Addr,
    host_port: u16,
    target_ip: Option<Ipv4Addr>,
    target_port: u16,
}

struct IpQueueDevice {
    rx_queue: VecDeque<Vec<u8>>,
    tx_queue: VecDeque<Vec<u8>>,
}

impl IpQueueDevice {
    fn new() -> Self {
        Self {
            rx_queue: VecDeque::new(),
            tx_queue: VecDeque::new(),
        }
    }
}

struct IpRxToken(Vec<u8>);

impl RxToken for IpRxToken {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        f(&self.0)
    }
}

struct IpTxToken<'a>(&'a mut VecDeque<Vec<u8>>);

impl<'a> TxToken for IpTxToken<'a> {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let mut buf = vec![0u8; len];
        let res = f(&mut buf);
        self.0.push_back(buf);
        res
    }
}

impl Device for IpQueueDevice {
    type RxToken<'a> = IpRxToken where Self: 'a;
    type TxToken<'a> = IpTxToken<'a> where Self: 'a;

    fn receive(&mut self, _timestamp: SmolInstant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let pkt = self.rx_queue.pop_front()?;
        Some((IpRxToken(pkt), IpTxToken(&mut self.tx_queue)))
    }

    fn transmit(&mut self, _timestamp: SmolInstant) -> Option<Self::TxToken<'_>> {
        Some(IpTxToken(&mut self.tx_queue))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ip;
        caps.max_transmission_unit = IPV4_MTU;
        caps
    }
}

enum PollTag {
    Uml,
    Wake,
    Listener(usize),
    Udp(u16),
    Icmp(u16),
    PendingTcp(TcpTuple),
    ActiveTcp(TcpTuple),
}

fn smol_now(start: Instant) -> SmolInstant {
    let elapsed = start.elapsed();
    SmolInstant::from_micros(elapsed.as_micros().min(i64::MAX as u128) as i64)
}

fn internet_checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut chunks = data.chunks_exact(2);
    for c in &mut chunks {
        sum += u16::from_be_bytes([c[0], c[1]]) as u32;
    }
    if let Some(&b) = chunks.remainder().first() {
        sum += (b as u32) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

fn pseudo_header_sum(src_ip: Ipv4Addr, dst_ip: Ipv4Addr, proto: u8, len: u16) -> u32 {
    let s = src_ip.octets();
    let d = dst_ip.octets();
    u16::from_be_bytes([s[0], s[1]]) as u32
        + u16::from_be_bytes([s[2], s[3]]) as u32
        + u16::from_be_bytes([d[0], d[1]]) as u32
        + u16::from_be_bytes([d[2], d[3]]) as u32
        + proto as u32
        + len as u32
}

fn finalize_checksum(mut sum: u32, data: &[u8]) -> u16 {
    let mut chunks = data.chunks_exact(2);
    for c in &mut chunks {
        sum += u16::from_be_bytes([c[0], c[1]]) as u32;
    }
    if let Some(&b) = chunks.remainder().first() {
        sum += (b as u32) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

fn udp_checksum(src_ip: Ipv4Addr, dst_ip: Ipv4Addr, udp_seg: &[u8]) -> u16 {
    let sum = pseudo_header_sum(src_ip, dst_ip, IP_PROTO_UDP, udp_seg.len() as u16);
    let c = finalize_checksum(sum, udp_seg);
    if c == 0 {
        0xFFFF
    } else {
        c
    }
}

fn tcp_checksum(src_ip: Ipv4Addr, dst_ip: Ipv4Addr, tcp_seg: &[u8]) -> u16 {
    let sum = pseudo_header_sum(src_ip, dst_ip, IP_PROTO_TCP, tcp_seg.len() as u16);
    finalize_checksum(sum, tcp_seg)
}

fn is_subnet_broadcast(addr: Ipv4Addr, guest_ip: Ipv4Addr) -> bool {
    let g = guest_ip.octets();
    addr == Ipv4Addr::new(g[0], g[1], g[2], 255)
}

fn should_drop_udp_or_icmp_dst(dst_ip: Ipv4Addr, cfg: &UmlNetConfig) -> bool {
    if dst_ip.is_multicast()
        || dst_ip.is_broadcast()
        || dst_ip.is_unspecified()
        || is_subnet_broadcast(dst_ip, cfg.guest_ip)
    {
        return true;
    }
    cfg.isolate_host_loopback && (dst_ip == cfg.gateway_ip || dst_ip.is_loopback())
}

fn build_arp_reply(dst_mac: [u8; 6], dst_ip: Ipv4Addr, src_mac: [u8; 6], src_ip: Ipv4Addr) -> [u8; 42] {
    let mut frame = [0u8; 42];
    frame[0..6].copy_from_slice(&dst_mac);
    frame[6..12].copy_from_slice(&src_mac);
    frame[12..14].copy_from_slice(&ETH_TYPE_ARP.to_be_bytes());
    frame[14..16].copy_from_slice(&1u16.to_be_bytes()); // HTYPE Ethernet
    frame[16..18].copy_from_slice(&ETH_TYPE_IPV4.to_be_bytes()); // PTYPE IPv4
    frame[18] = 6; // HLEN
    frame[19] = 4; // PLEN
    frame[20..22].copy_from_slice(&2u16.to_be_bytes()); // OPER Reply
    frame[22..28].copy_from_slice(&src_mac);
    frame[28..32].copy_from_slice(&src_ip.octets());
    frame[32..38].copy_from_slice(&dst_mac);
    frame[38..42].copy_from_slice(&dst_ip.octets());
    frame
}

fn wrap_ipv4_in_eth(dst_mac: [u8; 6], src_mac: [u8; 6], ipv4_pkt: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(ETH_HLEN + ipv4_pkt.len());
    frame.extend_from_slice(&dst_mac);
    frame.extend_from_slice(&src_mac);
    frame.extend_from_slice(&ETH_TYPE_IPV4.to_be_bytes());
    frame.extend_from_slice(ipv4_pkt);
    frame
}

fn build_ipv4_eth_frames(
    dst_mac: [u8; 6],
    src_mac: [u8; 6],
    src_ip: Ipv4Addr,
    dst_ip: Ipv4Addr,
    proto: u8,
    payload: &[u8],
    ip_id: &mut u16,
) -> Vec<Vec<u8>> {
    let id = *ip_id;
    *ip_id = ip_id.wrapping_add(1);
    let max_chunk = IPV4_MTU - IPV4_HLEN; // 1480, already a multiple of 8
    let mut frames = Vec::new();
    let mut offset = 0usize;

    while offset < payload.len() || payload.is_empty() {
        let end = (offset + max_chunk).min(payload.len());
        let more_frags = end < payload.len();
        let frag_field = ((offset / 8) as u16) | if more_frags { 0x2000 } else { 0 };
        let chunk = &payload[offset..end];
        let total_len = (IPV4_HLEN + chunk.len()) as u16;

        let mut frame = Vec::with_capacity(ETH_HLEN + IPV4_HLEN + chunk.len());
        frame.extend_from_slice(&dst_mac);
        frame.extend_from_slice(&src_mac);
        frame.extend_from_slice(&ETH_TYPE_IPV4.to_be_bytes());

        let ip_start = frame.len();
        frame.push(0x45);
        frame.push(0x00);
        frame.extend_from_slice(&total_len.to_be_bytes());
        frame.extend_from_slice(&id.to_be_bytes());
        frame.extend_from_slice(&frag_field.to_be_bytes());
        frame.push(64);
        frame.push(proto);
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(&src_ip.octets());
        frame.extend_from_slice(&dst_ip.octets());

        let csum = internet_checksum(&frame[ip_start..ip_start + IPV4_HLEN]);
        frame[ip_start + 10..ip_start + 12].copy_from_slice(&csum.to_be_bytes());
        frame.extend_from_slice(chunk);
        frames.push(frame);

        if payload.is_empty() || !more_frags {
            break;
        }
        offset = end;
    }
    frames
}

fn build_udp_eth_frames(
    dst_mac: [u8; 6],
    src_mac: [u8; 6],
    src_ip: Ipv4Addr,
    src_port: u16,
    dst_ip: Ipv4Addr,
    dst_port: u16,
    payload: &[u8],
    ip_id: &mut u16,
) -> Vec<Vec<u8>> {
    let udp_len = (8 + payload.len()) as u16;
    let mut seg = Vec::with_capacity(8 + payload.len());
    seg.extend_from_slice(&src_port.to_be_bytes());
    seg.extend_from_slice(&dst_port.to_be_bytes());
    seg.extend_from_slice(&udp_len.to_be_bytes());
    seg.extend_from_slice(&[0, 0]);
    seg.extend_from_slice(payload);
    let csum = udp_checksum(src_ip, dst_ip, &seg);
    seg[6..8].copy_from_slice(&csum.to_be_bytes());
    build_ipv4_eth_frames(dst_mac, src_mac, src_ip, dst_ip, IP_PROTO_UDP, &seg, ip_id)
}

fn build_tcp_rst_eth_frame(
    dst_mac: [u8; 6],
    src_mac: [u8; 6],
    src_ip: Ipv4Addr,
    src_port: u16,
    dst_ip: Ipv4Addr,
    dst_port: u16,
    ack_num: u32,
    ip_id: &mut u16,
) -> Vec<u8> {
    let mut seg = [0u8; 20];
    seg[0..2].copy_from_slice(&src_port.to_be_bytes());
    seg[2..4].copy_from_slice(&dst_port.to_be_bytes());
    seg[4..8].copy_from_slice(&0u32.to_be_bytes());
    seg[8..12].copy_from_slice(&ack_num.to_be_bytes());
    seg[12] = 0x50; // data offset = 5 (20 bytes)
    seg[13] = 0x14; // RST | ACK
    seg[14..16].copy_from_slice(&0u16.to_be_bytes());
    let csum = tcp_checksum(src_ip, dst_ip, &seg);
    seg[16..18].copy_from_slice(&csum.to_be_bytes());
    let mut frames =
        build_ipv4_eth_frames(dst_mac, src_mac, src_ip, dst_ip, IP_PROTO_TCP, &seg, ip_id);
    frames.pop().unwrap_or_default()
}

fn enqueue_uml_frame(queue: &mut VecDeque<Vec<u8>>, frame: Vec<u8>) {
    if !frame.is_empty() && queue.len() < MAX_PENDING_UML_TX {
        queue.push_back(frame);
    }
}

fn flush_uml_tx(uml_fd: RawFd, queue: &mut VecDeque<Vec<u8>>) {
    while let Some(front) = queue.front() {
        let rc = unsafe {
            libc::send(
                uml_fd,
                front.as_ptr().cast(),
                front.len(),
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
            )
        };
        if rc >= 0 {
            queue.pop_front();
            continue;
        }
        let err = io::Error::last_os_error();
        match err.raw_os_error() {
            Some(libc::EINTR) => continue,
            Some(libc::EAGAIN) | Some(libc::ENOBUFS) => break,
            _ => {
                queue.pop_front();
            }
        }
    }
}

fn drain_smoltcp_tx(
    device: &mut IpQueueDevice,
    cfg: &UmlNetConfig,
    pending_uml_tx: &mut VecDeque<Vec<u8>>,
) {
    while let Some(ip_pkt) = device.tx_queue.pop_front() {
        enqueue_uml_frame(
            pending_uml_tx,
            wrap_ipv4_in_eth(cfg.guest_mac, cfg.gateway_mac, &ip_pkt),
        );
    }
}

fn is_udp_rebind_error(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(
            libc::ENETUNREACH
                | libc::ENETDOWN
                | libc::ENETRESET
                | libc::EHOSTUNREACH
                | libc::EPERM
                | libc::EINVAL
                | libc::EADDRNOTAVAIL
        )
    )
}

fn open_unbound_udp() -> io::Result<UdpSocket> {
    let sock = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))?;
    sock.set_nonblocking(true)?;
    Ok(sock)
}

fn open_icmp_dgram_socket() -> Option<OwnedFd> {
    let fd = unsafe {
        libc::socket(
            libc::AF_INET,
            libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            libc::IPPROTO_ICMP,
        )
    };
    if fd < 0 {
        return None;
    }
    Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_nonblocking_tcp_connect(dst_ip: Ipv4Addr, dst_port: u16) -> Result<(OwnedFd, bool), ()> {
    let raw = unsafe {
        libc::socket(
            libc::AF_INET,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        )
    };
    if raw < 0 {
        return Err(());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let one: libc::c_int = 1;
    unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::IPPROTO_TCP,
            libc::TCP_NODELAY,
            (&one as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
    let mut addr: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    addr.sin_family = libc::AF_INET as libc::sa_family_t;
    addr.sin_port = dst_port.to_be();
    addr.sin_addr.s_addr = u32::from_ne_bytes(dst_ip.octets());

    let rc = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&addr as *const libc::sockaddr_in).cast(),
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        )
    };
    if rc == 0 {
        return Ok((fd, true));
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EINPROGRESS) {
        return Ok((fd, false));
    }
    Err(())
}

fn bind_forward_listener(bind_ip: Ipv4Addr, target: &ForwardTarget) -> Option<ListenerEntry> {
    let addr = SocketAddrV4::new(bind_ip, target.host_port);
    let listener = TcpListener::bind(addr).ok()?;
    if listener.set_nonblocking(true).is_err() {
        return None;
    }
    let one: libc::c_int = 1;
    unsafe {
        libc::setsockopt(
            listener.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_REUSEADDR,
            (&one as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
    Some(ListenerEntry {
        listener,
        bind_ip,
        host_port: target.host_port,
        target_ip: target.target_ip,
        target_port: target.target_port,
    })
}

fn reconcile_listeners(current: &mut Vec<ListenerEntry>, targets: &[ForwardTarget], lan_expose: bool) {
    let bind_ip = if lan_expose {
        Ipv4Addr::UNSPECIFIED
    } else {
        Ipv4Addr::LOCALHOST
    };
    // Drop removed or changed listeners first so rebinding the same port never hits EADDRINUSE.
    current.retain(|entry| {
        entry.bind_ip == bind_ip
            && targets.iter().any(|t| {
                t.host_port == entry.host_port
                    && t.target_ip == entry.target_ip
                    && t.target_port == entry.target_port
            })
    });
    for target in targets {
        let already = current.iter().any(|entry| {
            entry.bind_ip == bind_ip
                && entry.host_port == target.host_port
                && entry.target_ip == target.target_ip
                && entry.target_port == target.target_port
        });
        if !already {
            if let Some(entry) = bind_forward_listener(bind_ip, target) {
                current.push(entry);
            }
        }
    }
}

fn allocate_ephemeral_port(
    cursor: &mut u16,
    gateway_ip: Ipv4Addr,
    guest_ip: Ipv4Addr,
    guest_port: u16,
    active_tcp: &HashMap<TcpTuple, TcpConn>,
) -> u16 {
    for _ in 0..20_000 {
        let p = *cursor;
        *cursor = if *cursor >= 60_000 { 40_000 } else { *cursor + 1 };
        let tuple = TcpTuple {
            guest_ip,
            guest_port,
            remote_ip: gateway_ip,
            remote_port: p,
        };
        if !active_tcp.contains_key(&tuple) {
            return p;
        }
    }
    *cursor
}

#[allow(clippy::too_many_arguments)]
fn promote_tcp_conn(
    host_fd: OwnedFd,
    saved_syn_ip: Vec<u8>,
    tuple: TcpTuple,
    active_tcp: &mut HashMap<TcpTuple, TcpConn>,
    sockets: &mut SocketSet<'_>,
    device: &mut IpQueueDevice,
    iface: &mut Interface,
    cfg: &UmlNetConfig,
    pending_uml_tx: &mut VecDeque<Vec<u8>>,
    start_time: Instant,
) {
    if active_tcp.contains_key(&tuple) || active_tcp.len() >= MAX_TCP_CONNS {
        return;
    }
    let mut sock = TcpSocket::new(
        SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]),
        SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]),
    );
    sock.set_nagle_enabled(false);
    sock.set_timeout(Some(SmolDuration::from_secs(60)));
    sock.set_keep_alive(Some(SmolDuration::from_secs(20)));
    if sock
        .listen(IpListenEndpoint {
            addr: Some(IpAddress::Ipv4(tuple.remote_ip)),
            port: tuple.remote_port,
        })
        .is_err()
    {
        return;
    }
    let handle = sockets.add(sock);
    active_tcp.insert(
        tuple,
        TcpConn {
            handle,
            host_fd,
            established: false,
            host_eof: false,
            guest_eof_sent: false,
            pending_to_host: Vec::new(),
            pending_off: 0,
            dead: false,
        },
    );
    device.rx_queue.push_back(saved_syn_ip);
    let _ = iface.poll(smol_now(start_time), device, sockets);
    drain_smoltcp_tx(device, cfg, pending_uml_tx);
}

fn send_host_buf(fd: RawFd, data: &[u8]) -> Result<usize, io::Error> {
    let rc = unsafe { libc::send(fd, data.as_ptr().cast(), data.len(), libc::MSG_NOSIGNAL) };
    if rc >= 0 {
        Ok(rc as usize)
    } else {
        Err(io::Error::last_os_error())
    }
}

fn run_bridge_loop(
    uml_fd: OwnedFd,
    cfg: UmlNetConfig,
    stop_flag: Arc<AtomicBool>,
    net_epoch: Arc<AtomicU64>,
    fwd_epoch: Arc<AtomicU64>,
    desired_forwards: Arc<Mutex<(Vec<ForwardTarget>, bool)>>,
    wake_fd: Arc<OwnedFd>,
) {
    let start_time = Instant::now();
    let mut device = IpQueueDevice::new();
    let mut iface = Interface::new(
        SmolConfig::new(HardwareAddress::Ip),
        &mut device,
        smol_now(start_time),
    );
    iface.set_any_ip(true);
    iface.update_ip_addrs(|addrs| {
        let _ = addrs.push(IpCidr::new(IpAddress::Ipv4(cfg.gateway_ip), 24));
    });
    let _ = iface.routes_mut().add_default_ipv4_route(cfg.gateway_ip);

    let mut sockets = SocketSet::new(vec![]);
    let mut udp_flows: HashMap<u16, UdpFlow> = HashMap::new();
    let mut icmp_flows: HashMap<u16, IcmpFlow> = HashMap::new();
    let mut pending_tcp: HashMap<TcpTuple, PendingTcp> = HashMap::new();
    let mut active_tcp: HashMap<TcpTuple, TcpConn> = HashMap::new();
    let mut listeners: Vec<ListenerEntry> = Vec::new();
    reconcile_listeners(&mut listeners, &cfg.port_forwards, cfg.lan_expose);
    let mut last_fwd_epoch = fwd_epoch.load(Ordering::SeqCst);
    let mut pending_uml_tx: VecDeque<Vec<u8>> = VecDeque::new();
    let mut ip_id: u16 = 1;
    let mut ephem_cursor: u16 = 40_000;
    let mut last_epoch = net_epoch.load(Ordering::SeqCst);
    let mut rx_buf = vec![0u8; 65_536];
    let mut pollfds: Vec<libc::pollfd> = Vec::with_capacity(64);
    let mut tags: Vec<PollTag> = Vec::with_capacity(64);

    while !stop_flag.load(Ordering::SeqCst) {
        let cur_fwd_epoch = fwd_epoch.load(Ordering::SeqCst);
        if cur_fwd_epoch != last_fwd_epoch {
            last_fwd_epoch = cur_fwd_epoch;
            if let Ok(guard) = desired_forwards.lock() {
                reconcile_listeners(&mut listeners, &guard.0, guard.1);
            }
        }
        let cur_epoch = net_epoch.load(Ordering::SeqCst);
        if cur_epoch != last_epoch {
            last_epoch = cur_epoch;
            for flow in udp_flows.values_mut() {
                if let Ok(new_sock) = open_unbound_udp() {
                    flow.host_sock = new_sock;
                    flow.bound_net_epoch = cur_epoch;
                }
            }
            icmp_flows.clear();
            let stale_keys: Vec<TcpTuple> = pending_tcp
                .iter()
                .filter(|(_, p)| !p.is_loopback)
                .map(|(k, _)| *k)
                .collect();
            for key in stale_keys {
                if let Some(p) = pending_tcp.remove(&key) {
                    let syn_seq = parse_syn_seq(&p.saved_syn_ip);
                    enqueue_uml_frame(
                        &mut pending_uml_tx,
                        build_tcp_rst_eth_frame(
                            cfg.guest_mac,
                            cfg.gateway_mac,
                            key.remote_ip,
                            key.remote_port,
                            key.guest_ip,
                            key.guest_port,
                            syn_seq.wrapping_add(1),
                            &mut ip_id,
                        ),
                    );
                }
            }
        }

        // Flush any queued frames toward UML before sleeping in poll()
        if !pending_uml_tx.is_empty() {
            flush_uml_tx(uml_fd.as_raw_fd(), &mut pending_uml_tx);
        }

        let now = smol_now(start_time);
        let timeout_ms: libc::c_int = iface
            .poll_delay(now, &sockets)
            .map(|d| d.total_millis().clamp(1, 1000) as libc::c_int)
            .unwrap_or(1000);

        pollfds.clear();
        tags.clear();

        let uml_events = libc::POLLIN
            | if !pending_uml_tx.is_empty() {
                libc::POLLOUT
            } else {
                0
            };
        pollfds.push(libc::pollfd {
            fd: uml_fd.as_raw_fd(),
            events: uml_events,
            revents: 0,
        });
        tags.push(PollTag::Uml);

        pollfds.push(libc::pollfd {
            fd: wake_fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        tags.push(PollTag::Wake);

        for (idx, l) in listeners.iter().enumerate() {
            pollfds.push(libc::pollfd {
                fd: l.listener.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            tags.push(PollTag::Listener(idx));
        }

        for (&guest_port, flow) in &udp_flows {
            pollfds.push(libc::pollfd {
                fd: flow.host_sock.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            tags.push(PollTag::Udp(guest_port));
        }

        for (&icmp_id, flow) in &icmp_flows {
            pollfds.push(libc::pollfd {
                fd: flow.fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            tags.push(PollTag::Icmp(icmp_id));
        }

        for (&tuple, p) in &pending_tcp {
            pollfds.push(libc::pollfd {
                fd: p.host_fd.as_raw_fd(),
                events: libc::POLLOUT,
                revents: 0,
            });
            tags.push(PollTag::PendingTcp(tuple));
        }

        for (&tuple, conn) in &active_tcp {
            let sock = sockets.get::<TcpSocket>(conn.handle);
            let mut ev: i16 = 0;
            if !conn.host_eof && sock.can_send() {
                ev |= libc::POLLIN;
            }
            if conn.pending_off < conn.pending_to_host.len() {
                ev |= libc::POLLOUT;
            }
            if ev != 0 {
                pollfds.push(libc::pollfd {
                    fd: conn.host_fd.as_raw_fd(),
                    events: ev,
                    revents: 0,
                });
                tags.push(PollTag::ActiveTcp(tuple));
            }
        }

        let rc = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, timeout_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            break;
        }

        if stop_flag.load(Ordering::SeqCst) {
            break;
        }

        let mut uml_closed = false;
        let mut smol_dirty = false;

        for (pfd, tag) in pollfds.iter().zip(tags.iter()) {
            let rev = pfd.revents;
            if rev == 0 {
                continue;
            }
            match *tag {
                PollTag::Wake => {
                    drain_eventfd(wake_fd.as_raw_fd());
                }
                PollTag::Uml => {
                    if (rev & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0
                        && (rev & libc::POLLIN) == 0
                    {
                        uml_closed = true;
                        break;
                    }
                    if (rev & libc::POLLOUT) != 0 {
                        flush_uml_tx(uml_fd.as_raw_fd(), &mut pending_uml_tx);
                    }
                    if (rev & libc::POLLIN) != 0 {
                        loop {
                            let n = unsafe {
                                libc::recv(
                                    uml_fd.as_raw_fd(),
                                    rx_buf.as_mut_ptr().cast(),
                                    rx_buf.len(),
                                    libc::MSG_DONTWAIT,
                                )
                            };
                            if n > 0 {
                                let frame = &rx_buf[..n as usize];
                                if handle_guest_frame(
                                    frame,
                                    &cfg,
                                    last_epoch,
                                    &mut udp_flows,
                                    &mut icmp_flows,
                                    &mut pending_tcp,
                                    &mut active_tcp,
                                    &mut sockets,
                                    &mut device,
                                    &mut iface,
                                    &mut pending_uml_tx,
                                    &mut ip_id,
                                    start_time,
                                ) {
                                    smol_dirty = true;
                                }
                            } else if n == 0 {
                                uml_closed = true;
                                break;
                            } else {
                                let err = io::Error::last_os_error();
                                match err.raw_os_error() {
                                    Some(libc::EINTR) => continue,
                                    Some(libc::EAGAIN) => break,
                                    _ => {
                                        uml_closed = true;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                PollTag::Listener(idx) => {
                    let entry = &listeners[idx];
                    loop {
                        match entry.listener.accept() {
                            Ok((stream, _peer)) => {
                                if active_tcp.len() >= MAX_TCP_CONNS {
                                    drop(stream);
                                    continue;
                                }
                                if stream.set_nonblocking(true).is_err()
                                    || stream.set_nodelay(true).is_err()
                                {
                                    drop(stream);
                                    continue;
                                }
                                let host_fd: OwnedFd = stream.into();
                                let dest_ip = entry.target_ip.unwrap_or(cfg.guest_ip);
                                let dest_port = entry.target_port;
                                let ephem = allocate_ephemeral_port(
                                    &mut ephem_cursor,
                                    cfg.gateway_ip,
                                    dest_ip,
                                    dest_port,
                                    &active_tcp,
                                );
                                let mut sock = TcpSocket::new(
                                    SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]),
                                    SocketBuffer::new(vec![0u8; TCP_BUF_SIZE]),
                                );
                                sock.set_nagle_enabled(false);
                                sock.set_timeout(Some(SmolDuration::from_secs(60)));
                                sock.set_keep_alive(Some(SmolDuration::from_secs(20)));
                                if sock
                                    .connect(
                                        iface.context(),
                                        IpEndpoint::new(IpAddress::Ipv4(dest_ip), dest_port),
                                        IpListenEndpoint {
                                            addr: Some(IpAddress::Ipv4(cfg.gateway_ip)),
                                            port: ephem,
                                        },
                                    )
                                    .is_ok()
                                {
                                    let handle = sockets.add(sock);
                                    let tuple = TcpTuple {
                                        guest_ip: dest_ip,
                                        guest_port: dest_port,
                                        remote_ip: cfg.gateway_ip,
                                        remote_port: ephem,
                                    };
                                    active_tcp.insert(
                                        tuple,
                                        TcpConn {
                                            handle,
                                            host_fd,
                                            established: false,
                                            host_eof: false,
                                            guest_eof_sent: false,
                                            pending_to_host: Vec::new(),
                                            pending_off: 0,
                                            dead: false,
                                        },
                                    );
                                    smol_dirty = true;
                                }
                            }
                            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                            Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                            Err(_) => break,
                        }
                    }
                }
                PollTag::Udp(guest_port) => {
                    if let Some(flow) = udp_flows.get_mut(&guest_port) {
                        loop {
                            match flow.host_sock.recv_from(&mut rx_buf) {
                                Ok((n, src)) => {
                                    flow.last_active = Instant::now();
                                    let std::net::SocketAddr::V4(src_v4) = src else {
                                        continue;
                                    };
                                    let reply_ip = if *src_v4.ip() == Ipv4Addr::LOCALHOST
                                        && flow.gateway_reply_ports.contains(&src_v4.port())
                                    {
                                        cfg.gateway_ip
                                    } else {
                                        *src_v4.ip()
                                    };
                                    for frame in build_udp_eth_frames(
                                        cfg.guest_mac,
                                        cfg.gateway_mac,
                                        reply_ip,
                                        src_v4.port(),
                                        cfg.guest_ip,
                                        guest_port,
                                        &rx_buf[..n],
                                        &mut ip_id,
                                    ) {
                                        enqueue_uml_frame(&mut pending_uml_tx, frame);
                                    }
                                }
                                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                                Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                                Err(_) => break,
                            }
                        }
                    }
                }
                PollTag::Icmp(guest_icmp_id) => {
                    if let Some(flow) = icmp_flows.get_mut(&guest_icmp_id) {
                        loop {
                            let mut peer_addr: libc::sockaddr_in = unsafe { std::mem::zeroed() };
                            let mut peer_len =
                                std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
                            let n = unsafe {
                                libc::recvfrom(
                                    flow.fd.as_raw_fd(),
                                    rx_buf.as_mut_ptr().cast(),
                                    rx_buf.len(),
                                    libc::MSG_DONTWAIT,
                                    (&mut peer_addr as *mut libc::sockaddr_in).cast(),
                                    &mut peer_len,
                                )
                            };
                            if n >= 8 {
                                flow.last_active = Instant::now();
                                let reply = &mut rx_buf[..n as usize];
                                if reply[0] == 0 {
                                    reply[2] = 0;
                                    reply[3] = 0;
                                    reply[4..6].copy_from_slice(&guest_icmp_id.to_be_bytes());
                                    let csum = internet_checksum(reply);
                                    reply[2..4].copy_from_slice(&csum.to_be_bytes());
                                    let src_ip = Ipv4Addr::from(peer_addr.sin_addr.s_addr.to_ne_bytes());
                                    for frame in build_ipv4_eth_frames(
                                        cfg.guest_mac,
                                        cfg.gateway_mac,
                                        src_ip,
                                        cfg.guest_ip,
                                        IP_PROTO_ICMP,
                                        reply,
                                        &mut ip_id,
                                    ) {
                                        enqueue_uml_frame(&mut pending_uml_tx, frame);
                                    }
                                }
                            } else if n < 0 {
                                let err = io::Error::last_os_error();
                                match err.raw_os_error() {
                                    Some(libc::EINTR) => continue,
                                    Some(libc::EAGAIN) => break,
                                    _ => break,
                                }
                            } else {
                                break;
                            }
                        }
                    }
                }
                PollTag::PendingTcp(tuple) => {
                    if let Some(p) = pending_tcp.remove(&tuple) {
                        let mut so_err: libc::c_int = 0;
                        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
                        let grc = unsafe {
                            libc::getsockopt(
                                p.host_fd.as_raw_fd(),
                                libc::SOL_SOCKET,
                                libc::SO_ERROR,
                                (&mut so_err as *mut libc::c_int).cast(),
                                &mut len,
                            )
                        };
                        if grc == 0 && so_err == 0 {
                            promote_tcp_conn(
                                p.host_fd,
                                p.saved_syn_ip,
                                p.tuple,
                                &mut active_tcp,
                                &mut sockets,
                                &mut device,
                                &mut iface,
                                &cfg,
                                &mut pending_uml_tx,
                                start_time,
                            );
                        } else {
                            let syn_seq = parse_syn_seq(&p.saved_syn_ip);
                            enqueue_uml_frame(
                                &mut pending_uml_tx,
                                build_tcp_rst_eth_frame(
                                    cfg.guest_mac,
                                    cfg.gateway_mac,
                                    tuple.remote_ip,
                                    tuple.remote_port,
                                    tuple.guest_ip,
                                    tuple.guest_port,
                                    syn_seq.wrapping_add(1),
                                    &mut ip_id,
                                ),
                            );
                        }
                    }
                }
                PollTag::ActiveTcp(tuple) => {
                    if let Some(conn) = active_tcp.get_mut(&tuple) {
                        let sock = sockets.get_mut::<TcpSocket>(conn.handle);
                        if (rev & libc::POLLOUT) != 0 && conn.pending_off < conn.pending_to_host.len()
                        {
                            match send_host_buf(
                                conn.host_fd.as_raw_fd(),
                                &conn.pending_to_host[conn.pending_off..],
                            ) {
                                Ok(sent) => {
                                    conn.pending_off += sent;
                                    if conn.pending_off >= conn.pending_to_host.len() {
                                        conn.pending_to_host.clear();
                                        conn.pending_off = 0;
                                    }
                                }
                                Err(ref e)
                                    if e.kind() == io::ErrorKind::WouldBlock
                                        || e.kind() == io::ErrorKind::Interrupted => {}
                                Err(_) => {
                                    sock.abort();
                                    conn.dead = true;
                                }
                            }
                        }
                        if !conn.dead && !conn.host_eof && sock.can_send() && (rev & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0 {
                            let avail = sock.send_capacity().saturating_sub(sock.send_queue());
                            let want = avail.min(16_384).min(rx_buf.len());
                            if want > 0 {
                                let n = unsafe {
                                    libc::recv(
                                        conn.host_fd.as_raw_fd(),
                                        rx_buf.as_mut_ptr().cast(),
                                        want,
                                        libc::MSG_DONTWAIT,
                                    )
                                };
                                if n > 0 {
                                    let _ = sock.send_slice(&rx_buf[..n as usize]);
                                    smol_dirty = true;
                                } else if n == 0 {
                                    conn.host_eof = true;
                                    sock.close();
                                    smol_dirty = true;
                                } else {
                                    let err = io::Error::last_os_error();
                                    match err.kind() {
                                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted => {}
                                        _ => {
                                            sock.abort();
                                            conn.dead = true;
                                            smol_dirty = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if uml_closed {
            break;
        }

        // Poll smoltcp whenever ingress/host-read/timers need stepping
        let _ = iface.poll(smol_now(start_time), &mut device, &mut sockets);
        drain_smoltcp_tx(&mut device, &cfg, &mut pending_uml_tx);

        // Pump guest -> host TCP data and half-close / reap completed connections
        let mut to_remove = Vec::new();
        for (&tuple, conn) in &mut active_tcp {
            let sock = sockets.get_mut::<TcpSocket>(conn.handle);
            while !conn.dead && conn.pending_off >= conn.pending_to_host.len() && sock.can_recv() {
                match sock.recv_slice(&mut rx_buf[..16_384]) {
                    Ok(0) => break,
                    Ok(n) => {
                        match send_host_buf(conn.host_fd.as_raw_fd(), &rx_buf[..n]) {
                            Ok(sent) if sent == n => {}
                            Ok(sent) => {
                                conn.pending_to_host.clear();
                                conn.pending_to_host.extend_from_slice(&rx_buf[sent..n]);
                                conn.pending_off = 0;
                                break;
                            }
                            Err(ref e)
                                if e.kind() == io::ErrorKind::WouldBlock
                                    || e.kind() == io::ErrorKind::Interrupted =>
                            {
                                conn.pending_to_host.clear();
                                conn.pending_to_host.extend_from_slice(&rx_buf[..n]);
                                conn.pending_off = 0;
                                break;
                            }
                            Err(_) => {
                                sock.abort();
                                conn.dead = true;
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            if sock.state() == TcpState::Established || sock.may_recv() {
                conn.established = true;
            }
            if !conn.dead
                && conn.established
                && !sock.may_recv()
                && conn.pending_off >= conn.pending_to_host.len()
                && !conn.guest_eof_sent
            {
                unsafe {
                    libc::shutdown(conn.host_fd.as_raw_fd(), libc::SHUT_WR);
                }
                conn.guest_eof_sent = true;
            }
            if conn.dead || sock.state() == TcpState::Closed {
                to_remove.push(tuple);
            }
        }
        if smol_dirty || !to_remove.is_empty() {
            let _ = iface.poll(smol_now(start_time), &mut device, &mut sockets);
            drain_smoltcp_tx(&mut device, &cfg, &mut pending_uml_tx);
        }
        for tuple in to_remove {
            if let Some(conn) = active_tcp.remove(&tuple) {
                sockets.remove(conn.handle);
            }
        }

        // Expire idle UDP, ICMP, and pending TCP entries
        let now_inst = Instant::now();
        udp_flows.retain(|_, f| now_inst.duration_since(f.last_active) < Duration::from_secs(UDP_IDLE_SECS));
        icmp_flows.retain(|_, f| now_inst.duration_since(f.last_active) < Duration::from_secs(ICMP_IDLE_SECS));
        let timed_out_pending: Vec<TcpTuple> = pending_tcp
            .iter()
            .filter(|(_, p)| {
                now_inst.duration_since(p.started_at) >= Duration::from_secs(PENDING_TCP_TIMEOUT_SECS)
            })
            .map(|(k, _)| *k)
            .collect();
        for key in timed_out_pending {
            if let Some(p) = pending_tcp.remove(&key) {
                let syn_seq = parse_syn_seq(&p.saved_syn_ip);
                enqueue_uml_frame(
                    &mut pending_uml_tx,
                    build_tcp_rst_eth_frame(
                        cfg.guest_mac,
                        cfg.gateway_mac,
                        key.remote_ip,
                        key.remote_port,
                        key.guest_ip,
                        key.guest_port,
                        syn_seq.wrapping_add(1),
                        &mut ip_id,
                    ),
                );
            }
        }

        if !pending_uml_tx.is_empty() {
            flush_uml_tx(uml_fd.as_raw_fd(), &mut pending_uml_tx);
        }
    }
}

fn parse_syn_seq(ip_pkt: &[u8]) -> u32 {
    if ip_pkt.len() < IPV4_HLEN + 8 {
        return 0;
    }
    let ihl = ((ip_pkt[0] & 0x0f) as usize) * 4;
    if ihl < IPV4_HLEN || ip_pkt.len() < ihl + 8 {
        return 0;
    }
    u32::from_be_bytes([
        ip_pkt[ihl + 4],
        ip_pkt[ihl + 5],
        ip_pkt[ihl + 6],
        ip_pkt[ihl + 7],
    ])
}

#[allow(clippy::too_many_arguments)]
fn handle_guest_frame(
    frame: &[u8],
    cfg: &UmlNetConfig,
    cur_epoch: u64,
    udp_flows: &mut HashMap<u16, UdpFlow>,
    icmp_flows: &mut HashMap<u16, IcmpFlow>,
    pending_tcp: &mut HashMap<TcpTuple, PendingTcp>,
    active_tcp: &mut HashMap<TcpTuple, TcpConn>,
    sockets: &mut SocketSet<'_>,
    device: &mut IpQueueDevice,
    iface: &mut Interface,
    pending_uml_tx: &mut VecDeque<Vec<u8>>,
    ip_id: &mut u16,
    start_time: Instant,
) -> bool {
    if frame.len() < ETH_HLEN {
        return false;
    }
    let eth_type = u16::from_be_bytes([frame[12], frame[13]]);
    match eth_type {
        ETH_TYPE_ARP => {
            if frame.len() < 42 {
                return false;
            }
            let htype = u16::from_be_bytes([frame[14], frame[15]]);
            let ptype = u16::from_be_bytes([frame[16], frame[17]]);
            let hlen = frame[18];
            let plen = frame[19];
            let oper = u16::from_be_bytes([frame[20], frame[21]]);
            if htype == 1 && ptype == ETH_TYPE_IPV4 && hlen == 6 && plen == 4 && oper == 1 {
                let mut sha = [0u8; 6];
                sha.copy_from_slice(&frame[22..28]);
                let spa = Ipv4Addr::new(frame[28], frame[29], frame[30], frame[31]);
                let tpa = Ipv4Addr::new(frame[38], frame[39], frame[40], frame[41]);
                if tpa == cfg.gateway_ip {
                    let reply = build_arp_reply(sha, spa, cfg.gateway_mac, cfg.gateway_ip);
                    enqueue_uml_frame(pending_uml_tx, reply.to_vec());
                }
            }
            false
        }
        ETH_TYPE_IPV4 => {
            let ip_raw = &frame[ETH_HLEN..];
            if ip_raw.len() < IPV4_HLEN || (ip_raw[0] >> 4) != 4 {
                return false;
            }
            let ihl = ((ip_raw[0] & 0x0f) as usize) * 4;
            if ihl < IPV4_HLEN || ip_raw.len() < ihl {
                return false;
            }
            let total_len = u16::from_be_bytes([ip_raw[2], ip_raw[3]]) as usize;
            if total_len < ihl || total_len > ip_raw.len() {
                return false;
            }
            let ip = &ip_raw[..total_len];
            let proto = ip[9];
            let src_ip = Ipv4Addr::new(ip[12], ip[13], ip[14], ip[15]);
            let dst_ip = Ipv4Addr::new(ip[16], ip[17], ip[18], ip[19]);
            let l4 = &ip[ihl..];

            match proto {
                IP_PROTO_UDP => {
                    handle_guest_udp(src_ip, dst_ip, l4, cfg, cur_epoch, udp_flows);
                    false
                }
                IP_PROTO_ICMP => {
                    handle_guest_icmp(
                        src_ip,
                        dst_ip,
                        l4,
                        cfg,
                        icmp_flows,
                        pending_uml_tx,
                        ip_id,
                    );
                    false
                }
                IP_PROTO_TCP => handle_guest_tcp(
                    ip,
                    src_ip,
                    dst_ip,
                    l4,
                    cfg,
                    pending_tcp,
                    active_tcp,
                    sockets,
                    device,
                    iface,
                    pending_uml_tx,
                    ip_id,
                    start_time,
                ),
                _ => false,
            }
        }
        _ => false,
    }
}

fn handle_guest_udp(
    _src_ip: Ipv4Addr,
    dst_ip: Ipv4Addr,
    l4: &[u8],
    cfg: &UmlNetConfig,
    cur_epoch: u64,
    udp_flows: &mut HashMap<u16, UdpFlow>,
) {
    if l4.len() < 8 {
        return;
    }
    let src_port = u16::from_be_bytes([l4[0], l4[1]]);
    let dst_port = u16::from_be_bytes([l4[2], l4[3]]);
    let udp_len = u16::from_be_bytes([l4[4], l4[5]]) as usize;
    if udp_len < 8 || udp_len > l4.len() || dst_port == 0 {
        return;
    }
    if should_drop_udp_or_icmp_dst(dst_ip, cfg) {
        return;
    }
    let payload = &l4[8..udp_len];
    let host_dst_ip = if dst_ip == cfg.gateway_ip {
        Ipv4Addr::LOCALHOST
    } else {
        dst_ip
    };

    if !udp_flows.contains_key(&src_port) {
        if udp_flows.len() >= MAX_UDP_FLOWS {
            if let Some(oldest_port) = udp_flows
                .iter()
                .min_by_key(|(_, f)| f.last_active)
                .map(|(&p, _)| p)
            {
                udp_flows.remove(&oldest_port);
            }
        }
        let Ok(sock) = open_unbound_udp() else {
            return;
        };
        udp_flows.insert(
            src_port,
            UdpFlow {
                host_sock: sock,
                gateway_reply_ports: HashSet::new(),
                bound_net_epoch: cur_epoch,
                last_active: Instant::now(),
            },
        );
    }

    let Some(flow) = udp_flows.get_mut(&src_port) else {
        return;
    };
    flow.last_active = Instant::now();
    if dst_ip == cfg.gateway_ip {
        flow.gateway_reply_ports.insert(dst_port);
    }
    if flow.bound_net_epoch != cur_epoch {
        if let Ok(new_sock) = open_unbound_udp() {
            flow.host_sock = new_sock;
            flow.bound_net_epoch = cur_epoch;
        }
    }

    let target = SocketAddrV4::new(host_dst_ip, dst_port);
    if let Err(err) = flow.host_sock.send_to(payload, target) {
        if is_udp_rebind_error(&err) {
            if let Ok(new_sock) = open_unbound_udp() {
                flow.host_sock = new_sock;
                flow.bound_net_epoch = cur_epoch;
                let _ = flow.host_sock.send_to(payload, target);
            }
        }
    }
}

fn handle_guest_icmp(
    src_ip: Ipv4Addr,
    dst_ip: Ipv4Addr,
    l4: &[u8],
    cfg: &UmlNetConfig,
    icmp_flows: &mut HashMap<u16, IcmpFlow>,
    pending_uml_tx: &mut VecDeque<Vec<u8>>,
    ip_id: &mut u16,
) {
    if l4.len() < 8 {
        return;
    }
    let icmp_type = l4[0];
    let icmp_code = l4[1];
    if icmp_type != 8 || icmp_code != 0 {
        return;
    }
    if dst_ip == cfg.gateway_ip {
        let mut reply = l4.to_vec();
        reply[0] = 0;
        reply[1] = 0;
        reply[2] = 0;
        reply[3] = 0;
        let csum = internet_checksum(&reply);
        reply[2..4].copy_from_slice(&csum.to_be_bytes());
        for frame in build_ipv4_eth_frames(
            cfg.guest_mac,
            cfg.gateway_mac,
            cfg.gateway_ip,
            src_ip,
            IP_PROTO_ICMP,
            &reply,
            ip_id,
        ) {
            enqueue_uml_frame(pending_uml_tx, frame);
        }
        return;
    }
    if should_drop_udp_or_icmp_dst(dst_ip, cfg) {
        return;
    }
    let guest_icmp_id = u16::from_be_bytes([l4[4], l4[5]]);
    if !icmp_flows.contains_key(&guest_icmp_id) {
        if icmp_flows.len() >= MAX_ICMP_FLOWS {
            if let Some(oldest_id) = icmp_flows
                .iter()
                .min_by_key(|(_, f)| f.last_active)
                .map(|(&id, _)| id)
            {
                icmp_flows.remove(&oldest_id);
            }
        }
        let Some(fd) = open_icmp_dgram_socket() else {
            return;
        };
        icmp_flows.insert(
            guest_icmp_id,
            IcmpFlow {
                fd,
                last_active: Instant::now(),
            },
        );
    }
    if let Some(flow) = icmp_flows.get_mut(&guest_icmp_id) {
        flow.last_active = Instant::now();
        let mut addr: libc::sockaddr_in = unsafe { std::mem::zeroed() };
        addr.sin_family = libc::AF_INET as libc::sa_family_t;
        addr.sin_port = 0;
        addr.sin_addr.s_addr = u32::from_ne_bytes(dst_ip.octets());
        unsafe {
            libc::sendto(
                flow.fd.as_raw_fd(),
                l4.as_ptr().cast(),
                l4.len(),
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
                (&addr as *const libc::sockaddr_in).cast(),
                std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_guest_tcp(
    ip: &[u8],
    src_ip: Ipv4Addr,
    dst_ip: Ipv4Addr,
    l4: &[u8],
    cfg: &UmlNetConfig,
    pending_tcp: &mut HashMap<TcpTuple, PendingTcp>,
    active_tcp: &mut HashMap<TcpTuple, TcpConn>,
    sockets: &mut SocketSet<'_>,
    device: &mut IpQueueDevice,
    iface: &mut Interface,
    pending_uml_tx: &mut VecDeque<Vec<u8>>,
    ip_id: &mut u16,
    start_time: Instant,
) -> bool {
    if l4.len() < 20 {
        return false;
    }
    let src_port = u16::from_be_bytes([l4[0], l4[1]]);
    let dst_port = u16::from_be_bytes([l4[2], l4[3]]);
    let seq_num = u32::from_be_bytes([l4[4], l4[5], l4[6], l4[7]]);
    let flags = l4[13];
    let is_syn = (flags & 0x02) != 0;
    let is_ack = (flags & 0x10) != 0;
    let is_rst = (flags & 0x04) != 0;

    let tuple = TcpTuple {
        guest_ip: src_ip,
        guest_port: src_port,
        remote_ip: dst_ip,
        remote_port: dst_port,
    };

    if active_tcp.contains_key(&tuple) {
        device.rx_queue.push_back(ip.to_vec());
        return true;
    }

    if pending_tcp.contains_key(&tuple) {
        if is_rst {
            pending_tcp.remove(&tuple);
        }
        return false;
    }

    if !is_syn || is_ack || is_rst {
        return false;
    }

    let is_loopback = dst_ip == cfg.gateway_ip || dst_ip.is_loopback();
    let disallowed = dst_ip.is_multicast()
        || dst_ip.is_broadcast()
        || dst_ip.is_unspecified()
        || is_subnet_broadcast(dst_ip, cfg.guest_ip)
        || (cfg.isolate_host_loopback && is_loopback)
        || active_tcp.len() >= MAX_TCP_CONNS;

    if disallowed {
        enqueue_uml_frame(
            pending_uml_tx,
            build_tcp_rst_eth_frame(
                cfg.guest_mac,
                cfg.gateway_mac,
                dst_ip,
                dst_port,
                src_ip,
                src_port,
                seq_num.wrapping_add(1),
                ip_id,
            ),
        );
        return false;
    }

    let host_dst_ip = if dst_ip == cfg.gateway_ip {
        Ipv4Addr::LOCALHOST
    } else {
        dst_ip
    };

    match open_nonblocking_tcp_connect(host_dst_ip, dst_port) {
        Ok((host_fd, true)) => {
            promote_tcp_conn(
                host_fd,
                ip.to_vec(),
                tuple,
                active_tcp,
                sockets,
                device,
                iface,
                cfg,
                pending_uml_tx,
                start_time,
            );
            false
        }
        Ok((host_fd, false)) => {
            pending_tcp.insert(
                tuple,
                PendingTcp {
                    host_fd,
                    saved_syn_ip: ip.to_vec(),
                    tuple,
                    is_loopback,
                    started_at: Instant::now(),
                },
            );
            false
        }
        Err(()) => {
            enqueue_uml_frame(
                pending_uml_tx,
                build_tcp_rst_eth_frame(
                    cfg.guest_mac,
                    cfg.gateway_mac,
                    dst_ip,
                    dst_port,
                    src_ip,
                    src_port,
                    seq_num.wrapping_add(1),
                    ip_id,
                ),
            );
            false
        }
    }
}
