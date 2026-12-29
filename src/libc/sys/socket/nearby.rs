/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0.
 * If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Translate only Modern Combat 2's discovery broadcast. Actual match traffic
//! uses the game's sockets and packet formats without modification.
use std::ffi::c_void;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

pub const PORT: u16 = 7891;
extern "C" {
    fn mc_start(port: u16) -> *mut c_void;
    fn mc_stop(handle: *mut c_void);
    fn mc_peers(handle: *mut c_void, ips: *mut u32, capacity: usize) -> usize;
}

pub struct Discovery(*mut c_void);
impl Discovery {
    pub fn new(host: bool) -> Self {
        log!("MC2 LAN: {}", if host { "advertising" } else { "browsing" });
        Self(unsafe { mc_start(if host { PORT } else { 0 }) })
    }

    pub fn query(&self, socket: &UdpSocket, packet: &[u8]) {
        let mut ips = [0; 32];
        let count = unsafe { mc_peers(self.0, ips.as_mut_ptr(), ips.len()) };
        if count == 0 {
            return;
        }
        let Some(iface) = crate::libc::ifaddrs::wifi() else {
            return;
        };
        let peers = &mut ips[..count];
        peers.sort_unstable();
        for (i, &ip) in peers.iter().enumerate() {
            if i > 0 && peers[i - 1] == ip {
                continue;
            }
            let addr = Ipv4Addr::from(ip);
            if addr.is_multicast()
                || addr.is_unspecified()
                || addr.is_loopback()
                || addr.is_broadcast()
            {
                continue;
            }
            // Restrict discovery to addresses on the local Wi-Fi subnet.
            let mask = u32::from(iface.netmask);
            if mask == 0 || ip & mask != u32::from(iface.ip) & mask || iface.broadcast == Some(addr)
            {
                continue;
            }
            // Simulators share the Mac's Wi-Fi IP. Use the local route so
            // the game can distinguish the other process from its own Wi-Fi address.
            #[cfg(target_abi = "sim")]
            let addr = if iface.ip == addr {
                Ipv4Addr::LOCALHOST
            } else {
                addr
            };
            log_once!("MC2 LAN: sending discovery to a local host");
            if let Err(e) = socket.send_to(packet, (addr, PORT)) {
                log!("MC2 LAN discovery failed: {}", e);
            }
        }
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        // The native side consumes the retained handle exactly once.
        unsafe { mc_stop(self.0) }
    }
}

pub fn is_search(address: SocketAddrV4, len: u32) -> bool {
    address.ip().is_broadcast() && address.port() == PORT && len == 4
}
