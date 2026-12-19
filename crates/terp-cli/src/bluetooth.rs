//! This computer's Bluetooth, for the bootloader of a board after `ota start`.

use std::str::FromStr;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use btleplug::api::{
    Central, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Manager, Peripheral};
use futures::StreamExt;
use tokio::runtime::Runtime;
use uuid::Uuid;

use crate::ble_dfu::{CONTROL_POINT, Link, PACKET, SERVICE};

const SCAN: Duration = Duration::from_secs(5);
const SCANS: usize = 12;

/// Whether an advert is a bootloader waiting for an update: by its name, or
/// its DFU service. The official firmware, after its `start ota`, has that
/// service too but calls itself `<board>_OTA`.
pub fn is_bootloader(name: &str, has_service: bool) -> bool {
    let name = name.to_uppercase();
    name.contains("DFU") || (has_service && !name.ends_with("_OTA"))
}

/// A connection to a bootloader, as [`Link`] wants it.
pub struct Bootloader {
    runtime: Runtime,
    device: Peripheral,
    control: Characteristic,
    packet: Characteristic,
    notes: Receiver<Vec<u8>>,
}

fn uuid(text: &str) -> Uuid {
    Uuid::from_str(text).expect("a valid UUID")
}

/// Finds the one bootloader nearby and connects to it. Stops when it finds
/// none in a minute, or more than one, which could be another board.
pub fn connect(say: &mut dyn FnMut(&str)) -> Result<Bootloader, String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    let bt = |e: btleplug::Error| format!("Bluetooth: {e}");
    let device = runtime.block_on(async {
        let manager = Manager::new().await.map_err(bt)?;
        let adapter = manager.adapters().await.map_err(bt)?.into_iter().next().ok_or("This computer has no Bluetooth.")?;
        adapter.start_scan(ScanFilter::default()).await.map_err(bt)?;
        for _ in 0..SCANS {
            tokio::time::sleep(SCAN).await;
            let mut found = Vec::new();
            for device in adapter.peripherals().await.map_err(bt)? {
                let Ok(Some(about)) = device.properties().await else { continue };
                let name = about.local_name.unwrap_or_default();
                if is_bootloader(&name, about.services.contains(&uuid(SERVICE))) {
                    found.push((device, name));
                }
            }
            match found.len() {
                0 => continue,
                1 => {
                    let _ = adapter.stop_scan().await;
                    let (device, name) = found.pop().unwrap();
                    return Ok::<_, String>((device, name));
                }
                n => {
                    return Err(format!(
                        "{n} boards wait for an update over Bluetooth, and this computer can't tell which is ours. \
                         Finish or restart the others first."
                    ));
                }
            }
        }
        Err("Found no board waiting for an update over Bluetooth.".into())
    })?;
    let (device, name) = device;
    say(&format!(
        "Found {}.",
        if name.is_empty() {
            "a bootloader"
        } else {
            &name
        }
    ));
    let (control, packet, notes) = runtime.block_on(async {
        device.connect().await.map_err(bt)?;
        device.discover_services().await.map_err(bt)?;
        let find = |id: &str| {
            device
                .characteristics()
                .into_iter()
                .find(|c| c.uuid == uuid(id))
        };
        let (control, packet) = match (find(CONTROL_POINT), find(PACKET)) {
            (Some(c), Some(p)) => (c, p),
            _ => return Err("The board has no DFU service.".to_owned()),
        };
        device.subscribe(&control).await.map_err(bt)?;
        let mut stream = device.notifications().await.map_err(bt)?;
        let (tell, notes) = channel();
        let wanted = control.uuid;
        tokio::spawn(async move {
            while let Some(note) = stream.next().await {
                if note.uuid == wanted && tell.send(note.value).is_err() {
                    break;
                }
            }
        });
        Ok::<_, String>((control, packet, notes))
    })?;
    Ok(Bootloader {
        runtime,
        device,
        control,
        packet,
        notes,
    })
}

impl Link for Bootloader {
    fn control(&mut self, data: &[u8]) -> Result<(), String> {
        self.runtime
            .block_on(
                self.device
                    .write(&self.control, data, WriteType::WithResponse),
            )
            .map_err(|e| format!("Bluetooth: {e}"))
    }

    fn packet(&mut self, data: &[u8]) -> Result<(), String> {
        self.runtime
            .block_on(
                self.device
                    .write(&self.packet, data, WriteType::WithoutResponse),
            )
            .map_err(|e| format!("Bluetooth: {e}"))
    }

    fn notification(&mut self, within: Duration) -> Option<Vec<u8>> {
        self.notes.recv_timeout(within).ok()
    }

    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

impl Drop for Bootloader {
    fn drop(&mut self) {
        let _ = self.runtime.block_on(self.device.disconnect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootloaders_are_told_from_the_official_firmware_waiting() {
        assert!(is_bootloader("AdaDFU", false));
        assert!(is_bootloader("", true));
        assert!(
            !is_bootloader("RAK4631_OTA", true),
            "the official firmware, before its hand-over"
        );
        assert!(!is_bootloader("NL-TEST-01", false));
    }
}
