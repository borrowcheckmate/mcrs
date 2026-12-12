//! Checks that the official repeater behaves in the simulator, and compares it
//! with ours. `tools/compare-official.sh` runs these.
use crate::{
    all_linked, group_text, hops,
    sim::{Firmware, Mesh},
};
use mcrs_protocol::{ControlMessage, Payload};
use mcrs_repeater::app::discovery::discover_neighbours_request;

const MIXES: [&[Firmware]; 2] = [&[Firmware::Official], &[Firmware::Ours, Firmware::Official]];

#[test]
fn floods_cross_a_line_once() {
    for firmware in MIXES {
        let nodes: Vec<_> = firmware.iter().copied().cycle().take(3).collect();
        let mut mesh = Mesh::running(&nodes, &[(3, 0), (0, 1), (1, 2)], 1);
        mesh.inject(&group_text(7));
        mesh.run_ms(60_000);
        for node in 0..3 {
            let sent = mesh.sent_by(node);
            assert_eq!(sent.len(), 1, "{firmware:?} node {node}");
            assert_eq!(hops(&sent[0]), node + 1);
        }
    }
}

#[test]
fn firmwares_accept_each_others_adverts() {
    for nodes in [
        [Firmware::Official, Firmware::Ours],
        [Firmware::Ours, Firmware::Official],
    ] {
        let mut mesh = Mesh::running(&nodes, &[(0, 1)], 1);
        mesh.type_line(0, "advert");
        mesh.run_ms(60_000);
        assert_eq!(mesh.sent_by(1).len(), 1, "{nodes:?}");
    }
}

#[test]
fn discovery_is_answered() {
    let mut mesh = Mesh::running(&[Firmware::Official], &[(0, 1)], 1);
    mesh.inject(&discover_neighbours_request(1).unwrap());
    mesh.run_ms(60_000);
    let sent = mesh.sent_by(0);
    assert!(
        matches!(&sent[..], [reply] if matches!(
            &reply.payload,
            Payload::Control(control)
                if matches!(control.message(), Ok(ControlMessage::DiscoverResponse { .. }))
        )),
        "{sent:?}"
    );
}

#[test]
fn a_busy_channel_is_waited_for() {
    for seed in 0..50 {
        let mut mesh = Mesh::running(&[Firmware::Official], &[(0, 1)], seed);
        mesh.inject(&group_text(1));
        mesh.run_ms(401);
        // Keeps the channel busy for longer than the random delay lasts.
        for id in 2..7 {
            mesh.inject(&group_text(id));
            mesh.run_ms(400);
        }
        mesh.run_ms(60_000);
        let sent = mesh.world.sent.borrow();
        let sent = &sent[mesh.started..];
        let first = sent.iter().find(|packet| packet.from == 0).unwrap();
        let talking = sent.iter().any(|packet| {
            packet.from == 1 && packet.start + 50 < first.start && packet.end > first.start
        });
        assert!(!talking, "seed {seed}");
    }
}

#[test]
fn a_dense_mesh_repeats_once() {
    for seed in 0..20 {
        let mut mesh = Mesh::running(&[Firmware::Official; 6], &all_linked(6), seed);
        mesh.inject(&group_text(7));
        mesh.run_ms(120_000);
        let sent: Vec<_> = (0..6).map(|node| mesh.sent_by(node).len()).collect();
        assert!(sent.iter().all(|&count| count <= 1), "{sent:?}");
        assert!(sent.iter().sum::<usize>() >= 5, "seed {seed}: {sent:?}");
    }
}
