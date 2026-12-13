//! Reading the switch captures: classic pcap files as tcpdump writes them,
//! Ethernet link type, and the few header fields the capture summary needs.
//! Pure; a malformed or truncated file is an error, never a short read.

use std::net::Ipv4Addr;

const MAGIC_NS: u32 = 0xa1b2_3c4d;
const MAGIC_US: u32 = 0xa1b2_c3d4;
const LINKTYPE_ETHERNET: u32 = 1;
const GLOBAL_HEADER: usize = 24;
const RECORD_HEADER: usize = 16;

/// One captured frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Capture time, ns since the Unix epoch (kernel CLOCK_REALTIME stamp).
    pub t: u64,
    pub data: Vec<u8>,
}

pub fn parse(bytes: &[u8]) -> Result<Vec<Frame>, String> {
    if bytes.len() < GLOBAL_HEADER {
        return Err(format!(
            "pcap: {} bytes, shorter than the global header",
            bytes.len()
        ));
    }
    let magic_le = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let magic_be = u32::from_be_bytes(bytes[0..4].try_into().unwrap());
    let (le, ns) = match (magic_le, magic_be) {
        (MAGIC_NS, _) => (true, true),
        (MAGIC_US, _) => (true, false),
        (_, MAGIC_NS) => (false, true),
        (_, MAGIC_US) => (false, false),
        _ => return Err(format!("pcap: unknown magic {magic_le:08x}")),
    };
    let u32_at = |b: &[u8], o: usize| {
        let a: [u8; 4] = b[o..o + 4].try_into().unwrap();
        if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        }
    };
    let linktype = u32_at(bytes, 20);
    if linktype != LINKTYPE_ETHERNET {
        return Err(format!(
            "pcap: link type {linktype}, expected Ethernet ({LINKTYPE_ETHERNET})"
        ));
    }
    let mut frames = Vec::new();
    let mut o = GLOBAL_HEADER;
    while o < bytes.len() {
        if bytes.len() - o < RECORD_HEADER {
            return Err(format!("pcap: truncated record header at byte {o}"));
        }
        let sec = u64::from(u32_at(bytes, o));
        let frac = u64::from(u32_at(bytes, o + 4));
        let incl = u32_at(bytes, o + 8) as usize;
        o += RECORD_HEADER;
        if bytes.len() - o < incl {
            return Err(format!("pcap: truncated record body at byte {o}"));
        }
        let t = sec * 1_000_000_000 + if ns { frac } else { frac * 1_000 };
        frames.push(Frame {
            t,
            data: bytes[o..o + incl].to_vec(),
        });
        o += incl;
    }
    Ok(frames)
}

/// The header fields the capture summary uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headers {
    pub dst_mac: [u8; 6],
    pub src_mac: [u8; 6],
    pub ethertype: u16,
    /// IPv4 source and destination, if the frame is IPv4.
    pub ipv4: Option<(Ipv4Addr, Ipv4Addr)>,
    /// IPv4 protocol number (6 TCP, 17 UDP, 1 ICMP), if the frame is IPv4.
    pub ip_proto: Option<u8>,
    /// UDP payload, if the frame is IPv4/UDP (chatter carries its sender).
    pub udp_payload: Option<Vec<u8>>,
}

const ETHERTYPE_IPV4: u16 = 0x0800;
const IPPROTO_UDP: u8 = 17;

