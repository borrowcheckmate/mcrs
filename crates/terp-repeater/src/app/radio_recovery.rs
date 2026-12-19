//! Bringing the radio back without a visit: retry a failed start, and leave a
//! radio that stays broken to the hardware watchdog.
use crate::{app::config::RadioConfig, platform::Radio, watchdog::Health};
use core::cell::Cell;
use defmt::error;
use embedded_hal_async::delay::DelayNs;

/// The longest wait between two starts.
const MAX_RETRY_MS: u32 = 60_000;
/// Failed starts in a row after which the watchdog may reboot the board,
/// about four minutes with the waits in between.
const FAILED_STARTS_BEFORE_REBOOT: u32 = 10;
/// Receive errors in a row after which the chip is reset.
pub(crate) const RX_ERRORS_BEFORE_RESET: u32 = 3;
/// Receive errors in a row after which the watchdog may reboot the board: ten
/// resets that didn't help.
pub(crate) const RX_ERRORS_BEFORE_REBOOT: u32 = 10 * RX_ERRORS_BEFORE_RESET;

/// What `selftest` says about the radio since startup.
#[derive(Default)]
pub(crate) struct RadioHealth {
    pub started: Cell<bool>,
    pub failed_starts: Cell<u32>,
    /// Starts that worked. All but the first followed receive errors.
    pub starts: Cell<u32>,
    pub heard_at_ms: Cell<Option<u64>>,
}

