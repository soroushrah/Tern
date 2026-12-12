//! Finding a Mac on the same network without any server. The Mac you sit at asks the local network "is Tern <ID>
//! here?" (a broadcast); only the Mac with that ID answers, and only while its remote access is on, with the port to
//! reach it on. Nobody announces an ID by themselves, so a network learns a Tern ID only from the Mac that connects.
//! An answer can't impersonate a Mac: the connection itself proves the ID (its key), so a wrong answer just fails.
use serde_json::{json, Value};
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;

pub const PORT: u16 = 47491;

/// The Mac being worked on: answer questions about its own ID (until the task is stopped).
pub fn serve(ep: iroh::Endpoint, port: u16) -> tokio::task::JoinHandle<()> {
    super::rt().spawn(async move {
        let Ok(s) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).await else { return };
        let me = ep.id().to_string();
        let mut buf = [0u8; 512];
        while let Ok((n, from)) = s.recv_from(&mut buf).await {
            let Ok(q) = serde_json::from_slice::<Value>(&buf[..n]) else { continue };
            if q["t"] != "tern?" || q["id"].as_str() != Some(me.as_str()) { continue }
            let Some(p) = ep.bound_sockets().into_iter().find(|a| a.is_ipv4()).map(|a| a.port()) else { continue };
            let _ = s.send_to(json!({"t": "tern!", "id": me, "port": p}).to_string().as_bytes(), from).await;
        }
    })
}

/// The Mac you sit at: where `id` is on this network (None when nobody answers within `wait`).
pub async fn find(id: &str, wait: Duration) -> Option<SocketAddr> { find_at(id, SocketAddr::from((Ipv4Addr::BROADCAST, PORT)), wait).await }

pub async fn find_at(id: &str, to: SocketAddr, wait: Duration) -> Option<SocketAddr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    s.set_broadcast(true).ok()?;
    let q = json!({"t": "tern?", "id": id}).to_string();
    let end = tokio::time::Instant::now() + wait;
    let mut buf = [0u8; 512];
    // asked twice (a broadcast can be lost), answers taken until the time is up
    let mut next_ask = tokio::time::Instant::now();
    loop {
        let now = tokio::time::Instant::now();
        if now >= end { return None }
        if now >= next_ask { let _ = s.send_to(q.as_bytes(), to).await; next_ask = now + wait / 2; }
        let until = end.min(next_ask);
        match tokio::time::timeout_at(until, s.recv_from(&mut buf)).await {
            Ok(Ok((n, from))) => {
                let Ok(a) = serde_json::from_slice::<Value>(&buf[..n]) else { continue };
                if a["t"] != "tern!" || a["id"].as_str() != Some(id) { continue }
                let Some(port) = a["port"].as_u64().filter(|p| *p > 0 && *p <= 65535) else { continue };
                return Some(SocketAddr::new(from.ip(), port as u16))
            }
            Ok(Err(_)) => return None,
            Err(_) => {}
        }
    }
}

/// How a connection reaches the other Mac now: through a relay, directly on this network, or directly over the internet.
pub fn describe(conn: &iroh::endpoint::Connection) -> (String, u32) {
    let paths = conn.paths();
    let Some(p) = paths.iter().find(|p| p.is_selected()) else { return (String::new(), 0) };
    let rtt = p.rtt().as_millis().min(u32::MAX as u128) as u32;
    if p.is_relay() { return ("relay".into(), rtt) }
    let lan = match p.remote_addr() {
        iroh::TransportAddr::Ip(a) => match a.ip() { std::net::IpAddr::V4(v) => v.is_private() || v.is_loopback() || v.is_link_local(), std::net::IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80 },
        _ => false,
    };
    (if lan { "lan" } else { "direct" }.into(), rtt)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_mac_on_this_network_is_found_by_its_id_only() {
        super::super::rt().block_on(async {
            let ep = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).relay_mode(iroh::RelayMode::Disabled).bind().await.unwrap();
            let port = 47000 + (std::process::id() % 400) as u16;
            let h = super::serve(ep.clone(), port);
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let to = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            let id = ep.id().to_string();
            // (a busy machine — the whole test suite at once — may answer late)
            let a = super::find_at(&id, to, std::time::Duration::from_millis(2500)).await.expect("found");
            assert_eq!(Some(a.port()), ep.bound_sockets().into_iter().find(|a| a.is_ipv4()).map(|a| a.port()));
            // another ID: no answer (a Mac only speaks for itself)
            let other = iroh::SecretKey::generate().public().to_string();
            assert_eq!(super::find_at(&other, to, std::time::Duration::from_millis(400)).await, None);
            h.abort();
        });
    }
}
