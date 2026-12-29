/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `ifaddrs.h` and `net/if.h` (interface addresses and interface naming)

use crate::dyld::FunctionExports;
use crate::export_c_func;
use crate::libc::errno::{set_errno, ENXIO};
use crate::mem::{ConstPtr, MutPtr, SafeRead};
use crate::Environment;

// Mirrors the POSIX `struct ifaddrs` layout as seen by 32-bit ARM guests.
// All pointer fields are 4-byte guest pointers.
#[allow(non_camel_case_types)]
#[repr(C, packed)]
pub struct ifaddrs {
    /// Next node in the linked list (NULL = end).
    pub ifa_next: MutPtr<ifaddrs>,
    /// NUL-terminated interface name, e.g. "en0".
    pub ifa_name: ConstPtr<u8>,
    /// Interface flags (IFF_UP, IFF_LOOPBACK, …).
    pub ifa_flags: u32,
    /// Primary address (may be NULL).
    pub ifa_addr: u32, // guest ptr to sockaddr – typed as u32 to avoid pulling in socket types
    /// Netmask (may be NULL).
    pub ifa_netmask: u32,
    /// Broadcast or point-to-point destination address (may be NULL).
    pub ifa_broadaddr: u32,
    /// Protocol-specific data (may be NULL).
    pub ifa_data: u32,
}
// SAFETY: the struct is plain data; every field is either a scalar or a guest
// pointer that touchHLE's pointer type already validates.
unsafe impl SafeRead for ifaddrs {}

// ---------------------------------------------------------------------------
// getifaddrs / freeifaddrs
// ---------------------------------------------------------------------------

#[cfg(target_os = "ios")]
pub(crate) struct Wifi {
    pub ip: std::net::Ipv4Addr,
    pub netmask: std::net::Ipv4Addr,
    pub broadcast: Option<std::net::Ipv4Addr>,
    flags: u32,
}

#[cfg(target_os = "ios")]
pub(crate) fn wifi() -> Option<Wifi> {
    use ::libc::{freeifaddrs, getifaddrs, sockaddr, sockaddr_in, AF_INET, IFF_UP};
    use std::{ffi::CStr, net::Ipv4Addr};
    unsafe fn address(p: *const sockaddr) -> Option<Ipv4Addr> {
        if p.is_null() || (*p).sa_family as i32 != AF_INET {
            return None;
        }
        Some(Ipv4Addr::from(
            (*p.cast::<sockaddr_in>()).sin_addr.s_addr.to_ne_bytes(),
        ))
    }
    // Only expose active Wi-Fi. Cellular and VPN addresses stay private.
    unsafe {
        let mut head = std::ptr::null_mut();
        if getifaddrs(&mut head) != 0 {
            return None;
        }
        let mut result = None;
        let mut cursor = head;
        while let Some(entry) = cursor.as_ref() {
            cursor = entry.ifa_next;
            if entry.ifa_flags & IFF_UP as u32 == 0
                || entry.ifa_name.is_null()
                || CStr::from_ptr(entry.ifa_name).to_bytes() != b"en0"
            {
                continue;
            }
            if let (Some(ip), Some(netmask)) = (address(entry.ifa_addr), address(entry.ifa_netmask))
            {
                result = Some(Wifi {
                    ip,
                    netmask,
                    broadcast: address(entry.ifa_dstaddr),
                    flags: entry.ifa_flags,
                });
                break;
            }
        }
        freeifaddrs(head);
        result
    }
}

/// Return one contiguous allocation for the node, name and IPv4 addresses.
fn getifaddrs(env: &mut Environment, ifap: MutPtr<MutPtr<ifaddrs>>) -> i32 {
    if ifap.is_null() {
        return -1;
    }
    env.mem.write(ifap, MutPtr::null());
    #[cfg(target_os = "ios")]
    if env.options.network_access {
        if let Some(iface) = wifi() {
            let size = crate::mem::guest_size_of::<ifaddrs>();
            let block = env.mem.alloc(size + 4 + 3 * 16).cast::<u8>();
            let name = block + size;
            env.mem.bytes_at_mut(name, 4).copy_from_slice(b"en0\0");
            let mut store = |offset, ip: std::net::Ipv4Addr| {
                let ptr = name + offset;
                let mut bytes = [0u8; 16];
                bytes[0] = 16;
                bytes[1] = 2;
                bytes[4..8].copy_from_slice(&ip.octets());
                env.mem.bytes_at_mut(ptr, 16).copy_from_slice(&bytes);
                ptr.to_bits()
            };
            let node = ifaddrs {
                ifa_next: MutPtr::null(),
                ifa_name: name.cast_const(),
                ifa_flags: iface.flags,
                ifa_addr: store(4u32, iface.ip),
                ifa_netmask: store(20u32, iface.netmask),
                ifa_broadaddr: iface.broadcast.map_or(0, |ip| store(36u32, ip)),
                ifa_data: 0,
            };
            env.mem.write(block.cast(), node);
            env.mem.write(ifap, block.cast());
        }
    }
    0
}

