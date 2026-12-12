//! Runs several complete repeaters on a simulated radio channel and clock.
//! Time jumps to the next deadline, so minutes of mesh traffic take
//! milliseconds and every run is repeatable.
//!
//! Not simulated: the hardware watchdog, storage, noise and the capture effect.
use embedded_hal_async::delay::DelayNs;
use embedded_io_async::{ErrorType, Read, Write};
use mcrs_protocol::{
    ControlMessage, GroupEncryptedPayload, Packet, Path, Payload, RoutePath, RouteType,
};
use mcrs_repeater::{
    Platform, Repeater,
    app::{config::RadioConfig, discovery::discover_neighbours_request},
    memory::MemoryProfile,
    platform::{
        ChannelStatus, NoBattery, NoButton, NoDisplay, NoStorage, OtaStatus, Radio, ReceivedPacket,
        led::NoLed,
        sensors::{SensorReadings, Sensors},
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, VecDeque},
    convert::Infallible,
    future::{Future, pending, poll_fn},
    pin::Pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
};

const SNR_QUARTERS: i16 = 20;
const RSSI: i16 = -90;

#[derive(Clone, Debug, PartialEq)]
struct Transmission {
    from: usize,
    start: u64,
    end: u64,
    bytes: Vec<u8>,
}

impl Transmission {
    fn overlaps(&self, other: &Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// The clock and the radio channel that all nodes share.
#[derive(Default)]
struct World {
    now: Cell<u64>,
    deadlines: RefCell<BTreeSet<u64>>,
    /// Pairs of nodes that hear each other.
    links: RefCell<BTreeSet<(usize, usize)>>,
    sent: RefCell<Vec<Transmission>>,
}

impl World {
    async fn sleep_until(&self, deadline: u64) {
        poll_fn(|_| {
            if self.now.get() >= deadline {
                return Poll::Ready(());
            }
            self.deadlines.borrow_mut().insert(deadline);
            Poll::Pending
        })
        .await
    }

    fn transmit(&self, from: usize, bytes: &[u8], airtime_ms: u32) -> u64 {
        let start = self.now.get();
        let end = start + u64::from(airtime_ms);
        self.deadlines.borrow_mut().insert(end);
        self.sent.borrow_mut().push(Transmission {
            from,
            start,
            end,
            bytes: bytes.to_vec(),
        });
        end
    }

    fn hears(&self, node: usize, from: usize) -> bool {
        self.links
            .borrow()
            .contains(&(node.min(from), node.max(from)))
    }

    /// Whether `node` received the transmission: in range, not transmitting
    /// itself, and with nothing else audible on the channel at the same time.
    fn received(&self, node: usize, index: usize) -> bool {
        let sent = self.sent.borrow();
        let packet = &sent[index];
        self.hears(node, packet.from)
            && !sent.iter().enumerate().any(|(other_index, other)| {
                other_index != index
                    && (other.from == node || self.hears(node, other.from))
                    && other.overlaps(packet)
            })
    }
}

struct SimRadio {
    world: Rc<World>,
    node: usize,
    config: Option<RadioConfig>,
    /// Transmissions already offered to the repeater.
    handled: BTreeSet<usize>,
    inbox: VecDeque<usize>,
}

impl SimRadio {
    fn collect(&mut self) {
        let finished: Vec<usize> = self
            .world
            .sent
            .borrow()
            .iter()
            .enumerate()
            .filter(|(index, packet)| {
                packet.end <= self.world.now.get() && !self.handled.contains(index)
            })
            .map(|(index, _)| index)
            .collect();
        for index in finished {
            self.handled.insert(index);
            if self.world.received(self.node, index) {
                self.inbox.push_back(index);
            }
        }
    }

    fn config(&self) -> RadioConfig {
        self.config.expect("radio used before start")
    }
}

impl Radio for SimRadio {
    async fn start(&mut self, config: RadioConfig) -> Result<(), ()> {
        self.config = Some(config);
        Ok(())
    }

    async fn start_receive(&mut self) -> Result<(), ()> {
        Ok(())
    }

    async fn wait_for_irq(&mut self) -> Result<(), ()> {
        poll_fn(|_| {
            self.collect();
            if self.inbox.is_empty() {
                Poll::Pending
            } else {
                Poll::Ready(Ok(()))
            }
        })
        .await
    }

    async fn read_received(
        &mut self,
        buffer: &mut [u8],
        _now_ms: u64,
    ) -> Result<Option<ReceivedPacket>, ()> {
        self.collect();
        let Some(index) = self.inbox.pop_front() else {
            return Ok(None);
        };
        let sent = self.world.sent.borrow();
        let bytes = &sent[index].bytes;
        buffer[..bytes.len()].copy_from_slice(bytes);
        Ok(Some(ReceivedPacket {
            len: bytes.len(),
            rssi: RSSI,
            snr_quarters: SNR_QUARTERS,
        }))
    }

    async fn channel_status(&mut self, now_ms: u64) -> Result<ChannelStatus, ()> {
        self.collect();
        if !self.inbox.is_empty() {
            return Ok(ChannelStatus::Receiving { until_ms: now_ms });
        }
        // A scan covers eight symbols and needs about half of them to notice a
        // transmission, so two nodes that start together still collide.
        let symbol_ms = u64::from(self.config().symbol_time_ms());
        let end = self.world.now.get() + 8 * symbol_ms;
        self.world.sleep_until(end).await;
        let busy = self.world.sent.borrow().iter().any(|packet| {
            self.world.hears(self.node, packet.from)
                && packet.start + 4 * symbol_ms <= end
                && packet.end > end
        });
        Ok(if busy {
            ChannelStatus::Busy
        } else {
            ChannelStatus::Clear
        })
    }

    async fn sample_noise_floor(&mut self) -> Option<i16> {
        Some(-120)
    }

    async fn transmit(&mut self, payload: &[u8]) -> Result<(), ()> {
        let airtime_ms = self.config().packet_airtime_ms(payload.len());
        let end = self.world.transmit(self.node, payload, airtime_ms);
        self.world.sleep_until(end).await;
        Ok(())
    }

    async fn shutdown(&mut self) -> Result<(), ()> {
        Ok(())
    }
}

struct SimDelay(Rc<World>);

impl DelayNs for SimDelay {
    async fn delay_ns(&mut self, ns: u32) {
        let ms = u64::from(ns).div_ceil(1_000_000);
        self.0.sleep_until(self.0.now.get() + ms).await;
    }

    async fn delay_ms(&mut self, ms: u32) {
        self.0.sleep_until(self.0.now.get() + u64::from(ms)).await;
    }
}

struct SimPlatform {
    world: Rc<World>,
    node: usize,
    random: Cell<u32>,
}

impl Platform for SimPlatform {
    type Delay = SimDelay;

    fn model(&self) -> &'static str {
        "simulator"
    }

    fn memory_profile(&self) -> MemoryProfile {
        MemoryProfile::new(0, 16, 32, 32, 256)
    }

    fn identity_seed(&self) -> [u8; 32] {
        [self.node as u8 + 1; 32]
    }

    fn delay(&self) -> SimDelay {
        SimDelay(self.world.clone())
    }

    fn now_millis(&self) -> u64 {
        self.world.now.get()
    }

    fn now_seconds(&self) -> u32 {
        (self.world.now.get() / 1000) as u32
    }

    fn set_wall_clock(&self, _unix_seconds: u32) {}

    fn set_wall_clock_if_forward(&self, _unix_seconds: u32) -> bool {
        false
    }

    fn random_u32(&self) -> u32 {
        // xorshift32: repeatable, with a different sequence on each node.
        let mut value = self.random.get();
        value ^= value << 13;
        value ^= value >> 17;
        value ^= value << 5;
        self.random.set(value);
        value
    }

    fn reboot(&self) -> ! {
        panic!("node {} rebooted", self.node)
    }

    fn start_ota(&self) {}

    fn stop_ota(&self) {}

    fn ota_status(&self) -> OtaStatus {
        OtaStatus::Stopped
    }
}

struct NoSensors;

impl Sensors for NoSensors {
    async fn sample(&mut self, _readings: &mut SensorReadings) {}
}

/// CLI input that the test types into a node.
#[derive(Clone, Default)]
struct SimConsole(Rc<RefCell<VecDeque<u8>>>);

impl ErrorType for SimConsole {
    type Error = Infallible;
}

impl Read for SimConsole {
    async fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Infallible> {
        poll_fn(|_| match self.0.borrow_mut().pop_front() {
            Some(byte) => {
                buffer[0] = byte;
                Poll::Ready(Ok(1))
            }
            None => Poll::Pending,
        })
        .await
    }
}

impl Write for SimConsole {
    async fn write(&mut self, buffer: &[u8]) -> Result<usize, Infallible> {
        Ok(buffer.len())
    }

