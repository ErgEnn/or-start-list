//! SportIdent station: codec and serial thread.

pub mod codec;

use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::Duration;

use serialport::{ClearBuffer, SerialPort, SerialPortType};

/// Silicon Labs CP210x, and the id some SI USB sticks carry.
const VENDOR_IDS: [u16; 2] = [0x10C4, 0x0525];
const READ_TIMEOUT: Duration = Duration::from_millis(100);
const RETRY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiEvent {
    Connected {
        port: String,
    },
    /// Follows a `Connected` whose port has failed. Not sent while no station is found.
    Disconnected,
    Card(u32),
    CardRemoved,
}

/// Dropping it stops the serial thread.
#[must_use = "dropping the handle stops the serial thread"]
pub struct SiHandle {
    _stop: mpsc::Sender<()>,
}

/// Starts the serial thread. It looks for a station, reports cards to `sink`, and after a
/// failure looks again every two seconds. `sink` runs on that thread.
pub fn spawn(sink: impl Fn(SiEvent) + Send + 'static) -> SiHandle {
    let (stop, stopped) = mpsc::channel();
    thread::spawn(move || run(connect, &stopped, &sink));
    SiHandle { _stop: stop }
}

fn connect() -> Option<(String, Box<dyn SerialPort>)> {
    let name = serialport::available_ports()
        .ok()?
        .into_iter()
        .find_map(|p| match p.port_type {
            SerialPortType::UsbPort(usb) if VENDOR_IDS.contains(&usb.vid) => Some(p.port_name),
            _ => None,
        })?;
    // 8N1 without flow control is the builder's default.
    let mut port = serialport::new(&name, 38_400)
        .timeout(READ_TIMEOUT)
        .open()
        .ok()?;
    // A CP210x transmits only with both lines up. Failures are ignored, as the old reader
    // did: a driver that refuses these calls may still deliver data.
    let _ = port.write_data_terminal_ready(true);
    let _ = port.write_request_to_send(true);
    let _ = port.clear(ClearBuffer::All);
    port.write_all(&codec::set_master()).ok()?;
    Some((name, port))
}

/// Nothing is ever sent on `stop`: it disconnects when the handle is dropped.
fn run<P: Read + Write>(
    connect: impl Fn() -> Option<(String, P)>,
    stop: &Receiver<()>,
    sink: &impl Fn(SiEvent),
) {
    loop {
        if let Some((name, mut port)) = connect() {
            sink(SiEvent::Connected { port: name });
            if read_cards(&mut port, stop, sink).is_ok() {
                return;
            }
            sink(SiEvent::Disconnected);
        }
        if stop.recv_timeout(RETRY) != Err(RecvTimeoutError::Timeout) {
            return;
        }
    }
}

/// Returns `Ok` when asked to stop and `Err` when the port fails.
fn read_cards(
    port: &mut (impl Read + Write),
    stop: &Receiver<()>,
    sink: &impl Fn(SiEvent),
) -> io::Result<()> {
    let mut framer = codec::Framer::default();
    let mut buf = [0; 256];
    while stop.try_recv() == Err(TryRecvError::Empty) {
        let frames = match port.read(&mut buf) {
            // End of file. Failing here also keeps a port stuck in that state from spinning.
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => framer.push(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::TimedOut => framer.idle(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        for event in frames.iter().filter_map(codec::decode) {
            // The beep is not worth losing the card for: a dead port fails the next read.
            if matches!(event, SiEvent::Card(_)) && port.write_all(&codec::signal(1)).is_err() {
                let _ = port.write_all(&codec::ACK);
            }
            sink(event);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Plays back scripted reads, then times out for ever.
    struct FakePort {
        reads: VecDeque<io::Result<Vec<u8>>>,
        written: Arc<Mutex<Vec<u8>>>,
    }

    impl Read for FakePort {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let bytes = self
                .reads
                .pop_front()
                .unwrap_or(Err(io::ErrorKind::TimedOut.into()))?;
            buf[..bytes.len()].copy_from_slice(&bytes);
            Ok(bytes.len())
        }
    }

    impl Write for FakePort {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.written.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Runs the thread against one fake port; later discoveries find nothing.
    fn start(
        reads: Vec<io::Result<Vec<u8>>>,
    ) -> (mpsc::Sender<()>, Receiver<SiEvent>, Arc<Mutex<Vec<u8>>>) {
        let written = Arc::new(Mutex::new(Vec::new()));
        let port = Mutex::new(Some(FakePort {
            reads: reads.into(),
            written: written.clone(),
        }));
        let (stop, stopped) = mpsc::channel();
        let (sink, events) = mpsc::channel();
        thread::spawn(move || {
            run(
                || Some(("fake".to_owned(), port.lock().unwrap().take()?)),
                &stopped,
                &|event| sink.send(event).unwrap(),
            )
        });
        (stop, events, written)
    }

    /// Long enough for the thread to react, shorter than its retry wait.
    const WAIT: Duration = Duration::from_secs(1);

    /// The thread has ended once its sink is gone.
    const ENDED: Result<SiEvent, RecvTimeoutError> = Err(RecvTimeoutError::Disconnected);

    fn connected() -> Result<SiEvent, RecvTimeoutError> {
        Ok(SiEvent::Connected {
            port: "fake".to_owned(),
        })
    }

    #[test]
    fn reports_cards_and_beeps_then_disconnects_on_a_read_error() {
        let card = codec::command(0xE8, &[0x00, 0x03, 0x0F, 0x12, 0x34, 0x56]);
        let (stop, events, written) = start(vec![
            Ok(codec::command(0xF0, &[0x00, 0x03, 0x4D])),
            Ok(card[..5].to_vec()),
            Ok(card[5..].to_vec()),
            Err(io::ErrorKind::TimedOut.into()),
            Ok(codec::command(0xE7, &[0x00, 0x03, 0x0F, 0x12, 0x34, 0x56])),
            Err(io::ErrorKind::BrokenPipe.into()),
        ]);
        assert_eq!(
            (0..4)
                .map(|_| events.recv_timeout(WAIT))
                .collect::<Vec<_>>(),
            [
                connected(),
                Ok(SiEvent::Card(1_193_046)),
                Ok(SiEvent::CardRemoved),
                Ok(SiEvent::Disconnected),
            ]
        );
        assert_eq!(*written.lock().unwrap(), codec::signal(1));
        // The thread is now waiting to retry; dropping the handle must not wait that out.
        drop(stop);
        assert_eq!(events.recv_timeout(WAIT), ENDED);
    }

    #[test]
    fn stops_while_connected() {
        let (stop, events, _) = start(vec![]);
        assert_eq!(events.recv_timeout(WAIT), connected());
        drop(stop);
        assert_eq!(events.recv_timeout(WAIT), ENDED);
    }
}