fn freeifaddrs(_env: &mut Environment, _ifa: MutPtr<ifaddrs>) {
    #[cfg(target_os = "ios")]
    if !_ifa.is_null() {
        _env.mem.free(_ifa.cast());
    }
}

// ---------------------------------------------------------------------------
// net/if.h – interface index / name mapping
// (commonly used together with ifaddrs by network-aware apps)
// ---------------------------------------------------------------------------

/// Maximum length of an interface name including the NUL terminator.
const IF_NAMESIZE: usize = 16;

/// `unsigned int if_nametoindex(const char *ifname)`
///
/// Returns the index for the named interface, or 0 on error (per POSIX,
/// which also documents `errno` getting set to `ENXIO`). touchHLE
/// doesn't expose any host network interfaces to the guest, so the
/// answer is always "no such interface". Returning 0 silently is the
/// right behavior — apps that probe `en0` / `pdp_ip0` to detect Wi-Fi
/// vs cellular fall back to "offline" gracefully when this returns 0.
fn if_nametoindex(env: &mut Environment, ifname: ConstPtr<u8>) -> u32 {
    let name = env.mem.cstr_at_utf8(ifname).unwrap_or("<invalid>");
    log_dbg!(
        "if_nametoindex(\"{}\") => 0 (no host interfaces exposed to guest)",
        name
    );
    set_errno(env, ENXIO);
    0
}

/// `char *if_indextoname(unsigned int ifindex, char *ifname)`
///
/// Writes the name of interface `ifindex` into `ifname` (at least
/// `IF_NAMESIZE` bytes) and returns `ifname`, or NULL on error.
/// Stub: always returns NULL / ENXIO.
fn if_indextoname(env: &mut Environment, ifindex: u32, _ifname: MutPtr<u8>) -> MutPtr<u8> {
    log!(
        "TODO: if_indextoname({}) – returning NULL (not implemented)",
        ifindex
    );
    set_errno(env, ENXIO);
    MutPtr::null()
}

// `struct if_nameindex` used by if_nameindex() / if_freenameindex().
#[allow(non_camel_case_types)]
#[repr(C, packed)]
pub struct if_nameindex {
    pub if_index: u32,
    pub if_name: ConstPtr<u8>,
}
unsafe impl SafeRead for if_nameindex {}

/// `struct if_nameindex *if_nameindex(void)`
///
/// Returns an array of all interface name/index pairs terminated by an entry
/// with `if_index == 0` and `if_name == NULL`. Stub: returns NULL / EOPNOTSUPP.
fn if_nameindex(env: &mut Environment) -> MutPtr<if_nameindex> {
    log!("TODO: if_nameindex() – returning NULL (not implemented)");
    set_errno(env, 102 /* EOPNOTSUPP */);
    MutPtr::null()
}

/// `void if_freenameindex(struct if_nameindex *ptr)`
///
/// Frees the array returned by `if_nameindex`. No-op in the stub.
fn if_freenameindex(_env: &mut Environment, ptr: MutPtr<if_nameindex>) {
    if !ptr.is_null() {
        log!(
            "TODO: if_freenameindex({:#x}) – not allocated by us, ignoring",
            ptr.to_bits()
        );
    }
}

// ---------------------------------------------------------------------------
// Export table
// ---------------------------------------------------------------------------

pub const FUNCTIONS: FunctionExports = &[
    export_c_func!(getifaddrs(_)),
    export_c_func!(freeifaddrs(_)),
    export_c_func!(if_nametoindex(_)),
    export_c_func!(if_indextoname(_, _)),
    export_c_func!(if_nameindex()),
    export_c_func!(if_freenameindex(_)),
];
