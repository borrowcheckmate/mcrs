//! The village under attack, from a spammer next to its far end.
use super::{ATTACKER, Scene, VILLAGE};
use crate::{load, sim::Mesh};

/// The village with a spammer at the far end. `load` measures it.
pub const ATTACK: Scene = attack(
    "Spam",
    "A spammer next to the village sends junk on a channel no repeater can read, so both firmwares repeat it: see how much air it takes.",
    "",
    false,
    |mesh| spam(mesh, |id| load::message(b'S', id)),
);

/// The other attacks that the viewer plays, from the same place.
pub const ATTACKS: [Scene; 3] = [
    attack(
        "Public channel junk",
        "The spammer seals made-up contents with the Public channel's key. This firmware sees it isn't text and stops it at the first repeater.",
        "spam filter",
        false,
        |mesh| spam(mesh, load::public_junk),
    ),
    attack(
        "Replay",
        "After 200 real messages, the spammer sends the oldest again. This firmware still remembers them and drops them as duplicates; the official firmware remembers 160.",
        "",
        true,
        |mesh| {
            let recorded: Vec<_> = (0..200).map(|id| load::message(b'R', id)).collect();
            for message in &recorded {
                let phone = ATTACKER - 1;
                mesh.world
                    .transmit(phone, message, load::airtime_ms(message.len()));
                mesh.run_ms(4_000);
            }
            mesh.run_ms(30_000);
            mesh.started = mesh.world.sent.borrow().len();
            spam(mesh, |id| load::message(b'R', id));
        },
    ),
    attack(
        "Advert flood",
        "The spammer sends ever newer adverts of one node. This firmware repeats three of them, then one an hour.",
        "advert limit",
        false,
        |mesh| spam(mesh, |id| load::advert(0, id + 1)),
    ),
];

const fn attack(
    name: &'static str,
    note: &'static str,
    protection: &'static str,
    replays: bool,
    run: fn(&mut Mesh),
) -> Scene {
    Scene {
        name,
        note,
        range: 3.1,
        positions: VILLAGE,
        attacker: Some((12.3, 3.6)),
        replays,
        protection,
        deliveries: 0,
        run,
    }
}

/// 24 packets from the attacker, while the phone sends three messages.
fn spam(mesh: &mut Mesh, junk: fn(u32) -> Vec<u8>) {
    for id in 0..24 {
        if id % 8 == 4 {
            mesh.send_text(id as u8);
        }
        let junk = junk(id);
        mesh.world
            .transmit(ATTACKER, &junk, load::airtime_ms(junk.len()));
        mesh.run_ms(1_500);
    }
    mesh.run_ms(30_000);
}
