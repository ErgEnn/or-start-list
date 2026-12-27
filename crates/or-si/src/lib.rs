//! SPORTident Reader BT over Bluetooth Low Energy.
//!
//! The reader runs in readout mode. When a card is inserted it notifies a
//! "card state" message that already carries the card number, so nothing is
//! requested from it and no card data is read out.
//! Protocol: <https://docs.sportident.com/developers/reader-bt>.

use std::thread;
use std::time::Duration;

use btleplug::api::{Central as _, Manager as _, Peripheral as _, ScanFilter, WriteType};
use btleplug::platform::{Manager, Peripheral};
use futures_util::StreamExt as _;
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

/// The only service the reader advertises.
const SERVICE: Uuid = Uuid::from_u128(0xbd510001_6aec_4628_a146_f3e95bc49e62);
const CARD_STATE: Uuid = Uuid::from_u128(0xbd510012_6aec_4628_a146_f3e95bc49e62);
const CARD_DATA: Uuid = Uuid::from_u128(0xbd510013_6aec_4628_a146_f3e95bc49e62);

const CARD_STATE_CHANGE: u16 = 0x1101;
/// Feedback, type OK: the reader beeps and flashes twice.
const FEEDBACK_OK: [u8; 5] = [0x10, 0x11, 0x01, 0x00, 0x01];

const RETRY: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_secs(1);
/// How often a quiet connection is checked for still being there.
const WATCH: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiEvent {
    /// `port` is the reader's name, e.g. "Reader BT 123456".
    Connected {
        port: String,
    },
    /// Follows a `Connected` whose connection was lost. Not sent while no reader is found.
    Disconnected,
    Card(u32),
    CardRemoved,
}

/// Decodes one notification of the card state characteristic.
/// Header: message id and payload length, both u16 little-endian. Payload of a
/// card state change: card number u32 LE, state u8 (0 out, 1 in), control code u16.
pub fn decode(message: &[u8]) -> Option<SiEvent> {
    let (header, payload) = message.split_at_checked(4)?;
    let id = u16::from_le_bytes([header[0], header[1]]);
    let length = usize::from(u16::from_le_bytes([header[2], header[3]]));
    if id != CARD_STATE_CHANGE || payload.len() < length || length < 5 {
        return None;
    }
    let number = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    match payload[4] {
        1 => Some(SiEvent::Card(number)),
        0 => Some(SiEvent::CardRemoved),
        _ => None,
    }
}

/// Dropping it stops the reader thread.
#[must_use = "dropping the handle stops the reader thread"]
pub struct SiHandle {
    _stop: oneshot::Sender<()>,
}

/// Starts the reader thread. It looks for a Reader BT, reports cards to `sink`, and after a
/// failure looks again. `sink` runs on that thread.
pub fn spawn(sink: impl Fn(SiEvent) + Send + 'static) -> SiHandle {
    let (stop, stopped) = oneshot::channel();
    thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread().enable_time().build() {
            Ok(runtime) => runtime,
            Err(error) => return log::error!("si: no runtime: {error}"),
        };
        runtime.block_on(async {
            tokio::select! {
                // Resolves when the handle is dropped.
                _ = stopped => {}
                () = run(&sink) => {}
            }
        });
    });
    SiHandle { _stop: stop }
}

async fn run(sink: &impl Fn(SiEvent)) {
    loop {
        let mut connected = false;
        if let Err(error) = session(sink, &mut connected).await {
            log::warn!("si: {error}");
        }
        if connected {
            sink(SiEvent::Disconnected);
        }
        sleep(RETRY).await;
    }
}

/// Finds a reader, connects and passes its cards on until the connection ends.
async fn session(sink: &impl Fn(SiEvent), connected: &mut bool) -> btleplug::Result<()> {
    let manager = Manager::new().await?;
    let Some(adapter) = manager.adapters().await?.into_iter().next() else {
        return Ok(());
    };
    // The reader advertises for 20 s after it is woken with a card, so the scan just stays on.
    adapter.start_scan(ScanFilter { services: vec![SERVICE] }).await?;
    let (reader, name) = loop {
        if let Some(found) = find(&adapter.peripherals().await?).await {
            break found;
        }
        sleep(POLL).await;
    };
    let _ = adapter.stop_scan().await;

    // No pairing: the reader must not be paired in the system's Bluetooth settings.
    reader.connect().await?;
    reader.discover_services().await?;
    let characteristics = reader.characteristics();
    let Some(card_state) = characteristics.iter().find(|c| c.uuid == CARD_STATE) else {
        let _ = reader.disconnect().await;
        return Err(btleplug::Error::NoSuchCharacteristic);
    };
    let card_data = characteristics.iter().find(|c| c.uuid == CARD_DATA);
    let mut notifications = reader.notifications().await?;
    reader.subscribe(card_state).await?;
    *connected = true;
    sink(SiEvent::Connected { port: name });

    loop {
        match timeout(WATCH, notifications.next()).await {
            Ok(Some(notification)) if notification.uuid == CARD_STATE => {
                let Some(event) = decode(&notification.value) else { continue };
                let card = matches!(event, SiEvent::Card(_));
                // First the card, then the beep: the screen never waits for the reader's answer.
                sink(event);
                // In readout mode the reader stays silent until told the card was taken.
                if let (true, Some(card_data)) = (card, card_data) {
                    let _ = reader.write(card_data, &FEEDBACK_OK, WriteType::WithResponse).await;
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => return Ok(()),
            // Not every system ends the stream when the reader goes away.
            Err(_) if !reader.is_connected().await.unwrap_or(false) => return Ok(()),
            Err(_) => {}
        }
    }
}

/// The reader with the strongest signal: with two in range, the one on this desk.
async fn find(peripherals: &[Peripheral]) -> Option<(Peripheral, String)> {
    let mut best: Option<(i16, Peripheral, String)> = None;
    for peripheral in peripherals {
        let Ok(Some(properties)) = peripheral.properties().await else { continue };
        let name = properties.local_name.unwrap_or_default();
        // Some systems ignore the scan filter.
        if !properties.services.contains(&SERVICE) && !name.starts_with("Reader BT") {
            continue;
        }
        let rssi = properties.rssi.unwrap_or(i16::MIN);
        if best.as_ref().is_none_or(|(strongest, ..)| rssi > *strongest) {
            best = Some((rssi, peripheral.clone(), name));
        }
    }
    best.map(|(_, peripheral, name)| (peripheral, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_state_change_gives_the_card_number() {
        // id 0x1101, 7 bytes: card 8001234, in, control code 31
        let number = 8_001_234_u32.to_le_bytes();
        let message = |state| [&[0x01, 0x11, 0x07, 0x00][..], &number, &[state, 31, 0]].concat();
        assert_eq!(decode(&message(1)), Some(SiEvent::Card(8_001_234)));
        assert_eq!(decode(&message(0)), Some(SiEvent::CardRemoved));
        assert_eq!(decode(&message(7)), None);
    }

    #[test]
    fn other_and_broken_messages_are_ignored() {
        // The documentation's example of minimal card data (id 0x1102).
        assert_eq!(decode(&[0x02, 0x11, 0x07, 0x00, 1, 2, 3, 4, 0, 0, 0]), None);
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[0x01, 0x11, 0x07]), None);
        // says 7 bytes, carries 3
        assert_eq!(decode(&[0x01, 0x11, 0x07, 0x00, 1, 2, 3]), None);
    }
}