/// Starts the radio, retrying after 1, 2, 4 … seconds and then once a minute,
/// until it works. The CLI keeps running meanwhile. After
/// [`FAILED_STARTS_BEFORE_REBOOT`] failures it stops reporting progress, so the
/// watchdog reboots the board unless a later attempt succeeds.
pub(crate) async fn start_radio(
    radio: &mut impl Radio,
    config: RadioConfig,
    delay: &mut impl DelayNs,
    health: &Health,
    stats: &RadioHealth,
) {
    let mut retry_ms = 1_000u32;
    let mut failures = 0u32;
    stats.started.set(false);
    while radio.start(config).await.is_err() {
        failures = failures.saturating_add(1);
        stats
            .failed_starts
            .set(stats.failed_starts.get().saturating_add(1));
        error!("Radio: start failed, retrying in {} ms", retry_ms);
        if failures < FAILED_STARTS_BEFORE_REBOOT {
            health.radio_progress();
        }
        delay.delay_ms(retry_ms).await;
        retry_ms = (retry_ms * 2).min(MAX_RETRY_MS);
    }
    stats.started.set(true);
    stats.starts.set(stats.starts.get().saturating_add(1));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{AppContext, config::AppConfig, crypto::tests::TestPlatform, radio_loop},
        platform::{ChannelStatus, NoStorage, ReceivedPacket},
    };
    use alloc::vec::Vec;
    use core::{
        cell::Cell,
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    use embassy_futures::yield_now;

    /// A radio whose first `failed_starts` starts fail, and whose next
    /// `rx_errors` receives fail. Every wait yields once, so one poll is one
    /// step.
    #[derive(Default)]
    struct FaultyRadio {
        failed_starts: Cell<u32>,
        rx_errors: Cell<u32>,
        starts: Cell<u32>,
    }

    fn take_one(count: &Cell<u32>) -> bool {
        let left = count.get();
        count.set(left.saturating_sub(1));
        left > 0
    }

    impl Radio for &FaultyRadio {
        async fn start(&mut self, _: RadioConfig) -> Result<(), ()> {
            self.starts.set(self.starts.get() + 1);
            if take_one(&self.failed_starts) {
                Err(())
            } else {
                Ok(())
            }
        }
        async fn start_receive(&mut self) -> Result<(), ()> {
            Ok(())
        }
        async fn wait_for_irq(&mut self) -> Result<(), ()> {
            yield_now().await;
            Ok(())
        }
        async fn read_received(
            &mut self,
            _: &mut [u8],
            _: u64,
        ) -> Result<Option<ReceivedPacket>, ()> {
            if take_one(&self.rx_errors) {
                Err(())
            } else {
                Ok(None)
            }
        }
        async fn channel_status(&mut self, _: u64) -> Result<ChannelStatus, ()> {
            Ok(ChannelStatus::Clear)
        }
        async fn sample_noise_floor(&mut self) -> Option<i16> {
            None
        }
        async fn transmit(&mut self, _: &[u8], _: u16) -> Result<(), ()> {
            Ok(())
        }
        async fn shutdown(&mut self) -> Result<(), ()> {
            Ok(())
        }
    }

    struct Waits(Vec<u32>);

    impl DelayNs for Waits {
        async fn delay_ns(&mut self, _: u32) {}
        async fn delay_ms(&mut self, ms: u32) {
            self.0.push(ms);
            yield_now().await;
        }
    }

    /// Waits of a second or less pass at once; longer ones, such as the one
    /// for the next noise floor sample, never end.
    struct ShortWaits;

    impl DelayNs for ShortWaits {
        async fn delay_ns(&mut self, _: u32) {}
        async fn delay_ms(&mut self, ms: u32) {
            if ms > 1000 {
                core::future::pending::<()>().await;
            }
        }
    }

    fn radio_config() -> RadioConfig {
        AppConfig::generated_defaults([1; 32]).radio()
    }

    #[test]
    fn start_retries_with_capped_backoff_until_it_works() {
        let radio = FaultyRadio::default();
        radio.failed_starts.set(8);
        let mut waits = Waits(Vec::new());
        let stats = RadioHealth::default();
        embassy_futures::block_on(start_radio(
            &mut &radio,
            radio_config(),
            &mut waits,
            &Health::default(),
            &stats,
        ));
        assert_eq!(radio.starts.get(), 9);
        assert!(stats.started.get());
        assert_eq!((stats.failed_starts.get(), stats.starts.get()), (8, 1));
        assert_eq!(
            waits.0,
            [1000, 2000, 4000, 8000, 16000, 32000, 60000, 60000]
        );
    }

    #[test]
    fn a_radio_that_never_starts_is_left_to_the_watchdog() {
        let health = Health::default();
        let radio = FaultyRadio::default();
        radio.failed_starts.set(u32::MAX);
        let mut waits = Waits(Vec::new());
        let mut cx = Context::from_waker(Waker::noop());
        let mut radio_ref = &radio;
        let stats = RadioHealth::default();
        let mut start = pin!(start_radio(
            &mut radio_ref,
            radio_config(),
            &mut waits,
            &health,
            &stats
        ));
        let progress: Vec<bool> = (0..12)
            .map(|_| {
                assert_eq!(start.as_mut().poll(&mut cx), Poll::Pending);
                health.take_radio_progress()
            })
            .collect();
        assert_eq!(radio.starts.get(), 12);
        assert_eq!(progress.iter().filter(|&&p| p).count(), 9);
        assert!(progress[..9].iter().all(|&p| p));
    }

    /// Polls the radio loop `polls` times, and returns whether it reported
    /// progress to the watchdog after each, with the resets `selftest` counts.
    fn run_loop(radio: &FaultyRadio, polls: usize, health: &Health) -> (Vec<bool>, u32) {
        let context = AppContext::new(
            TestPlatform,
            AppConfig::generated_defaults([1; 32]),
            NoStorage,
        );
        let mut radio = radio;
        let mut delay = ShortWaits;
        let mut cx = Context::from_waker(Waker::noop());
        let mut looping = pin!(radio_loop(
            &mut radio,
            &context,
            radio_config(),
            &mut delay,
            health
        ));
        let progress = (0..polls)
            .map(|_| {
                assert!(looping.as_mut().poll(&mut cx).is_pending());
                health.take_radio_progress()
            })
            .collect();
        (progress, context.radio_health.starts.get())
    }

    #[test]
    fn three_receive_errors_in_a_row_reset_the_chip() {
        let health = Health::default();
        let radio = FaultyRadio::default();
        radio.rx_errors.set(5);
        let (progress, starts) = run_loop(&radio, 10, &health);
        assert_eq!(radio.rx_errors.get(), 0);
        assert_eq!(radio.starts.get(), 1);
        assert_eq!(starts, 1);
        assert!(progress.iter().all(|&p| p));
    }

    #[test]
    fn receive_errors_that_resets_dont_fix_are_left_to_the_watchdog() {
        let health = Health::default();
        let radio = FaultyRadio::default();
        radio.rx_errors.set(RX_ERRORS_BEFORE_REBOOT + 1);
        // The first poll only waits; each later one handles one receive.
        let (progress, _) = run_loop(&radio, RX_ERRORS_BEFORE_REBOOT as usize + 3, &health);
        assert_eq!(radio.starts.get(), 10);
        let reboot = RX_ERRORS_BEFORE_REBOOT as usize;
        assert!(progress[..reboot].iter().all(|&p| p));
        assert_eq!(progress[reboot..], [false, false, true]);
    }
}
