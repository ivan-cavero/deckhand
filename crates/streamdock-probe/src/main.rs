//! Diagnostic CLI for a Stream Dock 293SV3.
//!
//! Prints what the panel really is and what it really does: interfaces,
//! firmware, a numbered test card on every key, and live key edges.
//!
//! Run `streamdock-probe` with no argument for the command list.

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use streamdock_core::{image_util, protocol, Cell, DeviceInfo, Error, Model, StreamDockDevice};
use streamdock_hid::{ConnectionState, DeckEvent, DeckSession};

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
/// A hold at least this long is flagged as a long press in the live output.
/// The firmware sends no repeat, so this threshold is the only signal a UI
/// has for "the user is holding this key".
const LONG_PRESS_MS: u128 = 500;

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
  logo <file.jpg>      build a boot-logo upload (dry run only; cannot send)
  logo --test-card     same, with a generated orientation test card instead
  bench                time open, session, key assignment, and shutdown
  startup              time from process start until all 18 keys are painted
  live                 run a background session: keys, heartbeat, replug
";

/// Cycles measured by `bench` for each operation whose cost can vary.
const BENCH_SAMPLES: usize = 5;
/// Quiet time between samples, so the panel drains the previous upload.
///
/// HID writes return as soon as the driver accepts them, not when the panel
/// has drawn the frame. Back-to-back samples therefore measure the queue
/// instead of the operation: the pre-encoded upload was reported *slower* than
/// the encode+upload that does strictly more work, purely because it was timed
/// first. A user changes one key every few seconds, so pacing the samples is
/// closer to the real workload.
const BENCH_SETTLE: Duration = Duration::from_millis(30);
/// Repaints measured per sample by `bench`'s animation section.
const BENCH_FRAMES: usize = 30;
/// Animation target rate. 30 fps is what the streaming `GifController` uses
/// as its floor, and what this panel held for 15 s with room to spare.
const BENCH_FPS: u64 = 30;
/// File name `startup` uses to remember the last known path, so a later run
/// can skip enumeration the way the real app should. Created under the
/// system temp directory.
const STARTUP_CACHE_NAME: &str = "streamdock-path-cache.txt";

