//! Diagnostic CLI for a Stream Dock 293SV3.
//!
//! Prints what the panel really is and what it really does: interfaces,
//! firmware, a numbered test card on every key, and live key edges.
//!
//! Run `streamdock-probe` with no argument for the command list.

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use streamdock_core::{
    device, image_util, protocol, Cell, DeviceInfo, Error, Model, StreamDockDevice,
};

/// How long the watch commands listen before returning.
const WATCH_TIME: Duration = Duration::from_secs(90);
/// Timeout for one blocking input read while watching.
const WATCH_SLICE: Duration = Duration::from_millis(250);
/// Time the firmware query waits for a reply.
const FIRMWARE_WINDOW: Duration = Duration::from_millis(1500);
/// Brightness used by the test patterns.
const TEST_BRIGHTNESS: u8 = 80;
/// Bytes of a report shown in hex dumps.
const HEX_PREVIEW: usize = 64;

const USAGE: &str = "\
usage: streamdock-probe <command>

commands:
  list                 every HID interface of a supported deck
  version              firmware string and raw input reports
  read                 print key edges for 90 seconds
  test                 paint a numbered card on every key, then watch keys
  one <logical>        paint one key, 0..17
  clear                clear every key
  brightness <0-100>   set backlight brightness
  sleep | wake         put the panel to sleep or wake it
  heartbeat            send one CONNECT and report the result
  raw                  hex-dump every input report for 90 seconds
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "list".into());

    let result = match command.as_str() {
        "list" | "devices" => list_devices(),
        "version" => print_version(),
        "read" => print_events("Reading key edges"),
        "test" => test_pattern(),
        "one" => args
            .next()
            .and_then(|value| value.parse::<usize>().ok())
            .map_or_else(
                || Err(CliError::usage("`one` needs a logical key index, 0..17")),
                one_key,
            ),
        "clear" => clear(),
        "brightness" => args
            .next()
            .and_then(|value| value.parse::<u8>().ok())
            .map_or_else(
                || Err(CliError::usage("`brightness` needs a value, 0..100")),
                set_brightness,
            ),
        "sleep" => with_device(|device| {
            device.sleep()?;
            println!("Panel asleep.");
            Ok(())
        }),
        "wake" => with_device(|device| {
            device.wake()?;
            println!("Panel awake.");
            Ok(())
        }),
        "heartbeat" => with_device(|device| {
            device.heartbeat()?;
            println!("Heartbeat sent.");
            Ok(())
        }),
        "raw" => raw_dump(),
        "help" | "-h" | "--help" => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => Err(CliError::usage(format!("unknown command {other:?}"))),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// A CLI failure: either misuse of the tool or a driver error.
#[derive(Debug)]
enum CliError {
    Usage(String),
    Driver(Error),
}

impl CliError {
    fn usage(message: impl Into<String>) -> Self {
        Self::Usage(message.into())
    }
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(message) => {
                write!(f, "{message}\n\n{USAGE}")
            }
            Self::Driver(error) => write!(f, "{error}"),
        }
    }
}

impl From<Error> for CliError {
    fn from(error: Error) -> Self {
        Self::Driver(error)
    }
}

type CliResult = Result<(), CliError>;

fn with_device<T>(action: impl FnOnce(&StreamDockDevice) -> Result<T, Error>) -> CliResult {
    let device = StreamDockDevice::open(&device::first_vendor_interface()?)?;
    action(&device)?;
    Ok(())
}

fn print_interface(info: &DeviceInfo) {
    println!("path        : {}", info.path);
    println!("model       : {}", info.model.name());
    println!(
        "usb         : {:04x}:{:04x}",
        info.vendor_id, info.product_id
    );
    println!("manufacturer: {:?}", info.manufacturer);
    println!("product     : {:?}", info.product);
    println!("serial      : {:?}", info.serial_number);
    println!("bcdDevice   : {:04x}", info.release_number);
    println!(
        "hid         : usage_page=0x{:04x} usage=0x{:04x} interface={}",
        info.usage_page, info.usage, info.interface_number
    );
    println!("vendor iface: {}", info.is_vendor_interface());
}

fn list_devices() -> CliResult {
    let interfaces = device::enumerate_all()?;
    if interfaces.is_empty() {
        println!("No supported Stream Dock found (VID 6603, PID 1014/1005).");
        return Ok(());
    }
    for info in &interfaces {
        print_interface(info);
        println!();
    }
    Ok(())
}

fn print_version() -> CliResult {
    with_device(|device| {
        println!("Firmware: {:?}", device.firmware_version());

        match device.feature_report(0x01, HEX_PREVIEW) {
            Ok(report) => println!(
                "feature report 0x01 ({} bytes): {report:02x?}",
                report.len()
            ),
            Err(error) => println!("feature report 0x01: {error} (expected on this model)"),
        }

        println!("Sending VER (read-only)...");
        let reports = device.query_firmware(FIRMWARE_WINDOW)?;
        if reports.is_empty() {
            println!("No input report came back within {FIRMWARE_WINDOW:?}.");
        }
        for (index, report) in reports.iter().enumerate() {
            let shown = report.len().min(HEX_PREVIEW);
            println!(
                "input {index} ({} bytes): {:02x?}",
                report.len(),
                &report[..shown]
            );
            if let Some(text) = protocol::firmware_string(report) {
                println!("  text: {text}");
            }
        }
        Ok(())
    })
}