    async fn flush(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
}

async fn run_repeater(world: Rc<World>, node: usize, seed: u32, mut console: SimConsole) {
    let platform = SimPlatform {
        world: world.clone(),
        node,
        // Distinct and never zero for up to 63 nodes.
        random: Cell::new((seed * 64 + node as u32 + 1).wrapping_mul(0x9e37_79b9)),
    };
    let mut radio = SimRadio {
        world,
        node,
        config: None,
        handled: BTreeSet::new(),
        inbox: VecDeque::new(),
    };
    Repeater::new(
        platform,
        NoStorage,
        &mut radio,
        &mut console,
        &mut NoDisplay,
        &mut NoButton,
        &mut NoBattery,
        &mut NoSensors,
        &mut NoLed,
    )
    .run(false, pending::<()>(), || {})
    .await;
}

#[derive(Default)]
struct Woken(AtomicBool);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct Mesh {
    world: Rc<World>,
    nodes: Vec<Pin<Box<dyn Future<Output = ()>>>>,
    consoles: Vec<SimConsole>,
    /// How many transmissions belong to startup.
    started: usize,
}

impl Mesh {
    /// Starts `repeaters` nodes and runs them until their startup adverts are
    /// over. Node number `repeaters` is the test's own transmitter.
    fn new(repeaters: usize, links: &[(usize, usize)], seed: u32) -> Self {
        let world = Rc::new(World::default());
        world
            .links
            .borrow_mut()
            .extend(links.iter().map(|&(a, b)| (a.min(b), a.max(b))));
        let consoles: Vec<_> = (0..repeaters).map(|_| SimConsole::default()).collect();
        let nodes = consoles
            .iter()
            .enumerate()
            .map(|(node, console)| {
                Box::pin(run_repeater(world.clone(), node, seed, console.clone())) as Pin<Box<_>>
            })
            .collect();
        let mut mesh = Self {
            world,
            nodes,
            consoles,
            started: 0,
        };
        mesh.run_ms(60_000);
        mesh.started = mesh.world.sent.borrow().len();
        mesh
    }