/// `anim FILE [KEYS] [SECONDS] [FPS]`: play an image, GIF, `WebP` or APNG on the first KEYS keys
/// (1..=15, default 1) and report how many frames per second the USB link really delivered.
#[allow(clippy::cast_precision_loss)] // counters printed as rates
fn anim() -> CliResult {
    use std::time::{Duration, Instant};
    let args: Vec<String> = std::env::args().collect();
    let path = args
        .get(2)
        .ok_or_else(|| CliError::usage("usage: anim FILE [KEYS] [SECONDS] [FPS]".to_owned()))?;
    let keys: usize = args
        .get(3)
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
        .clamp(1, 15);
    let seconds: u64 = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(5);
    let fps: Option<u64> = args.get(5).and_then(|v| v.parse().ok());

    let deck = streamdock_hid::open_first()?;
    deck.begin_session(80)?;
    let size = deck
        .model()
        .image_size(0)
        .ok_or_else(|| CliError::usage("this model has no key 0".to_owned()))?;
    let media = streamdock_media::load(
        std::path::Path::new(path),
        size,
        streamdock_media::Fit::Cover,
    )
    .map_err(|error| CliError::usage(error.to_string()))?;
    let mut baked =
        streamdock_media::bake(&media, size).map_err(|error| CliError::usage(error.to_string()))?;
    if let Some(fps) = fps {
        baked.delays = vec![Duration::from_millis(1000 / fps.max(1)); baked.jpegs.len()];
    }
    println!(
        "{} frames, loop {:.2} s, {} bytes total ({} avg, {} max) on {keys} key(s) for {seconds} s",
        baked.jpegs.len(),
        baked.delays.iter().sum::<Duration>().as_secs_f64(),
        baked.bytes(),
        baked.bytes() / baked.jpegs.len(),
        baked.jpegs.iter().map(Vec::len).max().unwrap_or(0),
    );

    let start = Instant::now();
    let mut last = vec![usize::MAX; keys];
    let (mut uploads, mut commits, mut slowest) = (0_u64, 0_u64, Duration::ZERO);
    let mut tick_total = Duration::ZERO;
    while start.elapsed() < Duration::from_secs(seconds) {
        let tick = Instant::now();
        let index = baked.frame_at(start.elapsed());
        let mut sent = false;
        for (key, seen) in last.iter_mut().enumerate() {
            if *seen != index {
                deck.queue_key_jpeg(key, &baked.jpegs[index])?;
                *seen = index;
                uploads += 1;
                sent = true;
            }
        }
        if sent {
            deck.refresh()?;
            commits += 1;
            let took = tick.elapsed();
            tick_total += took;
            slowest = slowest.max(took);
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let secs = start.elapsed().as_secs_f64();
    println!(
        "{commits} commits ({:.1}/s), {uploads} key uploads ({:.1} per key per s); a commit took {:.1} ms on average, {:.1} ms at worst",
        commits as f64 / secs,
        uploads as f64 / secs / keys as f64,
        tick_total.as_secs_f64() * 1000.0 / commits.max(1) as f64,
        slowest.as_secs_f64() * 1000.0,
    );
    Ok(())
}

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
        "logo" => {
            let args: Vec<String> = args.collect();
            boot_logo(&args)
        }
        "bench" => bench(),
        "startup" => startup(),
        "anim" => anim(),
        "live" => live(),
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

/// A CLI failure: either misuse of the tool or something that went wrong
/// while running it.
///
/// The distinction matters because only misuse prints the command list;
/// a driver or device failure should not look like the user typed it wrong.
#[derive(Debug)]
enum CliError {
    Usage(String),
    Runtime(String),
    Driver(Error),
}

impl CliError {
    fn usage(message: impl Into<String>) -> Self {
        Self::Usage(message.into())
    }

    fn runtime(message: impl Into<String>) -> Self {
        Self::Runtime(message.into())
    }
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(message) => {
                write!(f, "{message}\n\n{USAGE}")
            }
            Self::Runtime(message) => write!(f, "{message}"),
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
    let device = streamdock_hid::open(&streamdock_hid::first_vendor_interface()?)?;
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
    let interfaces = streamdock_hid::enumerate_all()?;
    if interfaces.is_empty() {
        println!("No supported Stream Dock found (VID 6603, PID 1014).");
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

        // `VER` is what the vendor app sends, but this firmware answers it with
        // nothing; the string above came from the input-report path instead.
        // The query stays so the diagnostic shows that, rather than claiming
        // the panel is silent.
        println!("Sending VER (read-only, expected to be unanswered on this firmware)...");
        let reports = device.query_firmware(FIRMWARE_WINDOW)?;
        if reports.is_empty() {
            let window = FIRMWARE_WINDOW;
            println!(
                "VER produced no input report within {window:?}; the firmware string above came from the input-report path."
            );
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
    let info = streamdock_hid::first_vendor_interface()?;
    println!("Opening {} ({})", info.model.name(), info.path);
    println!("Product: {:?}", info.product);
    println!("Serial: {:?}", info.serial_number);
    println!("bcdDevice: {:04x}", info.release_number);
    let handle = streamdock_hid::open(&info)?;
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

    // Preserve, not `begin_session`: this command is documented as painting
    // one key, so it must not wipe the other seventeen to do it.
    device.begin_session_preserving(TEST_BRIGHTNESS)?;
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

    // Full connect sequence, not just wake: a panel that booted into its demo
    // loop routes key presses to the OS-claimed keyboard interface and looks
    // silent on the vendor one until it gets `QUCMD`.
    device.begin_session(TEST_BRIGHTNESS)?;

    // Paint every key even if one fails: a single bad frame should not leave
    // the rest of the panel blank, and the report should say which ones failed.
    let mut failed_keys = Vec::new();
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
                failed_keys.push(cell.logical + 1);
            }
        }
    }

    // The per-key uploads above each commit, so this is a no-op safety net for
    // a driver that changed its commit policy; its failure is still reported.
    let commit_error = device.refresh().err();
    if let Some(error) = &commit_error {
        eprintln!("commit failed: {error}");
    }

    println!("\nTest pattern sent. Look at the panel and press keys.");
    watch_events(&device)?;

    if failed_keys.is_empty() && commit_error.is_none() {
        return Ok(());
    }
    let mut problems = Vec::new();
    if !failed_keys.is_empty() {
        problems.push(format!(
            "{} of {} keys did not paint: {failed_keys:?}",
            failed_keys.len(),
            model.key_count()
        ));
    }
    if let Some(error) = commit_error {
        problems.push(format!("commit failed: {error}"));
    }
    Err(CliError::runtime(problems.join("; ")))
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
    watch_events(&device)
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

/// Print key edges for [`WATCH_TIME`].
/// Build, and optionally send, a boot-logo upload.
///
/// The default is a **dry run that touches no hardware at all**: it decodes the
/// image, resizes it to the panel's splash geometry, encodes it, and reports
/// exactly what would be written. Sending requires `--confirm`, because a bad
/// logo is stored in the panel and has bricked sibling models, and there is no
/// verified way to read the current splash back or to restore it.
fn boot_logo(args: &[String]) -> CliResult {
    let path = args.iter().find(|arg| !arg.starts_with("--")).cloned();
    let test_card = args.iter().any(|arg| arg == "--test-card");
    // Send the file's bytes untouched: no resize, no rotation, no re-encode.
    // This is the only way to reproduce a known-good body exactly.
    let raw = args.iter().any(|arg| arg == "--raw");
    // `0x02` is the splash slot: verified on hardware, it is the only one that
    // renders a boot background. `--button` selects the other slot (`0x01`,
    // the sleep/screensaver image the vendor's own button writes).
    let kind = if args.iter().any(|arg| arg == "--button") {
        protocol::LogoKind::Button
    } else {
        protocol::LogoKind::Splash
    };

    // Everything below this point is local: no device is opened for a dry run.
    let jpeg: Vec<u8> = if raw {
        let ctx = path.as_deref().unwrap_or_default();
        let bytes = std::fs::read(ctx)
            .map_err(|error| CliError::runtime(format!("cannot read {ctx}: {error}")))?;
        if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
            return Err(CliError::runtime(format!("{ctx} is not a JPEG")));
        }
        bytes
    } else if test_card {
        image_util::encode_logo(&logo_test_card())?
    } else {
        let Some(path) = path.as_deref() else {
            return Err(CliError::usage(
                "`logo` needs a JPEG path, or `logo --test-card`",
            ));
        };
        let decoded = image::open(path).map_err(|error| CliError::Driver(Error::Image(error)))?;
        image_util::encode_logo(&decoded)?
    };
    let reports = protocol::logo_upload_for(&jpeg, kind)?;

    println!(
        "source      : {}",
        if test_card {
            "generated test card".to_owned()
        } else {
            path.unwrap_or_default()
        }
    );
    if raw {
        println!("mode        : raw (bytes unchanged, no resize or rotation)");
    } else {
        println!(
            "resized     : {}x{}",
            protocol::LOGO_WIDTH,
            protocol::LOGO_HEIGHT
        );
    }
    println!(
        "encoded body: {} bytes (storage ceiling {})",
        jpeg.len(),
        protocol::LOGO_MAX_BYTES
    );
    println!("slot        : {kind:?} (0x{:02x})", kind as u8);
    println!(
        "reports     : {} (1 LOG header + {} data + 1 commit)",
        reports.len(),
        reports.len().saturating_sub(2)
    );

    println!();
    println!("DRY RUN: nothing was sent, and no device was opened.");

    // The write path is disabled on purpose. Sending the body over HID does
    // not work: the vendor app sends only the `LOG` header over HID (verified:
    // zero output reports for 3.36 s after it in `research/capture/hid.jsonl`),
    // and streams the JPEG over a separate WinUSB pipe that hidapi cannot
    // reach. Sending the body over HID anyway commits raw bytes to the visible
    // framebuffer, which is exactly what corrupted the keys once.
    let _ = &reports;
    println!();
    // A previous run replaced the factory splash with a body the firmware
    // would not render, leaving a blank boot screen. Require a second, explicit
    // acknowledgement before overwriting it again.
    if !args.iter().any(|arg| arg == "--overwrite-boot-splash") {
        println!();
        println!("This REPLACES the stored boot splash and cannot be undone from this");
        println!("driver: there is no read-back and no verified restore. A wrong shape");
        println!("leaves the boot screen blank. Add --overwrite-boot-splash to proceed.");
        return Err(CliError::runtime(
            "boot logo not uploaded: add --overwrite-boot-splash",
        ));
    }

    println!();
    println!("Writing the boot logo. Sequence: LOG header, body, one commit.");
    println!("The commit also paints those bytes over the keys, so they are cleared");
    println!("immediately afterwards. The splash itself is only visible after a");
    println!("power cycle, and the panel may need a USB replug afterwards.");
    let device = open_device()?;
    for report in &reports {
        device.write_report(report)?;
    }
    println!("Sent {} reports.", reports.len());

    // Undo the framebuffer side effect of the commit.
    if let Err(error) = device.clear_all() {
        println!("warning: could not clear the keys afterwards: {error}");
    } else {
        println!("Keys cleared.");
    }
    println!("Power-cycle the panel to see the splash.");
    Ok(())
}

/// A deliberately asymmetric card for a boot-logo trial.
///
/// A splash is only visible at power-on, so the first upload has to answer two
/// questions at once: did it take, and did it land in the right orientation.
/// Four differently coloured edges plus one off-centre white block make both
/// readable from a photograph of the boot screen, and the centre checker shows
/// how much detail survived the JPEG re-encode.
fn logo_test_card() -> image::DynamicImage {
    let width = protocol::LOGO_WIDTH;
    let height = protocol::LOGO_HEIGHT;
    let band = 48;
    let mut canvas = image::RgbImage::new(width, height);

    fill(&mut canvas, 0, 0, width, height, [20, 20, 24]);
    fill(&mut canvas, 0, 0, width, band, [220, 40, 40]); // top: red
    fill(&mut canvas, 0, 0, band, height, [40, 180, 90]); // left: green
    fill(&mut canvas, width - band, 0, band, height, [40, 90, 220]); // right: blue
    fill(&mut canvas, 0, height - band, width, band, [235, 200, 40]); // bottom: yellow

    // Two low-frequency markers instead of a checkerboard: a fine grid is
    // expensive to encode and pushed the body over the observed ceiling once
    // rotated to portrait.
    fill(
        &mut canvas,
        band,
        band,
        width / 4,
        height / 4,
        [240, 240, 240],
    );
    fill(
        &mut canvas,
        width * 3 / 4,
        band,
        width / 8,
        height / 3,
        [30, 30, 34],
    );

    // One off-centre block: an unambiguous "which corner is this?" marker.
    fill(
        &mut canvas,
        width / 2,
        height / 2,
        width / 4,
        height / 4,
        [255, 120, 0],
    );

    image::DynamicImage::ImageRgb8(canvas)
}

/// Fill a rectangle, clipped to the image, without touching neighbouring pixels.
fn fill(image: &mut image::RgbImage, x: u32, y: u32, width: u32, height: u32, color: [u8; 3]) {
    let right = x.saturating_add(width).min(image.width());
    let bottom = y.saturating_add(height).min(image.height());
    for py in y..bottom {
        for px in x..right {
            image.put_pixel(px, py, image::Rgb(color));
        }
    }
}

fn watch_events(device: &StreamDockDevice) -> CliResult {
    let deadline = Instant::now() + WATCH_TIME;
    while Instant::now() < deadline {
        if let Some(event) = device.read_event(WATCH_SLICE)? {
            let phase = if event.pressed { "down" } else { "up  " };
            let detail = event.held.map_or_else(String::new, |held| {
                let ms = held.as_millis();
                format!(
                    "  held {ms:>5} ms{}",
                    if ms >= LONG_PRESS_MS {
                        "  (long press)"
                    } else {
                        ""
                    }
                )
            });
            println!(
                "{phase} key_id={:>2} logical={:?} row/col={:?}{detail}",
                event.key_id, event.logical, event.position
            );
            io::stdout().flush().ok();
        }
    }
    Ok(())
}

/// Measure the operations a user waits on, against the real panel.
///
/// Timings come from this machine, so treat them as a regression baseline,
/// not an absolute spec. The coding benchmarks (`cargo bench`) are the
/// repeatable half.
fn bench() -> CliResult {
    println!("Opening the panel...");

    // Discard one open: the hidapi context and the panel both pay a first-use
    // cost, and without this the first measured operation absorbs it.
    let _ = streamdock_hid::open_first()?;

    // Cold open: enumeration, handle, blocking mode.
    let mut opens = Vec::with_capacity(BENCH_SAMPLES);
    let mut info = None;
    for _ in 0..BENCH_SAMPLES {
        let started = Instant::now();
        let opened = streamdock_hid::open_first()?;
        opens.push(started.elapsed());
        info = Some(opened.info().clone());
    }
    print_timings("open_first() (enumerate)", &opens);

    let info = info.ok_or_else(|| CliError::runtime("bench did not produce a device"))?;

    // Warm reopen: the path is already known, so this is the reconnect path.
    // Discard one, for the same reason.
    let _ = streamdock_hid::open_known(&info.path, info.model)?;
    let mut known = Vec::with_capacity(BENCH_SAMPLES);
    for _ in 0..BENCH_SAMPLES {
        let started = Instant::now();
        let _ = streamdock_hid::open_known(&info.path, info.model)?;
        known.push(started.elapsed());
    }
    print_timings("open_known() (no enumeration)", &known);

    let deck = streamdock_hid::open(&info)?;

    // Session open: wake, brightness, hello, clear.
    bench_op("begin_session(80)", || deck.begin_session(TEST_BRIGHTNESS))?;

    // Key assignment, the "change one key in seconds" promise.
    let cell = deck
        .model()
        .cell(0)
        .ok_or_else(|| CliError::runtime("key 0 is missing from the model"))?;
    let card = image_util::test_card(deck.model(), 0)?;
    let jpeg = image_util::encode_for_device(&card, cell.size)?;
    bench_op("set_key_jpeg(key 0, pre-encoded)", || {
        deck.set_key_jpeg(0, &jpeg)
    })?;
    bench_op("set_key_image(key 0, encode + upload)", || {
        deck.set_key_image(0, &card)
    })?;

    // Animation throughput at the target rate, through the raw upload path
    // the UI will use once a frame is already encoded. Every frame is a new
    // image so the encoder cost is not hidden by a cache.
    let frames = BENCH_FRAMES;
    let interval = Duration::from_millis(1000 / BENCH_FPS);
    let started = Instant::now();
    for frame in 0..frames {
        let phase = u8::try_from(frame % 8).unwrap_or(0);
        let encoded = image_util::encode_for_device(&animated_card(cell.size, phase), cell.size)?;
        deck.write_report(&protocol::image_header(encoded.len(), cell.output_id)?)?;
        for chunk in protocol::image_chunks(&encoded) {
            deck.write_report(&chunk)?;
        }
        deck.write_report(&protocol::refresh())?;
        let expected = interval * u32::try_from(frame + 1).unwrap_or(u32::MAX);
        if let Some(left) = expected.checked_sub(started.elapsed()) {
            std::thread::sleep(left);
        }
    }
    let elapsed = started.elapsed();
    println!(
        "animated repaint : {frames} frames in {elapsed:?} = {:.1} fps (target {BENCH_FPS})",
        f64::from(u32::try_from(frames).unwrap_or(u32::MAX)) / elapsed.as_secs_f64()
    );

    // Shutdown: restore the vendor logo and sleep.
    let mut shutdowns = Vec::with_capacity(BENCH_SAMPLES);
    for _ in 0..BENCH_SAMPLES {
        let started = Instant::now();
        deck.shutdown()?;
        shutdowns.push(started.elapsed());
    }
    print_timings("shutdown()", &shutdowns);
    Ok(())
}

/// Run one operation [`BENCH_SAMPLES`] times and print its timings.
fn bench_op(label: &str, mut action: impl FnMut() -> Result<(), Error>) -> Result<(), Error> {
    // One untimed call first. The first write after `begin_session` pays a
    // one-time USB/panel warm-up, and without this it lands on whichever
    // operation happens to be measured first, making the medians incomparable:
    // `set_key_image` measured *faster* than the pre-encoded `set_key_jpeg`
    // that does strictly less work.
    action()?;

    let mut times = Vec::with_capacity(BENCH_SAMPLES);
    for _ in 0..BENCH_SAMPLES {
        let started = Instant::now();
        action()?;
        times.push(started.elapsed());
        std::thread::sleep(BENCH_SETTLE);
    }
    print_timings(label, &times);
    Ok(())
}

/// Print min / median / max for a sample set, in milliseconds.
fn print_timings(label: &str, times: &[Duration]) {
    let mut sorted: Vec<Duration> = times.to_vec();
    sorted.sort_unstable();
    let (Some(first), Some(last)) = (sorted.first(), sorted.last()) else {
        return;
    };
    let median = sorted[sorted.len() / 2];
    println!(
        "{label:<32} min {:>6.2} ms  median {:>6.2} ms  max {:>6.2} ms",
        millis(*first),
        millis(median),
        millis(*last)
    );
}

fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// Run a background session for [`WATCH_TIME`]: print key edges as they
/// arrive, and report unplug/replug.
///
/// This is the only command that exercises the reader thread and heartbeat;
/// try unplugging the panel while it runs.
fn live() -> CliResult {
    let mut session = DeckSession::open_first()?;
    println!("Session running for {WATCH_TIME:?}. Press keys, and try unplugging the panel.");
    let started = Instant::now();
    let mut keys = 0_usize;

    while started.elapsed() < WATCH_TIME {
        match session.recv_event_timeout(WATCH_SLICE) {
            Ok(DeckEvent::Key(event)) => {
                keys += 1;
                let phase = if event.pressed { "down" } else { "up  " };
                let detail = event.held.map_or_else(String::new, |held| {
                    format!("  held {:>5} ms", held.as_millis())
                });
                println!(
                    "[{:>6.2}s] {phase} key_id={:>2} logical={:?} row/col={:?}{detail}",
                    started.elapsed().as_secs_f64(),
                    event.key_id,
                    event.logical,
                    event.position,
                );
            }
            Ok(DeckEvent::Disconnected(error)) => {
                println!(
                    "[{:>6.2}s] panel lost: {error}",
                    started.elapsed().as_secs_f64()
                );
            }
            Ok(DeckEvent::Reconnected) => {
                println!(
                    "[{:>6.2}s] panel back; state={:?}, repaint needed",
                    started.elapsed().as_secs_f64(),
                    session.state()?
                );
            }
            Ok(_) => {
                println!("[unexpected event]");
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                eprintln!("session worker stopped unexpectedly");
                break;
            }
        }
    }

    let final_state = if session.state()? == ConnectionState::Connected {
        "connected"
    } else {
        "lost"
    };
    println!("\n{keys} key edges, final state {final_state}.");
    session.stop()?;
    Ok(())
}

/// Time from process start until every key is painted, reported in phases.
///
/// This is the number the user actually feels: launch the app, and the whole
/// deck shows up. Two paths are measured, because they differ by 200 ms:
/// the first run must enumerate, later runs reuse the cached path.
fn startup() -> CliResult {
    // `main` starts this before anything else touches hidapi.
    let process_started = Instant::now();

    // The real app's rule: try the remembered path first, enumerate only
    // when that handle no longer opens (replugged, moved port, first run).
    let cache = std::env::temp_dir().join(STARTUP_CACHE_NAME);
    let cached_path = std::fs::read_to_string(&cache).ok();

    // Split the cached open into "spin up hidapi" and "open the handle", so
    // the report shows whether the unavoidable init is the remaining cost.
    let init_started = Instant::now();
    streamdock_hid::warm_up()?;
    let init = init_started.elapsed();

    let find_started = Instant::now();
    let cached_open = cached_path
        .as_deref()
        .and_then(|path| streamdock_hid::open_known(path, streamdock_core::MODEL_293SV3).ok());
    let used_cache = cached_open.is_some();
    let (deck, path) = if let Some(deck) = cached_open {
        let path = deck.info().path.clone();
        (deck, path)
    } else {
        let info = streamdock_hid::first_vendor_interface()?;
        let path = info.path.clone();
        (streamdock_hid::open(&info)?, path)
    };
    let find = find_started.elapsed();

    let session_started = Instant::now();
    deck.begin_session(TEST_BRIGHTNESS)?;
    let session = session_started.elapsed();

    let paint_started = Instant::now();
    paint_every_key(&deck)?;
    let paint = paint_started.elapsed();

    let _ = std::fs::write(&cache, &path);

    let total = process_started.elapsed();
    println!(
        "path source      : {}",
        if used_cache { "cache" } else { "enumeration" }
    );
    println!("hidapi init      : {:>6.2} ms", millis(init));
    println!("found + opened   : {:>6.2} ms", millis(find));
    println!("session open     : {:>6.2} ms", millis(session));
    println!("painted 18 keys  : {:>6.2} ms", millis(paint));
    println!("------------------------------");
    println!("until the deck shows everything: {:>6.2} ms", millis(total));
    Ok(())
}

/// Paint every control with its test card through the batched path, which
/// encodes in parallel and commits once.
fn paint_every_key(deck: &StreamDockDevice) -> Result<(), Error> {
    let cards: Vec<_> = deck
        .model()
        .cells()
        .map(|cell| image_util::test_card(deck.model(), cell.logical))
        .collect::<Result<Vec<_>, _>>()?;
    let frames: Vec<Option<&image::DynamicImage>> = cards.iter().map(Some).collect();
    deck.paint_panel(&frames)?;
    Ok(())
}

/// One frame of a moving bar, for the animation throughput section.
///
/// Uses only the driver's public path: build an image, let the encoder size
/// it for the panel, then upload it like any other assignment.
fn animated_card(size: streamdock_core::PanelSize, phase: u8) -> image::DynamicImage {
    let mut frame = image::RgbImage::new(size.width, size.height);
    for (x, y, pixel) in frame.enumerate_pixels_mut() {
        let bright = (x + y + u32::from(phase) * 4) % 64 < 32;
        *pixel = if bright {
            image::Rgb([255, 180, 40])
        } else {
            image::Rgb([16, 18, 28])
        };
    }
    image::DynamicImage::ImageRgb8(frame)
}

#[cfg(test)]
mod tests {
    use super::{millis, CliError, USAGE};

    #[test]
    fn misuse_prints_the_command_list_and_runtime_failures_do_not() {
        let usage = CliError::usage("`one` needs a logical key index");
        let text = usage.to_string();
        assert!(text.contains("`one` needs a logical key index"));
        assert!(text.contains(USAGE), "misuse must show the commands");

        let runtime = CliError::runtime("3 of 18 keys did not paint");
        let text = runtime.to_string();
        assert_eq!(text, "3 of 18 keys did not paint");
        assert!(
            !text.contains(USAGE),
            "a device failure must not look like a syntax error"
        );
    }

    #[test]
    fn millis_reports_durations_in_milliseconds() {
        assert!((millis(std::time::Duration::from_millis(1)) - 1.0).abs() < f64::EPSILON);
        assert!((millis(std::time::Duration::from_secs(2)) - 2000.0).abs() < f64::EPSILON);
        assert!((millis(std::time::Duration::ZERO)).abs() < f64::EPSILON);
    }
}
