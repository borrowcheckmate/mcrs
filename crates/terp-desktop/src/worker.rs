//! A thread that owns the port, so the window doesn't wait on the repeater.

use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use crate::console::{Console, Error};
use crate::settings::{Check, FIELDS, checks};

/// What the window asks for.
#[derive(Debug)]
pub enum Ask {
    /// Open this port and read the overview and settings.
    Connect(String),
    Disconnect,
    /// Read the overview and settings again.
    Refresh,
    /// Send a command the window made, such as `set name X`, then read again.
    Change(String),
    /// Send what the owner typed, and show the answer.
    Command(String),
}

/// What the window hears back.
#[derive(Debug)]
pub enum Event {
    Connected(String),
    /// The port is closed, with the reason if it failed.
    Disconnected(Option<String>),
    Overview {
        version: String,
        public_key: String,
        status: String,
        checks: Vec<Check>,
    },
    /// The value of each field in `FIELDS`, `None` where the firmware has none.
    Values(Vec<Option<String>>),
    /// The answer to a command, as sent.
    Answer {
        command: String,
        text: String,
    },
}

/// A worker for real serial ports. `wake` is called after each event, to redraw.
pub fn start(wake: impl Fn() + Send + 'static) -> (Sender<Ask>, Receiver<Event>) {
    spawn(open_serial, wake)
}

fn open_serial(path: &str) -> Result<Box<dyn serialport::SerialPort>, String> {
    serialport::new(path, 115_200)
        .timeout(Duration::from_millis(100))
        .dtr_on_open(true)
        .open()
        .map_err(|e| format!("Can't open {path}: {e}"))
}

/// The ports that look like a repeater on USB.
pub fn ports() -> Vec<String> {
    let mut found: Vec<String> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| matches!(p.port_type, serialport::SerialPortType::UsbPort(_)))
        .map(|p| p.port_name)
        // On macOS each port is there twice; the tty one waits for a modem line.
        .filter(|name| !name.starts_with("/dev/tty."))
        .collect();
    found.sort();
    found
}

/// The worker, with `open` making the port, so tests can give it a fake one.
pub fn spawn<P, O>(open: O, wake: impl Fn() + Send + 'static) -> (Sender<Ask>, Receiver<Event>)
where
    P: Read + Write + Send + 'static,
    O: Fn(&str) -> Result<P, String> + Send + 'static,
{
    let (ask, asks) = channel();
    let (tell, events) = channel();
    thread::spawn(move || {
        let send = |event| {
            let _ = tell.send(event);
            wake();
        };
        let mut console: Option<Console<P>> = None;
        for ask in asks {
            match ask {
                Ask::Connect(path) => match open(&path) {
                    Ok(port) => {
                        // The repeater may restart its console when the port opens.
                        thread::sleep(Duration::from_millis(1500));
                        console = Some(Console::new(port, Duration::from_secs(10)));
                        send(Event::Connected(path));
                        read_all(console.as_mut().unwrap(), &send)
                            .unwrap_or_else(|e| fail(&mut console, e, &send));
                    }
                    Err(e) => send(Event::Disconnected(Some(e))),
                },
                Ask::Disconnect => {
                    console = None;
                    send(Event::Disconnected(None));
                }
                Ask::Refresh | Ask::Change(_) | Ask::Command(_) => {
                    let Some(c) = console.as_mut() else { continue };
                    let done = match ask {
                        Ask::Change(command) => c.command(&command).and_then(|text| {
                            send(Event::Answer { command, text });
                            read_all(c, &send)
                        }),
                        Ask::Command(command) => c
                            .command(&command)
                            .map(|text| send(Event::Answer { command, text })),
                        _ => read_all(c, &send),
                    };
                    done.unwrap_or_else(|e| fail(&mut console, e, &send));
                }
            }
        }
    });
    (ask, events)
}

fn fail<P>(console: &mut Option<Console<P>>, error: Error, send: &impl Fn(Event)) {
    *console = None;
    send(Event::Disconnected(Some(error.to_string())));
}

fn read_all<P: Read + Write>(c: &mut Console<P>, send: &impl Fn(Event)) -> Result<(), Error> {
    let version = c.command("ver")?;
    let public_key = c.get("public.key")?.unwrap_or_default();
    let status = c.command("status")?;
    let checks = checks(&c.command("selftest")?);
    send(Event::Overview {
        version,
        public_key,
        status,
        checks,
    });
    let mut values = Vec::with_capacity(FIELDS.len());
    for field in FIELDS {
        values.push(c.get(field.key)?);
    }
    send(Event::Values(values));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io;
    use std::sync::{Arc, Mutex};

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    /// A repeater with a name that `set name` changes.
    #[derive(Clone)]
    struct Board(Arc<Mutex<(String, VecDeque<u8>, String)>>);

    impl Read for Board {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut s = self.0.lock().unwrap();
            if s.1.is_empty() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let n = buf.len().min(s.1.len());
            for b in buf.iter_mut().take(n) {
                *b = s.1.pop_front().unwrap();
            }
            Ok(n)
        }
    }

    impl Write for Board {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut s = self.0.lock().unwrap();
            for &b in buf {
                if b != b'\r' {
                    s.2.push(b as char);
                    continue;
                }
                let line = std::mem::take(&mut s.2);
                let answer = match line.as_str() {
                    "get public.key" => format!("> {KEY}"),
                    "get name" => format!("> {}", s.0),
                    "ver" => "Terp 0.3.2+test".into(),
                    "selftest" => "radio: OK started".into(),
                    l if l.starts_with("set name ") => {
                        s.0 = l["set name ".len()..].into();
                        "OK".into()
                    }
                    l if l.starts_with("get ") => "Error: unknown".into(),
                    _ => "Battery: 4150mV".into(),
                };
                let text = format!("{line}\r\n{answer}\r\n");
                s.1.extend(text.bytes());
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn next_values(events: &Receiver<Event>) -> Vec<Option<String>> {
        loop {
            match events.recv_timeout(Duration::from_secs(20)).unwrap() {
                Event::Values(v) => return v,
                Event::Disconnected(e) => panic!("disconnected: {e:?}"),
                _ => {}
            }
        }
    }

    #[test]
    fn connect_reads_everything_and_a_change_reads_it_again() {
        let board = Board(Arc::new(Mutex::new((
            "NL-TEST-01".into(),
            VecDeque::new(),
            String::new(),
        ))));
        let (ask, events) = spawn(move |_: &str| Ok(board.clone()), || {});
        ask.send(Ask::Connect("fake".into())).unwrap();
        let values = next_values(&events);
        assert_eq!(values[0].as_deref(), Some("NL-TEST-01"));
        assert_eq!(values[1], None, "unknown keys read as no value");
        ask.send(Ask::Change("set name NL-TEST-02".into())).unwrap();
        assert_eq!(next_values(&events)[0].as_deref(), Some("NL-TEST-02"));
    }

    #[test]
    fn a_port_that_does_not_open_says_why() {
        let (ask, events) = spawn(|_: &str| Err::<Board, _>("busy".to_owned()), || {});
        ask.send(Ask::Connect("fake".into())).unwrap();
        match events.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Disconnected(Some(e)) => assert_eq!(e, "busy"),
            other => panic!("{other:?}"),
        }
    }
}
