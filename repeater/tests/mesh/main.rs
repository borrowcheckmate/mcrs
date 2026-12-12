//! Runs several complete repeaters on a simulated radio channel and clock.
//! Time jumps to the next deadline, so minutes of mesh traffic take
//! milliseconds and every run is repeatable.
//!
//! Not simulated: the hardware watchdog, storage, noise and the capture effect.
mod compare;
mod console;
#[cfg(official)]
#[path = "official/tests.rs"]
mod official;
mod sim;
mod viewer;

use mcrs_protocol::{
    ControlMessage, GroupEncryptedPayload, Packet, Path, Payload, RoutePath, RouteType,
};
use mcrs_repeater::app::discovery::discover_neighbours_request;
use sim::Mesh;

fn group_text(id: u8) -> Vec<u8> {
    Packet {
        route_type: RouteType::Flood,
        transport_codes: None,
        path: RoutePath::Normal(Path::empty()),
        payload: Payload::GroupText(GroupEncryptedPayload {
            channel_hash: 1,
            mac: [id; 2],
            ciphertext: vec![id; 32],
        }),
    }
    .encode()
    .unwrap()
}

fn hops(packet: &Packet) -> usize {
    match &packet.path {
        RoutePath::Normal(path) => path.hop_count(),
        RoutePath::Trace(_) => panic!("unexpected trace"),
    }
}

/// Links every node to every other, including the test's transmitter.
fn all_linked(repeaters: usize) -> Vec<(usize, usize)> {
    (0..=repeaters)
        .flat_map(|a| (0..a).map(move |b| (b, a)))
        .collect()
}

#[test]
fn a_flood_crosses_a_line_of_repeaters() {
    let mut mesh = Mesh::new(3, &[(3, 0), (0, 1), (1, 2)], 1);
    mesh.inject(&group_text(7));
    mesh.run_ms(60_000);
    for node in 0..3 {
        let sent = mesh.sent_by(node);
        assert_eq!(sent.len(), 1, "node {node}");
        assert_eq!(hops(&sent[0]), node + 1);
    }
}

#[test]
fn a_dense_mesh_repeats_each_flood_at_most_once_per_node() {
    for seed in 0..20 {
        let mut mesh = Mesh::new(6, &all_linked(6), seed);
        mesh.inject(&group_text(7));
        mesh.run_ms(120_000);
        let sent: Vec<_> = (0..6).map(|node| mesh.sent_by(node).len()).collect();
        assert!(
            sent.iter().all(|&count| count <= 1),
            "seed {seed}: {sent:?}"
        );
        assert!(sent.contains(&1), "seed {seed}: nothing was repeated");
    }
}

#[test]
fn a_run_is_repeatable() {
    let run = |seed| {
        let mut mesh = Mesh::new(4, &all_linked(4), seed);
        mesh.inject(&group_text(7));
        mesh.run_ms(60_000);
        mesh.world.sent.take()
    };
    assert_eq!(run(1), run(1));
    assert_ne!(run(1), run(2));
}

#[test]
fn a_node_does_not_repeat_its_own_advert() {
    let mut mesh = Mesh::new(2, &[(0, 1)], 1);
    mesh.type_line(0, "advert");
    mesh.run_ms(60_000);
    assert_eq!(mesh.sent_by(1).len(), 1, "the neighbour repeats it back");
    assert_eq!(mesh.sent_by(0).len(), 1);
}

#[test]
fn a_forged_advert_is_not_repeated() {
    // Node 0 is out of range, so only the test passes its advert on.
    let mut mesh = Mesh::new(2, &[(1, 2)], 1);
    mesh.type_line(0, "advert");
    mesh.run_ms(60_000);
    let genuine = mesh.sent_by(0).remove(0);
    let mut forged = genuine.clone();
    let Payload::Advert(advert) = &mut forged.payload else {
        panic!("expected an advert");
    };
    advert.signature[0] ^= 1;

    mesh.inject(&forged.encode().unwrap());
    mesh.run_ms(60_000);
    assert_eq!(mesh.sent_by(1).len(), 0);

    mesh.inject(&genuine.encode().unwrap());
    mesh.run_ms(60_000);
    assert_eq!(mesh.sent_by(1).len(), 1);
}

#[test]
fn discovery_replies_are_spread_out() {
    const REPEATERS: usize = 5;
    const RUNS: usize = 20;
    // The repeaters can't hear each other, so only timing keeps them apart.
    let links: Vec<_> = (0..REPEATERS).map(|node| (node, REPEATERS)).collect();
    let mut replies = 0;
    for seed in 0..RUNS {
        let mut mesh = Mesh::new(REPEATERS, &links, seed as u32);
        mesh.inject(&discover_neighbours_request(seed as u32 + 1).unwrap());
        mesh.run_ms(60_000);
        let sent = mesh.world.sent.borrow();
        replies += (mesh.started..sent.len())
            .filter(|&index| mesh.world.received(REPEATERS, index))
            .filter(|&index| {
                matches!(
                    Packet::decode(&sent[index].bytes).unwrap().payload,
                    Payload::Control(control) if matches!(
                        control.message(),
                        Ok(ControlMessage::DiscoverResponse { .. })
                    )
                )
            })
            .count();
    }
    // Chance alone gets a bit under half through; without a delay none arrive.
    assert!(
        replies * 4 > RUNS * REPEATERS,
        "{replies} of {} replies arrived",
        RUNS * REPEATERS
    );
}

#[test]
fn a_replayed_flood_is_not_repeated() {
    let mut mesh = Mesh::new(3, &[(3, 0), (0, 1), (1, 2)], 1);
    for _ in 0..10 {
        mesh.inject(&group_text(7));
        mesh.run_ms(60_000);
    }
    for node in 0..3 {
        assert_eq!(mesh.sent_by(node).len(), 1, "node {node}");
    }
}