    fn run_ms(&mut self, duration_ms: u64) {
        let stop = self.world.now.get() + duration_ms;
        let woken = Arc::new(Woken::default());
        let waker = Waker::from(woken.clone());
        let mut context = Context::from_waker(&waker);
        loop {
            for node in &mut self.nodes {
                assert!(node.as_mut().poll(&mut context).is_pending());
            }
            if woken.0.swap(false, Ordering::Relaxed) {
                continue;
            }
            let now = self.world.now.get();
            let mut deadlines = self.world.deadlines.borrow_mut();
            *deadlines = deadlines.split_off(&(now + 1));
            match deadlines.first() {
                Some(&next) if next <= stop => self.world.now.set(next),
                _ => {
                    self.world.now.set(stop);
                    return;
                }
            }
        }
    }

    fn type_line(&self, node: usize, line: &str) {
        let mut input = self.consoles[node].0.borrow_mut();
        input.extend(line.bytes());
        input.push_back(b'\r');
    }

    fn inject(&self, bytes: &[u8]) {
        self.world.transmit(self.nodes.len(), bytes, 400);
    }

    fn sent_by(&self, node: usize) -> Vec<Packet> {
        self.world.sent.borrow()[self.started..]
            .iter()
            .filter(|packet| packet.from == node)
            .map(|packet| Packet::decode(&packet.bytes).unwrap())
            .collect()
    }
}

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
