//! Destination-address policy shared by untrusted network input boundaries.
//!
//! This is a literal-address check, not DNS validation. Callers must also
//! enforce the policy for every resolved address and every redirect target.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Return true only for addresses that are not local, private, reserved, or
/// otherwise unsafe for an untrusted download destination.
pub fn is_public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_ipv4(address),
        IpAddr::V6(address) => is_public_ipv6(address),
    }
}

fn is_public_ipv4(address: Ipv4Addr) -> bool {
    let octets = address.octets();
    let documentation = (octets[0] == 192 && octets[1] == 0 && octets[2] == 2)
        || (octets[0] == 198 && octets[1] == 51 && octets[2] == 100)
        || (octets[0] == 203 && octets[1] == 0 && octets[2] == 113);
    let carrier_grading_nat = octets[0] == 100 && (64..=127).contains(&octets[1]);
    let protocol_assignments = octets[0] == 192 && octets[1] == 0 && octets[2] == 0;
    let benchmarking = octets[0] == 198 && (octets[1] == 18 || octets[1] == 19);
    let relay_anycast = octets[0] == 192 && octets[1] == 88 && octets[2] == 99;
    !address.is_private()
        && !address.is_loopback()
        && !address.is_link_local()
        && !address.is_broadcast()
        && !address.is_unspecified()
        && !address.is_multicast()
        && !documentation
        && !carrier_grading_nat
        && !protocol_assignments
        && !benchmarking
        && !relay_anycast
        && octets[0] != 0 // "this network" (0.0.0.0/8)
        && octets[0] < 240 // reserved class E
}

fn is_public_ipv6(address: Ipv6Addr) -> bool {
    // An IPv4-mapped address must be evaluated using IPv4 policy; otherwise
    // ::ffff:127.0.0.1 could bypass the IPv4 loopback check.
    if let Some(mapped) = address.to_ipv4_mapped() {
        return is_public_ipv4(mapped);
    }
    let segments = address.segments();
    let documentation = segments[0] == 0x2001 && segments[1] == 0x0db8;
    let site_local = segments[0] & 0xffc0 == 0xfec0;
    let teredo = segments[0] == 0x2001 && segments[1] == 0;
    let six_to_four = segments[0] == 0x2002;
    let nat64 = segments[0] == 0x0064 && segments[1] == 0xff9b && segments[2] == 0;
    let discard_only = segments[0] == 0x0100 && segments[1] == 0 && segments[2] == 0;
    // IPv4-compatible and other unspecified IPv6 transition forms are not
    // needed for HTTP downloads and can obscure an embedded destination.
    let ipv4_transition = segments[..6] == [0, 0, 0, 0, 0, 0];
    !address.is_loopback()
        && !address.is_unspecified()
        && !address.is_multicast()
        && !address.is_unique_local()
        && !address.is_unicast_link_local()
        && !documentation
        && !site_local
        && !teredo
        && !six_to_four
        && !nat64
        && !discard_only
        && !ipv4_transition
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_public_and_ambiguous_destinations() {
        for raw in [
            "0.0.0.1",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "192.0.2.1",
            "198.18.0.1",
            "203.0.113.1",
            "240.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "2001:db8::1",
            "fc00::1",
            "fe80::1",
        ] {
            let address = raw.parse().unwrap();
            assert!(!is_public_address(address), "accepted {raw}");
        }
        assert!(is_public_address("8.8.8.8".parse().unwrap()));
        assert!(is_public_address("2606:4700:4700::1111".parse().unwrap()));
    }
}