fn open_device() -> Result<StreamDockDevice, Error> {
    let info = device::first_vendor_interface()?;
    println!("Opening {} ({})", info.model.name(), info.path);
    println!("Product: {:?}", info.product);
    println!("Serial: {:?}", info.serial_number);
    println!("bcdDevice: {:04x}", info.release_number);
    let handle = StreamDockDevice::open(&info)?;
    println!("Firmware: {:?}", handle.firmware_version());
    Ok(handle)
}

fn clear() -> CliResult {
    let device = open_device()?;
    device.wake()?;
    device.clear_all()?;
    println!("Cleared.");
    Ok(())
}

fn set_brightness(percent: u8) -> CliResult {
    if percent > 100 {
        return Err(CliError::usage(format!(
            "brightness {percent} is outside 0..=100"
        )));
    }
    let device = open_device()?;
    device.set_brightness(percent)?;
    println!("Brightness set to {percent}.");
    Ok(())
}

fn one_key(logical: usize) -> CliResult {
    let device = open_device()?;
    let model = device.model();
    let cell = model
        .cell(logical)
        .ok_or(Error::UnknownControl { logical, model })?;

    device.wake()?;
    device.set_brightness(TEST_BRIGHTNESS)?;
    let card = image_util::test_card(model, logical)?;
    let jpeg = image_util::encode_for_device(&card, cell.size)?;
    println!(
        "Sending logical {} (row {}, col {}, display id {}), {} bytes",
        logical + 1,
        cell.position.row + 1,
        cell.position.column + 1,
        cell.output_id,
        jpeg.len()
    );
    device.set_key_jpeg(logical, &jpeg)?;
    Ok(())
}

fn test_pattern() -> CliResult {
    let device = open_device()?;
    let model: Model = device.model();

    device.wake()?;
    device.set_brightness(TEST_BRIGHTNESS)?;
    device.clear_all()?;

    // Paint every key even if one fails: a single bad frame should not leave
    // the rest of the panel blank, and the report should say which ones failed.
    let mut failures = Vec::new();
    for cell in model.cells() {
        match paint_test_card(&device, model, cell) {
            Ok(bytes) => println!(
                "key {:>2} -> row {} col {} display id {}, {bytes} bytes",
                cell.logical + 1,
                cell.position.row + 1,
                cell.position.column + 1,
                cell.output_id,
            ),
            Err(error) => {
                eprintln!("key {:>2} failed: {error}", cell.logical + 1);
                failures.push(cell.logical + 1);
            }
        }
    }

    if let Err(error) = device.refresh() {
        eprintln!("commit failed: {error}");
        failures.push(0);
    }

    println!("\nTest pattern sent. Look at the panel and press keys.");
    watch_events(&device, "key")?;

    if failures.is_empty() {
        Ok(())
    } else {
        Err(CliError::usage(format!(
            "{} of {} keys did not paint: {failures:?}",
            failures.len(),
            model.key_count()
        )))
    }
}

/// Encode and upload one test card, returning the JPEG size for the log line.
fn paint_test_card(device: &StreamDockDevice, model: Model, cell: Cell) -> Result<usize, Error> {
    let card = image_util::test_card(model, cell.logical)?;
    let jpeg = image_util::encode_for_device(&card, cell.size)?;
    device.set_key_jpeg(cell.logical, &jpeg)?;
    Ok(jpeg.len())
}

fn print_events(label: &str) -> CliResult {
    let device = open_device()?;
    device.wake()?;
    println!("{label} for {WATCH_TIME:?} (Ctrl+C to stop)...");
    watch_events(&device, "key")
}

/// Hex-dump every input report, decoded or not, so unknown traffic is visible.
fn raw_dump() -> CliResult {
    let device = open_device()?;
    device.wake()?;
    println!("Hex-dumping every input report for {WATCH_TIME:?}...");
    let deadline = Instant::now() + WATCH_TIME;
    while Instant::now() < deadline {
        let Some(report) = device.read_raw(WATCH_SLICE)? else {
            continue;
        };
        let shown = report.len().min(HEX_PREVIEW);
        match protocol::parse_input(&report) {
            Some(key) => println!(
                "{} bytes: {:02x?}  -> key_id={} pressed={}",
                report.len(),
                &report[..shown],
                key.key_id,
                key.pressed
            ),
            None => println!("{} bytes: {:02x?}", report.len(), &report[..shown]),
        }
        io::stdout().flush().ok();
    }
    Ok(())
}

fn watch_events(device: &StreamDockDevice, _what: &str) -> CliResult {
    let deadline = Instant::now() + WATCH_TIME;
    while Instant::now() < deadline {
        if let Some(event) = device.read_event(WATCH_SLICE)? {
            println!(
                "key_id={:>2} logical={:?} row/col={:?} pressed={}",
                event.key_id, event.logical, event.position, event.pressed
            );
            io::stdout().flush().ok();
        }
    }
    Ok(())
}
