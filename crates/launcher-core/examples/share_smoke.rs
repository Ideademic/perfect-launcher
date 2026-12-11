//! cargo run -p launcher-core --example share_smoke [-- <relay or blossom URL>...]
//!
//! Sharing over the real network with two throwaway identities (never the
//! person's own): checks each relay and Blossom server on its own, then makes
//! the two friends, shares a small instance from one to the other (encrypted
//! upload + gift-wrapped offer), accepts it on the other side (download,
//! verify, decrypt, import) and sends the reply back. Writes into
//! ./smoke-data/share-a and ./smoke-data/share-b.
use launcher_core::content::Content;
use launcher_core::http::Http;
use launcher_core::instance::{Instance, Loader, LoaderKind};
use launcher_core::paths::Paths;
use launcher_core::share::message::{Body, Message};
use launcher_core::share::net::{npub, Net};
use launcher_core::share::state::{Effect, OutShare, State};
use launcher_core::share::{self, blossom, crypto, Keys, Link};
use std::time::{Duration, Instant};

fn now() -> i64 { chrono::Utc::now().timestamp() }

/// Wait until `pred` is true for a message `net` receives (catching up from `since`).
async fn wait_for(net: &Net, since: i64, secs: u64, mut pred: impl FnMut(&launcher_core::share::net::Incoming) -> bool) -> Option<launcher_core::share::net::Incoming> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        for m in net.fetch(since, Duration::from_secs(6)).await {
            if pred(&m) { return Some(m); }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    None
}

