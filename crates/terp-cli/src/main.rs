//! `terp`: manage a Terp or MeshCore repeater on a USB cable.

use std::process::ExitCode;
use std::time::Duration;

use terp_cli::commands::{Outcome, USAGE, run};
use terp_cli::console::Console;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let port = match args.iter().position(|a| a == "--port") {
        Some(i) if i + 1 < args.len() => {
            let port = args.remove(i + 1);
            args.remove(i);
            Some(port)
        }
        Some(_) => return fail("--port needs a port, such as --port /dev/cu.usbmodem101"),
        None => None,
    };
    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("ports") => {
            for port in ports() {
                println!("{port}");
            }
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let port = match port {
        Some(port) => port,
        None => match ports().as_slice() {
            [one] => one.clone(),
            [] => return fail("No repeater found on USB. Connect one, or name it with --port."),
            many => {
                return fail(&format!(
                    "More than one USB port: {}. Pick one with --port.",
                    many.join(", ")
                ));
            }
        },
    };
    let serial = match serialport::new(&port, 115_200)
        .timeout(Duration::from_millis(100))
        .dtr_on_open(true)
        .open()
    {
        Ok(serial) => serial,
        Err(e) => return fail(&format!("Can't open {port}: {e}")),
    };
    // The repeater may restart its console when the port opens.
    std::thread::sleep(Duration::from_millis(1500));
    let mut console = Console::new(serial, Duration::from_secs(10));
    match run(
        &mut console,
        &args,
        &mut std::io::stdin().lock(),
        &mut std::io::stdout(),
    ) {
        Ok(Outcome::Done) => ExitCode::SUCCESS,
        Ok(Outcome::Refused) => ExitCode::from(1),
        Err(e) => fail(&e),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("terp: {message}");
    ExitCode::from(2)
}

/// The ports that look like a repeater on USB.
fn ports() -> Vec<String> {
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
