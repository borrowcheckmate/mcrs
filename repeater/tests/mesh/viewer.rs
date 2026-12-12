//! Plays simulated runs back in a browser.
use crate::{group_text, hops, sim::Mesh};
use mcrs_protocol::Packet;
use mcrs_repeater::app::discovery::discover_neighbours_request;

/// A run to play back in the viewer. The last position is the test's own
/// transmitter, and nodes closer than `range` hear each other.
pub struct Scene {
    pub name: &'static str,
    note: &'static str,
    range: f64,
    positions: &'static [(f64, f64)],
    /// How many deliveries a perfect run has, as `compare` counts them.
    pub deliveries: usize,
    run: fn(&mut Mesh),
}

impl Scene {
    fn links(&self) -> Vec<(usize, usize)> {
        let nodes = self.positions.len();
        let mut links = Vec::new();
        for b in 0..nodes {
            for a in 0..b {
                let ((ax, ay), (bx, by)) = (self.positions[a], self.positions[b]);
                if (ax - bx).hypot(ay - by) < self.range {
                    links.push((a, b));
                }
            }
        }
        links
    }

    /// The number of the test's own transmitter.
    pub fn transmitter(&self) -> usize {
        self.positions.len() - 1
    }

    /// Plays the scene and returns the mesh and when the scene started.
    pub fn play(&self, seed: u32) -> (Mesh, u64) {
        let mut mesh = Mesh::new(self.transmitter(), &self.links(), seed);
        let start = mesh.world.now.get();
        (self.run)(&mut mesh);
        (mesh, start)
    }

    fn to_json(&self) -> String {
        let nodes = self.positions.len();
        let (mesh, start) = self.play(1);
        let sent = mesh.world.sent.borrow();
        let mut payloads = Vec::new();
        let packets: Vec<_> = (mesh.started..sent.len())
            .map(|index| {
                let packet = Packet::decode(&sent[index].bytes).unwrap();
                let payload = packet.payload.encode().unwrap();
                let message = payloads
                    .iter()
                    .position(|known| *known == payload)
                    .unwrap_or_else(|| {
                        payloads.push(payload);
                        payloads.len() - 1
                    });
                let outcomes: Vec<_> = (0..nodes)
                    .filter_map(|node| Some((node, mesh.world.outcome(node, index)?)))
                    .map(|(node, outcome)| format!(r#"[{node},"{outcome:?}"]"#))
                    .collect();
                format!(
                    r#"{{"from":{},"start":{},"end":{},"kind":"{:?}","hops":{},"message":{message},"outcomes":[{}]}}"#,
                    sent[index].from,
                    sent[index].start - start,
                    sent[index].end - start,
                    packet.payload.kind(),
                    hops(&packet),
                    outcomes.join(",")
                )
            })
            .collect();
        let positions: Vec<_> = self
            .positions
            .iter()
            .map(|(x, y)| format!("[{x},{y}]"))
            .collect();
        let links: Vec<_> = self
            .links()
            .iter()
            .map(|(a, b)| format!("[{a},{b}]"))
            .collect();
        format!(
            r#"{{"name":"{}","note":"{}","range":{},"positions":[{}],"links":[{}],"packets":[{}]}}"#,
            self.name,
            self.note,
            self.range,
            positions.join(","),
            links.join(","),
            packets.join(",")
        )
    }
}

pub const SCENES: [Scene; 4] = [
    Scene {
        name: "Village",
        note: "Two messages cross twelve repeaters, followed by an advert from R6.",
        range: 3.1,
        positions: &[
            (1.6, 2.2),
            (1.9, 4.6),
            (3.9, 1.2),
            (4.0, 3.4),
            (3.8, 5.8),
            (6.3, 2.2),
            (6.2, 4.6),
            (8.4, 1.1),
            (8.6, 3.5),
            (8.3, 5.9),
            (10.8, 2.3),
            (10.7, 4.9),
            (0.0, 3.4),
        ],
        deliveries: 35,
        run: |mesh| {
            mesh.inject(&group_text(1));
            mesh.run_ms(20_000);
            mesh.inject(&group_text(2));
            mesh.run_ms(20_000);
            mesh.type_line(6, "advert");
            mesh.run_ms(30_000);
        },
    },
    Scene {
        name: "Line",
        note: "One message hops along repeaters that only reach their neighbours.",
        range: 2.5,
        positions: &[(2.0, 0.6), (4.0, 0.0), (6.0, 0.6), (8.0, 0.0), (0.0, 0.0)],
        deliveries: 4,
        run: |mesh| {
            mesh.inject(&group_text(1));
            mesh.run_ms(60_000);
        },
    },
    Scene {
        name: "Crowded",
        note: "Six repeaters hear each other and the same message.",
        range: 5.0,
        positions: &[
            (4.0, 2.0),
            (3.0, 3.7),
            (1.0, 3.7),
            (0.0, 2.0),
            (1.0, 0.3),
            (3.0, 0.3),
            (2.0, 2.0),
        ],
        deliveries: 6,
        run: |mesh| {
            mesh.inject(&group_text(1));
            mesh.run_ms(60_000);
        },
    },
    Scene {
        name: "Discovery",
        note: "Five repeaters that can't hear each other answer one discovery request.",
        range: 2.1,
        positions: &[
            (2.0, 0.0),
            (3.9, 1.4),
            (3.2, 3.6),
            (0.8, 3.6),
            (0.1, 1.4),
            (2.0, 2.0),
        ],
        deliveries: 5,
        run: |mesh| {
            mesh.inject(&discover_neighbours_request(1).unwrap());
            mesh.run_ms(60_000);
        },
    },
];

/// Writes `target/mesh.html`, which plays the scenes back in a browser.
#[test]
#[ignore = "writes a page to look at; run with --ignored"]
fn write_viewer() {
    let scenes: Vec<_> = SCENES.iter().map(Scene::to_json).collect();
    let page =
        include_str!("../../../tools/mesh-viewer.html").replace("/*SCENES*/", &scenes.join(",\n"));
    let output = concat!(env!("CARGO_MANIFEST_DIR"), "/../target/mesh.html");
    std::fs::write(output, page).unwrap();
}