#[tokio::main]
async fn main() -> launcher_core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let relays: Vec<String> = { let r: Vec<String> = args.iter().filter(|a| a.starts_with("wss://")).cloned().collect(); if r.is_empty() { share::default_relays() } else { r } };
    let servers: Vec<String> = { let s: Vec<String> = args.iter().filter(|a| a.starts_with("https://")).cloned().collect(); if s.is_empty() { share::default_servers() } else { s } };
    let http = Http::new();
    let (ka, kb) = (Keys::generate(), Keys::generate());
    println!("A = {}\nB = {}", npub(&ka.public_key()), npub(&kb.public_key()));

    // ---- each relay on its own ----
    println!("\nRelays:");
    let mut good_relays = vec![];
    for r in &relays {
        let net = Net::connect(Keys::generate(), std::slice::from_ref(r)).await;
        net.wait_connected(Duration::from_secs(8)).await;
        let up = net.connected().await > 0;
        let sent = if up { net.send(&kb.public_key().to_hex(), &Message::new(Body::Hello { username: "probe".into(), ack: true })).await } else { Err(launcher_core::Error::Other("not connected".into())) };
        println!("  {r}: connected={up} accepts gift wrap={}", match &sent { Ok(_) => "yes".to_string(), Err(e) => format!("no ({e})") });
        if sent.is_ok() { good_relays.push(r.clone()); }
        net.shutdown().await;
    }

    // ---- each Blossom server on its own ----
    println!("\nBlossom servers:");
    let (probe, _) = crypto::encrypt(format!("Perfect Launcher smoke test {}", now()).repeat(200).as_bytes())?;
    let sha = crypto::sha256_hex(&probe);
    let mut good_servers = vec![];
    for s in &servers {
        let t = Instant::now();
        let (ok, failed) = blossom::upload(&http, &ka, std::slice::from_ref(s), &probe).await?;
        let back = if ok.is_empty() { None } else { blossom::download(&http, std::slice::from_ref(s), &sha).await };
        match (ok.is_empty(), back) {
            (false, Some(b)) if b == probe => { println!("  {s}: upload + download OK ({:.1}s)", t.elapsed().as_secs_f32()); good_servers.push(s.clone()); }
            (false, _) => println!("  {s}: upload OK but download FAILED"),
            (true, _) => println!("  {s}: upload FAILED: {}", failed.first().map(|f| f.1.as_str()).unwrap_or("?")),
        }
    }
    if good_relays.is_empty() || good_servers.is_empty() { println!("\nNo working relay or server; stopping."); return Ok(()); }

    // ---- the whole flow ----
    println!("\nFlow (relays {good_relays:?}, servers {good_servers:?}):");
    let start = now();
    let root = std::env::current_dir().unwrap().join("smoke-data");
    let (pa, pb) = (Paths::new(root.join("share-a")), Paths::new(root.join("share-b")));
    let _ = std::fs::remove_dir_all(&pa.root);
    let _ = std::fs::remove_dir_all(&pb.root);
    let (na, nb) = (Net::connect(ka.clone(), &good_relays).await, Net::connect(kb.clone(), &good_relays).await);
    na.wait_connected(Duration::from_secs(10)).await;
    nb.wait_connected(Duration::from_secs(10)).await;
    let (ha, hb) = (ka.public_key().to_hex(), kb.public_key().to_hex());
    let (mut sa, mut sb) = (State { username: Some("Ana".into()), ..Default::default() }, State { username: Some("Bo".into()), ..Default::default() });

    // Friends: both add each other; A's hello reaches B, B answers.
    sa.add_friend(&hb, now());
    sb.add_friend(&ha, now());
    na.send(&hb, &Message::new(Body::Hello { username: "Ana".into(), ack: false })).await?;
    let t = Instant::now();
    let hello = wait_for(&nb, start - 172_800 - 60, 60, |m| m.sender == ha && matches!(m.message.body, Body::Hello { .. })).await.expect("B never got A's hello");
    let eff = sb.receive(&hello.sender, hello.message.body, now());
    println!("  B got A's hello in {:.1}s -> {eff:?}; B knows A as {:?}", t.elapsed().as_secs_f32(), sb.name_of(&ha));
    if let Effect::Ack { to } = eff { nb.send(&to, &Message::new(Body::Hello { username: "Bo".into(), ack: true })).await?; }
    let ack = wait_for(&na, start - 172_800 - 60, 60, |m| m.sender == hb && matches!(m.message.body, Body::Hello { ack: true, .. })).await.expect("A never got B's answer");
    sa.receive(&ack.sender, ack.message.body, now());
    println!("  A sees B as {:?}, mutual={}", sa.name_of(&hb), sa.friend(&hb).unwrap().mutual);

    // A shares an instance.
    let inst = Instance::new(&pa, "Smoke Pack", "1.21.4", Loader { kind: LoaderKind::Vanilla, version: None });
    inst.save(&pa)?;
    let game = inst.game_dir(&pa);
    std::fs::create_dir_all(game.join("config")).unwrap();
    std::fs::write(game.join("config/smoke.toml"), b"shared = true").unwrap();
    let c = Content::new(http.clone(), None);
    let t = Instant::now();
    let prep = share::prepare(&c, &pa, &http, &ka, &inst, 1, &["config".into()], &good_servers, None).await?;
    println!("  A uploaded {} bytes (pack {} bytes) to {:?} in {:.1}s; refused by {:?}", prep.blob.size, prep.size, prep.blob.servers, t.elapsed().as_secs_f32(), prep.failed);
    let share_id = uuid::Uuid::new_v4().to_string();
    Link { share_id: share_id.clone(), owner: true, from: None }.save(&pa, &inst.id)?;
    sa.outgoing.push(OutShare { share_id: share_id.clone(), instance: inst.id.clone(), version: 1, pushed_at: now(), folders: vec!["config".into()],
        history: [(1, prep.snapshot.clone())].into(), blob: Some(prep.blob.clone()), recipients: vec![] });
    let offer = share::offer_for(&sa.outgoing[0], &inst, &hb, now()).unwrap();
    sa.record_offer(&share_id, &hb, 1, now());
    na.send(&hb, &Message::new(Body::Pack(offer))).await?;

    // B gets it, accepts.
    let t = Instant::now();
    let got = wait_for(&nb, start - 172_800 - 60, 60, |m| matches!(m.message.body, Body::Pack(_))).await.expect("B never got the offer");
    println!("  B got the offer in {:.1}s", t.elapsed().as_secs_f32());
    sb.receive(&got.sender, got.message.body, now());
    let offer = sb.incoming[0].offer.clone();
    let t = Instant::now();
    let imported = share::accept(&c, &pb, &http, &offer, &ha).await?;
    let g2 = imported.instance.game_dir(&pb);
    println!("  B imported \"{}\" in {:.1}s; config/smoke.toml = {:?}", imported.instance.name, t.elapsed().as_secs_f32(),
        std::fs::read_to_string(g2.join("config/smoke.toml")).ok());
    nb.send(&ha, &Message::new(Body::Reply { share_id: share_id.clone(), version: 1, accepted: true })).await?;
    let reply = wait_for(&na, start - 172_800 - 60, 60, |m| matches!(m.message.body, Body::Reply { .. })).await.expect("A never got the reply");
    sa.receive(&reply.sender, reply.message.body, now());
    println!("  A sees B's status: {:?}", sa.outgoing[0].recipients[0].status());

    // A blob nobody has reads as "gone".
    let mut gone = sb.incoming[0].offer.clone();
    gone.blob.sha256 = "00".repeat(32);
    println!("  missing blob -> {:?}", share::fetch(&http, &gone).await.err().map(|e| e.to_string()));
    na.shutdown().await;
    nb.shutdown().await;
    println!("\nAll good.");
    Ok(())
}
