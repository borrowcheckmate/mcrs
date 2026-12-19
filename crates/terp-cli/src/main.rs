//! `terp`: manage a Terp or MeshCore repeater on a USB cable.

use std::process::ExitCode;
use std::time::Duration;

use terp_cli::commands::{Outcome, USAGE, run};
use terp_cli::console::Console;
use terp_cli::{package, update};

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
    if args[0] == "update" {
        return match install(&port, &args[1..]) {
            Ok(Outcome::Done) => ExitCode::SUCCESS,
            Ok(Outcome::Refused) => ExitCode::from(1),
            Err(e) => fail(&e),
        };
    }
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

fn open(port: &str) -> Result<Console<Box<dyn serialport::SerialPort>>, String> {
    let serial = serialport::new(port, 115_200)
        .timeout(Duration::from_millis(100))
        .dtr_on_open(true)
        .open()
        .map_err(|e| format!("Can't open {port}: {e}"))?;
    // The repeater may restart its console when the port opens.
    std::thread::sleep(Duration::from_millis(1500));
    Ok(Console::new(serial, Duration::from_secs(10)))
}

/// `terp update <file>`: read, restart into update mode, send, check.
fn install(port: &str, args: &[String]) -> Result<Outcome, String> {
    let [file] = args else {
        return Err("Usage: terp update <file>-dfu-ota.zip".into());
    };
    let zip = std::fs::read(file).map_err(|e| format!("Can't read {file}: {e}"))?;
    let package = package::read(&zip)?;
    let before = update::snapshot(&mut open(port)?)?;
    println!("Now:     {}", before.version);
    println!("Restarting into update mode.");
    update::touch(port);
    let boot = update::wait_for_port(ports, Duration::from_secs(15))?;
    print!("Sending {} bytes: ", package.bin.len());
    update::send(&boot, &package, &mut std::io::stdout())?;
    println!("Sent. Waiting for the repeater to start.");
    let back = update::wait_for_port(ports, Duration::from_secs(30))?;
    // Its console takes a moment longer than its port.
    std::thread::sleep(Duration::from_secs(2));
    let after = update::snapshot(&mut open(&back)?)
        .map_err(|e| format!("{e} If the board is still in update mode, run the update again."))?;
    println!("Now:     {}", after.version);
    let changed = update::differences(&before, &after);
    if changed.is_empty() {
        println!(
            "The key and all {} settings are as before.",
            after.settings.len()
        );
        return Ok(Outcome::Done);
    }
    for line in changed {
        println!("{line}");
    }
    Ok(Outcome::Refused)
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
