use std::io::{self, Write};
use std::thread;
use std::time::{Duration, Instant};

use streamdock_core::{device, image_util};

fn main() {
    let command = std::env::args().nth(1).unwrap_or_else(|| "list".into());

    let result = match command.as_str() {
        "list" | "devices" => list_devices(),
        "version" => print_version(),
        "read" => read_keys(),
        "test" => test_pattern(),
        "one" => {
            let logical = std::env::args()
                .nth(2)
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            one_key(logical)
        }
        "clear" => clear(),
        other => {
            eprintln!(
                "usage: streamdock-probe [list|version|read|test|one <0-17>|clear] (got {other:?})"
            );
            std::process::exit(2);
        }
    };

    if let Err(error) = result {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn list_devices() -> streamdock_core::Result<()> {
    let interfaces = device::enumerate_all()?;
    if interfaces.is_empty() {
        println!("No supported Stream Dock found (VID 6603, PID 1014/1005).");
        return Ok(());
    }

    for info in interfaces {
        println!("path        : {}", info.path);
        println!("model       : {}", info.model.name());
        println!("usb         : {:04x}:{:04x}", info.vendor_id, info.product_id);
        println!("manufacturer: {:?}", info.manufacturer);
        println!("product     : {:?}", info.product);
        println!("serial      : {:?}", info.serial_number);
        println!("bcdDevice   : {:04x}", info.release_number);
        println!(
            "hid         : usage_page=0x{:04x} usage=0x{:04x} interface={}",
            info.usage_page, info.usage, info.interface_number
        );
        println!("vendor iface: {}", info.is_vendor_interface());
        println!();
    }
    Ok(())
}

fn print_version() -> streamdock_core::Result<()> {
    let device = open_device()?;
    match device.feature_report(0x01, 64) {
        Ok(report) => {
            println!("feature report 0x01 ({} bytes): {:02x?}", report.len(), report);
            println!(
                "feature text: {:?}",
                streamdock_core::protocol::printable_text(&report)
            );
        }
        Err(error) => println!("feature report 0x01: {error}"),
    }

    println!("Sending CRT VER (read-only)...");
    for (index, report) in device
        .query_firmware(std::time::Duration::from_millis(1500))?
        .iter()
        .enumerate()
    {
        let shown = report.len().min(64);
        println!(
            "input {index} ({} bytes): {:02x?}",
            report.len(),
            &report[..shown]
        );
        if let Some(text) = streamdock_core::protocol::printable_text(report) {
            println!("  text: {text}");
        }
    }
    Ok(())
}

fn open_device() -> streamdock_core::Result<streamdock_core::StreamDockDevice> {
    let devices = device::enumerate()?;
    let info = devices.first().ok_or(streamdock_core::Error::NotFound)?;
    println!("Opening {} ({})", info.model.name(), info.path);
    println!("Product: {:?}", info.product);
    println!("Serial: {:?}", info.serial_number);
    println!("bcdDevice: {:04x}", info.release_number);
    let device = streamdock_core::StreamDockDevice::open(info)?;
    println!("Firmware: {:?}", device.firmware_version());
    Ok(device)
}

fn clear() -> streamdock_core::Result<()> {
    let device = open_device()?;
    device.wake()?;
    device.clear_all()?;
    println!("Cleared.");
    Ok(())
}

fn one_key(logical: usize) -> streamdock_core::Result<()> {
    let device = open_device()?;
    let model = device.model();
    let position = model
        .position(logical)
        .ok_or(streamdock_core::Error::MissingVendorInterface)?;

    device.wake()?;
    device.set_brightness(80)?;
    let card = image_util::test_card(model, logical);
    let jpeg = image_util::encode_for_device(&card, model.image_size(logical))?;
    println!(
        "Sending logical {} (row {}, col {}, display id {:?}), {} bytes",
        logical + 1,
        position.row + 1,
        position.column + 1,
        model.output_id(logical),
        jpeg.len()
    );
    device.set_key_jpeg(logical, &jpeg)?;
    device.refresh()?;
    thread::sleep(Duration::from_secs(2));
    Ok(())
}

fn test_pattern() -> streamdock_core::Result<()> {
    let device = open_device()?;
    let model = device.model();

    device.wake()?;
    device.set_brightness(80)?;
    device.clear_all()?;

    for logical in 0..model.key_count() {
        let card = image_util::test_card(model, logical);
        let jpeg = image_util::encode_for_device(&card, model.image_size(logical))?;
        let position = model.position(logical).unwrap();
        println!(
            "key {:>2} -> row {} col {} display id {:?}, {} bytes JPEG",
            logical + 1,
            position.row + 1,
            position.column + 1,
            model.output_id(logical),
            jpeg.len()
        );
        device.set_key_jpeg(logical, &jpeg)?;
    }

    device.refresh()?;
    println!("\nTest pattern sent. Look at the device and press keys;");
    println!("press Ctrl+C to stop (or wait 90 seconds).\n");

    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(90) {
        if let Some(event) = device.read_event(250)? {
            println!(
                "key_id={:>2} logical={:?} row/col={:?} pressed={}",
                event.key_id, event.logical, event.position, event.pressed
            );
            io::stdout().flush().ok();
        }
    }

    Ok(())
}

fn read_keys() -> streamdock_core::Result<()> {
    let device = open_device()?;
    device.wake()?;
    println!("Reading input reports for 90 seconds (Ctrl+C to stop)...");
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(90) {
        if let Some(event) = device.read_event(250)? {
            println!(
                "key_id={:>2} logical={:?} row/col={:?} pressed={}",
                event.key_id, event.logical, event.position, event.pressed
            );
            io::stdout().flush().ok();
        }
    }
    let _ = thread::sleep(Duration::from_millis(10));
    Ok(())
}