pub fn headers(data: &[u8]) -> Option<Headers> {
    if data.len() < 14 {
        return None;
    }
    let mac = |o: usize| -> [u8; 6] { data[o..o + 6].try_into().unwrap() };
    let ethertype = u16::from_be_bytes([data[12], data[13]]);
    let mut h = Headers {
        dst_mac: mac(0),
        src_mac: mac(6),
        ethertype,
        ipv4: None,
        ip_proto: None,
        udp_payload: None,
    };
    let ip = &data[14..];
    if ethertype == ETHERTYPE_IPV4 && ip.len() >= 20 && ip[0] >> 4 == 4 {
        let a = |o: usize| Ipv4Addr::new(ip[o], ip[o + 1], ip[o + 2], ip[o + 3]);
        h.ipv4 = Some((a(12), a(16)));
        h.ip_proto = Some(ip[9]);
        let ihl = usize::from(ip[0] & 0x0f) * 4;
        let total = usize::from(u16::from_be_bytes([ip[2], ip[3]])).min(ip.len());
        if ip[9] == IPPROTO_UDP && ihl >= 20 && total >= ihl + 8 {
            h.udp_payload = Some(ip[ihl + 8..total].to_vec());
        }
    }
    Some(h)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A little-endian nanosecond pcap file holding `frames`.
    pub(crate) fn file(frames: &[(u64, Vec<u8>)]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(MAGIC_NS.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(4u16.to_le_bytes());
        b.extend([0u8; 8]);
        b.extend(262_144u32.to_le_bytes());
        b.extend(LINKTYPE_ETHERNET.to_le_bytes());
        for (t, d) in frames {
            b.extend(((t / 1_000_000_000) as u32).to_le_bytes());
            b.extend(((t % 1_000_000_000) as u32).to_le_bytes());
            b.extend((d.len() as u32).to_le_bytes());
            b.extend((d.len() as u32).to_le_bytes());
            b.extend(d);
        }
        b
    }

    /// An Ethernet/IPv4/UDP frame.
    pub(crate) fn udp(src_mac: [u8; 6], src: Ipv4Addr, dst: Ipv4Addr, payload: &[u8]) -> Vec<u8> {
        let mut f = Vec::new();
        f.extend([0xff; 6]);
        f.extend(src_mac);
        f.extend(ETHERTYPE_IPV4.to_be_bytes());
        let total = (20 + 8 + payload.len()) as u16;
        f.extend([0x45, 0]);
        f.extend(total.to_be_bytes());
        f.extend([0, 0, 0, 0, 64, IPPROTO_UDP, 0, 0]);
        f.extend(src.octets());
        f.extend(dst.octets());
        f.extend([0x1b, 0x59, 0x1b, 0x59]);
        f.extend((8 + payload.len() as u16).to_be_bytes());
        f.extend([0, 0]);
        f.extend(payload);
        f
    }

    #[test]
    fn parses_frames_and_headers() {
        let mac = [2, 0, 0, 0, 0, 1];
        let a = Ipv4Addr::new(10, 0, 0, 100);
        let b = Ipv4Addr::new(10, 0, 0, 1);
        let bytes = file(&[(1_700_000_000_123_456_789, udp(mac, a, b, b"primary 1"))]);
        let fs = parse(&bytes).unwrap();
        assert_eq!(fs.len(), 1);
        assert_eq!(fs[0].t, 1_700_000_000_123_456_789);
        let h = headers(&fs[0].data).unwrap();
        assert_eq!(h.src_mac, mac);
        assert_eq!(h.ipv4, Some((a, b)));
        assert_eq!(h.ip_proto, Some(IPPROTO_UDP));
        assert_eq!(h.udp_payload.as_deref(), Some(&b"primary 1"[..]));
    }

    #[test]
    fn empty_capture_is_no_frames() {
        assert_eq!(parse(&file(&[])).unwrap(), vec![]);
    }

    #[test]
    fn microsecond_files_are_scaled() {
        let mut bytes = file(&[(5_000_000_123, vec![0; 14])]);
        bytes[0..4].copy_from_slice(&MAGIC_US.to_le_bytes());
        // The record's fraction (123) is now read as microseconds.
        assert_eq!(parse(&bytes).unwrap()[0].t, 5_000_123_000);
    }

    #[test]
    fn rejects_truncation_and_foreign_files() {
        let bytes = file(&[(1, vec![0; 60])]);
        let e = parse(&bytes[..bytes.len() - 1]).unwrap_err();
        assert!(e.contains("truncated record body"), "{e}");
        let e = parse(&bytes[..GLOBAL_HEADER + 3]).unwrap_err();
        assert!(e.contains("truncated record header"), "{e}");
        assert!(parse(&[0; 10]).unwrap_err().contains("shorter"));
        let mut other = bytes.clone();
        other[20] = 113; // Linux cooked capture
        assert!(parse(&other).unwrap_err().contains("link type 113"));
        assert!(parse(&[0u8; 24]).unwrap_err().contains("magic"));
    }
}
