//! What a repeater does when it is busy: `dc.gate` and `filter rate 02 auto`.
use crate::{
    group_text, in_region, load,
    sim::{Firmware, Mesh},
};
use mcrs_protocol::PayloadKind;

fn sent(mesh: &Mesh, node: usize, kind: PayloadKind) -> usize {
    mesh.sent_by(node)
        .into_iter()
        .filter(|packet| packet.payload.kind() == kind)
        .count()
}

/// Makes node 0 of a line busy with messages in its own region, `nl`.
fn busy_line(gate: bool) -> Mesh {
    let mut mesh = Mesh::running(&[Firmware::OursDutch; 2], &[(2, 0), (0, 1)], 1);
    for line in ["set dc.gate.thresh 1", "set dc.gate.hyst 0"] {
        assert!(mesh.ask(0, line).contains("OK"), "{line}");
    }
    if gate {
        assert!(mesh.ask(0, "set dc.gate on").contains("OK"));
    }
    assert!(mesh.ask(0, "get dc.gate.status").contains("quiet"));
    for id in 1..=4 {
        mesh.inject(&in_region(&group_text(id), "nl"));
        mesh.run_ms(2_000);
    }
    assert_eq!(sent(&mesh, 0, PayloadKind::GroupText), 4);
    let status = mesh.ask(0, "get dc.gate.status");
    assert!(status.contains("busy for "), "{status}");
    mesh
}

#[test]
fn a_busy_repeater_gates_floods_of_other_regions() {
    let mut mesh = busy_line(true);
    assert!(mesh.ask(0, "get dc.gate").contains("> on"));
    assert!(mesh.ask(0, "set dc.gate.thresh 0").contains("Error"));
    assert!(mesh.ask(0, "set dc.gate.hyst 51").contains("Error"));
    // Twice, as a neighbour's copy would arrive; it counts once.
    for _ in 0..2 {
        mesh.inject(&in_region(&group_text(5), "eu"));
        mesh.run_ms(2_000);
    }
    mesh.inject(&in_region(&group_text(6), "nl"));
    mesh.run_ms(2_000);
    assert_eq!(sent(&mesh, 0, PayloadKind::GroupText), 5);
    assert_eq!(sent(&mesh, 1, PayloadKind::GroupText), 5);
    let stats = mesh.ask(0, "stats-filter");
    assert!(stats.contains(r#""gate":1}"#), "{stats}");
    let status = mesh.ask(0, "get dc.gate.status");
    assert!(status.contains("gate on, gated 1"), "{status}");
    // A quiet minute later, the other region passes again.
    mesh.run_ms(70_000);
    assert!(mesh.ask(0, "get dc.gate.status").contains("quiet"));
    mesh.inject(&in_region(&group_text(7), "eu"));
    mesh.run_ms(2_000);
    assert_eq!(sent(&mesh, 0, PayloadKind::GroupText), 6);
}

#[test]
fn a_repeater_without_the_gate_passes_other_regions_when_busy() {
    let mut mesh = busy_line(false);
    mesh.inject(&in_region(&group_text(5), "eu"));
    mesh.run_ms(2_000);
    assert_eq!(sent(&mesh, 0, PayloadKind::GroupText), 5);
    assert!(mesh.ask(0, "stats-filter").contains(r#""gate":0}"#));
}

fn flood_direct_messages(mesh: &mut Mesh, count: u32) -> usize {
    let before = sent(mesh, 0, PayloadKind::TextMessage);
    for id in 0..count {
        mesh.inject(&load::direct_message(b'D', 100 + id));
        // Apart, so that node 0 isn't sending when the next arrives.
        mesh.run_ms(3_000);
    }
    sent(mesh, 0, PayloadKind::TextMessage) - before
}

#[test]
fn flooded_direct_messages_get_the_strict_limit_only_when_busy() {
    let mut quiet = Mesh::running(&[Firmware::OursDutch; 2], &[(2, 0), (0, 1)], 1);
    assert!(quiet.ask(0, "filter rate").contains("> 02 auto"));
    assert_eq!(flood_direct_messages(&mut quiet, 7), 7);
    assert!(quiet.ask(0, "get dc.gate.status").contains("quiet"));

    let mut busy = busy_line(false);
    // 5 at once, and one more after 12 seconds.
    assert_eq!(flood_direct_messages(&mut busy, 7), 6);
    assert!(busy.ask(0, "stats-filter").contains(r#""rate":1,"#));

    // A limit the owner chose holds, busy or not.
    let mut fixed = busy_line(false);
    assert!(fixed.ask(0, "filter rate 02 3 60").contains("OK"));
    assert_eq!(flood_direct_messages(&mut fixed, 7), 3);
    assert!(fixed.ask(0, "filter rate 02 auto").contains("OK"));
    assert!(fixed.ask(0, "filter rate").contains("> 02 auto"));
}
