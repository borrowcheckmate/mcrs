//! The simulated radio channel, clock and devices, and the repeaters on them.
use crate::console::SimConsole;
use embedded_hal_async::delay::DelayNs;
use mcrs_protocol::Packet;
use mcrs_repeater::{
    Platform, Repeater,
    app::config::RadioConfig,
    memory::MemoryProfile,
    platform::{
        ChannelStatus, NoBattery, NoButton, NoDisplay, OtaStatus, Radio, ReceivedPacket, Storage,
        led::NoLed,
        sensors::{SensorReadings, Sensors},
        storage,
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, VecDeque},
    future::{Future, pending, poll_fn},
    pin::Pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
};

#[cfg(official)]
#[path = "official/node.rs"]
pub mod official;

const SNR_QUARTERS: i16 = 20;
const RSSI: i16 = -90;

#[derive(Clone, Debug, PartialEq)]
pub struct Transmission {
    pub from: usize,
    pub start: u64,
    pub end: u64,
    pub bytes: Vec<u8>,
}

impl Transmission {
    fn overlaps(&self, other: &Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Received,
    Collision,
    Sending,
}

/// The clock and the radio channel that all nodes share.
#[derive(Default)]
pub struct World {
    pub now: Cell<u64>,
    deadlines: RefCell<BTreeSet<u64>>,
    /// Pairs of nodes that hear each other.
    links: RefCell<BTreeSet<(usize, usize)>>,
    pub sent: RefCell<Vec<Transmission>>,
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

    /// What became of a transmission at `node`, or `None` if it's out of range.
    /// A packet is lost if `node` was transmitting, or if anything else was
    /// audible on the channel at the same time.
    pub fn outcome(&self, node: usize, index: usize) -> Option<Outcome> {
        let sent = self.sent.borrow();
        let packet = &sent[index];
        if !self.hears(node, packet.from) {
            return None;
        }
        let mut outcome = Outcome::Received;
        for (other_index, other) in sent.iter().enumerate() {
            if other_index == index || !other.overlaps(packet) {
                continue;
            }
            if other.from == node {
                return Some(Outcome::Sending);
            }
            if self.hears(node, other.from) {
                outcome = Outcome::Collision;
            }
        }
        Some(outcome)
    }

    pub fn received(&self, node: usize, index: usize) -> bool {
        self.outcome(node, index) == Some(Outcome::Received)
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
    fn new(world: Rc<World>, node: usize) -> Self {
        Self {
            world,
            node,
            config: None,
            handled: BTreeSet::new(),
            inbox: VecDeque::new(),
        }
    }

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
    seed: u32,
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
        identity_seed(self.seed, self.node)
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

/// The firmware a simulated node runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Firmware {
    Ours,
    /// The official repeater with its default settings.
    #[cfg(official)]
    Official,
}

// Distinct and never zero for up to 63 nodes.
fn random_seed(seed: u32, node: usize) -> u32 {
    (seed * 64 + node as u32 + 1).wrapping_mul(0x9e37_79b9)
}

// Forwarding delays follow from the node's key, so it has to vary too.
fn identity_seed(seed: u32, node: usize) -> [u8; 32] {
    let mut identity = [node as u8 + 1; 32];
    identity[..4].copy_from_slice(&seed.to_le_bytes());
    identity
}

/// Saved settings without regions, as a new repeater starts with some and the
/// messages in the tests have none.
struct SimStorage;

impl Storage for SimStorage {
    fn read(&mut self, _: &str, buffer: &mut [u8]) -> Result<usize, storage::Error> {
        let settings = b"region.*=true";
        buffer[..settings.len()].copy_from_slice(settings);
        Ok(settings.len())
    }

    fn write_atomic(&mut self, _: &str, _: &[u8]) -> Result<(), storage::Error> {
        Ok(())
    }
}

async fn run_repeater(world: Rc<World>, node: usize, seed: u32, mut console: SimConsole) {
    let platform = SimPlatform {
        world: world.clone(),
        node,
        seed,
        random: Cell::new(random_seed(seed, node)),
    };
    let mut radio = SimRadio::new(world, node);
    Repeater::new(
        platform,
        SimStorage,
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

pub struct Mesh {
    pub world: Rc<World>,
    nodes: Vec<Pin<Box<dyn Future<Output = ()>>>>,
    consoles: Vec<SimConsole>,
    /// How many transmissions belong to startup.
    pub started: usize,
}

impl Mesh {
    /// Starts `repeaters` nodes and runs them until their startup adverts are
    /// over. Node number `repeaters` is the test's own transmitter.
    pub fn new(repeaters: usize, links: &[(usize, usize)], seed: u32) -> Self {
        Self::running(&vec![Firmware::Ours; repeaters], links, seed)
    }

    /// The same, with a choice of firmware for each node.
    pub fn running(firmware: &[Firmware], links: &[(usize, usize)], seed: u32) -> Self {
        let repeaters = firmware.len();
        let world = Rc::new(World::default());
        world
            .links
            .borrow_mut()
            .extend(links.iter().map(|&(a, b)| (a.min(b), a.max(b))));
        let consoles: Vec<_> = (0..repeaters).map(|_| SimConsole::default()).collect();
        let nodes = consoles
            .iter()
            .zip(firmware)
            .enumerate()
            .map(
                |(node, (console, firmware))| -> Pin<Box<dyn Future<Output = ()>>> {
                    let (world, console) = (world.clone(), console.clone());
                    match firmware {
                        Firmware::Ours => Box::pin(run_repeater(world, node, seed, console)),
                        #[cfg(official)]
                        Firmware::Official => Box::pin(official::run(world, node, seed, console)),
                    }
                },
            )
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

    pub fn run_ms(&mut self, duration_ms: u64) {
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

    pub fn type_line(&self, node: usize, line: &str) {
        let mut input = self.consoles[node].0.borrow_mut();
        input.extend(line.bytes());
        input.push_back(b'\r');
    }

    pub fn inject(&self, bytes: &[u8]) {
        self.world.transmit(self.nodes.len(), bytes, 400);
    }

    pub fn sent_by(&self, node: usize) -> Vec<Packet> {
        self.world.sent.borrow()[self.started..]
            .iter()
            .filter(|packet| packet.from == node)
            .map(|packet| Packet::decode(&packet.bytes).unwrap())
            .collect()
    }
}
